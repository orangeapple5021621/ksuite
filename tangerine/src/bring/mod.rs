//! Brings bookmarks, visited pages and open tabs along from other browsers. A page of our own asks which; then
//! Tangerine closes for a moment, because only a resting engine lets its files be changed, and `run` does the work.
//!
//! Passwords and sign-ins stay out: browsers lock them so that no other program can take them. The page shows the
//! way that leads through the other browser's own export.

mod extras;
mod find;
mod marks;
mod past;
mod session;
mod store;

pub use session::{addresses, forget_unused, windows};

use crate::{home, home_folder, tabs, webgl};
use cef::*;
use find::Profile;
use marks::{Mark, Marks};
use serde_json::{json, Value};
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// The switch of a Tangerine that waits for the one before it to end.
pub const SWITCH: &str = "--bring";
const DONE: &str = "tangerine://home/bring/done";
/// Pages that lead to a new start, and are not opened a second time after it.
const OWN: [&str; 2] = ["tangerine://home/bring", webgl::ADDRESS];

static LEAVES: AtomicBool = AtomicBool::new(false);
/// What is opened once everything is in place.
static NEXT: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn wish() -> PathBuf {
    home_folder().join("Bring along.json")
}

fn told() -> PathBuf {
    home_folder().join("Brought along.json")
}

fn own() -> PathBuf {
    home_folder().join("User Data").join("Default")
}

fn parsed(file: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// There is always a whole file, the old one or the new one.
fn replace(file: &Path, content: &[u8]) -> Result<()> {
    let fresh = file.with_extension("new");
    std::fs::write(&fresh, content)?;
    std::fs::rename(fresh, file)
}

/// Now, in steps of a millionth of a second since 1601.
fn now() -> i64 {
    marks::EPOCHS + SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_micros() as i64)
}

/// Whether the page for new tabs should mention it.
pub fn is_worth_a_word() -> bool {
    static OTHERS: OnceLock<bool> = OnceLock::new();
    *OTHERS.get_or_init(|| !find::all().is_empty()) && !told().exists()
}

/// What stands behind `tangerine://home/bring`.
pub fn page(address: &str, pass: &str) -> Option<String> {
    let rest = address.strip_prefix("bring")?;
    if let Some(asked) = rest.strip_prefix('?').and_then(|asked| asked.strip_prefix(pass)).and_then(|asked| asked.strip_prefix('&')) {
        return Some(if begin(asked).is_ok() { shown("leaves", Vec::new(), pass) } else { shown("ask", offers(), pass) });
    }
    match rest {
        "/done" => Some(shown("done", parsed(&told()).and_then(|told| told.as_array().cloned()).unwrap_or_default(), pass)),
        _ => Some(shown("ask", offers(), pass)),
    }
}

fn shown(what: &str, all: Vec<Value>, pass: &str) -> String {
    let all = json!({ "what": what, "all": all, "pass": pass }).to_string();
    include_str!("../bring.html").replace("{style}", home::STYLE).replace("{fruit}", &home::fruit()).replace("{all}", &home::quoted(&all))
}

fn offers() -> Vec<Value> {
    let now = now();
    let about = |from: &Profile| {
        let marks = marks::read(from).unwrap_or_default();
        json!({ "key": from.key(), "title": from.title(), "bookmarks": marks::count(&marks.bar) + marks::count(&marks.rest), "history": past::count(from, now), "tabs": session::read(from).len() })
    };
    let has_any = |offer: &Value| ["bookmarks", "history", "tabs"].iter().any(|what| offer[what] != 0);
    find::all().iter().map(about).filter(has_any).collect()
}

/// Such as `from=1f..,2e..&what=bookmarks,tabs`.
fn begin(asked: &str) -> Result<()> {
    let list = |name: &str| -> Vec<String> {
        let given = asked.split('&').find_map(|part| part.strip_prefix(name)?.strip_prefix('='));
        given.into_iter().flat_map(|all| all.split(',')).filter(|one| !one.is_empty() && one.bytes().all(|letter| letter.is_ascii_alphanumeric())).map(String::from).collect()
    };
    let (from, what) = (list("from"), list("what"));
    if from.is_empty() || what.is_empty() {
        return Err(Error::other("nothing was chosen"));
    }
    leave_for(json!({ "from": from, "what": what, "then": DONE }))
}

/// Closes Tangerine and comes back with the same tabs and `then`, which has to be one of our own pages.
pub fn start_again(then: &str) {
    let _ = leave_for(json!({ "then": then }));
}

fn leave_for(wanted: Value) -> Result<()> {
    replace(&wish(), wanted.to_string().as_bytes())?;
    post_delayed_task(ThreadId::UI, Some(&mut Leave::new()), 600);
    Ok(())
}

wrap_task! {
    struct Leave;

    impl Task {
        fn execute(&self) {
            let Some(mut asked) = parsed(&wish()) else { return };
            asked["tabs"] = tabs::addresses().into_iter().filter(|address| !OWN.iter().any(|own| address.starts_with(own))).collect::<Vec<_>>().into();
            if replace(&wish(), asked.to_string().as_bytes()).is_ok() {
                LEAVES.store(true, Relaxed);
                tabs::close_all();
                // Bringing things in needs the engine to end, and it stays for as long as Kcord's page is open.
                crate::web::close_all();
            }
        }
    }
}

/// The engine has ended. If that was for this, Tangerine comes back.
pub fn come_back() {
    if !LEAVES.load(Relaxed) {
        return;
    }
    let switches = std::env::args().skip(1).filter(|word| word.starts_with("--") && !["--single-argument", "--incognito", SWITCH].contains(&word.as_str()));
    if let Ok(own) = std::env::current_exe() {
        let _ = std::process::Command::new(own).args(switches).arg(SWITCH).spawn();
    }
}

pub fn is_due() -> bool {
    wish().exists() && own().exists()
}

/// Does what was asked for. The engine must not be running.
pub fn run() {
    let asked = parsed(&wish()).unwrap_or_default();
    // Gone before the work begins: should anything go badly wrong, the next start is an ordinary one.
    let _ = std::fs::remove_file(wish());
    let has = |list: &str, one: &str| asked[list].as_array().is_some_and(|all| all.iter().any(|other| other == one));
    let chosen: Vec<Profile> = find::all().into_iter().filter(|from| has("from", &from.key())).collect();
    if !chosen.is_empty() {
        let done: Vec<Value> = chosen.iter().map(|from| bring(from, &own(), &|what| has("what", what))).collect();
        let _ = replace(&told(), Value::from(done).to_string().as_bytes());
    }
    let then = asked["then"].as_str().filter(|then| then.starts_with(home::ADDRESS)).unwrap_or(DONE);
    let tabs = asked["tabs"].as_array().into_iter().flatten().filter_map(|tab| tab.as_str().map(String::from));
    if let Ok(mut next) = NEXT.lock() {
        *next = tabs.chain([then.into()]).collect();
    }
}

pub fn next() -> Vec<String> {
    NEXT.lock().map(|mut next| std::mem::take(&mut *next)).unwrap_or_default()
}

fn bring(from: &Profile, own: &Path, wants: &dyn Fn(&str) -> bool) -> Value {
    let mut trouble = Vec::new();
    let mut note = |what: &str, done: Result<usize>| done.unwrap_or_else(|error| {
        trouble.push(format!("{what}: {error}"));
        0
    });
    let mut open = if wants("tabs") { session::read(from) } else { Vec::new() };
    open.truncate(500);
    let mut all = Marks::default();
    if wants("bookmarks") {
        note("Bookmarks", marks::read(from).map(|marks| {
            all = marks;
            0
        }));
    }
    if !open.is_empty() {
        all.rest.push(Mark { name: "Open tabs".into(), inside: open.clone(), ..Default::default() });
    }
    let added = marks::add(&own.join("Bookmarks"), &from.title(), all);
    let addresses = added.as_ref().cloned().unwrap_or_default();
    let tabs = open.iter().filter(|tab| tab.address.as_ref().is_some_and(|address| addresses.contains(address))).count();
    let bookmarks = note("Bookmarks", added.map(|all| all.len())).saturating_sub(tabs);
    // Nobody misses these little pictures enough to be told about them.
    let _ = past::add_icons(&own.join("Favicons"), from, &addresses);
    let history = if wants("history") { note("History", past::add(&own.join("History"), from, now())) } else { 0 };
    let extras: Vec<Value> = extras::missing(from, own).into_iter().map(|extra| json!({ "id": extra.id, "name": extra.name, "shield": extra.is_shield })).collect();
    json!({ "title": from.title(), "browser": from.browser, "bookmarks": bookmarks, "history": history, "tabs": tabs, "trouble": trouble, "extras": extras })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads what is on this PC, writes only to copies, and tells nothing but numbers.
    #[test]
    #[ignore = "needs other browsers on this PC"]
    fn everything_here_can_be_brought() {
        let folder = std::env::temp_dir().join(format!("tangerine brings {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["Bookmarks", "History", "Favicons"] {
            std::fs::copy(own().join(file), folder.join(file)).unwrap();
        }
        store::Store::change(&folder.join("History")).unwrap().run("DELETE FROM visits; DELETE FROM urls").unwrap();
        for from in find::all() {
            let began = std::time::Instant::now();
            let done = bring(&from, &folder, &|_| true);
            let took = began.elapsed().as_millis();
            println!("{}: bookmarks {}, history {}, tabs {}, extras {}, trouble {}, {took} ms", from.browser, done["bookmarks"], done["history"], done["tabs"], done["extras"].as_array().unwrap().len(), done["trouble"]);
            assert_eq!(done["trouble"], json!([]));
            let again = bring(&from, &folder, &|_| true);
            assert_eq!([&again["bookmarks"], &again["history"], &again["tabs"]], [0, 0, 0]);
        }
        let store = store::Store::read(&folder.join("History")).unwrap();
        assert_eq!(store.rows("PRAGMA integrity_check").unwrap(), [["ok"]]);
        assert_eq!(store.number("SELECT count(*) FROM visits WHERE url NOT IN (SELECT id FROM urls)").unwrap(), 0);
        drop(store);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pages_ask_only_with_the_pass() {
        assert!(page("bring", "77").unwrap().contains(r#"\"what\":\"ask\""#) && page("bring?78&from=a&what=tabs", "77").unwrap().contains(r#"\"what\":\"ask\""#));
        assert!(page("other", "77").is_none() && begin("from=&what=tabs").is_err() && begin("from=../x&what=tabs").is_err());
    }
}
