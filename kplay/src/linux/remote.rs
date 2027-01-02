//! Tells the bar and the media keys what plays, and does what they ask for, as every desktop knows it:
//! https://specifications.freedesktop.org/mpris-spec

use crate::files;
use crate::news::{News, NEWS};
use crate::tags::Tags;
use kit::bus::{Bus, Message, Sort, Value};
use kit::Win;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use super::deck::Deck;
use windows::core::Result;
use windows::Win32::Foundation::HWND;

const NAME: &str = "org.mpris.MediaPlayer2.ksuite";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What is open.
#[derive(Default)]
struct Card {
    deck: Option<Arc<Deck>>,
    tags: Tags,
    goes_on: bool,
}

pub struct Remote {
    card: Arc<Mutex<Card>>,
    bell: Arc<UnixStream>,
}

impl Remote {
    pub fn start(win: Win) -> Result<Self> {
        let (bell, heard) = UnixStream::pair()?;
        // Nobody waits because the bell was rung too often.
        bell.set_nonblocking(true)?;
        heard.set_nonblocking(true)?;
        let card = Arc::new(Mutex::new(Card::default()));
        let (own, window) = (card.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || serve(&own, &heard, window));
        Ok(Self { card, bell: Arc::new(bell) })
    }

    pub fn bell(&self) -> Arc<UnixStream> {
        self.bell.clone()
    }

    fn show(&self, card: Card) {
        *self.card.lock().unwrap() = card;
        let _ = (&*self.bell).write(&[1]);
    }

    pub fn introduce(&self, deck: Option<Arc<Deck>>, tags: Tags, goes_on: bool) {
        self.show(Card { deck, tags, goes_on });
    }

    pub fn forget(&self) {
        self.show(Card::default());
    }
}

/// Microseconds, as they are counted there.
fn micros(time: Duration) -> Value {
    Value::Long(time.as_micros() as i64)
}

struct Service<'a> {
    card: &'a Mutex<Card>,
    window: isize,
    /// The picture of what is open, once it was looked for.
    cover: Option<(PathBuf, Option<PathBuf>)>,
}

fn serve(card: &Mutex<Card>, bell: &UnixStream, window: isize) -> Result<()> {
    let mut bus = Bus::session()?;
    if !bus.own(NAME)? {
        bus.own(&format!("{NAME}.instance{}", std::process::id()))?;
    }
    let mut service = Service { card, window, cover: None };
    let mut before = service.player();
    loop {
        if let Some(message) = bus.next_or(bell.as_fd())? {
            if message.sort == Sort::Call {
                service.answer(&mut bus, &message)?;
            }
            continue;
        }
        let _ = (&*bell).read(&mut [0; 64]);
        service.find_cover();
        let now = service.player();
        let changed: Vec<(&str, Value)> = now.iter().filter(|one| !before.contains(one)).cloned().collect();
        if !changed.is_empty() {
            bus.signal(PATH, PROPERTIES, "PropertiesChanged", &[PLAYER.into(), Value::options(changed), Value::texts([])])?;
        }
        bus.signal(PATH, PLAYER, "Seeked", &[micros(service.at())])?;
        before = now;
    }
}

impl Service<'_> {
    fn deck(&self) -> Option<Arc<Deck>> {
        self.card.lock().unwrap().deck.clone()
    }

    fn at(&self) -> Duration {
        self.deck().map_or(Duration::ZERO, |deck| deck.state().now())
    }

    fn find_cover(&mut self) {
        /// As large as the bar may want it.
        const SIZE: i32 = 256;
        let Some(path) = self.deck().map(|deck| deck.path.clone()) else { return };
        if !files::is_far(&path) && self.cover.as_ref().is_none_or(|(of, _)| *of != path) {
            let cover = kit::small::kept(&path, SIZE);
            self.cover = Some((path, cover));
        }
    }

    fn player(&self) -> Vec<(&'static str, Value)> {
        let card = self.card.lock().unwrap();
        let (is_open, plays) = card.deck.as_ref().map_or((false, false), |deck| (true, deck.is_playing()));
        let volume = card.deck.as_ref().map_or(1.0, |deck| deck.state().volume.sqrt());
        let speed = card.deck.as_ref().map_or(1.0, |deck| deck.state().speed);
        vec![
            ("PlaybackStatus", if plays { "Playing" } else if is_open { "Paused" } else { "Stopped" }.into()),
            ("Metadata", self.about(&card)),
            ("Rate", Value::Real(speed as f64)),
            ("MinimumRate", Value::Real(0.25)),
            ("MaximumRate", Value::Real(2.0)),
            ("Volume", Value::Real((volume as f64 * 100.0).round() / 100.0)),
            ("CanGoNext", (is_open && card.goes_on).into()),
            ("CanGoPrevious", is_open.into()),
            ("CanPlay", is_open.into()),
            ("CanPause", is_open.into()),
            ("CanSeek", is_open.into()),
            ("CanControl", true.into()),
        ]
    }

    fn about(&self, card: &Card) -> Value {
        let Some(deck) = &card.deck else { return Value::options([]) };
        let link = |path: &PathBuf| if files::is_far(path) { path.to_string_lossy().into_owned() } else { kit::uri::of_path(path) };
        let mut about = vec![("mpris:trackid", Value::Path("/org/ksuite/player/now".into())), ("xesam:title", (&*card.tags.title).into()), ("xesam:url", (&*link(&deck.path)).into())];
        let length = deck.state().about.length;
        if !length.is_zero() {
            about.push(("mpris:length", micros(length)));
        }
        if !card.tags.artist.is_empty() {
            about.push(("xesam:artist", Value::texts([&*card.tags.artist])));
        }
        if !card.tags.album.is_empty() {
            about.push(("xesam:album", (&*card.tags.album).into()));
        }
        if let Some((of, Some(cover))) = &self.cover {
            if *of == deck.path {
                about.push(("mpris:artUrl", (&*kit::uri::of_path(cover)).into()));
            }
        }
        Value::options(about)
    }

    fn properties(&self, interface: &str) -> Vec<(&'static str, Value)> {
        if interface == PLAYER {
            let mut all = self.player();
            all.push(("Position", micros(self.at())));
            return all;
        }
        vec![
            ("CanQuit", false.into()),
            ("CanRaise", false.into()),
            ("HasTrackList", false.into()),
            ("Identity", "Player".into()),
            ("DesktopEntry", "ksuite-kplay".into()),
            ("SupportedUriSchemes", Value::texts(["file"])),
            ("SupportedMimeTypes", Value::texts(["audio/mpeg", "audio/flac", "audio/ogg", "video/mp4", "video/x-matroska"])),
        ]
    }

    fn answer(&self, bus: &mut Bus, call: &Message) -> Result<()> {
        let text = |at: usize| call.values.get(at).map(Value::text).unwrap_or_default();
        let way = |at: usize| call.values.get(at).and_then(Value::as_int).unwrap_or(0);
        let deck = self.deck();
        let go = |micros: i64| deck.iter().for_each(|deck| {
            let length = deck.state().about.length;
            deck.go(Duration::from_micros(micros.max(0) as u64).min(length));
        });
        let news = |news: News| Win { hwnd: HWND(self.window as *mut _) }.post(NEWS, news as usize, 0);
        match (&*call.interface, &*call.name) {
            (PROPERTIES, "Get") => {
                let found = self.properties(&text(0)).into_iter().find(|(name, _)| *name == text(1));
                return match found {
                    Some((_, value)) => bus.answer(call, &[Value::any(value)]),
                    None => bus.refuse(call, "The player does not know that"),
                };
            }
            (PROPERTIES, "GetAll") => return bus.answer(call, &[Value::options(self.properties(&text(0)))]),
            (PROPERTIES, "Set") => {}
            (_, "Introspect") => return bus.answer(call, &[DESCRIPTION.into()]),
            (_, "PlayPause") => deck.iter().for_each(|deck| if deck.is_playing() { deck.pause() } else { deck.play() }),
            (_, "Play") => deck.iter().for_each(Deck::play),
            (_, "Pause" | "Stop") => deck.iter().for_each(Deck::pause),
            (_, "Next") => news(News::Next),
            (_, "Previous") => news(News::Back),
            (_, "Seek") => go(self.at().as_micros() as i64 + way(0)),
            (_, "SetPosition") => go(way(1)),
            (_, "Ping") => {}
            _ => return bus.refuse(call, "The player does not know that"),
        }
        bus.answer(call, &[])
    }
}

const DESCRIPTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><interface name="org.mpris.MediaPlayer2"><method name="Raise"/><method name="Quit"/>
<property name="CanQuit" type="b" access="read"/><property name="CanRaise" type="b" access="read"/><property name="HasTrackList" type="b" access="read"/>
<property name="Identity" type="s" access="read"/><property name="DesktopEntry" type="s" access="read"/>
<property name="SupportedUriSchemes" type="as" access="read"/><property name="SupportedMimeTypes" type="as" access="read"/></interface>
<interface name="org.mpris.MediaPlayer2.Player"><method name="Next"/><method name="Previous"/><method name="Pause"/><method name="PlayPause"/><method name="Stop"/><method name="Play"/>
<method name="Seek"><arg type="x" direction="in"/></method><method name="SetPosition"><arg type="o" direction="in"/><arg type="x" direction="in"/></method>
<signal name="Seeked"><arg type="x"/></signal>
<property name="PlaybackStatus" type="s" access="read"/><property name="Rate" type="d" access="read"/><property name="Metadata" type="a{sv}" access="read"/><property name="Volume" type="d" access="read"/>
<property name="Position" type="x" access="read"/><property name="MinimumRate" type="d" access="read"/><property name="MaximumRate" type="d" access="read"/>
<property name="CanGoNext" type="b" access="read"/><property name="CanGoPrevious" type="b" access="read"/><property name="CanPlay" type="b" access="read"/><property name="CanPause" type="b" access="read"/>
<property name="CanSeek" type="b" access="read"/><property name="CanControl" type="b" access="read"/></interface></node>"#;
