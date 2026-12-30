//! The window.

use crate::app::{App, Then as Leaves, Wish as Asks};
use crate::ask::{Hand, Letter};
use crate::beside;
use crate::book::{Book, Deed, Page, Then};
use crate::brush::{edge, Brush, Hot};
use crate::cover::{self, Cover, Door, For, Over, EMOJI};
use crate::crowd::{People, WIDE};
use crate::door::{self, Step};
use crate::friends::{told, Friends};
use crate::key::Key;
use crate::line::Live;
use crate::markup::Goal;
use crate::model::{Line, Presence, now, right, Id, Kind, Mark, Message, News, Server, State, World};
use crate::native;
use crate::page;
use crate::phone::Phone;
use crate::picture::Pictures;
use crate::plugins::{self, Facts, Wish};
use crate::panel::Knobs;
use crate::post::{Post, Told, NEWS};
use crate::renew;
use crate::scene::{Scene, BEAT};
use crate::sheet::{choice, Sheet, What};
use crate::side::{Side, FREE, HEAD, RAIL, TOP};
use crate::tabs::{Place, Tabs};
use crate::talk::{self, Talking};
use crate::write::{About, Write};
use kit::popup::{self, Item};
use kit::window::{key_down, Pointer};
use kit::{theme, Button, Canvas, Event, Hit, Input, Rect, Scroll, Spring, Style, Text, Win};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Wakes the window while somebody is typing.
const WAVES: usize = 1;
/// Takes the words about a problem away again.
const CALM: usize = 2;
/// Moves what is in the air behind everything.
const AIR: usize = 3;
/// Lets the page of Discord's app tidy up, again and again as long as nobody sees it.
const REST: usize = 4;
/// Takes from its engine what was left after that.
const TRIM: usize = 5;
/// Looks whether other windows hide this one.
const SIGHT: usize = 6;
/// How often others are told that something is being written here.
const TYPING: u64 = 8_000;
/// New codes for signing in that are asked for without a click.
const CODES: u32 = 3;
/// How much a conversation needs beside the person it is with.
const TALK: f32 = 430.0;
/// How far one notch of the wheel goes.
const NOTCH: f32 = 96.0;

pub struct Chat {
    text: Text,
    pictures: Option<Pictures>,
    world: World,
    side: Side,
    talk: Talking,
    friends: Friends,
    phone: Phone,
    /// People whose names were asked for.
    asked: HashSet<Id>,
    write: Write,
    over: Over,
    /// How far the person beside the conversation has come in.
    beside: Spring,
    tabs: Tabs,
    scene: Scene,
    /// Something a plugin made, instead of a conversation, and how far it is scrolled.
    panel: Option<u32>,
    rolled: Scroll,
    most: f32,
    /// The field on a panel that is written into.
    focus: u32,
    knobs: Knobs,
    sheet: Option<Sheet>,
    book: Option<Book>,
    crowd: People,
    crowd_there: Spring,
    hot: Vec<(Rect, Hot)>,
    under: Option<Hot>,
    /// What is held down with the mouse, and how far it gives.
    held: (Option<Hot>, Spring),
    /// The conversations come in after signing in.
    arrival: Spring,
    mouse: (f32, f32),
    is_selecting: bool,
    maximised: bool,
    is_active: bool,
    /// Somebody is in a call.
    is_busy: bool,
    pub size: (i32, i32),
    post: Option<Post>,
    hand: Option<Hand>,
    live: Option<Arc<Live>>,
    key: Option<Key>,
    /// Nothing once somebody is signed in.
    door: Option<Door>,
    page: Option<page::Page>,
    /// Discord's own app, if it stands in the window instead of everything else.
    app: Option<App>,
    knock: Arc<AtomicBool>,
    codes: u32,
    drafts: HashMap<Id, String>,
    waiting: HashMap<u64, Letter>,
    said_typing: u64,
    /// The last thing that went wrong, or right.
    word: (String, Spring),
    /// The conversation of the last notification.
    called: Option<Id>,
    /// Files to send that came before the conversations did.
    brought: Vec<PathBuf>,
    /// The file that was saved last.
    saved: Option<PathBuf>,
    /// A version that waits to be installed.
    fresh: Option<String>,
    /// Which channel of each server was open last.
    last: HashMap<Id, Id>,
}

impl Chat {
    pub fn new() -> Self {
        Self {
            text: Text::new(),
            pictures: None,
            world: World::default(),
            side: Side::default(),
            talk: Talking::default(),
            friends: Friends::default(),
            phone: Phone::new(),
            asked: HashSet::new(),
            write: Write::default(),
            beside: Spring::at(native::shows_profile() as u8 as f32),
            tabs: Tabs::default(),
            scene: Scene::new(native::look(), native::moves()),
            panel: None,
            rolled: Scroll::default(),
            most: 0.0,
            focus: 0,
            knobs: Knobs::new(),
            book: None,
            crowd: People::default(),
            crowd_there: Spring::at(native::shows_people() as u8 as f32),
            sheet: (!native::is_warned()).then(|| Sheet::new(What::Welcome)),
            over: Over::default(),
            hot: Vec::new(),
            under: None,
            held: (None, Spring::at(0.0)),
            arrival: Spring::at(1.0),
            mouse: (-1.0, -1.0),
            is_selecting: false,
            maximised: false,
            is_active: true,
            is_busy: false,
            size: (1240, 760),
            post: None,
            hand: None,
            live: None,
            key: None,
            door: Some(Door::Waiting),
            page: None,
            app: None,
            knock: Default::default(),
            codes: 0,
            drafts: HashMap::new(),
            waiting: HashMap::new(),
            said_typing: 0,
            word: (String::new(), Spring::at(0.0)),
            called: None,
            brought: Vec::new(),
            saved: None,
            fresh: None,
            last: HashMap::new(),
        }
    }

    fn begin(&mut self, win: Win) {
        let post = Post::new(win);
        self.pictures = Some(Pictures::new(post.clone()));
        self.post = Some(post.clone());
        plugins::begin(plugins::folder(), post.clone());
        renew::keep_up(post);
        self.stir(win);
        crate::page::clean();
        match Key::load() {
            _ if native::uses_app() => self.open_app(win),
            Some(key) => self.enter(key),
            None if native::was_refused() => self.door = Some(Door::Refused),
            None => self.door = Some(Door::Choice),
        }
    }

    /// Discord's own app takes the window.
    fn open_app(&mut self, win: Win) {
        self.page = None;
        self.knock.store(true, Relaxed);
        self.door = Some(Door::Waiting);
        native::set_uses_app(true);
        let Some(post) = self.post.clone() else { return };
        match &mut self.app {
            Some(app) => app.load(win, post),
            None => self.app = Some(App::open(win, post)),
        }
        native::watch_windows(win, AROUND);
        win.timer(WAVES, 33, 0);
        if !win.visible() {
            win.timer(REST, 20_000, 2000);
        }
    }

    /// Back to Kcord's own view.
    fn leave_app(&mut self, win: Win, forgets: bool) {
        if let Some(app) = self.app.take().filter(|_| forgets) {
            app.forget();
        }
        native::hear_keys(win, false);
        native::set_uses_app(false);
        self.codes = 0;
        if native::was_refused() { self.door = Some(Door::Refused) } else { self.ask_in(win) }
    }

    fn app_menu(&mut self, win: Win) {
        match self.app.as_mut().and_then(|app| app.menu(win, self.fresh.as_deref())) {
            Some(Asks::Native) => self.leave_app(win, false),
            Some(Asks::Forget) => self.leave_app(win, true),
            Some(Asks::Quit) => self.close(),
            Some(Asks::Renew) => renew::now(),
            None => {}
        }
    }

    fn app_told(&mut self, win: Win, said: page::Said) {
        match self.app.as_mut().map(|app| app.told(win, said)) {
            Some(Leaves::Saved(path)) => self.has_saved(win, path),
            Some(Leaves::Close) => win.post(WM_CLOSE, 0, 0),
            Some(Leaves::Rests) => self.rest_or_wake(win),
            Some(Leaves::Coming) => {
                self.app.iter().for_each(|app| app.hear_keys(win));
                self.rest_or_wake(win);
                win.timer(WAVES, 33, 0);
            }
            _ => {}
        }
    }

    /// Discord's app gives back what it doesn't need a while after nobody sees or touches it, and then now and again.
    fn rest_or_wake(&mut self, win: Win) {
        match self.app.as_ref().is_some_and(App::rests) {
            true => win.timer(REST, 20_000, 2000),
            false => [REST, TRIM].into_iter().for_each(|timer| win.stop_timer(timer)),
        }
    }

    /// The part of the window that belongs to Discord's own page, in real pixels.
    fn page_area(win: Win) -> RECT {
        let ((w, h), top) = (win.real_size(), (cover::BAR * win.scale()).round() as i32);
        RECT { left: 0, top, right: w, bottom: h }
    }

    fn open_page(&mut self, win: Win, line: &'static str) {
        self.knock.store(true, Relaxed);
        self.door = Some(Door::Page { line, is_there: false });
        win.timer(WAVES, 33, 0);
        self.page = self.post.clone().map(|post| page::Page::open(win, Self::page_area(win), post, page::What::SignIn));
    }

    /// Asks for a code to sign in with.
    fn ask_in(&mut self, win: Win) {
        self.page = None;
        self.knock.store(true, Relaxed);
        self.knock = Default::default();
        self.door = Some(Door::Waiting);
        win.timer(WAVES, 33, 0);
        let (Some(post), is_over) = (self.post.clone(), self.knock.clone()) else { return };
        std::thread::spawn(move || {
            door::knock(&is_over.clone(), &|step| {
                if !is_over.load(Relaxed) {
                    post.tell(Told::Door(step));
                }
            })
        });
    }

    fn enter(&mut self, key: Key) {
        self.page = None;
        self.door = Some(Door::Entering);
        self.live = self.post.clone().map(|post| Live::start(key.clone(), post));
        self.key = Some(key);
    }

    fn sign_out(&mut self, win: Win, tells: bool) {
        self.phone.put_down();
        self.asked.clear();
        if let Some(live) = self.live.take() {
            live.end();
        }
        if let Some(hand) = self.hand.take().filter(|_| tells) {
            hand.sign_out();
        }
        Key::forget();
        self.key = None;
        (self.world, self.side, self.talk, self.write) = Default::default();
        self.drafts.clear();
        self.last.clear();
        self.tabs = Tabs::default();
        self.panel = None;
        if let Some(pictures) = &mut self.pictures {
            pictures.forget();
        }
        self.codes = 0;
        self.ask_in(win);
    }

    fn say(&mut self, win: Win, word: impl Into<String>) {
        (self.word.0, self.saved) = (word.into(), None);
        self.word.1.to = 1.0;
        win.stop_timer(CALM);
        win.timer(CALM, 4500, 500);
    }

    fn open_server(&mut self, server: Id) {
        if self.side.server == server {
            return;
        }
        let place = |id: Id| self.world.servers.iter().position(|server| server.id == id).map_or(0, |i| i + 1);
        let way = if place(server) > place(self.side.server) { 1.0 } else { -1.0 };
        let known = self.last.get(&server).copied().filter(|id| self.world.channel(*id).is_some());
        self.side.open(server, Id::NONE, way);
        let first = known.or_else(|| self.side.list(&self.world).iter().find(|channel| channel.is_talk()).map(|channel| channel.id));
        match first {
            Some(channel) => self.open(channel),
            None if server == Id::NONE => self.open_friends(),
            None => self.talk = Talking::default(),
        }
        self.ask_names();
    }

    /// Asks who the people are that sit in the calls of the open server.
    fn ask_names(&mut self) {
        let Some(server) = self.world.server(self.side.server) else { return };
        let is_here = |channel: Id| server.channels.iter().any(|known| known.id == channel);
        let unknown: Vec<Id> = self.world.guests.iter().filter(|(who, guest)| !self.world.people.contains_key(who) && !self.asked.contains(who) && is_here(guest.channel)).map(|(who, _)| *who).collect();
        if let (Some(live), false) = (&self.live, unknown.is_empty()) {
            live.names(server.id, &unknown);
            self.asked.extend(unknown);
        }
    }

    fn call(&mut self, win: Win, channel: Id) {
        let (Some(live), Some(hand)) = (&self.live, &self.hand) else { return };
        if let Err(why) = self.phone.join(&self.world, channel, live, hand) {
            return self.say(win, why);
        }
        self.world.speaking.clear();
        if self.world.channel(channel).is_some_and(|channel| channel.is_talk()) && self.talk.channel != channel {
            self.open(channel);
        }
    }

    fn open_friends(&mut self) {
        self.put_away();
        self.talk = Talking::default();
        self.friends.show(self.friends.which);
        self.side.open(Id::NONE, Id::NONE, -1.0);
        self.arrive(Place::Friends);
    }

    /// Keeps what was written but not sent.
    fn put_away(&mut self) -> Write {
        let old = std::mem::take(&mut self.write);
        if !old.is_empty() && old.about == About::Nothing {
            self.drafts.insert(self.talk.channel, old.input.text().into());
        }
        old
    }

    fn arrive(&mut self, at: Place) {
        (self.panel, self.focus) = (if let Place::Panel(panel) = at { Some(panel) } else { None }, 0);
        self.tabs.went(at);
    }

    fn lists_people(&self) -> bool {
        self.crowd_there.to > 0.0 && self.panel.is_none() && self.world.channel(self.talk.channel).is_some_and(|channel| channel.server != Id::NONE)
    }

    fn is_there(&self, place: Place) -> bool {
        match place {
            Place::Friends => true,
            Place::Talk(channel) => self.world.channel(channel).is_some(),
            Place::Panel(panel) => plugins::tabs().iter().any(|(known, _)| *known == panel),
        }
    }

    /// The step to a place that is still there, before this one or after it.
    fn next(&self, back: bool) -> Option<usize> {
        self.tabs.next(back, |place| self.is_there(place))
    }

    fn walk(&mut self, back: bool) {
        if let Some(step) = self.next(back) {
            let place = self.tabs.walk(step);
            self.go(place);
        }
    }

    /// Shows what a tab says it shows.
    fn go(&mut self, place: Option<Place>) {
        match place.filter(|place| self.is_there(*place)).unwrap_or(Place::Friends) {
            Place::Friends => self.open_friends(),
            Place::Talk(channel) => self.open(channel),
            Place::Panel(panel) => {
                self.put_away();
                (self.talk, self.rolled) = Default::default();
                self.side.channel = Id::NONE;
                self.arrive(Place::Panel(panel));
            }
        }
    }

    fn close_tab(&mut self, win: Win, at: usize) {
        let was_seen = at == self.tabs.now();
        if !self.tabs.close(at) {
            return self.leave_window(win);
        }
        if was_seen {
            self.go(self.tabs.place());
        }
    }

    fn new_tab(&mut self, win: Win) {
        let open = self.tabs.places();
        let closed: Vec<(u32, String)> = plugins::tabs().into_iter().filter(|(panel, _)| !open.contains(&Some(Place::Panel(*panel)))).collect();
        let mut place = Place::Friends;
        if !closed.is_empty() {
            let items = [Item::new(1, "Conversation"), Item::line()].into_iter().chain(closed.iter().enumerate().map(|(i, (_, title))| Item::new(2 + i as u32, title.as_str())));
            match popup::show(win, kit::window::pointer(), items.collect()) {
                Some(1) => {}
                Some(picked) => place = Place::Panel(closed[picked as usize - 2].0),
                None => return,
            }
        }
        self.tabs.open(place, true);
        self.go(Some(place));
        if place == Place::Friends {
            self.over.show(Cover::Find { input: Input::default(), chosen: 0 });
        }
    }

    /// What the tabs are called.
    fn tab_names(&self) -> Vec<(String, &'static str)> {
        let name = |place: Option<Place>| match place {
            Some(Place::Talk(id)) => match self.world.channel(id) {
                Some(channel) => (self.world.title(channel), match channel.kind {
                    Kind::Direct => "\u{E77B}",
                    Kind::Crowd => "\u{E716}",
                    _ => "#",
                }),
                None => ("Gone".into(), "#"),
            },
            Some(Place::Panel(panel)) => (plugins::title(panel), "\u{EA86}"),
            Some(Place::Friends) | None => ("Friends".into(), "\u{E716}"),
        };
        self.tabs.places().into_iter().map(name).collect()
    }

    /// Lets the air move as long as somebody can see it.
    fn stir(&self, win: Win) {
        if self.scene.moves() && self.app.is_none() {
            win.timer(AIR, BEAT, 10);
        }
    }

    /// Tells the plugins how things are.
    fn tell_plugins(&self) {
        if self.post.is_some() {
            plugins::tell(Facts { is_online: self.side.is_online && self.door.is_none(), me: self.world.me.0, channel: self.talk.channel.0, call: self.phone.there().0 });
        }
    }

    fn wish(&mut self, win: Win, wish: Wish) {
        match wish {
            Wish::Look => {}
            Wish::Tab { panel, is_shown } => {
                let place = Place::Panel(panel);
                match self.tabs.places().iter().position(|open| *open == Some(place)) {
                    Some(at) if is_shown => _ = self.tabs.choose(at),
                    Some(_) => return,
                    None => self.tabs.open(place, is_shown),
                }
                if is_shown {
                    self.go(Some(place));
                }
            }
            Wish::TabGone(panel) => {
                if self.tabs.forget(Place::Panel(panel)) {
                    self.go(self.tabs.place());
                }
            }
            Wish::Window(panel) => (self.sheet, self.focus) = (Some(Sheet::new(What::Plugin(panel))), 0),
            Wish::WindowGone(panel) => self.sheet.iter_mut().filter(|sheet| sheet.what == What::Plugin(panel)).for_each(Sheet::leave),
            Wish::Join(channel) => self.call(win, Id(channel)),
            Wish::HangUp => self.click(win, Hot::HangUp),
            Wish::Mute(on) if on != self.phone.is_muted() => self.phone.mute(self.live.as_deref()),
            Wish::Deafen(on) if on != self.phone.is_deaf() => self.phone.deafen(self.live.as_deref()),
            Wish::Mute(_) | Wish::Deafen(_) => {}
            Wish::Open(channel) => self.open(Id(channel)),
        }
    }

    /// Something on a panel was clicked.
    fn piece(&mut self, win: Win, piece: u32) {
        self.focus = 0;
        if piece > plugins::OWN {
            if plugins::click(piece) {
                self.focus = piece;
            }
            return;
        }
        if let Some(book) = self.book.as_ref().filter(|book| book.has(piece)) {
            if book.is_field(piece) {
                self.focus = piece;
            } else if let Some(deed) = book.deed(piece) {
                self.do_deed(win, deed);
            }
            return;
        }
        match piece {
            choice::MOVES => {
                native::set_moves(!native::moves());
                self.scene.set_moving(native::moves());
                self.stir(win);
            }
            choice::NOTICES => native::set_notify(!native::may_notify()),
            choice::STAYS => native::set_stays(!native::stays()),
            choice::TYPING => native::set_tells_typing(!native::tells_typing()),
            choice::HIDDEN => {
                native::set_hidden(!native::is_hidden());
                native::hide_from_screens(win);
            }
            choice::MUSIC => self.phone.set_open(),
            choice::MICROPHONE => self.phone.choose(win, true),
            choice::SPEAKERS => self.phone.choose(win, false),
            choice::RELOAD => {
                plugins::again();
                self.say(win, "The plugins were loaded again.");
            }
            choice::FOLDER => {
                let folder = plugins::folder();
                let _ = std::fs::create_dir_all(&folder);
                native::open_folder(&folder);
            }
            choice::UNDERSTOOD => {
                native::set_warned();
                self.sheet.iter_mut().for_each(Sheet::leave);
            }
            _ if piece >= choice::PLUGINS => plugins::choose(piece - choice::PLUGINS),
            _ => {}
        }
    }

    fn appear(&mut self, presence: Presence) {
        native::set_presence(presence);
        self.live.iter().for_each(|live| live.appear());
    }

    /// Opens a page about something, and asks Discord for what it needs.
    fn turn(&mut self, page: Page) {
        let book = Book::new(page, &self.world);
        self.focus = book.first_field();
        if book.is_waiting() {
            self.hand.iter().for_each(|hand| hand.look(book.page.clone()));
        }
        self.book = Some(book);
        match &mut self.sheet {
            Some(sheet) if sheet.what == What::Book && sheet.is_open() => sheet.turn(),
            _ => self.sheet = Some(Sheet::new(What::Book)),
        }
    }

    fn close_sheet(&mut self) {
        self.focus = 0;
        self.sheet.iter_mut().for_each(Sheet::leave);
    }

    fn do_deed(&mut self, win: Win, deed: Deed) {
        let Some(book) = &self.book else { return };
        match deed {
            Deed::Turn(page) => self.turn(page),
            Deed::Ask(asked) => self.hand.iter().for_each(|hand| hand.act(book.page.clone(), asked.clone())),
            Deed::Open(channel) => {
                self.close_sheet();
                self.open(channel);
            }
            Deed::Meet(who) => {
                self.close_sheet();
                self.meet(who);
            }
            Deed::Copy(text) => {
                kit::input::copy(&text);
                self.say(win, "Copied.");
            }
            Deed::Appear(presence) => {
                self.appear(presence);
                self.book.iter_mut().for_each(|book| book.write(&self.world));
            }
            Deed::Say => {
                self.side.words = book.written().into_iter().next().unwrap_or_default();
                native::set_words(&self.side.words);
                self.live.iter().for_each(|live| live.appear());
                self.close_sheet();
            }
        }
    }

    /// Discord did what a page asked for, or not.
    fn acted(&mut self, win: Win, page: Page, then: Then, answer: Result<serde_json::Value, String>) {
        let is_seen = self.sheet.as_ref().is_some_and(|sheet| sheet.what == What::Book && sheet.is_open()) && self.book.as_ref().is_some_and(|book| book.page == page);
        match (answer, then) {
            (Err(problem), _) => self.say(win, problem),
            (Ok(answer), Then::Invite) => {
                kit::input::copy(&format!("https://discord.gg/{}", answer["code"].as_str().unwrap_or_default()));
                self.say(win, "The invitation is copied. It works for a week.");
            }
            (Ok(_), _) if !is_seen => {}
            (Ok(_), Then::Again) => self.hand.iter().for_each(|hand| hand.look(page.clone())),
            (Ok(_), Then::Leave) => self.close_sheet(),
            (Ok(_), Then::Turn(page)) => self.turn(page),
        }
    }

    /// The field of a panel that is written into.
    fn into_field(&mut self, write: impl FnOnce(&mut Input)) {
        match self.book.as_mut().filter(|_| self.focus < plugins::OWN) {
            Some(book) => _ = book.field(self.focus).map(write),
            None => plugins::write(self.focus, write),
        }
    }

    /// People who can be called by name in the open conversation.
    fn near(&self) -> Vec<(Id, String)> {
        let Some(channel) = self.world.channel(self.talk.channel) else { return Vec::new() };
        let writers = self.world.talks.get(&channel.id).into_iter().flat_map(|talk| talk.messages.iter().rev()).map(|message| message.from);
        let listed = self.world.crowd.lines.iter().filter(|_| self.world.crowd.server == channel.server).filter_map(|line| if let Line::One { who, .. } = line { Some(*who) } else { None });
        let mut known = std::collections::HashSet::from([Id::NONE]);
        channel.people.iter().copied().chain(writers).chain(listed).filter(|who| known.insert(*who)).filter_map(|who| Some((who, self.world.people.get(&who)?.name.clone()))).collect()
    }

    fn guess(&mut self) {
        let people = if self.write.input.text().contains('@') { self.near() } else { Vec::new() };
        let server = self.world.channel(self.talk.channel).map_or(Id::NONE, |channel| channel.server);
        self.write.guess(&people, self.world.server(server).map_or(&[], |server| &server.letters));
    }

    fn choose_emoji(&mut self, whose: For, x: f32, y: f32) {
        let server = self.world.channel(self.talk.channel).map_or(Id::NONE, |channel| channel.server);
        let own = self.world.server(server).map(|server| server.letters.iter().filter(|letter| !letter.moves).take(40).cloned().collect()).unwrap_or_default();
        self.over.show(Cover::Emoji { whose, x, y, own });
    }

    /// Tells Discord which small news are wanted: only those of what is seen.
    fn follow(&self) {
        let server = self.world.channel(self.talk.channel).map_or(Id::NONE, |channel| channel.server);
        let listed = if self.crowd_there.to > 0.0 { self.talk.channel } else { Id::NONE };
        self.live.iter().for_each(|live| live.follow(server, listed, self.crowd.part));
    }

    /// Opens the conversation with somebody, and asks Discord for one if there is none yet.
    fn meet(&mut self, who: Id) {
        match (self.world.direct(who), &self.hand) {
            (Some(chat), _) => self.open(chat),
            (None, Some(hand)) if who != self.world.me => hand.meet(who),
            _ => {}
        }
    }

    /// Asks what the person beside the conversation tells about themselves, once.
    fn look_beside(&mut self) {
        let who = self.world.channel(self.talk.channel).and_then(beside::whose).filter(|who| !self.world.profiles.contains_key(who));
        if let (Some(who), Some(hand), true) = (who, &self.hand, self.beside.to > 0.0) {
            self.world.profiles.insert(who, Default::default());
            hand.profile(who);
        }
    }

    pub fn open(&mut self, channel: Id) {
        let Some(found) = self.world.channel(channel) else { return };
        if !found.is_talk() {
            return;
        }
        let server = found.server;
        let old = self.put_away();
        self.write.set(&self.drafts.remove(&channel).unwrap_or_default());
        if self.talk.channel == channel {
            self.write.add(old.files);
        }
        self.last.insert(server, channel);
        let way = {
            let list = self.side.list(&self.world);
            let place = |id: Id| list.iter().position(|channel| channel.id == id);
            if place(channel) < place(self.talk.channel) { -1.0 } else { 1.0 }
        };
        self.side.open(server, channel, way);
        self.talk.open(&self.world, channel, way);
        self.world.look_at(channel);
        self.arrive(Place::Talk(channel));
        self.look_beside();
        if let Some(live) = &self.live {
            let listed = if self.crowd_there.to > 0.0 { channel } else { Id::NONE };
            live.follow(server, listed, 0);
        }
        if !self.world.is_loaded(channel) {
            self.load(Id::NONE);
        }
        self.read();
    }

    fn load(&mut self, before: Id) {
        if let (Some(hand), false) = (&self.hand, self.talk.is_loading) {
            self.talk.is_loading = true;
            hand.history(self.talk.channel, before);
        }
    }

    /// What is seen is read.
    fn read(&mut self) {
        if !self.is_active || !self.talk.is_at_end() || self.door.is_some() {
            return;
        }
        let channel = self.talk.channel;
        if let (Some(last), Some(hand)) = (self.world.mark_read(channel), &self.hand) {
            hand.read(channel, last);
        }
    }

    fn told(&mut self, win: Win, told: Told) {
        match told {
            Told::Door(step) => self.step(win, step),
            Told::Online(on) => {
                self.side.is_online = on;
                self.side.was_online |= on;
            }
            Told::Out { is_key_good } => {
                native::set_refused(true);
                self.sign_out(win, is_key_good);
                self.knock.store(true, Relaxed);
                self.door = Some(Door::Refused);
            }
            Told::News(news) => self.news(win, news),
            Told::History { channel, before, messages } => {
                if channel == self.talk.channel {
                    self.talk.is_loading = false;
                }
                match messages {
                    Ok(messages) => {
                        let is_whole = messages.len() < crate::ask::PAGE;
                        self.world.older(channel, messages, is_whole);
                        self.talk.stale(None);
                    }
                    Err(problem) => {
                        // Asking again at once would only fail again.
                        self.world.older(channel, Vec::new(), before != Id::NONE || !problem.contains("reached"));
                        self.say(win, problem);
                    }
                }
                self.read();
            }
            Told::Sent { channel, token, message } => {
                self.talk.sending.remove(&token);
                match message {
                    Ok(message) => {
                        self.waiting.remove(&token);
                        self.world.take(News::Message(*message));
                    }
                    Err(problem) => {
                        let talk = self.world.talks.get_mut(&channel);
                        if let Some(own) = talk.and_then(|talk| talk.messages.iter_mut().find(|m| m.token == token)) {
                            own.state = State::Stuck;
                        }
                        self.say(win, problem);
                    }
                }
                self.talk.stale(None);
            }
            Told::Call(number, news) => {
                if let Some(word) = self.phone.news(&mut self.world, number, news, self.live.as_deref()) {
                    self.say(win, word);
                }
            }
            Told::Entrance(entrance, session) => {
                if let Some(post) = &self.post {
                    self.phone.enter(&self.world, entrance, session, post);
                }
            }
            Told::Plugin(wish) => self.wish(win, wish),
            Told::Papers(page, papers) => {
                if let Some(book) = self.book.as_mut().filter(|book| book.page == page) {
                    book.take(papers, &self.world);
                    if self.focus == 0 {
                        self.focus = book.first_field();
                    }
                }
            }
            Told::Acted(page, then, answer) => self.acted(win, page, then, answer),
            Told::Moved(channel) => self.phone.moved(&self.world, channel),
            Told::Met(chat) => self.open(chat),
            Told::Sending { token, part } => _ = self.talk.sending.insert(token, part),
            Told::Problem(problem) => self.say(win, problem),
            Told::Fresh(version) => {
                self.say(win, format!("Kcord {version} is there. Click here to have it now."));
                win.timer(CALM, 30_000, 500);
                self.fresh = Some(version);
            }
            Told::Picture(want, picture) => {
                if let Some(pictures) = &mut self.pictures {
                    pictures.put(want, picture);
                }
            }
            Told::Saved(path) => self.has_saved(win, path),
            Told::App(said) => self.app_told(win, said),
        }
    }

    fn has_saved(&mut self, win: Win, path: PathBuf) {
        self.say(win, format!("{} is in your downloads.", path.file_name().unwrap_or_default().to_string_lossy()));
        self.saved = Some(path);
    }

    fn step(&mut self, win: Win, step: Step) {
        if let Some(app) = &mut self.app {
            return match step {
                Step::Shown => app.shown(),
                Step::Failed(_) => app.lost(),
                _ => {}
            };
        }
        self.door = Some(match step {
            Step::Code(code) => Door::Code(code),
            Step::Seen(name) => Door::Seen(name),
            Step::Again if self.codes < CODES => {
                self.codes += 1;
                return self.ask_in(win);
            }
            Step::Again => Door::Old,
            Step::Failed(why) => {
                self.page = None;
                Door::Failed(why.into())
            }
            Step::Human => return self.open_page(win, "Discord wants to see that you are human. Please sign in here, on its own page."),
            Step::Shown => match self.door.take() {
                Some(Door::Page { line, .. }) => Door::Page { line, is_there: true },
                door => return self.door = door,
            },
            Step::In(key) => {
                if !key.keep() {
                    self.say(win, "Windows couldn't keep the key, so you will have to sign in again next time.");
                }
                return self.enter(key);
            }
        });
    }

    fn news(&mut self, win: Win, news: News) {
        match news {
            News::World(world) => {
                self.world.take(News::World(world));
                self.side.words = native::words();
                self.live.iter().for_each(|live| self.phone.again(live));
                self.asked.clear();
                if let (Some(key), Some(post)) = (&self.key, &self.post) {
                    self.hand = Some(Hand::new(key.clone(), self.world.me, post.clone()));
                }
                if self.door.take().is_some() {
                    self.arrival = Spring { x: 0.0, v: 0.0, to: 1.0 };
                    self.side.arrive();
                }
                let open = Some(self.talk.channel).filter(|id| self.world.channel(*id).is_some());
                let first = open.or_else(|| self.side.list(&self.world).first().map(|channel| channel.id));
                self.talk = Talking::default();
                match first {
                    Some(channel) => self.open(channel),
                    None => self.open_server(self.world.servers.first().map_or(Id::NONE, |server| server.id)),
                }
                let brought = std::mem::take(&mut self.brought);
                self.write.add(brought);
                // What came with the beginning is large and not needed any more.
                win.post(NEWS, 1, 0);
            }
            News::Message(message) => {
                let (channel, is_mine) = (message.channel, message.from == self.world.me);
                let count = self.world.talks.get(&channel).map_or(0, |talk| talk.messages.len());
                let note = (!is_mine).then(|| (self.world.channel(channel).map(|c| (c.server, c.kind)), talk::in_short(&self.world, &message), message.name.clone(), message.calls_me));
                self.world.take(News::Message(message));
                if channel == self.talk.channel {
                    if self.world.talks.get(&channel).is_some_and(|talk| talk.messages.len() != count) {
                        self.talk.arrived();
                    } else {
                        self.talk.stale(None);
                    }
                    self.read();
                }
                let is_seen = self.is_active && channel == self.talk.channel;
                if let Some((Some((server, kind)), text, name, calls_me)) = note.filter(|_| !is_seen) {
                    let is_quiet = self.world.quiet.contains(&channel) || self.world.quiet.contains(&server);
                    if (calls_me || matches!(kind, Kind::Direct | Kind::Crowd)) && !is_quiet {
                        let place = self.world.server(server).map(|server| server.name.clone());
                        self.called = Some(channel);
                        native::notify(&place.map_or(name.clone(), |place| format!("{name} in {place}")), &text);
                    }
                }
            }
            News::Changed(message) => {
                let id = message.id;
                self.world.take(News::Changed(message));
                self.talk.stale(Some(id));
            }
            News::Marked { message, ref mark, by_me, more, .. } => {
                if more && !by_me {
                    self.talk.pop(message, mark);
                }
                self.world.take(news);
                self.talk.stale(Some(message));
            }
            News::Gone(..) => {
                self.world.take(news);
                self.talk.stale(None);
            }
            News::Typing(channel, ..) => {
                self.world.take(news);
                if channel == self.talk.channel {
                    win.timer(WAVES, 33, 0);
                }
            }
            News::Guest(who, ref guest) => {
                self.phone.met(&self.world, who, guest);
                self.world.take(news);
                self.ask_names();
            }
            News::Ring(..) => {
                self.world.take(news);
                if self.phone.listen(&self.world) && !self.is_active {
                    self.called = self.world.caller();
                    native::notify(&self.phone.caller(&self.world), "is calling");
                }
            }
            _ => self.world.take(news),
        }
    }

    fn message(&self, i: usize) -> Option<&Message> {
        self.world.talks.get(&self.talk.channel)?.messages.get(i)
    }

    fn send(&mut self, win: Win) {
        if self.write.is_empty() || self.hand.is_none() {
            return;
        }
        let channel = self.talk.channel;
        let text = crate::veil::plain_words(self.write.spoken().trim());
        let write = std::mem::take(&mut self.write);
        if let (About::Change(id), Some(hand)) = (&write.about, &self.hand) {
            hand.edit(channel, *id, &text);
            if let Some(message) = self.world.message_mut(channel, *id) {
                message.text = text;
            }
            return self.talk.stale(Some(*id));
        }
        const LONGEST: usize = 2000;
        if text.chars().count() > LONGEST {
            self.write = write;
            return self.say(win, format!("A message can have {LONGEST} letters. This one has {}.", self.write.input.text().chars().count()));
        }
        let token = Id::at(now()).0 | self.waiting.len() as u64;
        let answers = if let About::Answer(id, _) = write.about { id } else { Id::NONE };
        let letter = Letter { channel, text: text.clone(), answers, files: write.files, token };
        let me = self.world.people.get(&self.world.me).cloned().unwrap_or_default();
        let known = self.message_of(answers).map(|message| (message.name.clone(), message.text.clone()));
        let message = Message { channel, from: self.world.me, name: me.name, picture: me.picture, text, answers: known, files: letter.files.iter().map(|path| native::attached(path)).collect(), state: State::Leaving, token, ..Default::default() };
        self.world.talks.entry(channel).or_default().messages.push_back(message);
        self.talk.arrived();
        self.talk.to_end();
        self.said_typing = 0;
        self.leave(letter);
    }

    fn leave(&mut self, letter: Letter) {
        if let Some(hand) = &self.hand {
            self.waiting.insert(letter.token, letter.clone());
            hand.send(letter);
        }
    }

    fn message_of(&self, id: Id) -> Option<&Message> {
        self.world.talks.get(&self.talk.channel)?.messages.iter().find(|message| message.id == id && id != Id::NONE)
    }

    fn wrote(&mut self) {
        if !native::tells_typing() {
            return;
        }
        let (now, channel) = (now(), self.talk.channel);
        if let (Some(hand), false) = (&self.hand, self.write.input.is_empty() || now < self.said_typing + TYPING || matches!(self.write.about, About::Change(_))) {
            self.said_typing = now;
            hand.typing(channel);
        }
    }

    fn mark(&mut self, id: Id, mark: Mark, on: bool) {
        let channel = self.talk.channel;
        if let (Some(message), Some(hand)) = (self.world.message_mut(channel, id), &self.hand) {
            hand.mark(channel, id, &mark, on);
            if on {
                self.talk.pop(id, &mark);
            }
            message.mark(mark, true, on);
            self.talk.stale(Some(id));
        }
    }

    fn change(&mut self, i: usize) {
        if let Some((id, text)) = self.message(i).filter(|m| m.from == self.world.me && m.state == State::There && !m.is_note).map(|m| (m.id, m.text.clone())) {
            self.write = Write::default();
            self.write.about = About::Change(id);
            self.write.set(&text);
        }
    }

    fn more(&mut self, win: Win, i: usize) {
        const ANSWER: u32 = 1;
        const REACT: u32 = 2;
        const COPY: u32 = 3;
        const CHANGE: u32 = 4;
        const DELETE: u32 = 5;
        const PIN: u32 = 6;
        const WHO: u32 = 7;
        let Some(message) = self.message(i).filter(|message| message.state == State::There).cloned() else { return };
        let is_mine = message.from == self.world.me;
        let may_tidy = is_mine || self.world.channel(self.talk.channel).is_some_and(|channel| channel.server != Id::NONE && self.world.may(channel, right::TIDY));
        let mut items = vec![Item::new(ANSWER, "Answer").glyph("\u{E97A}"), Item::new(REACT, "React").glyph("\u{E76E}")];
        if !message.text.is_empty() {
            items.push(Item::new(COPY, "Copy text").glyph("\u{E8C8}"));
        }
        let may_pin = self.world.channel(self.talk.channel).is_some_and(|channel| channel.server == Id::NONE || self.world.may(channel, right::PIN) || self.world.may(channel, right::TIDY));
        if may_pin && !message.is_note {
            items.push(Item::new(PIN, "Pin").glyph("\u{E718}"));
        }
        if !is_mine {
            items.push(Item::new(WHO, format!("About {}", message.name)).glyph("\u{E77B}"));
        }
        if is_mine && !message.is_note {
            items.push(Item::new(CHANGE, "Change").glyph("\u{E70F}"));
        }
        if may_tidy {
            items.extend([Item::line(), Item::new(DELETE, "Delete for everybody").glyph("\u{E74D}")]);
        }
        match popup::show(win, kit::window::pointer(), items) {
            Some(ANSWER) => self.write.about = About::Answer(message.id, message.name),
            Some(REACT) => self.choose_emoji(For::Message(message.id), self.mouse.0, self.mouse.1),
            Some(COPY) => kit::input::copy(&message.text),
            Some(CHANGE) => self.change(i),
            Some(PIN) => {
                self.hand.iter().for_each(|hand| hand.pin(message.channel, message.id));
                self.say(win, "Pinned.");
            }
            Some(WHO) => self.turn(Page::Person(self.side.server, message.from)),
            Some(DELETE) => {
                if let Some(hand) = &self.hand {
                    hand.delete(message.channel, message.id);
                    self.world.take(News::Gone(message.channel, message.id));
                    self.talk.stale(None);
                }
            }
            _ => {}
        }
    }

    fn me_menu(&mut self, win: Win) {
        const SETTINGS: u32 = 1;
        const STATUS: u32 = 2;
        const OUT: u32 = 3;
        const QUIT: u32 = 4;
        const RENEW: u32 = 5;
        const PLUGINS: u32 = 10;
        let news = self.fresh.iter().flat_map(|version| [Item::new(RENEW, format!("Update to {version}")).glyph("\u{E896}"), Item::line()]);
        let mut items: Vec<_> = news.collect();
        items.extend([Item::new(SETTINGS, "Settings").glyph("\u{E713}"), Item::new(STATUS, "How others see you\u{2026}").glyph("\u{E77B}"), Item::line()]);
        items.extend(plugins::menu().into_iter().enumerate().map(|(i, label)| Item::new(PLUGINS + i as u32, label).glyph("\u{EA86}")));
        items.extend([Item::line(), Item::new(OUT, "Sign out"), Item::new(QUIT, "Quit")]);
        popup::tidy(&mut items);
        match popup::show(win, kit::window::pointer(), items) {
            Some(SETTINGS) => self.sheet = Some(Sheet::new(What::Settings)),
            Some(STATUS) => self.turn(Page::Status),
            Some(OUT) => self.sign_out(win, true),
            Some(QUIT) => self.close(),
            Some(RENEW) => renew::now(),
            Some(picked) => plugins::pick((picked - PLUGINS) as usize),
            None => {}
        }
    }

    fn channel_menu(&mut self, win: Win, id: Id) {
        const READ: u32 = 1;
        const QUIET: u32 = 2;
        const PINS: u32 = 3;
        const THREADS: u32 = 4;
        const PEOPLE: u32 = 5;
        const WHO: u32 = 6;
        const AWAY: u32 = 7;
        const INVITE: u32 = 8;
        const TAB: u32 = 9;
        let Some(channel) = self.world.channel(id).cloned() else { return };
        let (is_quiet, is_crowd) = (self.world.quiet.contains(&id), channel.kind == Kind::Crowd);
        let mut items = Vec::new();
        if channel.is_talk() {
            items.extend([Item::new(READ, "Mark as read").glyph("\u{E73E}"), Item::new(TAB, "Open in a new tab").glyph("\u{E7C4}"), Item::new(PINS, "Pinned messages").glyph("\u{E718}")]);
        }
        items.push(Item::new(QUIET, "Mute").mark(popup::Mark::Tick, is_quiet));
        if channel.server != Id::NONE {
            if matches!(channel.kind, Kind::Text | Kind::News) {
                items.push(Item::new(THREADS, "Threads").glyph("\u{E8F2}"));
            }
            if self.world.may(&channel, right::INVITE) {
                items.push(Item::new(INVITE, "Copy an invitation").glyph("\u{E71B}"));
            }
        } else {
            items.push(Item::new(PEOPLE, if is_crowd { "People" } else { "Add friends" }).glyph("\u{E8FA}"));
            if !is_crowd {
                items.push(Item::new(WHO, "About them").glyph("\u{E77B}"));
            }
            items.extend([Item::line(), Item::new(AWAY, if is_crowd { "Leave" } else { "Close" }).glyph("\u{E711}")]);
        }
        match popup::show(win, kit::window::pointer(), items) {
            Some(READ) => {
                if let (Some(last), Some(hand)) = (self.world.mark_read(id), &self.hand) {
                    hand.read(id, last);
                }
            }
            Some(QUIET) => {
                self.world.take(News::Quiet(id, !is_quiet));
                self.hand.iter().for_each(|hand| hand.quiet(channel.server, id, !is_quiet));
            }
            Some(TAB) => self.tabs.open(Place::Talk(id), false),
            Some(PINS) => self.turn(Page::Pins(id)),
            Some(THREADS) => self.turn(Page::Threads(id)),
            Some(PEOPLE) => self.turn(Page::People(id)),
            Some(WHO) => channel.people.first().into_iter().for_each(|who| self.turn(Page::Person(Id::NONE, *who))),
            Some(AWAY) => self.hand.iter().for_each(|hand| hand.close(id)),
            Some(INVITE) => self.hand.iter().for_each(|hand| hand.act(Page::Server(channel.server), crate::book::invite(id))),
            _ => {}
        }
    }

    fn server_menu(&mut self, win: Win, id: Id) {
        const READ: u32 = 1;
        const QUIET: u32 = 2;
        const MORE: u32 = 3;
        let Some(server) = self.world.server(id) else { return };
        let is_quiet = self.world.quiet.contains(&id);
        let items = vec![Item::new(READ, "Mark as read").glyph("\u{E73E}"), Item::new(QUIET, "Mute").mark(popup::Mark::Tick, is_quiet), Item::line(), Item::new(MORE, "About this server").glyph("\u{E713}")];
        match popup::show(win, kit::window::pointer(), items) {
            Some(READ) => {
                let channels: Vec<Id> = server.channels.iter().filter(|channel| channel.is_talk()).map(|channel| channel.id).collect();
                for channel in channels {
                    let is_new = self.world.channel(channel).is_some_and(|channel| self.world.unread(channel).0 || self.world.unread(channel).1 > 0);
                    if let (true, Some(last), Some(hand)) = (is_new, self.world.mark_read(channel), &self.hand) {
                        hand.read(channel, last);
                    }
                }
            }
            Some(QUIET) => {
                self.world.take(News::Quiet(id, !is_quiet));
                self.hand.iter().for_each(|hand| hand.quiet(id, Id::NONE, !is_quiet));
            }
            Some(MORE) => self.turn(Page::Server(id)),
            _ => {}
        }
    }

    fn guest_menu(&mut self, win: Win, who: Id) {
        const TALK: u32 = 1;
        const WHO: u32 = 2;
        if who == self.world.me {
            return self.phone.choose(win, true);
        }
        let items = vec![Item::new(TALK, "Write to them").glyph("\u{E8BD}"), Item::new(WHO, "About them").glyph("\u{E77B}"), self.phone.loudness(who)];
        match popup::show(win, kit::window::pointer(), items) {
            Some(TALK) => self.meet(who),
            Some(WHO) => self.turn(Page::Person(self.side.server, who)),
            Some(picked) => self.phone.set_loudness(who, picked),
            None => {}
        }
    }

    fn click(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Minimise => _ = unsafe { ShowWindow(win.hwnd, SW_MINIMIZE) },
            Hot::Maximise => _ = unsafe { ShowWindow(win.hwnd, if self.maximised { SW_RESTORE } else { SW_MAXIMIZE }) },
            Hot::Close => self.leave_window(win),
            Hot::Back => self.walk(true),
            Hot::Forth => self.walk(false),
            Hot::Chats => self.open_server(Id::NONE),
            Hot::Friends => self.open_friends(),
            Hot::Which(which) => self.friends.show(which),
            Hot::AddFriend => self.turn(Page::Friend),
            Hot::JoinServer => self.turn(Page::Join),
            Hot::Accept(who) => self.hand.iter().for_each(|hand| hand.answer(who, true)),
            Hot::Refuse(who) => self.hand.iter().for_each(|hand| hand.answer(who, false)),
            Hot::Person(who) => self.turn(Page::Person(self.side.server, who)),
            Hot::Pins => self.turn(Page::Pins(self.talk.channel)),
            Hot::Hint(at) => self.write.choose(at),
            Hot::Above => {
                if let Some(page) = self.book.as_ref().and_then(|book| book.page.above()) {
                    self.turn(page);
                }
            }
            Hot::Meet(who) => self.meet(who),
            Hot::Folder(id) => self.side.toggle(id),
            Hot::Beside if self.world.channel(self.talk.channel).is_some_and(|channel| channel.server != Id::NONE) => {
                self.crowd_there.to = 1.0 - self.crowd_there.to;
                native::set_shows_people(self.crowd_there.to > 0.0);
                self.follow();
            }
            Hot::Beside => {
                self.beside.to = 1.0 - self.beside.to;
                native::set_shows_profile(self.beside.to > 0.0);
                self.look_beside();
            }
            Hot::Server(id) => self.open_server(id),
            Hot::Channel(id) => {
                if self.world.channel(id).is_some_and(|channel| channel.kind == Kind::Voice) {
                    return self.call(win, id);
                }
                self.open(id);
            }
            Hot::Call(id) => self.call(win, id),
            Hot::HangUp => {
                self.live.iter().for_each(|live| self.phone.hang_up(live));
                self.world.speaking.clear();
            }
            Hot::Decline(id) => {
                self.hand.iter().for_each(|hand| hand.decline(id));
                self.world.take(News::Ring(id, Vec::new()));
                self.phone.listen(&self.world);
            }
            Hot::Mute => self.phone.mute(self.live.as_deref()),
            Hot::Deaf => self.phone.deafen(self.live.as_deref()),
            Hot::Guest(who) => self.guest_menu(win, who),
            Hot::Secret => self.say(win, self.phone.secret()),
            Hot::Tab(at) => {
                let place = self.tabs.choose(at);
                self.go(place);
            }
            Hot::Untab(at) => self.close_tab(win, at),
            Hot::NewTab => self.new_tab(win),
            Hot::Piece(piece) => self.piece(win, piece),
            Hot::Look(look) => {
                native::set_look(look);
                self.scene.choose(look);
                self.stir(win);
                // Letters are kept in their colours.
                self.talk.stale(None);
            }
            Hot::CloseSheet => {
                self.focus = 0;
                self.sheet.iter_mut().for_each(Sheet::leave);
            }
            Hot::Nothing => self.focus = 0,
            Hot::Find => self.over.show(Cover::Find { input: Input::default(), chosen: 0 }),
            Hot::Me => self.me_menu(win),
            Hot::Row(_) | Hot::Write => {}
            Hot::React(i) => {
                if let Some(id) = self.message(i).map(|message| message.id) {
                    self.choose_emoji(For::Message(id), self.mouse.0 + 60.0, self.mouse.1 - 14.0);
                }
            }
            Hot::Answer(i) => {
                if let Some(message) = self.message(i) {
                    self.write.about = About::Answer(message.id, message.name.clone());
                }
            }
            Hot::More(i) => self.more(win, i),
            Hot::Mark(i, at) => {
                if let Some((id, mark)) = self.message(i).and_then(|message| Some((message.id, message.marks.get(at)?.clone()))) {
                    let on = !mark.is_mine;
                    self.mark(id, mark, on);
                }
            }
            Hot::Goal(Goal::Address(address)) => native::open_link(&address),
            Hot::Goal(Goal::Channel(id)) => self.open(id),
            Hot::Goal(Goal::Person(id)) => self.world.direct(id).into_iter().for_each(|chat| self.open(chat)),
            Hot::Uncover(i) => {
                if let Some(id) = self.message(i).map(|message| message.id) {
                    self.talk.uncover(id);
                }
            }
            Hot::File(usize::MAX, _) => {
                if let Cover::Picture { file, .. } = &self.over.cover {
                    let (address, name) = (file.address.clone(), file.name.clone());
                    self.save(address, name);
                }
                self.over.leave();
            }
            Hot::File(i, at) => self.show_file(win, i, at),
            Hot::Again(i) => {
                if let Some(letter) = self.message(i).map(|message| message.token).and_then(|token| self.waiting.get(&token).cloned()) {
                    if let Some(message) = self.world.talks.get_mut(&self.talk.channel).and_then(|talk| talk.messages.get_mut(i)) {
                        message.state = State::Leaving;
                    }
                    self.talk.stale(None);
                    self.leave(letter);
                }
            }
            Hot::Newest => self.talk.to_end(),
            Hot::Add => {
                if self.may_attach(win) {
                    let files = native::choose_files(win);
                    self.write.add(files);
                }
            }
            Hot::Smile => self.choose_emoji(For::Text, self.mouse.0 + 20.0, self.mouse.1 - 24.0),
            Hot::Send => self.send(win),
            Hot::Drop(i) => self.write.drop(i),
            Hot::Leave => {
                if matches!(self.write.about, About::Change(_)) {
                    self.write.set("");
                }
                self.write.about = About::Nothing;
            }
            Hot::Emoji(i) => {
                let Cover::Emoji { whose, own, .. } = &self.over.cover else { return };
                let (whose, own) = (*whose, i.checked_sub(EMOJI.len()).and_then(|at| own.get(at)).cloned());
                match (whose, own) {
                    (For::Text, None) => self.write.input.insert(EMOJI[i]),
                    (For::Text, Some(own)) => self.write.own_letter(own.id, &own.name),
                    (For::Message(id), own) => {
                        let mark = own.map_or_else(|| Mark { emoji: EMOJI[i].into(), ..Default::default() }, |own| Mark { emoji: own.name, id: own.id, ..Default::default() });
                        self.mark(id, mark, true);
                    }
                }
                self.over.leave();
            }
            Hot::Found(i) => self.go_to_found(i),
            Hot::Behind => self.over.leave(),
            Hot::Word => match (&self.saved, &self.fresh) {
                (Some(path), _) => kit::show_in_folder(path),
                (None, Some(version)) if self.word.0.contains(version.as_str()) => renew::now(),
                _ => {}
            },
            Hot::Door => {
                self.codes = 0;
                native::set_refused(false);
                self.ask_in(win);
            }
            Hot::App => self.open_app(win),
            Hot::AppMenu => self.app_menu(win),
            Hot::Page => self.open_page(win, "This page is Discord's own. Kcord never sees your password."),
        }
    }

    fn may_attach(&mut self, win: Win) -> bool {
        let may = self.world.channel(self.talk.channel).is_some_and(|channel| self.world.may(channel, right::ATTACH));
        if !may {
            self.say(win, "Files are not allowed here.");
        }
        may
    }

    fn go_to_found(&mut self, i: usize) {
        if let Cover::Find { input, .. } = &self.over.cover {
            let found = cover::found(&self.world, input.text()).get(i).map(|(channel, ..)| channel.id);
            self.over.leave();
            found.into_iter().for_each(|channel| self.open(channel));
        }
    }

    fn save(&self, address: String, name: String) {
        if let Some(hand) = self.hand.as_ref().filter(|_| address.starts_with("http")) {
            hand.save(address, name);
        }
    }

    fn show_file(&mut self, win: Win, i: usize, at: usize) {
        let Some(file) = self.message(i).filter(|m| m.state == State::There).and_then(|m| m.files.get(at)).cloned() else { return };
        if file.is_film {
            return native::open_link(&file.address);
        }
        if file.w == 0 {
            self.say(win, format!("Saving {}", file.name));
            return self.save(file.address, file.name);
        }
        let small = self.hot.iter().find(|(_, hot)| *hot == Hot::File(i, at)).map_or(Rect::around(self.mouse.0, self.mouse.1, 40.0, 40.0), |(area, _)| *area);
        let (w, h) = win.size();
        let side = (w - 80.0).min(h - 110.0).max(100.0);
        let want = talk::large(&file, side);
        self.over.show(Cover::Picture { small, want, file });
    }

    /// Somebody wants to see the window: by starting the program again, or by clicking on a notification.
    fn wake(&mut self, win: Win, files: &str) {
        if !win.visible() {
            win.show(SW_SHOWNORMAL);
        }
        // Before the window is in front, which makes what is waiting old.
        self.away(win, false);
        self.app.iter_mut().for_each(App::follow_latest);
        kit::window::switch_to(win.hwnd);
        self.is_active = true;
        if let Some(channel) = self.called.take().filter(|id| self.world.unread_calls(*id) > 0) {
            self.open(channel);
        }
        self.bring(files.lines().map(PathBuf::from).collect());
    }

    pub fn bring(&mut self, files: Vec<PathBuf>) {
        if self.door.is_some() { self.brought.extend(files) } else { self.write.add(files) }
    }

    /// Nobody sees Discord's app, or somebody does again.
    fn away(&mut self, win: Win, is_away: bool) {
        if self.app.as_mut().is_some_and(|app| app.away(is_away)) {
            self.rest_or_wake(win);
        }
    }

    /// Lets Discord's app rest while a game or another window hides all of this one. Looks again after `soon`.
    fn look_around(&mut self, win: Win, soon: u32) {
        if self.app.is_none() || self.is_active || !win.visible() || win.minimised() {
            return win.stop_timer(SIGHT);
        }
        self.away(win, kit::sight::is_covered(win.hwnd));
        win.timer(SIGHT, soon, soon / 4);
    }

    /// Stays in the background, or ends.
    fn leave_window(&mut self, win: Win) {
        native::keep_size(self.size);
        let may_stay = self.app.as_ref().map_or(self.door.is_none(), App::may_stay);
        if !may_stay || !native::stays() {
            return self.close();
        }
        self.is_active = false;
        self.over = Over::default();
        kit::window::later(move || win.vanish());
    }

    fn close(&mut self) {
        self.phone.put_down();
        plugins::stop_all();
        if let Some(live) = self.live.take() {
            live.end();
        }
        self.knock.store(true, Relaxed);
        (self.page, self.app) = (None, None);
        // The window goes with a movement of its own.
        kit::window::quit();
    }

    fn key(&mut self, win: Win, key: u16) {
        let (ctrl, code) = (key_down(VK_CONTROL), VIRTUAL_KEY(key));
        if let Cover::Find { input, chosen } = &mut self.over.cover {
            match code {
                VK_ESCAPE => self.over.leave(),
                VK_UP => *chosen = chosen.saturating_sub(1),
                VK_DOWN => *chosen += 1,
                VK_RETURN => {
                    let chosen = *chosen;
                    self.go_to_found(chosen);
                }
                _ => {
                    if input.key(key) {
                        *chosen = 0;
                    }
                }
            }
            return;
        }
        if self.focus != 0 && code != VK_ESCAPE {
            if code == VK_RETURN {
                let deed = self.book.as_ref().filter(|_| self.focus < plugins::OWN).and_then(|book| book.usual(self.focus));
                return deed.into_iter().for_each(|deed| self.do_deed(win, deed));
            }
            return self.into_field(|input| _ = input.key(key));
        }
        let tabs = |this: &mut Self, place| this.go(place);
        match code {
            VK_ESCAPE if self.sheet.as_ref().is_some_and(|sheet| sheet.is_open() && sheet.what != What::Welcome) => self.click(win, Hot::CloseSheet),
            _ if self.sheet.as_ref().is_some_and(Sheet::is_open) => {}
            VK_T if ctrl => self.new_tab(win),
            VK_W if ctrl => self.close_tab(win, self.tabs.now()),
            VK_TAB if ctrl => {
                let place = self.tabs.turn(key_down(VK_SHIFT));
                tabs(self, place);
            }
            VIRTUAL_KEY(digit @ 0x31..=0x39) if ctrl => {
                let place = self.tabs.choose(digit as usize - 0x31);
                tabs(self, place);
            }
            VK_ESCAPE if self.over.is_open() => self.over.leave(),
            VK_ESCAPE if !self.write.hints.all.is_empty() => self.write.refuse(),
            VK_ESCAPE if self.write.about != About::Nothing => self.click(win, Hot::Leave),
            VK_ESCAPE => {
                self.talk.to_end();
                self.read();
            }
            VK_K if ctrl => self.click(win, Hot::Find),
            VK_LEFT | VK_RIGHT if key_down(VK_MENU) => self.walk(code == VK_LEFT),
            _ if self.talk.channel == Id::NONE => {}
            VK_UP | VK_DOWN if !self.write.hints.all.is_empty() => {
                let count = self.write.hints.all.len();
                self.write.hints.chosen = (self.write.hints.chosen + if code == VK_UP { count - 1 } else { 1 }) % count;
            }
            VK_RETURN | VK_TAB if !self.write.hints.all.is_empty() => self.write.choose(self.write.hints.chosen),
            VK_RETURN if key_down(VK_SHIFT) => self.write.input.insert("\n"),
            VK_RETURN => self.send(win),
            VK_UP if self.write.input.is_empty() => {
                let own = self.world.talks.get(&self.talk.channel).and_then(|talk| talk.messages.iter().rposition(|m| m.from == self.world.me && !m.is_note));
                own.into_iter().for_each(|i| self.change(i));
            }
            VK_PRIOR | VK_NEXT => {
                let h = win.size().1 - TOP - HEAD - 80.0;
                self.talk.wheel(if code == VK_PRIOR { -h } else { h } * 0.8, h);
            }
            VK_V if ctrl => {
                let files = native::pasted_files();
                if files.is_empty() {
                    self.write.key(key, &mut self.text);
                } else if self.may_attach(win) {
                    self.write.add(files);
                }
            }
            _ => {
                self.write.key(key, &mut self.text);
                self.guess();
            }
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<&Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| hot)
    }

    fn moved(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if self.is_selecting {
            return self.write.click(x, y, true, &mut self.text);
        }
        self.under = self.at(x, y).cloned();
        let row = self.hot.iter().find(|(area, hot)| matches!(hot, Hot::Row(_)) && area.has(x, y));
        let is_action = matches!(self.under, Some(Hot::React(_) | Hot::Answer(_) | Hot::More(_)));
        if !is_action {
            self.talk.under = row.and_then(|(_, hot)| if let Hot::Row(i) = hot { Some(*i) } else { None });
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let mut hot = std::mem::take(&mut self.hot);
        hot.clear();
        let Some(mut pictures) = self.pictures.take() else { return false };
        self.scene.draw(c, w, h);
        let names = self.tab_names();
        let moving = self.held.1.step(dt, if self.held.1.to > 0.0 { 0.12 } else { 0.34 }, if self.held.1.to > 0.0 { 1.0 } else { 0.5 });
        let (is_with_friends, steps) = (self.is_with_friends(), [true, false].map(|back| self.next(back).is_some()));
        let mut b = Brush { c, text: &mut self.text, pictures: &mut pictures, scene: &self.scene, hot: &mut hot, over: self.under.clone(), held: (self.held.0.clone(), self.held.1.x), dt, moving };
        let (mut wants_older, mut turned) = (false, false);
        b.moving |= self.arrival.step(b.dt, 0.5, 1.0);
        if let Some(app) = &self.app {
            b.moving |= self.word.1.step(b.dt, 0.3, 0.85);
            app.draw(&mut b, (&self.word.0, self.word.1.x), self.maximised, w, h);
            let moving = b.moving;
            (self.hot, self.pictures) = (hot, Some(pictures));
            return moving;
        }
        if let Some(door) = &self.door {
            cover::door(&mut b, door, w, h);
        } else {
            let left = self.side.fit(w);
            // The panel reaches out of the window, so that only its upper left corner is round.
            b.c.stroke(Rect::new(RAIL, TOP, w, h), 9.0, 1.0, edge());
            b.c.fill(Rect::new(RAIL + 1.0, TOP + HEAD - 1.0, w - RAIL, 1.0), 0.0, edge());
            self.side.draw(&mut b, &self.world, &mut self.phone, h);
            let whole = Rect::new(left, TOP, w - left, h - TOP);
            let channel = self.world.channel(self.talk.channel);
            let who = channel.and_then(beside::whose).filter(|_| whole.w > TALK + beside::WIDE);
            b.moving |= self.beside.step(b.dt, 0.34, 1.0);
            let has_people = channel.is_some_and(|channel| channel.server != Id::NONE) && self.panel.is_none() && whole.w > TALK + WIDE;
            b.moving |= self.crowd_there.step(b.dt, 0.34, 1.0);
            let area = match (who.is_some() && self.beside.to > 0.0, has_people) {
                (true, _) => Rect { w: whole.w - beside::WIDE - 9.0, ..whole },
                (_, true) if self.crowd_there.to > 0.0 => Rect { w: whole.w - WIDE, ..whole },
                _ => whole,
            };
            if let Some(panel) = self.panel {
                let (focus, knobs) = (self.focus, &mut self.knobs);
                let below = Rect::new(whole.x, TOP + HEAD, whole.w, whole.h - HEAD);
                b.fit(&plugins::title(panel), Style::ui(16.0, 650), (left + 20.0, TOP + HEAD / 2.0 - 0.5), whole.w - 40.0, theme::ink());
                let (scrolled, mut high) = (self.rolled.x(), 0.0);
                b.inside(below, |b| high = plugins::show(panel, |panel| panel.draw(b, below, scrolled, focus, knobs)));
                self.most = (high - below.h).max(0.0);
                b.moving |= self.rolled.step(b.dt, self.most);
            } else if is_with_friends {
                self.friends.draw(&mut b, &self.world, whole);
            } else if let Some(channel) = channel {
                let title = self.world.title(channel);
                let is_server = channel.server != Id::NONE;
                let place = format!("Message {}{title}", if is_server { "#" } else if channel.kind == Kind::Direct { "@" } else { "" });
                let typing: Vec<&str> = self.world.talks.get(&channel.id).map(|talk| talk.typing.iter().filter(|(_, until)| *until > now()).map(|(who, _)| self.world.name(*who)).collect()).unwrap_or_default();
                let typing = match typing[..] {
                    [] => None,
                    [one] => Some(format!("{one} is typing")),
                    [one, two] => Some(format!("{one} and {two} are typing")),
                    _ => Some("Several people are typing".into()),
                };
                let may_write = self.world.may(channel, right::WRITE | right::SEE);
                let end = self.write.draw(&mut b, area, &place, may_write, typing);
                let used = self.phone.stage(&mut b, &self.world, channel.id, Rect::new(area.x, TOP + HEAD, area.w, end - TOP - HEAD));
                let sheet = Rect::new(area.x, TOP + HEAD + used, area.w, end - TOP - HEAD - used);
                wants_older = self.talk.draw(&mut b, &self.world, sheet);
                self.write.offer(&mut b, &self.world, area);

                let middle = TOP + HEAD / 2.0;
                let end = if who.is_some() { w - 64.0 } else { w - 14.0 };
                let end = end - if is_server { 72.0 } else { 36.0 };
                match (beside::whose(channel), is_server) {
                    (Some(who), _) => {
                        let nobody = Default::default();
                        b.face(who, self.world.people.get(&who).unwrap_or(&nobody), left + 25.0, middle, 24.0, 1.0);
                        b.presence(left + 33.5, middle + 8.5, 7.5, self.world.mood(who).presence, &[Some(theme::sheet())], 1.0);
                    }
                    (None, true) => b.middle("#", Style::ui(21.0, 450), (left + 25.0, middle - 1.0), theme::muted()),
                    (None, false) => b.crowd(channel.id, &title, &channel.picture, left + 25.0, middle, 24.0, 1.0),
                }
                let used = b.fit(&title, Style::ui(16.0, 650), (left + 46.0, middle - 0.5), (end - left - 46.0) * 0.6, theme::ink());
                let more = match beside::whose(channel) {
                    Some(who) => told(self.world.mood(who).presence),
                    None => channel.topic.lines().next().unwrap_or_default(),
                };
                if !more.is_empty() {
                    let from = left + 46.0 + used + 12.0;
                    b.c.fill(Rect::around(from, middle, 1.0, 22.0), 0.0, edge());
                    b.fit(more, Style::ui(14.0, 400), (from + 12.0, middle), (end - from - 24.0).max(0.0), theme::muted());
                }
                if is_server {
                    b.knob(Rect::around(end + 16.0, middle, 34.0, 34.0), "\u{E718}", 15.0, false, Hot::Pins);
                    b.knob(Rect::around(end + 52.0, middle, 34.0, 34.0), "\u{E716}", 16.0, self.crowd_there.to > 0.0, Hot::Beside);
                } else {
                    b.knob(Rect::around(end + 16.0, middle, 34.0, 34.0), "\u{E717}", 16.0, false, Hot::Call(channel.id));
                }
                if who.is_some() {
                    b.knob(Rect::around(w - 30.0, middle, 34.0, 34.0), "\u{E77B}", 17.0, self.beside.to > 0.0, Hot::Beside);
                }
            } else {
                b.middle("Nothing is open", Style::ui(14.0, 450), whole.centre(), theme::faint());
            }
            if has_people && self.crowd_there.x > 0.005 {
                let list = Rect::new(w - WIDE * self.crowd_there.x, TOP + HEAD, WIDE, h - TOP - HEAD);
                turned = self.crowd.draw(&mut b, &self.world, list);
            }
            if let Some(who) = who.filter(|_| self.beside.x > 0.005) {
                let top = TOP + HEAD + 9.0;
                let card = Rect::new(w - (beside::WIDE + 9.0) * self.beside.x, top, beside::WIDE, h - top - FREE);
                b.inside(Rect::new(left, TOP + HEAD, w - left, h - TOP - HEAD), |b| beside::draw(b, &self.world, who, card));
            }
            arrows(&mut b, steps);
            match self.tabs.len() {
                1 => bar(&mut b, self.world.server(self.side.server), w),
                _ => self.tabs.draw(&mut b, &names, w, TOP),
            }
        }
        if self.arrival.x < 1.0 {
            b.ground(Rect::new(RAIL, TOP, w - RAIL, h - TOP), 1.0 - self.arrival.x);
        }
        if self.door.is_none() {
            self.side.above(&mut b, &self.world, &self.phone, h);
            self.phone.banner(&mut b, &self.world, w);
        }
        let (word, there) = &mut self.word;
        b.moving |= there.step(b.dt, 0.3, 0.85);
        if there.x > 0.01 {
            let style = Style::ui(13.0, 500);
            let left = if self.door.is_some() { 0.0 } else { self.side.end() };
            let word = b.text.fit(word, style, w - left - 90.0);
            let wide = b.text.width(&word, style) + 32.0;
            let top = if self.door.is_some() { TOP + 20.0 } else { TOP + HEAD + 26.0 };
            let card = Rect::around((w + left) / 2.0, top - (1.0 - there.x) * 24.0, wide, 34.0);
            b.c.shadow(card, 17.0, 16.0, theme::shadow(40).fade(there.x));
            b.c.fill(card, 17.0, theme::raised().fade(there.x));
            b.middle(&word, style, (card.centre().0, card.centre().1 - 0.5), theme::ink().fade(there.x));
            b.hot.push((card, Hot::Word));
        }
        self.over.draw(&mut b, &self.world, w, h);
        if let Some(sheet) = &mut self.sheet {
            sheet.draw(&mut b, &self.scene, &self.phone, (self.book.as_ref(), &self.world), self.focus, &mut self.knobs, w, h);
            if sheet.is_gone() {
                (self.sheet, self.book) = (None, None);
            }
        }
        let is_dark = matches!(self.over.cover, Cover::Picture { .. }) && self.over.is_open();
        if !is_dark {
            for (right, glyph, hot) in [(88.0, "\u{E921}", Hot::Minimise), (52.0, if self.maximised { "\u{E923}" } else { "\u{E922}" }, Hot::Maximise), (17.0, "\u{E8BB}", Hot::Close)] {
                b.knob(Rect::around(w - right, TOP / 2.0, 32.0, TOP - 4.0), glyph, 10.0, true, hot);
            }
        }
        let moving = b.moving;
        self.hot = hot;
        self.pictures = Some(pictures);
        if turned {
            self.follow();
        }
        if wants_older {
            let first = self.world.talks.get(&self.talk.channel).and_then(|talk| talk.messages.iter().find(|m| m.state == State::There)).map_or(Id::NONE, |m| m.id);
            self.load(first);
        }
        moving
    }

    fn is_with_friends(&self) -> bool {
        self.side.server == Id::NONE && self.talk.channel == Id::NONE && self.panel.is_none()
    }

    /// Something in the window goes on by itself.
    fn is_waving(&self) -> bool {
        let is_typing = self.world.talks.get(&self.talk.channel).is_some_and(|talk| talk.typing.iter().any(|(_, until)| *until > now()));
        match &self.door {
            Some(_) if self.app.is_some() => self.app.as_ref().is_some_and(App::is_coming),
            Some(door) => matches!(door, Door::Waiting | Door::Entering | Door::Page { is_there: false, .. }),
            None => is_typing,
        }
    }
}

/// Back and forth, as far as there is something.
fn arrows(b: &mut Brush, steps: [bool; 2]) {
    let middle = TOP / 2.0;
    for ((x, glyph, hot), is_there) in [(20.0, "\u{E72B}", Hot::Back), (50.0, "\u{E72A}", Hot::Forth)].into_iter().zip(steps) {
        match is_there {
            true => b.knob(Rect::around(x, middle, 28.0, TOP - 4.0), glyph, 12.5, true, hot),
            false => b.middle(glyph, Style::icon(12.5), (x, middle), theme::faint()),
        }
    }
}

/// The name of where one is, as long as there are no tabs.
fn bar(b: &mut Brush, server: Option<&Server>, w: f32) {
    let (middle, style) = (TOP / 2.0, Style::ui(13.5, 600));
    b.knob(Rect::around(82.0, middle, 26.0, TOP - 4.0), "\u{E710}", 11.5, false, Hot::NewTab);
    let name = b.text.fit(server.map_or("Direct Messages", |server| &server.name), style, (w - 300.0).max(60.0));
    let left = (w - b.text.width(&name, style) - 26.0) / 2.0;
    match server {
        Some(server) => b.emblem(server.id, &server.name, &server.picture, Rect::around(left + 9.0, middle, 18.0, 18.0), 5.0, 1.0),
        None => b.middle("\u{E8BD}", Style::icon(14.0), (left + 9.0, middle + 0.5), theme::ink()),
    }
    b.say(&name, style, (left + 26.0, middle - 0.5), theme::ink());
}

impl kit::View for Chat {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(NEWS, 1, _) => return kit::window::trim_memory(),
            Event::User(NEWS, ..) => {
                let all = self.post.as_ref().map(Post::empty).unwrap_or_default();
                // People come and go all the time, and most of them aren't seen anywhere here.
                let is_seen = all.iter().any(|told| !matches!(told, Told::News(News::Mood(who, mood)) if !self.world.is_new_mood(*who, mood)));
                for told in all {
                    self.told(win, told);
                }
                self.tell_plugins();
                let is_busy = self.phone.is_calling() || self.app.as_ref().is_some_and(App::is_calling);
                if is_busy != std::mem::replace(&mut self.is_busy, is_busy) {
                    native::mark_busy(win, is_busy);
                    self.app.iter().for_each(|app| app.hear_keys(win));
                }
                if !is_seen {
                    return;
                }
                if self.is_waving() {
                    win.timer(WAVES, 33, 0);
                }
            }
            Event::User(START, ..) => self.begin(win),
            Event::User(WM_HOTKEY, id, _) => return self.app.iter_mut().for_each(|app| app.key(id)),
            Event::User(END, ..) => return self.close(),
            Event::User(AROUND, ..) => return self.look_around(win, 150),
            Event::User(WM_COPYDATA, _, l) => match kit::window::handed(l) {
                Some(files) => self.wake(win, &files),
                None => return,
            },
            Event::User(..) => return,
            Event::Move(x, y) => {
                let before = (self.under.clone(), self.talk.under);
                self.moved(x, y);
                let swells = self.door.is_none() && self.side.point((x, y), win.size().1);
                if before == (self.under.clone(), self.talk.under) && !self.is_selecting && !swells {
                    return;
                }
            }
            // In a rehearsal the real pointer is always somewhere else.
            Event::Leave if crate::home::is_rehearsal() => return,
            Event::Leave => {
                (self.under, self.talk.under, self.mouse) = (None, None, (-1.0, -1.0));
                self.side.point(self.mouse, 0.0);
            }
            Event::Down(Button::Left, x, y) => {
                self.moved(x, y);
                (self.held.0, self.held.1.to) = (self.under.clone(), 1.0);
                if self.under == Some(Hot::Write) {
                    self.write.click(x, y, false, &mut self.text);
                    self.is_selecting = true;
                    win.capture(true);
                }
            }
            Event::Up(Button::Left, x, y) => {
                self.held.1.to = 0.0;
                if std::mem::take(&mut self.is_selecting) {
                    win.capture(false);
                } else if let Some(hot) = self.at(x, y).cloned().filter(|hot| self.under.as_ref() == Some(hot)) {
                    self.click(win, hot);
                    self.guess();
                    self.tell_plugins();
                    self.moved(x, y);
                }
            }
            Event::Up(Button::Middle, x, y) => {
                self.moved(x, y);
                match self.under {
                    Some(Hot::Tab(at) | Hot::Untab(at)) => self.close_tab(win, at),
                    Some(Hot::Channel(id)) if self.world.channel(id).is_some_and(|channel| channel.is_talk()) => self.tabs.open(Place::Talk(id), false),
                    Some(Hot::Friends) => self.tabs.open(Place::Friends, false),
                    _ => return,
                }
            }
            Event::Up(Button::Back, ..) => self.walk(true),
            Event::Up(Button::Forward, ..) => self.walk(false),
            Event::Up(Button::Right, x, y) => {
                self.moved(x, y);
                match (&self.under, self.talk.under) {
                    (Some(Hot::Channel(id)), _) => self.channel_menu(win, *id),
                    (Some(Hot::Server(id)), _) => self.server_menu(win, *id),
                    (Some(Hot::Meet(who) | Hot::Person(who)), _) => self.turn(Page::Person(self.side.server, *who)),
                    (Some(Hot::Guest(who)), _) => self.guest_menu(win, *who),
                    (Some(Hot::Mute), _) => self.phone.choose(win, true),
                    (Some(Hot::Deaf), _) => self.phone.choose(win, false),
                    (Some(hot), Some(i)) if !matches!(hot, Hot::Write | Hot::Behind) => self.more(win, i),
                    _ => {}
                }
            }
            Event::Wheel(by) => {
                let ((x, _), h) = (self.mouse, win.size().1);
                if x > win.size().0 - WIDE && self.sheet.is_none() && self.lists_people() {
                    self.crowd.wheel(-by * NOTCH);
                    return win.redraw();
                }
                if let Some(sheet) = &mut self.sheet {
                    sheet.wheel(-by * NOTCH);
                    return win.redraw();
                }
                if self.over.is_open() || self.door.is_some() {
                    return;
                }
                if x < self.side.end() {
                    self.side.wheel(x, -by * NOTCH, &self.world, h);
                } else if self.panel.is_some() {
                    self.rolled.wheel(-by * NOTCH, self.most);
                } else if self.is_with_friends() {
                    self.friends.wheel(-by * NOTCH, &self.world, h);
                } else {
                    self.talk.wheel(-by * NOTCH, h - TOP - HEAD - 80.0);
                    self.read();
                }
            }
            Event::Key(key) if self.door.is_none() => self.key(win, key),
            Event::Char(c) if self.focus != 0 && !c.is_control() => self.into_field(|input| input.char(c)),
            Event::Char(_) if self.sheet.as_ref().is_some_and(Sheet::is_open) => return,
            Event::Char(c) if self.door.is_none() && !c.is_control() => {
                if let Cover::Find { input, chosen } = &mut self.over.cover {
                    input.char(c);
                    *chosen = 0;
                } else if self.talk.channel != Id::NONE {
                    self.write.input.char(c);
                    self.guess();
                    self.wrote();
                }
            }
            Event::Active(on) => {
                self.is_active = on;
                if on {
                    self.away(win, false);
                }
                self.look_around(win, 150);
                if let Some(app) = self.app.as_mut().filter(|_| on) {
                    app.forget_latest();
                    kit::settings::Settings::load();
                    app.wear();
                    app.focus();
                }
                if on {
                    native::clear_notices();
                    self.stir(win);
                }
                self.read();
            }
            Event::Timer(WAVES) => {
                if let (Some(page), Some(post)) = (&self.page, &self.post) {
                    page.look(post);
                }
                if let (Some(app), Some(post)) = (&self.app, &self.post) {
                    app.look(post);
                }
                if !self.is_waving() {
                    win.stop_timer(WAVES);
                }
                if win.minimised() {
                    return;
                }
            }
            Event::Timer(AIR) => {
                if !self.scene.moves() || self.app.is_some() || !self.is_active || win.minimised() || !win.visible() {
                    return win.stop_timer(AIR);
                }
            }
            Event::Timer(REST) => {
                self.app.iter().for_each(App::tidy);
                win.timer(TRIM, 4000, 1000);
                return win.timer(REST, 600_000, 60_000);
            }
            Event::Timer(TRIM) => {
                win.stop_timer(TRIM);
                return self.app.iter().for_each(App::rest);
            }
            Event::Timer(SIGHT) => return self.look_around(win, 1000),
            Event::Timer(CALM) => {
                win.stop_timer(CALM);
                self.word.1.to = 0.0;
            }
            Event::Dropped(handle) => {
                let files = kit::menu::dropped(handle);
                if self.door.is_none() && self.may_attach(win) {
                    self.write.add(files.into_iter().map(Into::into));
                }
            }
            Event::Resized => {
                let is_minimised = win.minimised();
                if !win.maximised() && !is_minimised && !self.app.as_ref().is_some_and(App::is_full) {
                    self.size = win.outer_size();
                }
                self.away(win, is_minimised || !win.visible());
                if !is_minimised {
                    self.app.iter().for_each(|app| app.lay(win));
                }
                self.page.iter().for_each(|page| page.lay(Self::page_area(win)));
            }
            Event::Shown(false) => {
                self.away(win, true);
                if let Some(pictures) = &mut self.pictures {
                    pictures.forget();
                }
                self.talk.stale(None);
                self.text = Text::new();
                return kit::window::trim_memory();
            }
            Event::Close => return self.leave_window(win),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < TOP + HEAD => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        match self.under {
            Some(Hot::Write) => Pointer::Text,
            Some(Hot::Goal(Goal::Address(_))) => Pointer::Hand,
            _ => Pointer::Arrow,
        }
    }

    fn least(&self) -> (i32, i32) {
        (720, 460)
    }

    fn rows(&self) -> i32 {
        if self.app.as_ref().is_some_and(App::covers) { TOP as i32 } else { i32::MAX }
    }
}

/// Tells the window that it can begin.
pub const START: u32 = WM_APP + 2;
/// `--quit`: ends the program, whatever is open.
pub const END: u32 = WM_APP + 3;
/// Something happened to other windows.
const AROUND: u32 = WM_APP + 4;

/// `--shot LAYOUT W H OUT`: draws the window with people who don't exist into a picture.
pub fn shot(layout: &str, w: &str, h: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: Default::default() };
    let post = Post::new(win);
    let mut chat = Chat { pictures: Some(Pictures::new(post.clone())), post: Some(post.clone()), world: crate::demo::world(), door: None, ..Chat::new() };
    (chat.side.is_online, chat.is_active, chat.sheet) = (true, false, None);
    let mut canvas = Canvas::new(w.parse().unwrap_or(1060), h.parse().unwrap_or(700));
    chat.beside = Spring::at(1.0);
    chat.open(if layout == "chat" { crate::demo::CHAT } else { crate::demo::TALK });
    match layout {
        "refused" => chat.door = Some(Door::Refused),
        "choice" => chat.door = Some(Door::Choice),
        "door" => chat.door = Some(Door::Code("https://discord.com/ra/a-code-that-leads-nowhere-1234567890abc".into())),
        "find" => chat.over.show(Cover::Find { input: Input::new("", 0), chosen: 0 }),
        "emoji" => chat.over.show(Cover::Emoji { whose: For::Text, x: 1000.0, y: 600.0, own: Vec::new() }),
        "write" => {
            chat.write.about = About::Answer(Id(1), "Jonas".into());
            chat.write.set("The light is much warmer now. I also moved the lamp a little so that the corner isn't dark any more, and the shadows are softer.\nWant to see it?");
            chat.write.files = vec![std::env::current_exe().unwrap_or_default()];
        }
        "friends" => chat.open_friends(),
        "folder" => chat.side.toggle(1),
        "tabs" => {
            chat.tabs.open(Place::Talk(crate::demo::CHAT), false);
            chat.tabs.open(Place::Talk(Id(202)), false);
            chat.tabs.open(Place::Friends, false);
        }
        "people" => {
            chat.crowd_there = Spring::at(1.0);
            crate::demo::crowd(&mut chat.world);
        }
        "pins" => {
            chat.turn(Page::Pins(chat.talk.channel));
            let papers = vec![Ok(serde_json::json!({ "items": [{ "message": { "id": "1100000000000000000", "content": "Rules: be kind, no spoilers.", "author": { "id": "6", "username": "Mira Holt" } } }] }))];
            chat.book.iter_mut().for_each(|book| book.take(papers.clone(), &chat.world));
        }
        "about" => {
            chat.turn(Page::Person(Id::NONE, crate::demo::MIRA));
            let papers = vec![Ok(serde_json::json!({ "note": "Has the old map files" }))];
            chat.book.iter_mut().for_each(|book| book.take(papers.clone(), &chat.world));
        }
        "status" => chat.turn(Page::Status),
        "server" => {
            chat.world.servers[0].owner = chat.world.me;
            chat.turn(Page::Server(chat.world.servers[0].id));
        }
        "role" => {
            chat.world.servers[0].owner = chat.world.me;
            let role = chat.world.servers[0].roles.iter().find(|(_, role)| !role.is_fixed).map_or(Id::NONE, |(id, _)| *id);
            chat.turn(Page::Role(chat.world.servers[0].id, role));
        }
        "hints" => {
            chat.write.set("Hey @jo");
            chat.guess();
        }
        "settings" => chat.sheet = Some(Sheet::new(What::Settings)),
        "welcome" => (chat.sheet, chat.door) = (Some(Sheet::new(What::Welcome)), Some(Door::Code("https://discord.com/ra/a-code-that-leads-nowhere-1234567890abc".into()))),
        look if look.starts_with("look") => chat.scene.choose(look[4..].parse().unwrap_or(0)),
        #[cfg(feature = "rehearse")]
        "call" => {
            let (server, channel) = crate::demo::call(&mut chat.world);
            chat.phone.pretend(server, channel, crate::demo::CHAT);
        }
        #[cfg(feature = "rehearse")]
        "ring" => {
            chat.open(crate::demo::CHAT);
            crate::demo::chat_call(&mut chat.world);
            chat.phone.pretend(Id::NONE, crate::demo::CHAT, Id::NONE);
        }
        "hover" => {
            while chat.draw(&mut canvas, 1.0 / 60.0) {}
            chat.moved(700.0, 420.0);
        }
        _ => {}
    }
    // Pictures are made by other threads.
    for _ in 0..40 {
        while chat.draw(&mut canvas, 1.0 / 60.0) {}
        std::thread::sleep(std::time::Duration::from_millis(15));
        for told in post.empty() {
            if let (Told::Picture(want, picture), Some(pictures)) = (told, &mut chat.pictures) {
                pictures.put(want, picture);
            }
        }
    }
    let _ = canvas.save(out);
}
