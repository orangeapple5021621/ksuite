//! Where Windows keeps the notifications of all apps. They are read from there the moment they arrive.

use super::sqlite::{Database, Row};
use super::toast::{self, Toast};
use kit::app::{self, App};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

const LOOKS_EVERY: Duration = Duration::from_millis(500);
const MOST: usize = 60;

#[derive(Debug, PartialEq)]
pub struct Notice {
    pub id: i64,
    /// The id of the app that sent it.
    pub from: String,
    pub app: App,
    /// What the app calls it. A later one with the same tag takes its place.
    pub tag: String,
    pub arrived: u64,
    pub toast: Toast,
}

pub type Notices = Vec<Arc<Notice>>;

pub fn now() -> u64 {
    let time = unsafe { GetSystemTimeAsFileTime() };
    (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64
}

/// Calls `tell` on a thread of its own with all notifications, the oldest first, whenever they change.
pub fn watch(tell: impl Fn(Notices) + Send + 'static) {
    let work = move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut store = Store::new(folder());
        loop {
            if let Some(all) = store.changed() {
                tell(all);
            }
            std::thread::sleep(LOOKS_EVERY);
        }
    };
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(work);
}

fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Notifications")
}

struct Store {
    folder: PathBuf,
    /// The count of changes that the database keeps, as of the last reading.
    stamp: Option<[u8; 8]>,
    known: HashMap<Version, Arc<Notice>>,
    apps: HashMap<String, App>,
    last: Vec<Version>,
}

/// A notification, when it came, and a sum of the values in it that the app may change later.
type Version = (i64, u64, u64);
type Values = HashMap<String, String>;

impl Store {
    fn new(folder: PathBuf) -> Self {
        Self { folder, stamp: None, known: HashMap::new(), apps: HashMap::new(), last: vec![(-1, 0, 0)] }
    }

    /// All notifications, if there are other ones than before.
    fn changed(&mut self) -> Option<Notices> {
        let stamp = self.stamp()?;
        if self.stamp == Some(stamp) {
            return None;
        }
        let (versions, all) = self.read()?;
        self.stamp = Some(stamp);
        let last = std::mem::replace(&mut self.last, versions);
        (last != self.last).then_some(all)
    }

    /// The index next to the database starts with a count of its changes, so there is no need to open it to ask.
    fn stamp(&self) -> Option<[u8; 8]> {
        let mut start = [0; 24];
        std::fs::File::open(self.folder.join("wpndatabase.db-shm")).ok()?.read_exact(&mut start).ok()?;
        let mut stamp = [0; 8];
        stamp[..4].copy_from_slice(&start[8..12]);
        stamp[4..].copy_from_slice(&start[16..20]);
        Some(stamp)
    }

    fn read(&mut self) -> Option<(Vec<Version>, Notices)> {
        let database = Database::open(&self.folder.join("wpndatabase.db").to_string_lossy())?;
        let question = format!(
            r#"SELECT n.Id, n.ArrivalTime, h.PrimaryId, n.Tag, n."Group", n.Payload FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId
            WHERE n.Type = 'toast' AND (n.ExpiryTime = 0 OR n.ExpiryTime > {}) ORDER BY n.ArrivalTime DESC, n."Order" DESC LIMIT {MOST}"#,
            now()
        );
        let read = |row: &Row| (row.number(0), row.number(1) as u64, row.text(2), format!("{}\n{}", row.text(3), row.text(4)), row.text(5));
        let rows = database.ask(&question, read)?;
        let mut values: HashMap<i64, Values> = HashMap::new();
        if rows.iter().any(|(.., payload)| payload.contains('{')) {
            for (id, key, value) in database.ask("SELECT NotificationId, Key, Value FROM NotificationData", |row| (row.number(0), row.text(1), row.text(2)))? {
                values.entry(id).or_default().insert(key, value);
            }
        }
        let (mut versions, mut all) = (Vec::new(), Vec::new());
        for (id, arrived, from, tag, payload) in rows.into_iter().rev() {
            let values = values.remove(&id).unwrap_or_default();
            let version = (id, arrived, sum(&values));
            let notice = match self.known.get(&version) {
                Some(notice) => notice.clone(),
                None => {
                    let place = |address: &str| toast::picture(address, &from, || app::home(&from));
                    let Some(toast) = Toast::read(&payload, &values, place) else { continue };
                    let app = self.apps.entry(from.clone()).or_insert_with(|| app::find(&from)).clone();
                    Arc::new(Notice { id, arrived, from, app, tag, toast })
                }
            };
            versions.push(version);
            all.push(notice);
        }
        self.known = versions.iter().copied().zip(all.iter().cloned()).collect();
        Some((versions, all))
    }
}

fn sum(values: &Values) -> u64 {
    let one = |pair: (&String, &String)| {
        let mut hasher = DefaultHasher::new();
        pair.hash(&mut hasher);
        hasher.finish()
    };
    values.iter().map(one).fold(0, u64::wrapping_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p kshell the_store -- --ignored --nocapture`: counts what is there without showing any of it.
    #[test]
    #[ignore = "reads the notifications of whoever runs it"]
    fn the_store_can_be_read() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut store = Store::new(folder());
        let start = std::time::Instant::now();
        let all = store.changed().expect("Windows keeps a store");
        println!("{} notifications in {:?}", all.len(), start.elapsed());
        let start = std::time::Instant::now();
        assert!((0..1000).all(|_| store.changed().is_none()));
        println!("looking takes {:?}", start.elapsed() / 1000);
    }

    #[test]
    fn other_values_are_another_version() {
        let values = |pairs: &[(&str, &str)]| sum(&pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
        assert_eq!(values(&[("a", "1"), ("b", "2")]), values(&[("b", "2"), ("a", "1")]));
        assert!(values(&[("a", "1"), ("b", "2")]) != values(&[("a", "2"), ("b", "1")]) && values(&[]) == 0);
    }

    #[test]
    fn nothing_to_read_is_no_problem() {
        let mut store = Store::new(std::env::temp_dir().join("kshell has no such folder"));
        assert!(store.changed().is_none() && store.read().is_none());
    }
}
