//! Our own protection: what it found, who may go online, and everything about it that can be chosen. The guard
//! itself is a service. This only speaks with it.

mod choices;
mod found;
mod inside;
mod kept;
mod starters;
mod wall;

use super::tools::ask;
use super::{Page, GUARDS};
use crate::rows::{Group, Row};
use crate::setup;
use kguard::talk;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

type Lines = Vec<Vec<String>>;

static LOOKS: AtomicBool = AtomicBool::new(false);

/// Whether the guard looks through the PC right now.
pub fn is_looking() -> bool {
    LOOKS.load(Relaxed)
}

/// Empty without a guard.
fn hear(words: &[&str]) -> Lines {
    talk::ask(words).unwrap_or_default()
}

/// Sends what everybody may ask for.
fn tell(words: &[&str]) {
    let _ = talk::ask(words);
}

/// Sends what takes an administrator.
fn tell_as_admin(words: &[&str]) {
    ask(&[&["guard"], words].concat());
}

/// The copy with administrator rights passes it on.
pub fn pass_on(words: &[&str]) -> bool {
    talk::ask(words).is_ok_and(|answer| answer.first().is_none_or(|line| line[0] != "error"))
}

/// Puts rules of the user where the guard reads them.
pub fn add_rules(file: &str) -> std::io::Result<()> {
    let folder = std::path::PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join(r"K Suite\Guard\Own rules");
    std::fs::create_dir_all(&folder)?;
    let kept = folder.join(name(file));
    std::fs::copy(file, &kept)?;
    if !pass_on(&["rules", "build"]) {
        std::fs::remove_file(kept)?;
        return Err(std::io::Error::other("these are no rules"));
    }
    Ok(())
}

/// The value of an option among the lines of `state`.
fn option<'a>(state: &'a Lines, name: &str) -> &'a str {
    state.iter().find(|line| line.len() == 3 && line[0] == "option" && line[1] == name).map_or("", |line| &line[2])
}

fn field<'a>(state: &'a Lines, name: &str, at: usize) -> &'a str {
    state.iter().find(|line| line[0] == name).and_then(|line| line.get(at)).map_or("", String::as_str)
}

/// A switch for an option that is on or off. Turning protection off takes an administrator.
fn switch(state: &Lines, glyph: &'static str, title: &str, name: &'static str) -> Row {
    Row::switch(glyph, title, option(state, name) == "on", move |on| match on {
        true => tell(&["set", name, "on"]),
        false => tell_as_admin(&["set", name, "off"]),
    })
}

/// A choice between words, shown in others.
fn pick(state: &Lines, glyph: &'static str, title: &str, name: &'static str, words: &'static [(&'static str, &'static str)]) -> Row {
    let chosen = words.iter().position(|(word, _)| *word == option(state, name)).unwrap_or(0);
    Row::pick(glyph, title, words.iter().map(|(_, shown)| shown.to_string()).collect(), chosen, move |chosen| tell_as_admin(&["set", name, words[chosen].0]))
}

fn name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn when(seconds: &str) -> String {
    // Windows counts tenths of microseconds since 1601.
    crate::dates::moment((seconds.parse::<u64>().unwrap_or(0) + 11_644_473_600) * 10_000_000)
}

pub fn read() -> Vec<Group> {
    let state = hear(&["state"]);
    let own: Vec<Row> = setup::guard().into_iter().collect();
    let theirs = Row::inside("\u{EA18}", "What Windows has for it", Page::Protection).note("Its virus protection and its firewall");
    if state.is_empty() {
        return vec![
            Group::new("", own),
            Group::new("What it does", vec![
                Row::value("\u{E8A5}", "Looks at new files and at programs that start", "").note("What is dangerous is put away, and can come back"),
                Row::value("\u{E943}", "Reads scripts before they run", "").note("Also those that hide in others"),
                Row::value("\u{E72E}", "Holds a program that locks your files", "").note("One after the other, to ask for money"),
                Row::value("\u{E774}", "Knows who goes online", "").note("And asks before new programs may, if you want that"),
            ]),
            Group::new("What it cannot do", vec![Row::value("\u{E946}", "It is not a reason to switch off what Windows has", "").note("It sees a program the moment it starts, not before, and knows fewer viruses. Two pairs of eyes see more")]),
            Group::new("Also", vec![theirs]),
        ];
    }
    vec![
        Group::new("", own.into_iter().chain(summary(&state)).collect()),
        Group::new("Look through this PC", scans(&state)),
        Group::new("What it does by itself", vec![
            switch(&state, "\u{E8A5}", "New files", "files").note("Looks at everything that is saved, fetched or unpacked"),
            switch(&state, "\u{E768}", "Programs that start", "programs").note("Whoever nobody knows stands still until it was looked at"),
            switch(&state, "\u{E943}", "Scripts", "scripts").note("Reads them before they run, also hidden ones"),
            switch(&state, "\u{E72E}", "Locked files", "locking").note("Stops a program that locks one of your files after the other"),
            switch(&state, "\u{E823}", "New starters", "changes").note("Tells when a program has itself started by Windows"),
        ]),
        Group::new("More", GUARDS.iter().map(|(page, name, glyph, about)| Row::inside(glyph, *name, *page).note(*about)).chain([theirs]).collect()),
    ]
}

/// Looks at what somebody clicked in Files. Returns the page that tells what comes of it.
pub fn check(path: &str) -> Page {
    if std::path::Path::new(path).is_dir() {
        let _ = talk::ask(&["scan", path]);
        return Page::Guard;
    }
    inside::look_at(path);
    Page::Inside
}

/// The first time, the large collection only comes if somebody asks for it. From then on it stays new.
fn fetch() {
    let _ = talk::ask(&["rules", "fetch"]);
    tell(&["set", "fetch", "on"]);
}

fn knows_little(state: &Lines) -> bool {
    field(state, "guard", 2) == "own"
}

fn summary(state: &Lines) -> Vec<Row> {
    let is_whole = ["files", "programs", "scripts"].iter().all(|name| option(state, name) == "on");
    let rules = if knows_little(state) { "Knows what goes around among players".into() } else { format!("Knows the malware of {}", field(state, "guard", 2)) };
    let last = field(state, "last scan", 1);
    let title = if is_whole { "It looks after this PC" } else { "Partly switched off" };
    let summary = Row::value(if is_whole { "\u{EA18}" } else { "\u{E7BA}" }, title, if last.is_empty() { "Never looked through yet".into() } else { format!("Looked through {last}") }).note(rules);
    let more = Row::button("\u{E896}", "Learn much more malware", "Fetch", fetch).note("A free collection by YARA Forge, from GitHub. About 2 MB, and what is new every day");
    std::iter::once(summary).chain(knows_little(state).then_some(more)).collect()
}

fn scans(state: &Lines) -> Vec<Row> {
    let count = |at: usize| field(state, "sweep", at).parse::<u64>().unwrap_or(0);
    LOOKS.store(count(1) == 1, Relaxed);
    if is_looking() {
        let found = match (count(4), count(5)) {
            (0, 0) => "Nothing bad so far".into(),
            (bad, odd) => format!("{bad} dangerous, {odd} odd"),
        };
        return vec![
            Row::value("\u{E721}", format!("{} files seen, {} looked into", count(2), count(3)), found).note(field(state, "sweep", 6)),
            Row::button("", "Looking through this PC", "Stop", || tell(&["stop"])),
        ];
    }
    vec![
        Row::button("\u{E721}", "Where trouble usually sits", "Look", || tell(&["scan", "quick"])).note("Running programs, downloads, what starts by itself. About a minute"),
        Row::button("\u{EDA2}", "Everything", "Look", || tell(&["scan", "full"])).note("Every file on every drive. You can go on working"),
        Row::button("\u{E8B7}", "One folder", "Choose", || if let Some(folder) = crate::picker::folder() { tell(&["scan", &folder]) }),
    ]
}

pub fn read_one(page: Page) -> Vec<Group> {
    if !talk::is_there() {
        return read();
    }
    super::tools::with_trouble(match page {
        Page::Found => found::read(),
        Page::Wall => wall::read(),
        Page::Starters => starters::read(),
        Page::Kept => kept::read(),
        Page::Inside => inside::read(),
        _ => choices::read(),
    })
}
