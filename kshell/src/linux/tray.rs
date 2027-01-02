//! Programs that run in the background: their icons, which drop down from the bar.
//! https://www.freedesktop.org/wiki/Specifications/StatusNotifierItem

use crate::menus;
use kit::bus::{Bus, Message, Sort, Value};
use kit::{icon, Sprite, Win};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::Result;
use windows::Win32::Foundation::POINT;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const BUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// Twice as large as they are shown, for screens with small points.
const SIZE: i32 = 48;
/// One that hangs is not waited for by the others.
const PATIENCE: Duration = Duration::from_millis(1500);

/// What some programs ask for before they say anything.
const ABOUT: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher"><method name="RegisterStatusNotifierItem"><arg name="service" type="s" direction="in"/></method><method name="RegisterStatusNotifierHost"><arg name="service" type="s" direction="in"/></method><property name="RegisteredStatusNotifierItems" type="as" access="read"/><property name="IsStatusNotifierHostRegistered" type="b" access="read"/><property name="ProtocolVersion" type="i" access="read"/><signal name="StatusNotifierItemRegistered"><arg type="s"/></signal><signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal><signal name="StatusNotifierHostRegistered"/></interface></node>"#;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Click {
    Left,
    Double,
    Right,
}

#[derive(Clone, Default)]
pub struct Icon {
    pub picture: Option<Sprite>,
    name: String,
    /// Who it is, and where there.
    at: (String, String),
    menu: Option<String>,
    /// There is nothing behind it but its menu.
    is_menu: bool,
}

/// An icon, and who sends news about it.
struct Item {
    icon: Icon,
    owner: String,
    /// It has nothing to say now.
    is_passive: bool,
}

static ALL: Mutex<Vec<Icon>> = Mutex::new(Vec::new());

/// How many icons there are to show.
pub fn count() -> usize {
    ALL.lock().unwrap().len()
}

pub fn icons() -> Vec<Icon> {
    ALL.lock().unwrap().clone()
}

pub fn name(icon: &Icon) -> String {
    icon.name.clone()
}

/// Does with an icon what people expect of a click on it.
pub fn click(win: Win, icon: &Icon, click: Click, at: POINT) {
    let (service, path) = (&*icon.at.0, &*icon.at.1);
    let show_menu = || icon.menu.as_ref().is_some_and(|menu| menus::show(win, at, service, menu).is_ok());
    let place = [Value::Int(at.x), Value::Int(at.y)];
    let ask = |what: &str| -> Result<()> {
        let mut bus = Bus::session()?;
        if let Some(pass) = kit::window::pass(win, service) {
            let _ = bus.tell(service, path, ITEM, "ProvideXdgActivationToken", &[(&*pass).into()]);
        }
        // Whoever has no such thing says so at once.
        match bus.ask_for(Duration::from_millis(300), service, path, ITEM, what, &place) {
            Err(error) if error.to_string() != "there was no answer" => Err(error),
            _ => Ok(()),
        }
    };
    match click {
        // The first click has done everything already.
        Click::Double => {}
        Click::Left if icon.is_menu => _ = show_menu(),
        Click::Left => _ = ask("Activate").is_ok() || show_menu(),
        Click::Right => _ = show_menu() || ask("ContextMenu").is_ok(),
    }
}

/// Follows all icons from now on.
pub fn catch_up() {
    const PAUSE: Duration = Duration::from_secs(3);
    std::thread::spawn(|| loop {
        let _ = follow();
        show(&[]);
        std::thread::sleep(PAUSE);
    });
}

fn show(all: &[Item]) {
    *ALL.lock().unwrap() = all.iter().filter(|item| !item.is_passive).map(|item| item.icon.clone()).collect();
    crate::flyout::follow_tray();
}

struct Tray {
    bus: Bus,
    /// Nobody else keeps the list, so programs come here.
    is_ours: bool,
    items: Vec<Item>,
}

/// Comes back when the one that keeps the list is gone.
fn follow() -> Result<()> {
    const LONG: Duration = Duration::from_secs(24 * 3600);
    let mut bus = Bus::session()?;
    bus.watch(&format!("type='signal',interface='{ITEM}'"))?;
    bus.watch(&format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged'"))?;
    let is_ours = bus.own(WATCHER)?;
    let mut tray = Tray { bus, is_ours, items: Vec::new() };
    if is_ours {
        tray.bus.signal(WATCHER_PATH, WATCHER, "StatusNotifierHostRegistered", &[])?;
    } else {
        tray.join()?;
    }
    show(&tray.items);
    loop {
        let Some(message) = tray.bus.next(LONG)? else { continue };
        let is_new = match message.sort {
            Sort::Call => tray.answer(&message)?,
            Sort::Signal => match (&*message.interface, &*message.name) {
                (BUS, "NameOwnerChanged") => {
                    let [name, _, new] = [0, 1, 2].map(|i| message.values.get(i).map(Value::text).unwrap_or_default());
                    if name == WATCHER && new.is_empty() && !tray.is_ours {
                        return Ok(());
                    }
                    new.is_empty() && tray.forget(|item| item.owner == name || item.icon.at.0 == name)?
                }
                (WATCHER, "StatusNotifierItemRegistered") => message.values.first().is_some_and(|address| tray.add(&address.text())),
                (WATCHER, "StatusNotifierItemUnregistered") => {
                    let gone = message.values.first().map(|address| address_of(&address.text())).unwrap_or_default();
                    tray.forget(|item| item.icon.at == gone)?
                }
                (ITEM, _) => tray.renew(&message),
                _ => false,
            },
            _ => false,
        };
        if is_new {
            show(&tray.items);
        }
    }
}

/// A program, and where in it the icon is: `:1.5/org/it`, or only the program.
fn address_of(text: &str) -> (String, String) {
    text.find('/').map_or_else(|| (text.into(), ITEM_PATH.into()), |at| (text[..at].into(), text[at..].into()))
}

impl Tray {
    /// Asks the one that keeps the list for it, and to be told from now on.
    fn join(&mut self) -> Result<()> {
        self.bus.watch(&format!("type='signal',interface='{WATCHER}'"))?;
        let own = format!("org.kde.StatusNotifierHost-{}", std::process::id());
        self.bus.own(&own)?;
        self.bus.ask(WATCHER, WATCHER_PATH, WATCHER, "RegisterStatusNotifierHost", &[(&*own).into()])?;
        let all = self.bus.get(WATCHER, WATCHER_PATH, WATCHER, "RegisteredStatusNotifierItems")?;
        all.items().iter().for_each(|address| _ = self.add(&address.text()));
        Ok(())
    }

    /// Calls of programs that want to be on the list.
    fn answer(&mut self, call: &Message) -> Result<bool> {
        let first = call.values.first().map(Value::text).unwrap_or_default();
        match &*call.name {
            "RegisterStatusNotifierItem" => {
                self.bus.answer(call, &[])?;
                // Some say what they are called, others only where in them the icon is.
                let address = if first.starts_with('/') { format!("{}{first}", call.from) } else { first + ITEM_PATH };
                let is_new = self.add(&address);
                self.bus.signal(WATCHER_PATH, WATCHER, "StatusNotifierItemRegistered", &[(&*address).into()])?;
                return Ok(is_new);
            }
            "RegisterStatusNotifierHost" => self.bus.answer(call, &[])?,
            "Introspect" => self.bus.answer(call, &[ABOUT.into()])?,
            "Get" | "GetAll" => {
                let all = Value::texts(self.items.iter().map(|item| format!("{}{}", item.icon.at.0, item.icon.at.1)).collect::<Vec<_>>().iter().map(String::as_str));
                let known = [("RegisteredStatusNotifierItems", all), ("IsStatusNotifierHostRegistered", true.into()), ("ProtocolVersion", 0i32.into())];
                let wanted = call.values.get(1).map(Value::text).unwrap_or_default();
                match known.iter().find(|(name, _)| *name == wanted) {
                    _ if call.name == "GetAll" => self.bus.answer(call, &[Value::options(known)])?,
                    Some((_, value)) => self.bus.answer(call, &[Value::any(value.clone())])?,
                    None => self.bus.refuse(call, "there is no such property")?,
                }
            }
            _ => self.bus.refuse(call, "there is no such method")?,
        }
        Ok(false)
    }

    fn add(&mut self, address: &str) -> bool {
        let at = address_of(address);
        let Some(mut item) = self.read(&at) else { return false };
        let owner = self.bus.ask(BUS, "/org/freedesktop/DBus", BUS, "GetNameOwner", &[(&*at.0).into()]);
        item.owner = owner.ok().and_then(|owner| owner.first().map(Value::text)).unwrap_or_default();
        self.items.retain(|known| known.icon.at != at);
        self.items.push(item);
        true
    }

    /// One of the programs says that something about its icon is new, but not always what.
    fn renew(&mut self, news: &Message) -> bool {
        let Some(at) = self.items.iter().position(|item| item.owner == news.from && item.icon.at.1 == news.path) else { return false };
        let Some(item) = self.read(&self.items[at].icon.at.clone()) else { return false };
        self.items[at] = Item { owner: news.from.clone(), ..item };
        true
    }

    fn forget(&mut self, is_gone: impl Fn(&Item) -> bool) -> Result<bool> {
        let before = self.items.len();
        let gone: Vec<String> = self.items.iter().filter(|item| is_gone(item)).map(|item| format!("{}{}", item.icon.at.0, item.icon.at.1)).collect();
        self.items.retain(|item| !is_gone(item));
        if self.is_ours {
            for address in &gone {
                self.bus.signal(WATCHER_PATH, WATCHER, "StatusNotifierItemUnregistered", &[(&**address).into()])?;
            }
        }
        Ok(self.items.len() != before)
    }

    fn read(&mut self, at: &(String, String)) -> Option<Item> {
        let about = self.bus.ask_for(PATIENCE, &at.0, &at.1, PROPERTIES, "GetAll", &[ITEM.into()]).ok()?.into_iter().next()?;
        let text = |name: &str| about.get(name).map(Value::text).filter(|text| !text.trim().is_empty());
        let status = text("Status").unwrap_or_default();
        let kinds: &[&str] = if status == "NeedsAttention" { &["Attention", ""] } else { &[""] };
        let folder = text("IconThemePath");
        let picture = kinds.iter().find_map(|kind| {
            let drawn = || about.get(&format!("{kind}IconPixmap")).and_then(largest);
            text(&format!("{kind}IconName")).and_then(|name| by_name(&name, folder.as_deref())).or_else(drawn)
        });
        // The words that are shown over the icon start with what it is, more often than the name does.
        let hint = about.get("ToolTip").and_then(|hint| hint.items().get(2)).map(Value::text).filter(|hint| !hint.trim().is_empty());
        let id = text("Id");
        let known = id.as_deref().and_then(kit::apps::of_window).map(|app| app.name);
        let name = known.or_else(|| text("Title")).or(hint).or(id).unwrap_or_else(|| "A program".into());
        let icon = Icon {
            picture,
            name: name.lines().next().unwrap_or_default().trim().into(),
            at: at.clone(),
            menu: text("Menu").filter(|path| path != "/" && path != "/NO_DBUSMENU"),
            is_menu: about.get("ItemIsMenu").is_some_and(Value::is_on),
        };
        Some(Item { icon, owner: String::new(), is_passive: status == "Passive" })
    }
}

/// A name from the theme of the desktop, or from a folder that the program brings along.
fn by_name(name: &str, folder: Option<&str>) -> Option<Sprite> {
    if name.starts_with('/') {
        return icon::drawn(Path::new(name), SIZE);
    }
    let own = || folder.and_then(|folder| inside(Path::new(folder), name, 0)).and_then(|path| icon::drawn(&path, SIZE));
    own().or_else(|| icon::named(&[name.into()], SIZE))
}

/// Looks for the largest picture of this name, a few folders deep.
fn inside(folder: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    const DEEPEST: usize = 4;
    let all: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).collect();
    let is_it = |path: &&PathBuf| path.file_stem().is_some_and(|own| own == name) && path.extension().is_some_and(|ending| ["svg", "png"].iter().any(|one| ending == *one));
    let here = all.iter().filter(is_it).cloned();
    let below = all.iter().filter(|path| depth < DEEPEST && path.is_dir()).filter_map(|path| inside(path, name, depth + 1));
    here.chain(below).max_by_key(|path| path.metadata().map_or(0, |about| about.len()))
}

/// Of the same picture in several sizes, each as its width, its height and its points, the one that fits best.
fn largest(all: &Value) -> Option<Sprite> {
    let size = |one: &Value, at: usize| one.items().get(at).and_then(Value::as_int).unwrap_or(0);
    let enough = |one: &&Value| (size(one, 0) < SIZE as i64, (size(one, 0) - SIZE as i64).abs());
    let best = all.items().iter().min_by_key(enough)?;
    let (w, h, bytes) = (size(best, 0) as usize, size(best, 1) as usize, best.items().get(2)?.as_bytes()?);
    if w == 0 || h == 0 || bytes.len() < w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    // In the order of the net: how solid, red, green, blue.
    let px = bytes.chunks_exact(4).take(w * h).map(|p| u32::from_be_bytes([p[0], p[1], p[2], p[3]])).collect();
    Some(kit::small::squared(kit::pictures::Flat { w, h, px, dpi: 96.0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_come_in_two_forms() {
        assert_eq!(address_of(":1.5/org/it"), (":1.5".into(), "/org/it".into()));
        assert_eq!(address_of("org.it"), ("org.it".into(), ITEM_PATH.into()));
    }

    #[test]
    fn the_picture_that_fits_best_is_taken() {
        let one = |side: i32, blue: u8| {
            let bytes: Vec<Value> = (0..side * side).flat_map(|_| [128, 0, 0, blue]).map(Value::Byte).collect();
            Value::Group(vec![side.into(), side.into(), Value::List("y".into(), bytes)])
        };
        let all = Value::List("(iiay)".into(), vec![one(16, 1), one(64, 255), one(128, 3)]);
        let best = largest(&all).unwrap();
        assert_eq!((best.size, best.px[0]), (64, 0x8000_0080));
        assert!(largest(&Value::List("(iiay)".into(), vec![Value::Group(vec![9.into(), 9.into(), Value::List("y".into(), vec![])])])).is_none());
    }
}
