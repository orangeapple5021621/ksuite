//! Plugins: which there are, what they put into the window, and everything they can ask Kcord for.
//!
//! A plugin is somebody else's program inside this one. So none is even opened before it was switched on by hand.
//! Kcord calls plugins from the thread of its window, and never while it holds on to `HOUSE`, since they call back.

use crate::panel::{Act, Kind, Panel};
use crate::post::{Post, Told};
use kcord_plugin::raw::{self, Callbacks, Click, Flip, Host, Own, Query, Text, Thing};
use kit::Input;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, CStr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use windows::core::{s, HSTRING};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};

/// What a plugin wants from the program. The window does it.
#[derive(Clone, PartialEq, Debug)]
pub enum Wish {
    /// Something on a panel looks different now.
    Look,
    /// This plugin's tab was added, or should be seen.
    Tab { panel: u32, is_shown: bool },
    TabGone(u32),
    Window(u32),
    WindowGone(u32),
    Join(u64),
    HangUp,
    Mute(bool),
    Deafen(bool),
    Open(u64),
}

/// How things are, for plugins that ask.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Facts {
    pub is_online: bool,
    pub me: u64,
    pub channel: u64,
    /// Where this account is in a call, once it really is there.
    pub call: u64,
}

struct Choice {
    name: String,
    label: String,
    about: String,
    is_on: bool,
    change: Option<Flip>,
    own: usize,
}

#[derive(Default)]
struct Plugin {
    path: PathBuf,
    is_on: bool,
    /// Its own name for itself, once it was opened.
    id: String,
    name: String,
    about: String,
    /// Why it doesn't run although it should.
    problem: &'static str,
    module: usize,
    calls: Option<Callbacks>,
    choices: Vec<Choice>,
    menu: Vec<(String, Click, usize)>,
}

/// A tab or a window.
struct Frame {
    owner: String,
    name: String,
    title: String,
    panel: u32,
    size: (f32, f32),
}

#[derive(Default)]
struct House {
    /// Where the plugins lie, with what they remember and what they say.
    folder: PathBuf,
    post: Option<Post>,
    facts: Facts,
    plugins: Vec<Plugin>,
    panels: BTreeMap<u32, (String, Panel)>,
    tabs: Vec<Frame>,
    windows: Vec<Frame>,
    kept: Kept,
    /// The last number that was given to something. Numbers below belong to the program itself.
    last: u32,
}

static HOUSE: Mutex<Option<House>> = Mutex::new(None);

pub const OWN: u32 = 1 << 12;
/// What a plugin can change about the program.
const FEATURES: [&str; 1] = ["hide_voice_modal"];

fn with<T: Default>(act: impl FnOnce(&mut House) -> T) -> T {
    let mut house: MutexGuard<Option<House>> = HOUSE.lock().unwrap();
    house.as_mut().map(act).unwrap_or_default()
}

/// A value as it was before it had to fit on one line.
fn unfolded(line: &str) -> String {
    let (mut text, mut is_marked) = (String::new(), false);
    for c in line.chars() {
        match c {
            '\\' if !is_marked => is_marked = true,
            'n' if std::mem::take(&mut is_marked) => text.push('\n'),
            _ => {
                is_marked = false;
                text.push(c);
            }
        }
    }
    text
}

/// What is remembered, as `name = value` below the name of a plugin in brackets.
#[derive(Default)]
struct Kept {
    path: PathBuf,
    all: BTreeMap<String, BTreeMap<String, String>>,
}

impl Kept {
    fn load(path: PathBuf) -> Self {
        let mut all = BTreeMap::<String, BTreeMap<String, String>>::new();
        let mut now = String::new();
        for line in std::fs::read_to_string(&path).unwrap_or_default().lines() {
            if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                now = name.into();
            } else if let Some((name, value)) = line.split_once(" = ") {
                all.entry(now.clone()).or_default().insert(name.into(), unfolded(value));
            }
        }
        Self { path, all }
    }

    fn get(&self, of: &str, name: &str) -> Option<&str> {
        self.all.get(of)?.get(name).map(String::as_str)
    }

    fn is_on(&self, of: &str, name: &str) -> Option<bool> {
        self.get(of, name).map(|value| value == "yes")
    }

    fn set(&mut self, of: &str, name: &str, value: &str) {
        let plain = |text: &str| text.replace(['\r', '\n', '[', ']', '='], " ").trim().to_string();
        let (of, name) = (plain(of), plain(name));
        if self.get(&of, &name) == Some(value) {
            return;
        }
        self.all.entry(of).or_default().insert(name, value.into());
        let line = |(name, value): (&String, &String)| format!("{name} = {}\n", value.replace('\\', "\\\\").replace('\r', "").replace('\n', "\\n"));
        let text: String = self.all.iter().map(|(of, all)| format!("[{of}]\n{}\n", all.iter().map(line).collect::<String>())).collect();
        let _ = std::fs::write(&self.path, text);
    }

    fn set_on(&mut self, of: &str, name: &str, on: bool) {
        self.set(of, name, if on { "yes" } else { "no" });
    }
}

pub fn folder() -> PathBuf {
    kit::settings::folder().join("Kcord plugins")
}

/// The program's own name for a file: that of the plugin that lies in it.
fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Finds the plugins in `folder`, and starts those that are switched on.
/// Deletes what plugins remember. The plugins themselves stay, unless they came with the suite.
pub fn forget() {
    for name in ["plugins.txt", "log.txt"] {
        let _ = std::fs::remove_file(folder().join(name));
    }
}

pub fn begin(folder: PathBuf, post: Post) {
    let kept = Kept::load(folder.join("plugins.txt"));
    *HOUSE.lock().unwrap() = Some(House { folder, post: Some(post), kept, last: OWN, ..Default::default() });
    look();
}

fn look() {
    let folder = with(|house| house.folder.clone());
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
    let mut files: Vec<PathBuf> = files.filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("dll"))).collect();
    files.sort();
    let wanted: Vec<String> = with(|house| {
        house.plugins = files.into_iter().map(|path| {
            let file = stem(&path);
            Plugin { is_on: house.kept.is_on("on", &file) == Some(true), name: house.kept.get("names", &file).unwrap_or(&file).into(), about: house.kept.get("about", &file).unwrap_or_default().into(), path, ..Default::default() }
        }).collect();
        house.plugins.iter().filter(|plugin| plugin.is_on).map(|plugin| stem(&plugin.path)).collect()
    });
    wanted.iter().for_each(|file| start(file));
}

/// Stops all of them and looks again, for whoever just built one.
pub fn again() {
    stop_all();
    look();
}

pub fn stop_all() {
    let running: Vec<String> = with(|house| house.plugins.iter().filter(|plugin| plugin.module != 0).map(|plugin| stem(&plugin.path)).collect());
    running.iter().for_each(|file| stop(file));
}

pub fn switch(file: &str, on: bool) {
    with(|house| {
        house.kept.set_on("on", file, on);
        house.plugins.iter_mut().filter(|plugin| stem(&plugin.path) == file).for_each(|plugin| (plugin.is_on, plugin.problem) = (on, ""));
    });
    if on { start(file) } else { stop(file) }
}

fn start(file: &str) {
    let path = with(|house| house.plugins.iter().find(|plugin| stem(&plugin.path) == file && plugin.module == 0).map(|plugin| plugin.path.clone()));
    let Some(path) = path else { return };
    let fail = |problem: &'static str| with(|house| house.plugins.iter_mut().filter(|plugin| plugin.path == path).for_each(|plugin| plugin.problem = problem));
    // Only from its own folder and from Windows, never from wherever the program was started.
    let Ok(module) = (unsafe { LoadLibraryExW(&HSTRING::from(path.as_path()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }) else {
        return fail("Windows can't open this file. It may need others that are not here.");
    };
    let close = || unsafe { _ = FreeLibrary(module) };
    let Some(query) = (unsafe { GetProcAddress(module, s!("akeno_plugin_query")) }) else {
        close();
        return fail("This file is no plugin.");
    };
    let query: Query = unsafe { std::mem::transmute(query) };
    let mut calls = Callbacks { on_load: None, on_unload: None, on_ready: None, on_disconnect: None, on_channel_changed: None, on_voice_connected: None, on_voice_disconnected: None, user_data: std::ptr::null_mut() };
    let meta = unsafe { query(&mut calls).as_ref() };
    let Some(meta) = meta.filter(|meta| meta.api_version == raw::VERSION && !word(meta.id).is_empty()) else {
        close();
        return fail("This plugin is for another version.");
    };
    let id = word(meta.id);
    if with(|house| house.plugins.iter().any(|plugin| plugin.module != 0 && plugin.id == id)) {
        close();
        return fail("Another plugin with this id already runs.");
    }
    let (name, version, author) = (word(meta.name), word(meta.version), word(meta.author));
    let name = format!("{} {version}", if name.is_empty() { &id } else { &name }).trim().to_string();
    let about = [word(meta.description), if author.is_empty() { author } else { format!("By {author}.") }].join(" ").trim().to_string();
    let facts = with(|house| {
        house.kept.set("names", file, &name);
        house.kept.set("about", file, &about);
        for plugin in house.plugins.iter_mut().filter(|plugin| plugin.path == path) {
            (plugin.id, plugin.name, plugin.about, plugin.module, plugin.calls) = (id.clone(), name.clone(), about.clone(), module.0 as usize, Some(calls));
        }
        house.facts
    });
    if let Some(load) = calls.on_load {
        load(&HOST, calls.user_data);
    }
    if let Some(ready) = calls.on_ready.filter(|_| facts.is_online) {
        ready(calls.user_data);
    }
}

fn stop(file: &str) {
    let found = with(|house| {
        let plugin = house.plugins.iter_mut().find(|plugin| stem(&plugin.path) == file && plugin.module != 0)?;
        plugin.choices.clear();
        plugin.menu.clear();
        Some((plugin.id.clone(), std::mem::take(&mut plugin.module), plugin.calls.take()))
    });
    let Some((id, module, calls)) = found else { return };
    if let Some((unload, own)) = calls.and_then(|calls| Some((calls.on_unload?, calls.user_data))) {
        unload(own);
    }
    with(|house| {
        for tab in house.tabs.iter().filter(|tab| tab.owner == id) {
            house.post.iter().for_each(|post| post.tell(Told::Plugin(Wish::TabGone(tab.panel))));
        }
        for window in house.windows.iter().filter(|window| window.owner == id) {
            house.post.iter().for_each(|post| post.tell(Told::Plugin(Wish::WindowGone(window.panel))));
        }
        house.tabs.retain(|tab| tab.owner != id);
        house.windows.retain(|window| window.owner != id);
        house.panels.retain(|_, (owner, _)| *owner != id);
    });
    // Nothing points into it any more.
    unsafe { _ = FreeLibrary(HMODULE(module as _)) };
}

/// Tells the plugins what has changed since the last time.
pub fn tell(facts: Facts) {
    let (before, calls) = with(|house| {
        let before = std::mem::replace(&mut house.facts, facts);
        (before, if before == facts { Vec::new() } else { house.plugins.iter().filter_map(|plugin| plugin.calls).collect::<Vec<_>>() })
    });
    for calls in calls {
        let own = calls.user_data;
        match (before.is_online, facts.is_online) {
            (false, true) => calls.on_ready.into_iter().for_each(|ready| ready(own)),
            (true, false) => calls.on_disconnect.into_iter().for_each(|cut| cut(own)),
            _ => {}
        }
        if before.channel != facts.channel {
            calls.on_channel_changed.into_iter().for_each(|opened| opened(facts.channel, own));
        }
        if before.call != facts.call {
            if before.call != 0 {
                calls.on_voice_disconnected.into_iter().for_each(|ended| ended(own));
            }
            if facts.call != 0 {
                calls.on_voice_connected.into_iter().for_each(|began| began(facts.call, own));
            }
        }
    }
}

/// Whether a plugin changed something about the program.
pub fn has_feature(name: &str) -> bool {
    with(|house| house.kept.is_on("features", name) == Some(true) && house.plugins.iter().any(|plugin| plugin.module != 0))
}

pub fn title(panel: u32) -> String {
    with(|house| house.tabs.iter().chain(&house.windows).find(|frame| frame.panel == panel).map(|frame| frame.title.clone()).unwrap_or_default())
}

/// How large a plugin wants its window.
pub fn size(panel: u32) -> (f32, f32) {
    with(|house| house.windows.iter().find(|frame| frame.panel == panel).map(|frame| frame.size)).unwrap_or((420.0, 320.0))
}

/// The panels of all tabs, in the order they came.
pub fn tabs() -> Vec<(u32, String)> {
    with(|house| house.tabs.iter().map(|tab| (tab.panel, tab.title.clone())).collect())
}

/// What plugins added to the program's menu.
pub fn menu() -> Vec<String> {
    with(|house| house.plugins.iter().flat_map(|plugin| &plugin.menu).map(|(label, ..)| label.clone()).collect())
}

pub fn pick(at: usize) {
    let found = with(|house| house.plugins.iter().flat_map(|plugin| &plugin.menu).nth(at).map(|(_, click, own)| (*click, *own)));
    if let Some((click, own)) = found {
        click(own as Own);
    }
}

/// Lets somebody draw a panel.
pub fn show<T: Default>(panel: u32, draw: impl FnOnce(&Panel) -> T) -> T {
    with(|house| house.panels.get(&panel).map(|(_, panel)| draw(panel)).unwrap_or_default())
}

/// Somebody clicked something of a plugin. Returns true for a field, which wants to be written into.
pub fn click(piece: u32) -> bool {
    let (act, is_on, is_field) = with(|house| {
        let Some(piece) = house.piece(piece) else { return (Act::None, false, false) };
        match &mut piece.kind {
            Kind::Switch { is_on, .. } => {
                *is_on = !*is_on;
                (piece.act, *is_on, false)
            }
            kind => (piece.act, false, matches!(kind, Kind::Field { .. })),
        }
    });
    match act {
        Act::Click(click, own) => click(own as Own),
        Act::Flip(flip, own) => flip(is_on as c_int, own as Own),
        Act::None => {}
    }
    is_field
}

/// Lets somebody write into a field.
pub fn write(piece: u32, act: impl FnOnce(&mut Input)) {
    with(|house| {
        if let Some(Kind::Field { input, .. }) = house.piece(piece).map(|piece| &mut piece.kind) {
            act(input);
        }
    });
}

/// Adds all plugins to the program's own choices. What is clicked there has numbers from `from` on.
pub fn list(panel: &mut Panel, from: u32) {
    with(|house| {
        let mut id = from;
        for plugin in &house.plugins {
            let mut add = |kind| {
                panel.add(id, kind, Act::None);
                id += 1;
            };
            let about = if plugin.problem.is_empty() { plugin.about.clone() } else { plugin.problem.into() };
            add(Kind::Switch { label: plugin.name.clone(), below: about, is_on: plugin.is_on });
            for choice in &plugin.choices {
                add(Kind::Switch { label: format!("    {}", choice.label), below: choice.about.lines().map(|line| format!("    {line}")).collect(), is_on: choice.is_on });
            }
            for (label, ..) in &plugin.menu {
                add(Kind::Button(label.clone()));
            }
        }
    });
}

/// Does what was clicked in that list.
pub fn choose(mut at: u32) {
    enum Found {
        Plugin(String, bool),
        Choice(Option<Flip>, bool, usize),
        Menu(Click, usize),
    }
    let found = with(|house| {
        for plugin in &mut house.plugins {
            if at == 0 {
                return Some(Found::Plugin(stem(&plugin.path), !plugin.is_on));
            }
            at -= 1;
            let count = plugin.choices.len() as u32;
            if let Some(choice) = plugin.choices.get_mut(at as usize) {
                choice.is_on = !choice.is_on;
                house.kept.set_on(&plugin.id, &choice.name, choice.is_on);
                return Some(Found::Choice(choice.change, choice.is_on, choice.own));
            }
            at -= count;
            if let Some((_, click, own)) = plugin.menu.get(at as usize) {
                return Some(Found::Menu(*click, *own));
            }
            at -= plugin.menu.len() as u32;
        }
        None
    });
    match found {
        Some(Found::Plugin(file, on)) => switch(&file, on),
        Some(Found::Choice(Some(change), is_on, own)) => change(is_on as c_int, own as Own),
        Some(Found::Menu(click, own)) => click(own as Own),
        _ => {}
    }
}

impl House {
    fn piece(&mut self, id: u32) -> Option<&mut crate::panel::Piece> {
        self.panels.values_mut().find_map(|(_, panel)| panel.pieces.iter_mut().find(|piece| piece.id == id))
    }

    fn plugin(&mut self, id: &str) -> Option<&mut Plugin> {
        self.plugins.iter_mut().find(|plugin| plugin.id == id)
    }

    fn next(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    fn wish(&self, wish: Wish) {
        self.post.iter().for_each(|post| post.tell(Told::Plugin(wish.clone())));
    }

    fn add(&mut self, panel: Thing, kind: Kind, act: Act) -> Thing {
        let id = self.next();
        let Some((_, panel)) = self.panels.get_mut(&number(panel)) else { return std::ptr::null_mut() };
        panel.add(id, kind, act);
        self.wish(Wish::Look);
        thing(id)
    }

    fn note(&self, who: &str, words: &str) {
        const LONGEST: u64 = 1 << 18;
        let path = self.folder.join("log.txt");
        let is_long = std::fs::metadata(&path).is_ok_and(|about| about.len() > LONGEST);
        let file = std::fs::OpenOptions::new().create(true).append(!is_long).write(true).truncate(is_long).open(path);
        if let Ok(mut file) = file {
            let _ = std::io::Write::write_all(&mut file, format!("{who}: {}\n", words.replace(['\r', '\n'], " ")).as_bytes());
        }
    }
}

/// Plugins know what is on a panel by a number that looks like a place in memory. They never look there.
fn thing(id: u32) -> Thing {
    id as usize as Thing
}

fn number(thing: Thing) -> u32 {
    u32::try_from(thing as usize).unwrap_or(0)
}

fn word(text: Text) -> String {
    if text.is_null() { String::new() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() }
}

/// Writes `text` where a plugin wants it, as far as it fits. Returns how long it is.
fn fill(text: &str, room: *mut c_char, long: usize) -> c_int {
    if room.is_null() || long == 0 {
        return 0;
    }
    let mut end = text.len().min(long - 1);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), room.cast(), end);
        *room.add(end) = 0;
    }
    end as c_int
}

static HOST: Host = Host {
    api_version: raw::VERSION,
    set_feature,
    get_feature,
    set_bool,
    get_bool,
    set_string,
    get_string,
    register_toggle_option,
    add_tab,
    remove_tab,
    focus_tab,
    open_window,
    close_window,
    add_menu_item,
    ui_create_panel,
    ui_panel_widget,
    ui_add_header,
    ui_add_label,
    ui_set_label_text,
    ui_add_toggle,
    ui_set_toggle_state,
    ui_add_button,
    ui_add_entry,
    ui_get_entry_text,
    ui_add_separator,
    is_discord_connected,
    is_in_voice,
    get_self_user_id,
    get_active_channel_id,
    get_voice_channel_id,
    join_voice_channel,
    disconnect_voice,
    set_voice_muted,
    set_voice_deafened,
    open_channel,
    log_info,
    log_warn,
};

extern "C" fn set_feature(who: Text, name: Text, on: c_int) {
    let (who, name, on) = (word(who), word(name), on != 0);
    let changes = with(|house| {
        if !FEATURES.contains(&name.as_str()) {
            house.note(&who, &format!("wants {name}, which Kcord doesn't have"));
            return Vec::new();
        }
        if (house.kept.is_on("features", &name) == Some(true)) == on {
            return Vec::new();
        }
        house.kept.set_on("features", &name, on);
        house.wish(Wish::Look);
        // A choice with the same name stands for it.
        let mut changes = Vec::new();
        for plugin in &mut house.plugins {
            for choice in plugin.choices.iter_mut().filter(|choice| choice.name == name && choice.is_on != on) {
                choice.is_on = on;
                house.kept.set_on(&plugin.id, &name, on);
                changes.extend(choice.change.map(|change| (change, choice.own)));
            }
        }
        changes
    });
    changes.into_iter().for_each(|(change, own)| change(on as c_int, own as Own));
}

extern "C" fn get_feature(name: Text) -> c_int {
    let name = word(name);
    with(|house| house.kept.is_on("features", &name) == Some(true)) as c_int
}

extern "C" fn set_bool(who: Text, name: Text, on: c_int) {
    with(|house| house.kept.set_on(&word(who), &word(name), on != 0));
}

extern "C" fn get_bool(who: Text, name: Text, or: c_int) -> c_int {
    with(|house| house.kept.is_on(&word(who), &word(name))).map_or(or, c_int::from)
}

extern "C" fn set_string(who: Text, name: Text, value: Text) {
    with(|house| house.kept.set(&word(who), &word(name), &word(value)));
}

extern "C" fn get_string(who: Text, name: Text, or: Text, room: *mut c_char, long: usize) -> c_int {
    let text = with(|house| house.kept.get(&word(who), &word(name)).map(str::to_string)).unwrap_or_else(|| word(or));
    fill(&text, room, long)
}

extern "C" fn register_toggle_option(who: Text, name: Text, label: Text, about: Text, or: c_int, change: Option<Flip>, own: Own) {
    let (who, name) = (word(who), word(name));
    with(|house| {
        let is_on = house.kept.is_on(&who, &name).unwrap_or(or != 0);
        let Some(plugin) = house.plugin(&who) else { return };
        plugin.choices.retain(|choice| choice.name != name);
        plugin.choices.push(Choice { name, label: word(label), about: word(about), is_on, change, own: own as usize });
    });
}

extern "C" fn add_tab(who: Text, name: Text, title: Text, panel: Thing) {
    let (owner, name, title, panel) = (word(who), word(name), word(title), number(panel));
    with(|house| {
        if !house.panels.contains_key(&panel) {
            return house.note(&owner, "brings its own GTK, which Kcord doesn't have. Only panels made by Kcord are shown.");
        }
        for old in house.tabs.iter().filter(|tab| tab.owner == owner && tab.name == name) {
            house.wish(Wish::TabGone(old.panel));
        }
        house.tabs.retain(|tab| tab.owner != owner || tab.name != name);
        house.tabs.push(Frame { owner, name, title, panel, size: (0.0, 0.0) });
        house.wish(Wish::Tab { panel, is_shown: false });
    });
}

extern "C" fn remove_tab(who: Text, name: Text) {
    let (owner, name) = (word(who), word(name));
    with(|house| {
        for old in house.tabs.iter().filter(|tab| tab.owner == owner && tab.name == name) {
            house.wish(Wish::TabGone(old.panel));
        }
        house.tabs.retain(|tab| tab.owner != owner || tab.name != name);
    });
}

extern "C" fn focus_tab(who: Text, name: Text) {
    let (owner, name) = (word(who), word(name));
    with(|house| house.tabs.iter().filter(|tab| tab.owner == owner && tab.name == name).for_each(|tab| house.wish(Wish::Tab { panel: tab.panel, is_shown: true })));
}

extern "C" fn open_window(who: Text, name: Text, title: Text, w: c_int, h: c_int, panel: Thing) -> Thing {
    let (owner, name, title, panel) = (word(who), word(name), word(title), number(panel));
    with(|house| {
        if !house.panels.contains_key(&panel) {
            house.note(&owner, "brings its own GTK, which Kcord doesn't have. Only panels made by Kcord are shown.");
            return 0;
        }
        let old: Vec<u32> = house.windows.iter().filter(|window| window.owner == owner && window.name == name && window.panel != panel).map(|window| window.panel).collect();
        house.windows.retain(|window| window.owner != owner || window.name != name);
        // Every opening brings a new panel, so the old one goes.
        old.iter().for_each(|panel| _ = house.panels.remove(panel));
        house.windows.push(Frame { owner, name, title, panel, size: (w.clamp(260, 900) as f32, h.clamp(160, 800) as f32) });
        house.wish(Wish::Window(panel));
        panel as usize
    }) as Thing
}

extern "C" fn close_window(who: Text, name: Text) {
    let (owner, name) = (word(who), word(name));
    with(|house| house.windows.iter().filter(|window| window.owner == owner && window.name == name).for_each(|window| house.wish(Wish::WindowGone(window.panel))));
}

extern "C" fn add_menu_item(who: Text, label: Text, click: Option<Click>, own: Own) {
    with(|house| {
        if let (Some(plugin), Some(click)) = (house.plugin(&word(who)), click) {
            plugin.menu.push((word(label), click, own as usize));
        }
    });
}

extern "C" fn ui_create_panel(who: Text, space: c_int, edge: c_int) -> Thing {
    with(|house| {
        let id = house.next();
        house.panels.insert(id, (word(who), Panel::new(space.clamp(0, 60) as f32, edge.clamp(0, 80) as f32)));
        id as usize
    }) as Thing
}

extern "C" fn ui_panel_widget(panel: Thing) -> Thing {
    panel
}

/// Adds something to a panel, as a place in memory.
fn add(panel: Thing, kind: Kind, act: Act) -> Thing {
    let panel = panel as usize;
    with(|house| house.add(panel as Thing, kind, act) as usize) as Thing
}

extern "C" fn ui_add_header(panel: Thing, title: Text, below: Text) {
    add(panel, Kind::Header { title: word(title), below: word(below) }, Act::None);
}

extern "C" fn ui_add_label(panel: Thing, text: Text) -> Thing {
    add(panel, Kind::Label(word(text)), Act::None)
}

extern "C" fn ui_set_label_text(label: Thing, text: Text) {
    let label = number(label);
    with(|house| {
        if let Some(Kind::Label(old)) = house.piece(label).map(|piece| &mut piece.kind) {
            *old = word(text);
            house.wish(Wish::Look);
        }
    });
}

extern "C" fn ui_add_toggle(panel: Thing, label: Text, on: c_int, flip: Option<Flip>, own: Own) -> Thing {
    add(panel, Kind::Switch { label: word(label), below: String::new(), is_on: on != 0 }, flip.map_or(Act::None, |flip| Act::Flip(flip, own as usize)))
}

extern "C" fn ui_set_toggle_state(toggle: Thing, on: c_int) {
    let toggle = number(toggle);
    with(|house| {
        if let Some(Kind::Switch { is_on, .. }) = house.piece(toggle).map(|piece| &mut piece.kind) {
            *is_on = on != 0;
            house.wish(Wish::Look);
        }
    });
}

extern "C" fn ui_add_button(panel: Thing, label: Text, click: Option<Click>, own: Own) -> Thing {
    add(panel, Kind::Button(word(label)), click.map_or(Act::None, |click| Act::Click(click, own as usize)))
}

extern "C" fn ui_add_entry(panel: Thing, place: Text, text: Text) -> Thing {
    add(panel, Kind::Field { place: word(place), input: Input::new(&word(text), 0) }, Act::None)
}

extern "C" fn ui_get_entry_text(entry: Thing, room: *mut c_char, long: usize) -> c_int {
    let entry = number(entry);
    let text = with(|house| match house.piece(entry).map(|piece| &piece.kind) {
        Some(Kind::Field { input, .. }) => input.text().to_string(),
        _ => String::new(),
    });
    fill(&text, room, long)
}

extern "C" fn ui_add_separator(panel: Thing) {
    add(panel, Kind::Line, Act::None);
}

fn facts() -> Facts {
    with(|house| house.facts)
}

fn wish(wish: Wish) {
    with(|house| house.wish(wish));
}

extern "C" fn is_discord_connected() -> c_int {
    facts().is_online as c_int
}

extern "C" fn is_in_voice() -> c_int {
    (facts().call != 0) as c_int
}

extern "C" fn get_self_user_id() -> u64 {
    facts().me
}

extern "C" fn get_active_channel_id() -> u64 {
    facts().channel
}

extern "C" fn get_voice_channel_id() -> u64 {
    facts().call
}

extern "C" fn join_voice_channel(channel: u64) {
    wish(Wish::Join(channel));
}

extern "C" fn disconnect_voice() {
    wish(Wish::HangUp);
}

extern "C" fn set_voice_muted(on: c_int) {
    wish(Wish::Mute(on != 0));
}

extern "C" fn set_voice_deafened(on: c_int) {
    wish(Wish::Deafen(on != 0));
}

extern "C" fn open_channel(channel: u64) {
    wish(Wish::Open(channel));
}

extern "C" fn log_info(who: Text, words: Text) {
    with(|house| house.note(&word(who), &word(words)));
}

extern "C" fn log_warn(who: Text, words: Text) {
    with(|house| house.note(&word(who), &format!("problem: {}", word(words))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_plugins_remember_is_read_again() {
        let path = std::env::temp_dir().join(format!("kcord plugins {}.txt", std::process::id()));
        let mut kept = Kept::load(path.clone());
        kept.set("a.plugin", "words", "two\nlines \\n and = signs [x]");
        kept.set_on("a.plugin", "on", true);
        kept.set_on("other", "on", false);
        let again = Kept::load(path.clone());
        assert_eq!(again.get("a.plugin", "words"), Some("two\nlines \\n and = signs [x]"));
        assert_eq!((again.is_on("a.plugin", "on"), again.is_on("other", "on"), again.is_on("other", "off")), (Some(true), Some(false), None));
        std::fs::remove_file(path).unwrap();
    }

    /// There is only one house for plugins, so its tests wait for each other.
    static ALONE: Mutex<()> = Mutex::new(());

    /// Needs `cargo build -p kcord-example -p kcord-template` in the same way as this test was built.
    #[test]
    #[ignore = "needs the built plugins"]
    fn real_plugins_live_in_the_window() {
        let _alone = ALONE.lock();
        let built = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
        let folder = std::env::temp_dir().join(format!("kcord plugins {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["kcord_example", "kcord_template"] {
            std::fs::copy(built.join(format!("{name}.dll")), folder.join(format!("{name}.dll"))).unwrap();
        }
        std::fs::write(folder.join("broken.dll"), "no program").unwrap();
        let post = Post::new(kit::Win { hwnd: Default::default() });
        let wishes = || post.empty().into_iter().filter_map(|told| if let Told::Plugin(wish) = told { Some(wish) } else { None }).filter(|wish| *wish != Wish::Look).collect::<Vec<_>>();
        let listed = || {
            let mut panel = Panel::default();
            list(&mut panel, 0);
            panel.pieces.into_iter().map(|piece| match piece.kind {
                Kind::Switch { label, is_on, .. } => format!("{}{}", label.trim(), if is_on { " on" } else { "" }),
                Kind::Button(label) => format!("[{label}]"),
                _ => panic!(),
            }).collect::<Vec<_>>()
        };
        begin(folder.clone(), post.clone());
        assert_eq!(listed(), ["broken", "kcord_example", "kcord_template"], "nothing runs by itself");
        assert!(tabs().is_empty() && wishes().is_empty());

        switch("broken", true);
        switch("broken", false);
        choose(1);
        assert_eq!(listed(), ["broken", "Example Plugin 2.0.0 on", "Hide what opens in a call", "[Example window]", "kcord_template"]);
        let tab = tabs()[0].clone();
        assert_eq!((tab.1.as_str(), wishes()), ("Example", vec![Wish::Tab { panel: tab.0, is_shown: false }]));
        let words = |panel: u32| show(panel, |panel| panel.pieces.iter().filter_map(|piece| if let Kind::Label(words) = &piece.kind { Some(words.clone()) } else { None }).collect::<String>());
        let find = |panel: u32, name: &str| show(panel, |panel| panel.pieces.iter().find(|piece| matches!(&piece.kind, Kind::Button(label) | Kind::Switch { label, .. } if label == name) || matches!(&piece.kind, Kind::Field { place, .. } if place == name)).map(|piece| piece.id)).unwrap();
        assert_eq!(words(tab.0), "Discord can't be reached.");
        tell(Facts { is_online: true, me: 5, channel: 9, call: 0 });
        assert_eq!(words(tab.0), "Connected to Discord, and not in a call.");
        tell(Facts { is_online: true, me: 5, channel: 9, call: 12 });
        assert_eq!(words(tab.0), "In a call, in channel 12.");

        // A switch on the tab, the choice in the settings and the feature itself are one thing.
        assert!(!has_feature("hide_voice_modal"));
        click(find(tab.0, "Hide what opens in a call"));
        assert!(has_feature("hide_voice_modal") && listed()[2].ends_with(" on"));
        choose(2);
        assert!(!has_feature("hide_voice_modal"));

        pick(0);
        let Some(Wish::Window(window)) = wishes().pop() else { panic!() };
        assert_eq!((title(window).as_str(), size(window)), ("Example plugin", (420.0, 320.0)));
        let field = find(window, "Number of a voice channel");
        assert!(click(field), "a field wants to be written into");
        "4711".chars().for_each(|c| write(field, |input| input.char(c)));
        click(find(window, "Join"));
        click(find(window, "Hang up"));
        assert_eq!(wishes(), [Wish::Join(4711), Wish::HangUp]);

        switch("kcord_template", true);
        pick(1);
        let Some(Wish::Window(own)) = wishes().pop() else { panic!() };
        write(find(own, "Something to remember"), |input| input.insert("two words"));
        click(find(own, "Save"));
        again();
        assert_eq!(listed().iter().filter(|line| line.ends_with(" on")).count(), 3, "both run again, and the option is on: {:?}", listed());
        pick(1);
        let Some(Wish::Window(own)) = wishes().pop() else { panic!() };
        assert!(show(own, |panel| panel.pieces.iter().any(|piece| matches!(&piece.kind, Kind::Field { input, .. } if input.text() == "two words"))));

        stop_all();
        assert!(tabs().is_empty() && menu().is_empty() && show(own, |panel| panel.pieces.len()) == 0);
        assert!(std::fs::read_to_string(folder.join("log.txt")).unwrap().contains("akeno.plugin.example: In a call in 12"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// `AKENO_PLUGINS` is a folder with plugins that were built from Akeno's own examples in C++.
    #[test]
    #[ignore = "needs plugins built for Akeno"]
    fn plugins_for_akeno_run_here() {
        let _alone = ALONE.lock();
        let from = PathBuf::from(std::env::var_os("AKENO_PLUGINS").unwrap());
        let folder = std::env::temp_dir().join(format!("kcord akeno {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["akeno_example.dll", "akeno_template.dll"] {
            std::fs::copy(from.join(name), folder.join(name)).unwrap();
        }
        let post = Post::new(kit::Win { hwnd: Default::default() });
        begin(folder.clone(), post.clone());
        switch("akeno_example", true);
        switch("akeno_template", true);
        let (tab, title) = tabs()[0].clone();
        let words = || show(tab, |panel| panel.pieces.iter().filter_map(|piece| if let Kind::Label(words) = &piece.kind { Some(words.clone()) } else { None }).collect::<String>());
        assert_eq!((title.as_str(), words().as_str()), ("Example Plugin", "Status: Not connected to Discord gateway"));
        tell(Facts { is_online: true, me: 5, channel: 9, call: 12 });
        assert_eq!(words(), "Status: In voice channel 12");
        let toggle = show(tab, |panel| panel.pieces.iter().find(|piece| matches!(piece.kind, Kind::Switch { .. })).map(|piece| piece.id)).unwrap();
        click(toggle);
        assert!(has_feature("hide_voice_modal"));
        assert_eq!(menu(), ["Example Plugin Window...", "My Plugin..."]);
        post.empty();
        pick(1);
        let window = post.empty().into_iter().find_map(|told| if let Told::Plugin(Wish::Window(window)) = told { Some(window) } else { None }).unwrap();
        assert!(show(window, |panel| panel.pieces.iter().any(|piece| matches!(&piece.kind, Kind::Label(words) if words == "Discord: Connected (User 5) | Voice VC: 12"))));
        stop_all();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn words_fit_into_the_room_a_plugin_has() {
        let mut room = [1 as c_char; 8];
        assert_eq!(fill("caf\u{e9} au lait", room.as_mut_ptr(), 5), 3, "no half letters");
        assert_eq!(word(room.as_ptr()), "caf");
        assert_eq!((fill("x", std::ptr::null_mut(), 5), fill("x", room.as_mut_ptr(), 0)), (0, 0));
    }
}
