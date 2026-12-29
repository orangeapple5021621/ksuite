//! The window.

use crate::ask::{Hand, Letter};
use crate::beside;
use crate::brush::{edge, Brush, Hot};
use crate::cover::{self, Cover, Door, For, Over, EMOJI};
use crate::door::{self, Step};
use crate::friends::{told, Friends};
use crate::key::Key;
use crate::line::Live;
use crate::markup::Goal;
use crate::model::{now, right, Id, Kind, Mark, Message, News, Server, State, World};
use crate::native;
use crate::page::Page;
use crate::picture::Pictures;
use crate::post::{Post, Told, NEWS};
use crate::side::{Side, FREE, HEAD, RAIL, TOP};
use crate::talk::{self, Talking};
use crate::write::{About, Write};
use kit::popup::{self, Item};
use kit::window::{key_down, Pointer};
use kit::{theme, Button, Canvas, Event, Hit, Input, Rect, Spring, Style, Text, Win};
use std::collections::HashMap;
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
/// How often others are told that something is being written here.
const TYPING: u64 = 8_000;
/// New codes for signing in that are asked for without a click.
const CODES: u32 = 3;
/// Places that can be gone back to.
const STEPS: usize = 40;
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
    write: Write,
    over: Over,
    /// How far the person beside the conversation has come in.
    beside: Spring,
    /// Conversations in the order they were opened, and which of them is seen. Nothing stands for the friends.
    trail: Vec<Id>,
    step: usize,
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
    pub size: (i32, i32),
    post: Option<Post>,
    hand: Option<Hand>,
    live: Option<Arc<Live>>,
    key: Option<Key>,
    /// Nothing once somebody is signed in.
    door: Option<Door>,
    page: Option<Page>,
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
            write: Write::default(),
            beside: Spring::at(native::shows_profile() as u8 as f32),
            trail: Vec::new(),
            step: 0,
            over: Over::default(),
            hot: Vec::new(),
            under: None,
            held: (None, Spring::at(0.0)),
            arrival: Spring::at(1.0),
            mouse: (-1.0, -1.0),
            is_selecting: false,
            maximised: false,
            is_active: true,
            size: (1240, 760),
            post: None,
            hand: None,
            live: None,
            key: None,
            door: Some(Door::Waiting),
            page: None,
            knock: Default::default(),
            codes: 0,
            drafts: HashMap::new(),
            waiting: HashMap::new(),
            said_typing: 0,
            word: (String::new(), Spring::at(0.0)),
            called: None,
            brought: Vec::new(),
            saved: None,
            last: HashMap::new(),
        }
    }

    fn begin(&mut self, win: Win) {
        let post = Post::new(win);
        self.pictures = Some(Pictures::new(post.clone()));
        self.post = Some(post);
        crate::page::clean();
        match Key::load() {
            Some(key) => self.enter(key),
            None => self.ask_in(win),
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
        self.page = self.post.clone().map(|post| Page::open(win, Self::page_area(win), post));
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
        self.trail.clear();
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
    }

    fn open_friends(&mut self) {
        self.put_away();
        self.talk = Talking::default();
        self.friends.show(self.friends.only_there);
        self.side.open(Id::NONE, Id::NONE, -1.0);
        self.went(Id::NONE);
    }

    /// Keeps what was written but not sent.
    fn put_away(&mut self) -> Write {
        let old = std::mem::take(&mut self.write);
        if !old.is_empty() && old.about == About::Nothing {
            self.drafts.insert(self.talk.channel, old.input.text().into());
        }
        old
    }

    fn went(&mut self, to: Id) {
        if self.trail.get(self.step) == Some(&to) {
            return;
        }
        self.trail.truncate(self.step + 1);
        self.trail.push(to);
        if self.trail.len() > STEPS {
            self.trail.remove(0);
        }
        self.step = self.trail.len() - 1;
    }

    /// The step to a place that is still there, before this one or after it.
    fn next(&self, back: bool) -> Option<usize> {
        let is_there = |step: &usize| self.trail[*step] == Id::NONE || self.world.channel(self.trail[*step]).is_some();
        if back { (0..self.step.min(self.trail.len())).rev().find(is_there) } else { (self.step + 1..self.trail.len()).find(is_there) }
    }

    fn walk(&mut self, back: bool) {
        if let Some(step) = self.next(back) {
            self.step = step;
            match self.trail[step] {
                Id::NONE => self.open_friends(),
                channel => self.open(channel),
            }
        }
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
        self.went(channel);
        self.look_beside();
        if let Some(live) = &self.live {
            live.follow(server);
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
                self.sign_out(win, is_key_good);
                self.say(win, if is_key_good { "Discord doesn't let this program stay connected." } else { "Discord ended this sign-in." });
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
            Told::Met(chat) => self.open(chat),
            Told::Sending { token, part } => _ = self.talk.sending.insert(token, part),
            Told::Problem(problem) => self.say(win, problem),
            Told::Picture(want, picture) => {
                if let Some(pictures) = &mut self.pictures {
                    pictures.put(want, picture);
                }
            }
            Told::Saved(path) => {
                self.say(win, format!("{} is in your downloads.", path.file_name().unwrap_or_default().to_string_lossy()));
                self.saved = Some(path);
            }
        }
    }

    fn step(&mut self, win: Win, step: Step) {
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
                self.side.is_unseen = native::is_unseen();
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
        let text = crate::veil::plain_words(self.write.input.text().trim());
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
        let Some(message) = self.message(i).filter(|message| message.state == State::There).cloned() else { return };
        let is_mine = message.from == self.world.me;
        let may_tidy = is_mine || self.world.channel(self.talk.channel).is_some_and(|channel| channel.server != Id::NONE && self.world.may(channel, right::TIDY));
        let mut items = vec![Item::new(ANSWER, "Answer").glyph("\u{E97A}"), Item::new(REACT, "React").glyph("\u{E76E}")];
        if !message.text.is_empty() {
            items.push(Item::new(COPY, "Copy text").glyph("\u{E8C8}"));
        }
        if is_mine && !message.is_note {
            items.push(Item::new(CHANGE, "Change").glyph("\u{E70F}"));
        }
        if may_tidy {
            items.extend([Item::line(), Item::new(DELETE, "Delete for everybody").glyph("\u{E74D}")]);
        }
        match popup::show(win, kit::window::pointer(), items) {
            Some(ANSWER) => self.write.about = About::Answer(message.id, message.name),
            Some(REACT) => self.over.show(Cover::Emoji { whose: For::Message(message.id), x: self.mouse.0, y: self.mouse.1 }),
            Some(COPY) => kit::input::copy(&message.text),
            Some(CHANGE) => self.change(i),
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
        const OUT: u32 = 1;
        const TOLD: u32 = 2;
        const STAY: u32 = 3;
        const QUIT: u32 = 4;
        const TYPES: u32 = 5;
        const UNSEEN: u32 = 6;
        const HIDDEN: u32 = 7;
        let tick = |id, name: &str, on| Item::new(id, name).mark(popup::Mark::Tick, on);
        let items = vec![tick(TOLD, "Notifications", native::may_notify()), tick(STAY, "Stay when the window is closed", native::stays()), Item::line(),
            tick(TYPES, "Show others when I type", native::tells_typing()), tick(UNSEEN, "Appear offline", native::is_unseen()), tick(HIDDEN, "Hide from screen sharing", native::is_hidden()),
            Item::line(), Item::new(OUT, "Sign out"), Item::new(QUIT, "Quit")];
        match popup::show(win, kit::window::pointer(), items) {
            Some(OUT) => self.sign_out(win, true),
            Some(TOLD) => native::set_notify(!native::may_notify()),
            Some(STAY) => native::set_stays(!native::stays()),
            Some(TYPES) => native::set_tells_typing(!native::tells_typing()),
            Some(UNSEEN) => {
                self.side.is_unseen = !native::is_unseen();
                native::set_unseen(self.side.is_unseen);
                self.live.iter().for_each(|live| live.appear());
            }
            Some(HIDDEN) => {
                native::set_hidden(!native::is_hidden());
                native::hide_from_screens(win);
            }
            Some(QUIT) => self.close(),
            _ => {}
        }
    }

    fn channel_menu(&mut self, win: Win, id: Id) {
        const READ: u32 = 1;
        const QUIET: u32 = 2;
        let is_quiet = self.world.quiet.contains(&id);
        let items = vec![Item::new(READ, "Mark as read").glyph("\u{E73E}"), Item::new(QUIET, "Quiet on this PC").mark(popup::Mark::Tick, is_quiet)];
        match popup::show(win, kit::window::pointer(), items) {
            Some(READ) => {
                if let (Some(last), Some(hand)) = (self.world.mark_read(id), &self.hand) {
                    hand.read(id, last);
                }
            }
            Some(QUIET) if is_quiet => _ = self.world.quiet.remove(&id),
            Some(QUIET) => _ = self.world.quiet.insert(id),
            _ => {}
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
            Hot::There(only_there) => self.friends.show(only_there),
            Hot::Meet(who) => self.meet(who),
            Hot::Folder(id) => self.side.toggle(id),
            Hot::Beside => {
                self.beside.to = 1.0 - self.beside.to;
                native::set_shows_profile(self.beside.to > 0.0);
                self.look_beside();
            }
            Hot::Server(id) => self.open_server(id),
            Hot::Channel(id) => {
                if self.world.channel(id).is_some_and(|channel| channel.kind == Kind::Voice) {
                    return self.say(win, "Calls are not in this program yet.");
                }
                self.open(id);
            }
            Hot::Find => self.over.show(Cover::Find { input: Input::default(), chosen: 0 }),
            Hot::Me => self.me_menu(win),
            Hot::Row(_) | Hot::Write => {}
            Hot::React(i) => {
                if let Some(id) = self.message(i).map(|message| message.id) {
                    self.over.show(Cover::Emoji { whose: For::Message(id), x: self.mouse.0 + 60.0, y: self.mouse.1 - 14.0 });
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
            Hot::Smile => self.over.show(Cover::Emoji { whose: For::Text, x: self.mouse.0 + 20.0, y: self.mouse.1 - 24.0 }),
            Hot::Send => self.send(win),
            Hot::Drop(i) => self.write.drop(i),
            Hot::Leave => {
                if matches!(self.write.about, About::Change(_)) {
                    self.write.set("");
                }
                self.write.about = About::Nothing;
            }
            Hot::Emoji(i) => {
                let whose = if let Cover::Emoji { whose, .. } = self.over.cover { whose } else { For::Text };
                match whose {
                    For::Text => self.write.input.insert(EMOJI[i]),
                    For::Message(id) => self.mark(id, Mark { emoji: EMOJI[i].into(), ..Default::default() }, true),
                }
                self.over.leave();
            }
            Hot::Found(i) => self.go_to_found(i),
            Hot::Behind => self.over.leave(),
            Hot::Word => self.saved.iter().for_each(|path| native::show_in_files(path)),
            Hot::Door => {
                self.codes = 0;
                self.ask_in(win);
            }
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

    /// Stays in the background, or ends.
    fn leave_window(&mut self, win: Win) {
        native::keep_size(self.size);
        if self.door.is_some() || !native::stays() {
            return self.close();
        }
        self.is_active = false;
        self.over = Over::default();
        kit::window::later(move || win.vanish());
    }

    fn close(&mut self) {
        if let Some(live) = self.live.take() {
            live.end();
        }
        self.knock.store(true, Relaxed);
        self.page = None;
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
        match code {
            VK_ESCAPE if self.over.is_open() => self.over.leave(),
            VK_ESCAPE if self.write.about != About::Nothing => self.click(win, Hot::Leave),
            VK_ESCAPE => {
                self.talk.to_end();
                self.read();
            }
            VK_K if ctrl => self.click(win, Hot::Find),
            VK_LEFT | VK_RIGHT if key_down(VK_MENU) => self.walk(code == VK_LEFT),
            _ if self.talk.channel == Id::NONE => {}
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
        let moving = self.held.1.step(dt, if self.held.1.to > 0.0 { 0.12 } else { 0.34 }, if self.held.1.to > 0.0 { 1.0 } else { 0.5 });
        let (is_with_friends, steps) = (self.is_with_friends(), [true, false].map(|back| self.next(back).is_some()));
        let mut b = Brush { c, text: &mut self.text, pictures: &mut pictures, hot: &mut hot, over: self.under.clone(), held: (self.held.0.clone(), self.held.1.x), dt, moving };
        let mut wants_older = false;
        b.moving |= self.arrival.step(b.dt, 0.5, 1.0);
        if let Some(door) = &self.door {
            cover::door(&mut b, door, w, h);
        } else {
            let left = self.side.fit(w);
            b.c.fill(Rect::new(0.0, 0.0, w, h), 0.0, theme::sheet());
            // The panel reaches out of the window, so that only its upper left corner is round.
            b.c.stroke(Rect::new(RAIL, TOP, w, h), 9.0, 1.0, edge());
            b.c.fill(Rect::new(RAIL + 1.0, TOP + HEAD - 1.0, w - RAIL, 1.0), 0.0, edge());
            self.side.draw(&mut b, &self.world, h);
            let whole = Rect::new(left, TOP, w - left, h - TOP);
            let channel = self.world.channel(self.talk.channel);
            let who = channel.and_then(beside::whose).filter(|_| whole.w > TALK + beside::WIDE);
            b.moving |= self.beside.step(b.dt, 0.34, 1.0);
            let area = if who.is_some() && self.beside.to > 0.0 { Rect { w: whole.w - beside::WIDE - 9.0, ..whole } } else { whole };
            if is_with_friends {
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
                let end = self.write.draw(&mut b, &self.world, area, &place, may_write, typing);
                let sheet = Rect::new(area.x, TOP + HEAD, area.w, end - TOP - HEAD);
                wants_older = self.talk.draw(&mut b, &self.world, sheet);

                let middle = TOP + HEAD / 2.0;
                let end = if who.is_some() { w - 64.0 } else { w - 20.0 };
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
                if who.is_some() {
                    b.knob(Rect::around(w - 30.0, middle, 34.0, 34.0), "\u{E77B}", 17.0, self.beside.to > 0.0, Hot::Beside);
                }
            } else {
                b.middle("Nothing is open", Style::ui(14.0, 450), whole.centre(), theme::faint());
            }
            if let Some(who) = who.filter(|_| self.beside.x > 0.005) {
                let top = TOP + HEAD + 9.0;
                let card = Rect::new(w - (beside::WIDE + 9.0) * self.beside.x, top, beside::WIDE, h - top - FREE);
                b.inside(Rect::new(left, TOP + HEAD, w - left, h - TOP - HEAD), |b| beside::draw(b, &self.world, who, card));
            }
            bar(&mut b, self.world.server(self.side.server), steps, w);
        }
        if self.arrival.x < 1.0 {
            b.c.fill(Rect::new(RAIL, TOP, w - RAIL, h - TOP), 0.0, theme::sheet().fade(1.0 - self.arrival.x));
        }
        if self.door.is_none() {
            self.side.above(&mut b, &self.world, h);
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
        let is_dark = matches!(self.over.cover, Cover::Picture { .. }) && self.over.is_open();
        if !is_dark {
            for (right, glyph, hot) in [(88.0, "\u{E921}", Hot::Minimise), (52.0, if self.maximised { "\u{E923}" } else { "\u{E922}" }, Hot::Maximise), (17.0, "\u{E8BB}", Hot::Close)] {
                b.knob(Rect::around(w - right, TOP / 2.0, 32.0, TOP - 4.0), glyph, 10.0, true, hot);
            }
        }
        let moving = b.moving;
        self.hot = hot;
        self.pictures = Some(pictures);
        if wants_older {
            let first = self.world.talks.get(&self.talk.channel).and_then(|talk| talk.messages.iter().find(|m| m.state == State::There)).map_or(Id::NONE, |m| m.id);
            self.load(first);
        }
        moving
    }

    fn is_with_friends(&self) -> bool {
        self.side.server == Id::NONE && self.talk.channel == Id::NONE
    }

    /// Something in the window goes on by itself.
    fn is_waving(&self) -> bool {
        let is_typing = self.world.talks.get(&self.talk.channel).is_some_and(|talk| talk.typing.iter().any(|(_, until)| *until > now()));
        match &self.door {
            Some(door) => matches!(door, Door::Waiting | Door::Entering | Door::Page { is_there: false, .. }),
            None => is_typing,
        }
    }
}

/// The bar above everything: back and forth, as far as there is something, and where one is.
fn bar(b: &mut Brush, server: Option<&Server>, steps: [bool; 2], w: f32) {
    let middle = TOP / 2.0;
    for ((x, glyph, hot), is_there) in [(20.0, "\u{E72B}", Hot::Back), (50.0, "\u{E72A}", Hot::Forth)].into_iter().zip(steps) {
        match is_there {
            true => b.knob(Rect::around(x, middle, 28.0, TOP - 4.0), glyph, 12.5, true, hot),
            false => b.middle(glyph, Style::icon(12.5), (x, middle), theme::faint()),
        }
    }
    let style = Style::ui(13.5, 600);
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
                if !is_seen {
                    return;
                }
                if self.is_waving() {
                    win.timer(WAVES, 33, 0);
                }
            }
            Event::User(START, ..) => self.begin(win),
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
                    self.moved(x, y);
                }
            }
            Event::Up(Button::Right, x, y) => {
                self.moved(x, y);
                match (&self.under, self.talk.under) {
                    (Some(Hot::Channel(id)), _) => self.channel_menu(win, *id),
                    (Some(hot), Some(i)) if !matches!(hot, Hot::Write | Hot::Behind) => self.more(win, i),
                    _ => {}
                }
            }
            Event::Wheel(by) => {
                let ((x, _), h) = (self.mouse, win.size().1);
                if self.over.is_open() || self.door.is_some() {
                    return;
                }
                if x < self.side.end() {
                    self.side.wheel(x, -by * NOTCH, &self.world, h);
                } else if self.is_with_friends() {
                    self.friends.wheel(-by * NOTCH, &self.world, h);
                } else {
                    self.talk.wheel(-by * NOTCH, h - TOP - HEAD - 80.0);
                    self.read();
                }
            }
            Event::Key(key) if self.door.is_none() => self.key(win, key),
            Event::Char(c) if self.door.is_none() && !c.is_control() => {
                if let Cover::Find { input, chosen } = &mut self.over.cover {
                    input.char(c);
                    *chosen = 0;
                } else if self.talk.channel != Id::NONE {
                    self.write.input.char(c);
                    self.wrote();
                }
            }
            Event::Active(on) => {
                self.is_active = on;
                if on {
                    native::clear_notices();
                }
                self.read();
            }
            Event::Timer(WAVES) => {
                if let (Some(page), Some(post)) = (&self.page, &self.post) {
                    page.look(post);
                }
                if !self.is_waving() {
                    win.stop_timer(WAVES);
                }
                if win.minimised() {
                    return;
                }
            }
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
                if !win.maximised() && !win.minimised() {
                    self.size = win.outer_size();
                }
                self.page.iter().for_each(|page| page.lay(Self::page_area(win)));
            }
            Event::Shown(false) => {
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
}

/// Tells the window that it can begin.
pub const START: u32 = WM_APP + 2;

/// `--shot LAYOUT W H OUT`: draws the window with people who don't exist into a picture.
pub fn shot(layout: &str, w: &str, h: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: Default::default() };
    let post = Post::new(win);
    let mut chat = Chat { pictures: Some(Pictures::new(post.clone())), post: Some(post.clone()), world: crate::demo::world(), door: None, ..Chat::new() };
    (chat.side.is_online, chat.is_active) = (true, false);
    let mut canvas = Canvas::new(w.parse().unwrap_or(1060), h.parse().unwrap_or(700));
    chat.beside = Spring::at(1.0);
    chat.open(if layout == "chat" { crate::demo::CHAT } else { crate::demo::TALK });
    match layout {
        "door" => chat.door = Some(Door::Code("https://discord.com/ra/a-code-that-leads-nowhere-1234567890abc".into())),
        "find" => chat.over.show(Cover::Find { input: Input::new("", 0), chosen: 0 }),
        "emoji" => chat.over.show(Cover::Emoji { whose: For::Text, x: 1000.0, y: 600.0 }),
        "write" => {
            chat.write.about = About::Answer(Id(1), "Jonas".into());
            chat.write.set("The light is much warmer now. I also moved the lamp a little so that the corner isn't dark any more, and the shadows are softer.\nWant to see it?");
            chat.write.files = vec![std::env::current_exe().unwrap_or_default()];
        }
        "friends" => chat.open_friends(),
        "folder" => chat.side.toggle(1),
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
