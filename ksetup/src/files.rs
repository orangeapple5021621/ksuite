//! Exchanges the files of the suite for new ones, all or none.

use std::fs;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

/// What was installed, one path on every line.
const LIST: &str = "installed.txt";
/// Where old versions wait that are still running. The bar empties it when it starts.
pub const OLD: &str = "old";

/// What has been moved, as long as it can still go back.
pub struct Exchange {
    moved: Vec<(PathBuf, PathBuf)>,
    old: PathBuf,
}

impl Exchange {
    pub fn settle(self) {
        clear(&self.old);
    }

    pub fn undo(self) {
        self.moved.iter().rev().for_each(|(from, to)| _ = rename(to, from));
    }
}

/// Virus protection and other programs that look at every new file hold on to it for a moment.
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    const TRIES: usize = 80;
    let is_held = |error: &Error| [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION].iter().any(|held| error.raw_os_error() == Some(held.0 as i32));
    for _ in 0..TRIES {
        match fs::rename(from, to) {
            Err(error) if is_held(&error) => std::thread::sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
    fs::rename(from, to)
}

/// Moves the files called `names` from `fresh` into `home`. Whatever is in the way steps aside into `old`, which
/// even works for programs that are running. If one file cannot be moved, everything goes back.
pub fn exchange(fresh: &Path, home: &Path, old: &Path, names: &[String]) -> Result<Exchange> {
    fs::create_dir_all(old)?;
    clear(old);
    fs::write(fresh.join(LIST), names.join("\n"))?;
    let mut moved = Vec::new();
    let mut go = |from: PathBuf, to: PathBuf| match rename(&from, &to) {
        Ok(()) => {
            moved.push((from, to));
            Ok(())
        }
        Err(problem) => Err(Error::new(problem.kind(), format!("{}: {problem}", from.display()))),
    };
    let before = list(home);
    let gone = before.iter().filter(|name| !names.contains(name) && home.join(name).exists());
    let names = || names.iter().map(String::as_str).chain([LIST]);
    let present = names().filter(|name| home.join(name).exists());
    let mut all = present.chain(gone.map(String::as_str)).enumerate().try_for_each(|(i, name)| go(home.join(name), aside(old, i, name)));
    if all.is_ok() {
        all = names().try_for_each(|name| {
            let to = home.join(name);
            fs::create_dir_all(to.parent().unwrap_or(home))?;
            go(fresh.join(name), to)
        });
    }
    let exchange = Exchange { moved, old: old.into() };
    match all {
        Ok(()) => Ok(exchange),
        Err(problem) => {
            exchange.undo();
            Err(problem)
        }
    }
}

/// Takes away what was installed and what the programs can make again. What the user made stays. A file that
/// is still in use goes to the folder for temporary ones.
pub fn take_away(home: &Path) {
    const CACHES: [&str; 15] = [
        "apps.idx", "menu.idx", "walls.idx", "files.txt", "offered.txt", "pins.txt", "runs.txt", "picked.txt", "lock.txt", "claims.txt",
        "tuned.txt", "tuned kept.txt", "tuned apps.txt", "replaced apps.txt", LIST,
    ];
    let names = list(home);
    clear(&home.join(OLD));
    for (i, name) in names.iter().map(String::as_str).chain(CACHES).enumerate() {
        let path = home.join(name);
        if fs::remove_file(&path).is_err() && path.exists() {
            let _ = fs::rename(&path, aside(&std::env::temp_dir(), i, name));
        }
    }
    let folders = names.iter().filter_map(|name| Path::new(name).parent()).flat_map(Path::ancestors);
    let mut folders: Vec<PathBuf> = folders.map(|folder| home.join(folder)).chain([home.join(OLD), home.into()]).collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    folders.iter().for_each(|folder| _ = fs::remove_dir(folder));
}

fn list(home: &Path) -> Vec<String> {
    fs::read_to_string(home.join(LIST)).unwrap_or_default().lines().map(String::from).collect()
}

/// A name that nothing has yet.
fn aside(folder: &Path, number: usize, name: &str) -> PathBuf {
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let name = Path::new(name).file_name().unwrap_or_default().to_string_lossy();
    folder.join(format!("{time} {number} {name}.old"))
}

fn clear(folder: &Path) {
    fs::read_dir(folder).into_iter().flatten().flatten().for_each(|entry| _ = fs::remove_file(entry.path()));
}

/// How much more fits on the disk that `folder` is on.
pub fn room(folder: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder.as_os_str()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("ksetup files {name} {}", std::process::id()));
            fs::create_dir_all(folder.join(r"home\sub")).unwrap();
            fs::create_dir_all(folder.join(r"fresh\sub")).unwrap();
            Self(folder)
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or("-".into())
        }

        fn exchange(&self, names: &[&str]) -> Result<()> {
            self.try_out(names).map(Exchange::settle)
        }

        fn try_out(&self, names: &[&str]) -> Result<Exchange> {
            let home = self.0.join("home");
            exchange(&self.0.join("fresh"), &home, &home.join(OLD), &names.iter().map(|name| name.to_string()).collect::<Vec<_>>())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_files_take_over_even_from_running_programs() {
        let place = Place::new("new");
        let program = place.0.join(r"home\a.exe");
        fs::copy(r"C:\Windows\System32\cmd.exe", &program).unwrap();
        let mut running = std::process::Command::new(&program).args(["/c", "set /p x="]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        for (name, text) in [(r"home\sub\gone.txt", "1"), (r"home\installed.txt", "a.exe\nsub\\gone.txt"), (r"home\notes.txt", "mine"), (r"fresh\a.exe", "2"), (r"fresh\sub\b.txt", "2")] {
            place.write(name, text);
        }
        place.exchange(&["a.exe", r"sub\b.txt"]).unwrap();
        assert_eq!([r"home\a.exe", r"home\sub\b.txt", r"home\sub\gone.txt", r"home\notes.txt"].map(|name| place.read(name)), ["2", "2", "-", "mine"]);
        assert!(running.try_wait().unwrap().is_none() && fs::read_dir(place.0.join(r"home\old")).unwrap().count() == 1);
        running.kill().unwrap();
        running.wait().unwrap();

        take_away(&place.0.join("home"));
        assert_eq!((place.read(r"home\a.exe"), place.read(r"home\notes.txt")), ("-".into(), "mine".into()));
        assert!(!place.0.join(r"home\sub").exists() && !place.0.join(r"home\old").exists() && !place.0.join(r"home\installed.txt").exists());
    }

    #[test]
    fn a_file_that_somebody_looks_at_is_waited_for() {
        let place = Place::new("looked at");
        for (name, text) in [(r"home\a", "1"), (r"home\installed.txt", "a"), (r"fresh\a", "2"), (r"fresh\b", "2")] {
            place.write(name, text);
        }
        let look = |name: &str| fs::OpenOptions::new().read(true).share_mode(1).open(place.0.join(name)).unwrap();
        let held = [look(r"home\a"), look(r"fresh\b")];
        let looking = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            drop(held);
        });
        place.exchange(&["a", "b"]).unwrap();
        looking.join().unwrap();
        assert_eq!((place.read(r"home\a"), place.read(r"home\b")), ("2".into(), "2".into()));
    }

    #[test]
    fn an_exchange_can_be_taken_back() {
        let place = Place::new("back");
        for (name, text) in [(r"home\a", "1"), (r"home\sub\gone", "1"), (r"home\installed.txt", "a\nsub\\gone"), (r"fresh\a", "2"), (r"fresh\b", "2")] {
            place.write(name, text);
        }
        let seen = || [r"home\a", r"home\b", r"home\sub\gone", r"home\installed.txt"].map(|name| place.read(name));
        let before = seen();
        let exchange = place.try_out(&["a", "b"]).unwrap();
        assert_eq!(seen(), ["2", "2", "-", "a\nb"]);
        exchange.undo();
        assert_eq!(seen(), before);
    }

    #[test]
    fn a_file_that_cannot_be_moved_leaves_everything_as_it_was() {
        let place = Place::new("held");
        for name in ["a", "b", "c"] {
            place.write(&format!(r"home\{name}"), "1");
            place.write(&format!(r"fresh\{name}"), "2");
        }
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(place.0.join(r"home\b")).unwrap();
        assert!(place.exchange(&["a", "b", "c"]).is_err());
        assert_eq!([r"home\a", r"home\b", r"home\c"].map(|name| place.read(name)), ["1", "1", "1"]);
        drop(held);
        place.exchange(&["a", "b", "c"]).unwrap();
        assert_eq!([r"home\a", r"home\b", r"home\c"].map(|name| place.read(name)), ["2", "2", "2"]);
    }
}
