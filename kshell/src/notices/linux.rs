//! Takes the notifications of all programs: https://specifications.freedesktop.org/notification-spec

use super::toast::{Act, Sound, Toast};
use super::{bring, desk, now, Notice, DESK, NEWS};
use crate::bar::Shared;
use kit::apps::App;
use kit::bus::{Bus, Message, Sort, Value};
use kit::notices::{level, Level};
use kit::tasks::{self, Deed};
use kit::{icon, pictures, Win};
use rustix::event::{eventfd, EventfdFlags};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::Result;
use windows::Win32::UI::WindowsAndMessaging::{WS_EX_NOACTIVATE, WS_EX_TOPMOST};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// Older ones are forgotten.
const MOST: usize = 60;
/// More than this no card shows.
const MOST_TEXT: usize = 600;
/// As large as the icon of a card can be.
const SIZE: f32 = 64.0;
/// How long one may want to stay that is not to stay for long, in milliseconds.
const SHORT: i64 = 12_000;
/// Why one is gone.
const BY_SOMEBODY: u32 = 2;
const BY_ITS_APP: u32 = 3;

const ABOUT: &str = r#"<node><interface name="org.freedesktop.Notifications"><method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method><method name="CloseNotification"><arg type="u" direction="in"/></method><method name="GetCapabilities"><arg type="as" direction="out"/></method><method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method><signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal><signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal></interface></node>"#;

/// What somebody did with one of them.
enum Deal {
    Answered(i64, String, Option<String>),
    Closed(i64),
    Cleared(String),
}

static DEALS: Mutex<Vec<Deal>> = Mutex::new(Vec::new());

/// Rings when there is a new deal.
fn bell() -> &'static OwnedFd {
    static BELL: OnceLock<OwnedFd> = OnceLock::new();
    BELL.get_or_init(|| eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC).expect("no more files can be opened"))
}

fn deal(deal: Deal) {
    DEALS.lock().unwrap().push(deal);
    let _ = rustix::io::write(bell(), &1u64.to_ne_bytes());
}

/// Takes the place of whoever shows notifications here, unless there is somebody.
pub fn start(hub: &Shared) -> Result<()> {
    let mut bus = Bus::session()?;
    if !bus.own(NAME)? {
        return Ok(());
    }
    let window = Win::overlay("kshell notices", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(super::desk::Desk::new(kit::notices::KEY)))?;
    window.post(super::desk::ATTACH, Box::into_raw(Box::new(hub.clone())) as usize, 0);
    DESK.store(window.hwnd.0 as isize, Relaxed);
    std::thread::spawn(move || {
        let mut server = Server { bus, all: Vec::new(), last: 0 };
        while server.turn().is_ok() {}
    });
    Ok(())
}

pub fn react(notice: &Notice, act: &Act) {
    match act {
        Act::App(key) => deal(Deal::Answered(notice.id, key.clone(), kit::window::pass(desk(), &notice.from))),
        Act::Close => {}
    }
}

/// Everything that these apps said was cleared away.
pub fn cleared(apps: &[&str]) {
    apps.iter().for_each(|app| deal(Deal::Cleared(app.to_string())));
}

pub fn closed(id: i64) {
    deal(Deal::Closed(id));
}

/// Plays a sound file, or one of the sounds of the desktop by its name.
pub fn sound(name: &str) {
    let file = if name.starts_with('/') { Some(PathBuf::from(name)) } else { find_sound(name) };
    let Some(file) = file.filter(|file| file.is_file()) else { return };
    std::thread::spawn(move || ["pw-play", "paplay"].iter().any(|player| Command::new(player).arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()));
}

fn find_sound(name: &str) -> Option<PathBuf> {
    let themes = ["ocean", "LinuxMint", "freedesktop"];
    let folders: Vec<PathBuf> = kit::homes::data().into_iter().flat_map(|data| themes.map(|theme| data.join("sounds").join(theme).join("stereo"))).collect();
    let files = folders.iter().flat_map(|folder| ["oga", "ogg", "wav"].map(|ending| folder.join(format!("{name}.{ending}"))));
    files.into_iter().find(|file| file.is_file())
}

struct Server {
    bus: Bus,
    /// The newest last.
    all: Vec<Arc<Notice>>,
    last: u32,
}

impl Server {
    fn turn(&mut self) -> Result<()> {
        match self.bus.next_or(bell().as_fd())? {
            Some(call) if call.sort == Sort::Call => self.answer(&call),
            Some(_) => Ok(()),
            None => self.settle(),
        }
    }

    fn answer(&mut self, call: &Message) -> Result<()> {
        match &*call.name {
            "Notify" => {
                let number = |at: usize| call.values.get(at).and_then(Value::as_int).unwrap_or(0);
                let id = if number(1) > 0 { number(1) as u32 } else { self.last.max(1) + 1 };
                self.last = self.last.max(id);
                self.bus.answer(call, &[id.into()])?;
                let Some(notice) = read(id, &call.values).filter(|notice| level(&notice.from) != Level::Off) else { return Ok(()) };
                self.all.retain(|known| known.id != notice.id);
                self.all.push(Arc::new(notice));
                let extra = self.all.len().saturating_sub(MOST);
                self.all.drain(..extra);
                self.tell();
            }
            "CloseNotification" => {
                self.bus.answer(call, &[])?;
                let id = call.values.first().and_then(Value::as_int).unwrap_or(0);
                self.remove(BY_ITS_APP, |notice| notice.id == id)?;
                self.tell();
            }
            "GetCapabilities" => self.bus.answer(call, &[Value::texts(["actions", "body", "icon-static", "persistence", "sound"])])?,
            "GetServerInformation" => self.bus.answer(call, &["K Suite".into(), "K Suite".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into()])?,
            "Introspect" => self.bus.answer(call, &[ABOUT.into()])?,
            _ => self.bus.refuse(call, "there is no such method")?,
        }
        Ok(())
    }

    fn tell(&self) {
        bring(self.all.clone(), NEWS);
    }

    fn remove(&mut self, why: u32, which: impl Fn(&Notice) -> bool) -> Result<()> {
        let (gone, left) = std::mem::take(&mut self.all).into_iter().partition(|notice| which(notice));
        self.all = left;
        let gone: Vec<Arc<Notice>> = gone;
        gone.iter().try_for_each(|notice| {
            let _ = std::fs::remove_file(picture_file(notice.id));
            self.bus.signal(PATH, NAME, "NotificationClosed", &[(notice.id as u32).into(), why.into()])
        })
    }

    /// Tells the programs what somebody did.
    fn settle(&mut self) -> Result<()> {
        let _ = rustix::io::read(bell(), &mut [0; 8]);
        let deals = std::mem::take(&mut *DEALS.lock().unwrap());
        for deal in deals {
            match deal {
                Deal::Answered(id, key, pass) => {
                    if key.is_empty() {
                        self.raise(id);
                        continue;
                    }
                    if let Some(pass) = pass {
                        self.bus.signal(PATH, NAME, "ActivationToken", &[(id as u32).into(), (&*pass).into()])?;
                    }
                    self.bus.signal(PATH, NAME, "ActionInvoked", &[(id as u32).into(), (&*key).into()])?;
                }
                Deal::Closed(id) => self.remove(BY_SOMEBODY, |notice| notice.id == id)?,
                Deal::Cleared(app) => self.remove(BY_SOMEBODY, |notice| notice.from == app)?,
            }
        }
        Ok(())
    }

    /// Brings the window of a program to the front that has no wish of its own.
    fn raise(&self, id: i64) {
        let Some(notice) = self.all.iter().find(|notice| notice.id == id) else { return };
        let is_its = |class: &str| class == notice.from || kit::apps::of_window(class).is_some_and(|app| app.id == notice.from);
        if let Some(task) = tasks::all().iter().find(|task| is_its(&task.class)) {
            tasks::ask(task.id, Deed::Raise);
        }
    }
}

/// Where a picture lies that came without a file.
fn picture_file(id: i64) -> PathBuf {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join("ksuite");
    folder.join(format!("notice-{id}.png"))
}

/// What a program sent: its name, which one this takes the place of, its icon, title, text, buttons, hints and how long
/// it should stay.
fn read(id: u32, values: &[Value]) -> Option<Notice> {
    let text = |at: usize| values.get(at).map(Value::text).unwrap_or_default();
    let hints = values.get(6)?;
    let hint = |names: &[&str]| names.iter().find_map(|name| hints.get(name)).cloned();
    let app = sender(&hint(&["desktop-entry"]).map(|id| id.text()).unwrap_or_default(), &text(0));
    let given = Some(text(2)).filter(|icon| !icon.is_empty()).and_then(|icon| place(&icon));
    let sent = hint(&["image-data", "image_data"]).and_then(|data| keep(id as i64, &data));
    let sent = sent.or_else(|| hint(&["image-path", "image_path"]).and_then(|path| place(&path.text()))).or_else(|| hint(&["icon_data"]).and_then(|data| keep(id as i64, &data)));
    let icon = app.as_ref().and_then(|app| place(&app.picture())).or_else(|| given.clone());
    let logo = sent.or(given).filter(|logo| Some(logo) != icon.as_ref());
    let urgency = hint(&["urgency"]).and_then(|urgency| urgency.as_int());
    let stays = values.get(7).and_then(Value::as_int).unwrap_or(-1);
    let actions: Vec<String> = values.get(5)?.items().iter().map(Value::text).collect();
    let actions = actions.chunks_exact(2).map(|pair| (pair[0].clone(), pair[1].clone()));
    let (usual, others): (Vec<_>, Vec<_>) = actions.partition(|(key, _)| key == "default");
    let is_silent = hint(&["suppress-sound"]).is_some_and(|hint| hint.is_on());
    let sound = hint(&["sound-file", "sound-name"]).map_or_else(|| "message-new-instant".into(), |sound| sound.text());
    Some(Notice {
        id: id as i64,
        from: app.as_ref().map_or_else(|| text(0), |app| app.id.clone()),
        name: app.map_or_else(|| text(0), |app| app.name),
        icon: icon.map(|icon| icon.to_string_lossy().into_owned()).unwrap_or_default(),
        tag: String::new(),
        arrived: now(),
        toast: Toast {
            title: plain(&text(3)),
            text: plain(&text(4)).chars().take(MOST_TEXT).collect(),
            logo,
            progress: hint(&["value"]).and_then(|value| value.as_int()).map(|value| (Some(value.clamp(0, 100) as f32 / 100.0), format!("{value}%"))),
            // Without a wish of its own, the window of the program comes to the front.
            click: Act::App(usual.first().map(|(key, _)| key.clone()).unwrap_or_default()),
            buttons: others.into_iter().filter(|(_, label)| !label.trim().is_empty()).take(3).map(|(key, label)| (label, Act::App(key))).collect(),
            sound: if is_silent { Sound::None } else { Sound::Named(sound) },
            is_long: stays > SHORT,
            waits: stays == 0 || urgency == Some(2),
            ..Toast::empty()
        },
    })
}

/// The program that speaks, by what it says it is or what it calls itself.
fn sender(id: &str, name: &str) -> Option<App> {
    let by_name = || kit::apps::all().iter().find(|app| app.is_shown && app.name.eq_ignore_ascii_case(name)).cloned();
    Some(id).filter(|id| !id.is_empty()).and_then(|id| kit::apps::by_id(id).or_else(|| kit::apps::of_window(id))).or_else(by_name).or_else(|| kit::apps::of_window(name))
}

/// The file behind a path, an address or the name of an icon. Nothing is fetched from the internet: that would tell
/// others when a notification was seen.
fn place(what: &str) -> Option<PathBuf> {
    if what.starts_with("file:") {
        return kit::uri::to_path(what).filter(|path| path.is_file());
    }
    if what.contains("://") || what.is_empty() {
        return None;
    }
    if what.starts_with('/') { Some(PathBuf::from(what)).filter(|path| path.is_file()) } else { icon::find(&[what.into()], SIZE) }
}

/// Writes down a picture that was sent along: width, height, length of a row, whether it can be clear, bits, parts of a
/// point, and the points.
fn keep(id: i64, data: &Value) -> Option<PathBuf> {
    let parts = data.items();
    let number = |at: usize| parts.get(at).and_then(Value::as_int).and_then(|number| usize::try_from(number).ok());
    let (w, h, row, each, bytes) = (number(0)?, number(1)?, number(2)?, number(5)?, parts.get(6)?.as_bytes()?);
    let is_whole = (1..=2048).contains(&w) && (1..=2048).contains(&h) && (3..=4).contains(&each) && row >= w * each && bytes.len() >= row * (h - 1) + w * each;
    if !is_whole {
        return None;
    }
    let px: Vec<u32> = (0..h).flat_map(|y| bytes[y * row..][..w * each].chunks_exact(each).map(|p| (if each == 4 { p[3] as u32 } else { 255 }) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect::<Vec<_>>()).collect();
    let file = picture_file(id);
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")));
    std::fs::write(&file, pictures::write(pictures::Kind::Png, (w, h), &px, each == 4, 96.0)?).ok()?;
    Some(file)
}

/// Text without the few signs of the web that may be in it.
fn plain(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let inside = rest[at + 1..].split('>').next().unwrap_or_default();
        let name = inside.trim_start_matches('/').split([' ', '/']).next().unwrap_or_default().to_lowercase();
        let is_sign = rest[at..].contains('>') && ["b", "i", "u", "a", "img", "br", "p", "span", "small", "strong", "em"].contains(&name.as_str());
        if is_sign {
            out.push_str(if name == "br" { "\n" } else { "" });
            rest = &rest[at + inside.len() + 2..];
        } else {
            out.push('<');
            rest = &rest[at + 1..];
        }
    }
    out.push_str(rest);
    let signs = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&#39;", "'"), ("&nbsp;", " "), ("&amp;", "&")];
    signs.iter().fold(out, |text, (sign, letter)| text.replace(sign, letter)).trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(title: &str, text: &str, actions: &[&str], hints: Vec<(&'static str, Value)>, stays: i32) -> Vec<Value> {
        vec!["it".into(), 0u32.into(), "".into(), title.into(), text.into(), Value::texts(actions.iter().copied()), Value::options(hints), stays.into()]
    }

    #[test]
    fn what_programs_send_is_read() {
        let hints = vec![("urgency", Value::Byte(2)), ("value", 40i32.into()), ("suppress-sound", true.into())];
        let notice = read(7, &sent("A &amp; B", "<b>Bold</b> 1 < 2<br/>next", &["default", "Open", "later", "Later", "no", " "], hints, 5000)).unwrap();
        let toast = &notice.toast;
        assert_eq!((notice.id, notice.name.as_str(), toast.title.as_str(), toast.text.as_str()), (7, "it", "A & B", "Bold 1 < 2\nnext"));
        assert_eq!((&toast.click, &toast.buttons[..]), (&Act::App("default".into()), &[("Later".to_string(), Act::App("later".into()))][..]));
        assert_eq!((toast.progress.clone(), toast.waits, toast.is_long, toast.sound.clone()), (Some((Some(0.4), "40%".into())), true, false, Sound::None));
        assert!(read(1, &[]).is_none());
    }

    #[test]
    fn pictures_that_are_sent_become_files() {
        let id = -(std::process::id() as i64);
        let bytes: Vec<Value> = [255, 0, 0, 0, 255, 0, 9, 9].map(Value::Byte).to_vec();
        let data = |w: i32| Value::Group(vec![w.into(), 1.into(), 8.into(), false.into(), 8.into(), 3.into(), Value::List("y".into(), bytes.clone())]);
        let file = keep(id, &data(2)).unwrap();
        let picture = pictures::read(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!((picture.w, &picture.px[..]), (2, &[0xFFFF_0000, 0xFF00_FF00][..]));
        assert!(keep(id, &data(3)).is_none(), "a row is too short for that");
        std::fs::remove_file(file).unwrap();
    }
}
