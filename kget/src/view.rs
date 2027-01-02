//! The window: programs to find, what is installed, and what each of them is.

mod draw;

use crate::about::{About, Group};
use crate::jobs::{self, Job, State, What, Worker};
use crate::native::catalogue::{self, Catalogue, Entry};
use crate::native::store::{self, Wish};
use crate::native::there::{self, There};
use crate::native::{self, known};
use crate::keeps;
use kit::motion::Scroll;
use kit::window::{key_down, Pointer};
use kit::{Button, Canvas, Event, Hit, Input, Rect, Shelf, Spring, Style, Text, Win};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 80;
/// More than anybody looks through.
const MOST: usize = 120;
const STRONG: Style = Style::ui(14.0, 600);

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    Front,
    Found,
    Newer,
    There,
    One(String),
}

impl Page {
    /// What another program asks for.
    pub fn named(name: &str) -> Self {
        match name {
            "" => Self::Front,
            "updates" => Self::Newer,
            "installed" => Self::There,
            id => Self::One(id.into()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Back,
    Field,
    Clear,
    Tab(usize),
    /// A program of the catalogue, or one that is installed, by its place in the list.
    Entry(String),
    There(usize),
    Get(String),
    Renew(usize),
    RenewAll,
    Remove(usize),
    Stop(usize),
    Open(PathBuf),
    Site(String),
    Keep(String),
    Again,
}

/// What was asked and came back.
enum News {
    /// The list, what it has for the first page, and why it is not the newest.
    List(Result<(Arc<Catalogue>, Vec<Group>, Option<String>), String>),
    About(String, Result<About, String>),
    /// What a product of the Store is called.
    Product(String, Option<String>),
    Job(jobs::News),
    /// Nothing more comes of what was looked for.
    Over,
}

/// What somebody followed a link to the Store for.
struct Product {
    id: String,
    name: Option<String>,
    is_coming: bool,
}

enum List {
    Coming,
    Here(Arc<Catalogue>),
    Missing(String),
}

pub struct View {
    list: List,
    /// Whether a newer list is on its way.
    is_looking: bool,
    /// Why the list is not the newest.
    stale: Option<String>,
    front: Vec<Group>,
    there: Vec<There>,
    /// Whether `there` was looked up already.
    is_known: bool,
    kept: Vec<String>,
    jobs: Vec<Job>,
    worker: Option<Worker>,
    news: (Sender<News>, Receiver<News>),
    page: Page,
    before: Vec<(Page, f32)>,
    field: Input,
    /// What the words in the field have found, and the line the keys are at. What a link was for has the first one.
    found: Vec<Entry>,
    at: usize,
    product: Option<Product>,
    about: HashMap<String, Result<About, String>>,
    icons: Shelf,
    scroll: Scroll,
    most: f32,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    /// How far the rings of what takes an unknown time have turned.
    turn: f32,
    text: Text,
}

impl View {
    pub fn new(wish: Wish) -> Self {
        let mut new = Self {
            list: List::Coming,
            is_looking: false,
            stale: None,
            front: Vec::new(),
            there: Vec::new(),
            is_known: false,
            kept: keeps::all(),
            jobs: Vec::new(),
            worker: None,
            news: channel(),
            page: Page::Front,
            before: Vec::new(),
            field: Input::new("", 0),
            found: Vec::new(),
            at: 0,
            product: None,
            about: HashMap::new(),
            icons: Shelf::new(56),
            scroll: Scroll::default(),
            most: 0.0,
            maximised: false,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            turn: 0.0,
            text: Text::new(),
        };
        new.fulfil(wish);
        new
    }

    fn fulfil(&mut self, wish: Wish) {
        match wish {
            Wish::Page(page) => self.go_to(page),
            #[cfg(windows)]
            Wish::Words(words) => {
                self.go_to(Page::Front);
                self.write(&words);
            }
            Wish::Product(id) => {
                self.go_to(Page::Front);
                self.found.clear();
                self.go(Page::Found);
                self.product = Some(Product { id, name: None, is_coming: true });
            }
        }
    }

    /// As if somebody had typed it.
    fn write(&mut self, words: &str) {
        self.field = Input::new(words, words.len());
        self.typed();
    }

    /// Asks what the product is called that a link named by its number.
    fn learn(&self, win: Win) {
        let Some(product) = self.product.as_ref().filter(|product| product.is_coming) else { return };
        let (id, tell) = (product.id.clone(), self.teller(win));
        std::thread::spawn(move || {
            let name = store::name(&id);
            tell(News::Product(id, name));
        });
    }

    /// Something that other threads can tell the window with.
    fn teller(&self, win: Win) -> impl Fn(News) + Send + 'static {
        let (send, window) = (self.news.0.clone(), win.hwnd.0 as isize);
        move |news| {
            let _ = send.send(news);
            Win { hwnd: HWND(window as _) }.post(START, 1, 0);
        }
    }

    fn load(&mut self, win: Win, is_new: bool) {
        if std::mem::replace(&mut self.is_looking, true) {
            return;
        }
        let tell = self.teller(win);
        if !matches!(self.list, List::Here(_)) {
            self.list = List::Coming;
        }
        std::thread::spawn(move || {
            native::begin();
            // What is there already does until a newer one has come.
            for is_new in [Some(is_new), (!is_new && catalogue::is_behind()).then_some(true)].into_iter().flatten() {
                let (all, problem) = match catalogue::load(is_new) {
                    Ok((all, problem)) => (Arc::new(all), problem.map(|problem| problem.to_string())),
                    Err(error) => return tell(News::List(Err(error.to_string()))),
                };
                tell(News::List(Ok((all.clone(), known::groups(&all), problem))));
                tell(News::Job(jobs::News::There(there::all(&all))));
            }
            tell(News::Over);
        });
    }

    fn all(&self) -> Option<Arc<Catalogue>> {
        if let List::Here(all) = &self.list { Some(all.clone()) } else { None }
    }

    /// Asks what the catalogue says about the program that is shown.
    fn look(&mut self, win: Win) {
        let (Page::One(id), Some(all)) = (&self.page, self.all()) else { return };
        if self.about.get(id).is_some_and(Result::is_ok) {
            return;
        }
        self.about.remove(id);
        #[cfg(not(windows))]
        let all = if id.starts_with('/') { self.with_file(&id.clone(), all) } else { all };
        let Page::One(id) = &self.page else { return };
        let (id, tell, old) = (id.clone(), self.teller(win), self.there_of(id).cloned());
        std::thread::spawn(move || {
            let Some(entry) = all.named(&id) else { return tell(News::About(id, Err("The list does not have it".into()))) };
            let about = all.about(entry, old.as_ref()).map_err(|error| error.to_string());
            tell(News::About(id, about));
        });
    }

    /// A file that was opened is no part of the list, and is put there.
    #[cfg(not(windows))]
    fn with_file(&mut self, file: &str, mut all: Arc<Catalogue>) -> Arc<Catalogue> {
        if all.named(file).is_none() {
            Arc::make_mut(&mut all).take_in(file);
            self.list = List::Here(all.clone());
        }
        all
    }

    fn hear(&mut self, win: Win) {
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::List(Ok((all, front, problem))) => {
                    (self.stale, self.front) = (problem, front);
                    self.list = List::Here(all);
                    self.search();
                }
                News::List(Err(problem)) => {
                    self.is_looking = false;
                    self.list = List::Missing(problem);
                }
                News::Over => self.is_looking = false,
                News::About(id, about) => _ = self.about.insert(id, about),
                News::Product(id, name) => {
                    let Some(mut product) = self.product.take_if(|product| product.id == id) else { continue };
                    if let Some(name) = &name {
                        self.write(name);
                    }
                    (product.name, product.is_coming) = (name, false);
                    self.product = Some(product);
                }
                News::Job(jobs::News::There(there)) => {
                    (self.there, self.is_known) = (there, true);
                    // What an installer would do depends on what is there.
                    self.about.retain(|_, about| about.is_ok());
                    self.look(win);
                }
                News::Job(jobs::News::State(at, state, link)) => {
                    self.jobs[at].state = state;
                    self.jobs[at].link = link;
                    // With a new place for programs the list is another one.
                    if self.jobs[at].id == native::ADDS_MORE && self.jobs[at].state.is_over() {
                        self.load(win, false);
                    }
                }
            }
        }
    }

    fn there_of(&self, id: &str) -> Option<&There> {
        self.there.iter().filter(|there| there.id.as_deref() == Some(id)).max_by_key(|there| there.newer.is_some())
    }

    /// Whether a file holds another version of what is installed.
    fn replaces(&self, file: &str, package: &str) -> bool {
        file.starts_with('/') && self.there.iter().any(|there| there.package == package)
    }

    /// What is being done with a program of the catalogue, or with one that is installed.
    fn job_of(&self, id: &str) -> Option<usize> {
        self.jobs.iter().rposition(|job| job.id == id && !id.is_empty())
    }

    /// Whether it was installed just now, but goes by a name on this PC that the catalogue does not have.
    fn is_unrecognised(&self, id: &str) -> bool {
        let is_got = |job: &Job| job.what != What::Remove && matches!(job.state, State::Done(_));
        self.there_of(id).is_none() && self.job_of(id).is_some_and(|at| is_got(&self.jobs[at]))
    }

    fn job_on(&self, there: &There) -> Option<usize> {
        self.jobs.iter().rposition(|job| job.old.as_ref().is_some_and(|old| old.is(there)))
    }

    /// The installed ones that could be newer, and those that shall stay as they are.
    fn newer(&self) -> (Vec<usize>, Vec<usize>) {
        let all = self.there.iter().enumerate().filter(|(_, there)| there.is_outdated()).map(|(at, _)| at);
        all.partition(|at| self.there[*at].stays().is_none() && self.there[*at].id.as_ref().is_some_and(|id| !self.kept.iter().any(|own| own.eq_ignore_ascii_case(id))))
    }

    fn begin(&mut self, win: Win, job: Job) {
        let Some(all) = self.all() else { return };
        let is_same = |own: &Job| match (&own.old, &job.old) {
            (Some(own), Some(old)) => own.is(old),
            (own, old) => own.is_none() && old.is_none(),
        };
        let is_going = |own: &Job| !own.state.is_over() && own.id == job.id && is_same(own);
        if self.jobs.iter().any(is_going) {
            return;
        }
        let tell = self.teller(win);
        let worker = self.worker.get_or_insert_with(|| Worker::start(move |news| tell(News::Job(news))));
        worker.take(self.jobs.len(), job.clone(), all);
        self.jobs.push(job);
    }

    fn renew(&mut self, win: Win, at: usize) {
        let there = self.there[at].clone();
        if let Some(id) = there.id.clone().filter(|_| there.stays().is_none()) {
            self.begin(win, Job::new(What::Renew, &id, &there.name.clone(), Some(there)));
        }
    }

    fn search(&mut self) {
        let found = self.all().map(|all| all.find(self.field.text(), MOST).into_iter().cloned().collect());
        self.found = found.unwrap_or_default();
        self.at = 0;
    }

    /// The words in the field are others now.
    fn typed(&mut self) {
        self.product = None;
        self.search();
        if self.field.text().trim().is_empty() {
            if self.page == Page::Found {
                self.go_back();
            }
            return;
        }
        if self.page != Page::Found {
            self.go(Page::Found);
        }
        self.scroll.go(0.0);
        self.scroll.arrive();
    }

    fn go(&mut self, page: Page) {
        if page != self.page {
            let from = std::mem::replace(&mut self.page, page);
            self.before.push((from, self.scroll.goal()));
            self.scroll.go(0.0);
            self.scroll.arrive();
        }
    }

    fn go_back(&mut self) -> bool {
        let Some((page, at)) = self.before.pop() else { return false };
        self.page = page;
        self.most = self.most.max(at);
        self.scroll.go(at);
        self.scroll.arrive();
        if self.page != Page::Found && !matches!(self.page, Page::One(_)) {
            self.field.clear();
        }
        true
    }

    /// From one of the three lists to another, which is no way that leads back.
    fn go_to(&mut self, page: Page) {
        self.field.clear();
        self.before.clear();
        self.product = None;
        self.page = page;
        self.scroll.go(0.0);
        self.scroll.arrive();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| hot.clone())
    }

    fn is_working(&self) -> bool {
        self.jobs.iter().any(|job| !job.state.is_over())
    }

    fn close(&mut self, win: Win) {
        // It goes on while nobody looks, and closes when it is called again.
        if self.is_working() { win.command(SC_MINIMIZE) } else { kit::window::quit() }
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Back => _ = self.go_back(),
            Hot::Field => {}
            Hot::Clear => {
                self.field.clear();
                self.typed();
            }
            Hot::Tab(at) => self.go_to([Page::Front, Page::Newer, Page::There][at].clone()),
            Hot::Entry(id) => {
                self.go(Page::One(id));
                self.look(win);
            }
            Hot::There(at) => {
                if let Some(id) = self.there[at].id.clone() {
                    self.go(Page::One(id));
                    self.look(win);
                }
            }
            Hot::Get(id) => {
                if let Some(entry) = self.all().and_then(|all| all.named(&id).cloned()) {
                    self.begin(win, Job::new(What::Get, &id, &entry.name, None));
                }
            }
            Hot::Renew(at) => self.renew(win, at),
            Hot::RenewAll => self.newer().0.into_iter().for_each(|at| self.renew(win, at)),
            Hot::Remove(at) => {
                let there = self.there[at].clone();
                let asked = kit::Dialog::new(format!("Remove {}?", there.name), there.farewell()).buttons(&["Remove", "Cancel"]).warns();
                if asked.ask(Some(win)).button == 0 {
                    self.begin(win, Job::new(What::Remove, &there.id.clone().unwrap_or_default(), &there.name.clone(), Some(there)));
                }
            }
            Hot::Stop(at) => self.jobs[at].stop(),
            Hot::Open(link) => native::work::open(win, &link),
            Hot::Site(address) => kit::open(&address),
            Hot::Keep(id) => {
                let is_kept = self.kept.iter().any(|own| own.eq_ignore_ascii_case(&id));
                keeps::change(&id, !is_kept);
                self.kept = keeps::all();
            }
            Hot::Again => {
                self.about.clear();
                self.load(win, true);
            }
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if !self.field.is_empty() && self.page == Page::Found => {
                self.field.clear();
                self.typed();
            }
            VK_ESCAPE => {
                if !self.go_back() {
                    win.ask_to_close();
                }
            }
            VK_W if key_down(VK_CONTROL) => win.ask_to_close(),
            VK_BROWSER_BACK => _ = self.go_back(),
            VK_LEFT if key_down(VK_MENU) => _ = self.go_back(),
            VK_F5 => self.press(win, Hot::Again),
            VK_RETURN if self.page == Page::Found => {
                let site = self.product.as_ref().filter(|_| self.at == 0).map(|product| Hot::Site(store::site(&product.id)));
                let found = || self.found.get(self.at - self.lead()).map(|one| Hot::Entry(one.id.clone()));
                if let Some(hot) = site.or_else(found) {
                    self.press(win, hot);
                }
            }
            VK_DOWN if self.page == Page::Found => self.step(1),
            VK_UP if self.page == Page::Found => self.step(-1),
            VK_DOWN => self.scroll.wheel(60.0, self.most),
            VK_UP => self.scroll.wheel(-60.0, self.most),
            VK_NEXT => self.scroll.wheel(400.0, self.most),
            VK_PRIOR => self.scroll.wheel(-400.0, self.most),
            _ => {
                let before = self.field.text().to_string();
                self.field.key(key);
                if before != self.field.text() {
                    self.typed();
                }
            }
        }
    }

    fn step(&mut self, by: isize) {
        self.at = self.at.saturating_add_signed(by).min((self.found.len() + self.lead()).saturating_sub(1));
        self.follow();
    }

    /// How many lines stand before what was found.
    fn lead(&self) -> usize {
        self.product.is_some() as usize
    }

    fn field_area(&self) -> Option<Rect> {
        self.hot.iter().find(|(_, hot)| *hot == Hot::Field).map(|(area, _)| *area)
    }
}

/// The website that something comes from, without the way to it.
pub fn host(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).trim_start_matches("www.").to_string()
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                if let Some(area) = self.field_area().filter(|_| self.held == Some(Hot::Field)) {
                    self.field.click(&mut self.text, STRONG, area.x + draw::FIELD_LEFT, x);
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y).as_ref() == Some(hot)) {
                    self.press(win, hot);
                    self.over = None;
                }
            }
            Event::Up(Button::Back, ..) => _ = self.go_back(),
            Event::Wheel(by) => self.scroll.wheel(-by * 110.0, self.most),
            Event::Key(key) => self.key(win, key),
            Event::Char(c) if !c.is_control() && self.field.text().len() < 100 && !(c == ' ' && self.field.is_empty()) => {
                self.field.char(c);
                self.typed();
            }
            Event::User(START, 0, _) => {
                self.load(win, false);
                self.learn(win);
            }
            Event::User(START, ..) => self.hear(win),
            Event::User(WM_COPYDATA, ..) => {
                let Some(wish) = win.handed().map(|text| store::read(&text)) else { return };
                if wish != Wish::Page(Page::Front) {
                    self.fulfil(wish);
                    self.look(win);
                    self.learn(win);
                }
                kit::window::switch_to(win.hwnd);
            }
            Event::User(WM_SETTINGCHANGE, ..) => {}
            Event::User(..) => return,
            Event::Resized => self.maximised = win.maximised(),
            Event::Close => return self.close(win),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < draw::HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        if self.over == Some(Hot::Field) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (640, 460)
    }
}

pub use draw::picture;
