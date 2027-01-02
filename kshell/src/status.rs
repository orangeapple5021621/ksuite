//! What the bar shows: time, load, browser, music and volume.

pub use crate::reader::*;
use crate::vpn::Tunnel;
use kit::battery::Battery;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const MEDIA_CHANGED: u32 = WM_APP + 5;

#[derive(Clone, Default, PartialEq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Status {
    pub cpu: u32,
    pub memory: u32,
    pub gpu: u32,
    pub clock: String,
    pub browser: Option<String>,
    pub media: Media,
    pub volume: f32,
    pub muted: bool,
    pub tunnel: Tunnel,
    /// Notifications that nobody has looked at, and whether they are kept off the screen.
    pub unseen: u32,
    pub quiet: bool,
    /// How many programs run in the background with an icon.
    pub programs: usize,
    pub battery: Option<Battery>,
}

impl Status {
    /// Takes over what Windows and Mullvad report by themselves. The load is left alone,
    /// as it means nothing when measured over the moment between two turns of the wheel.
    pub fn catch_up(&mut self) {
        self.media = MEDIA.lock().unwrap().clone();
        (self.volume, self.muted) = crate::volume::read();
        self.tunnel = crate::vpn::state();
        (self.unseen, self.quiet) = (crate::notices::unseen(), crate::notices::are_ours() && kit::notices::is_quiet());
        self.programs = crate::tray::count();
        self.battery = crate::battery::now();
    }
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

pub fn clock(long: bool, half_day: bool) -> String {
    let now = kit::clock::local(kit::clock::now());
    let time = time(&now, half_day);
    if long { format!("{}, {} {time}", weekday(&now), date(&now)) } else { time }
}

pub fn time(at: &SYSTEMTIME, half_day: bool) -> String {
    kit::clock::time(at.wHour, at.wMinute, half_day)
}

/// A time soon, with the day if it is another one.
pub fn moment(at: &SYSTEMTIME, half_day: bool) -> String {
    let time = time(at, half_day);
    if at.wDay == kit::clock::local(kit::clock::now()).wDay { time } else { format!("{} {time}", &weekday(at)[..3]) }
}

pub fn weekday(at: &SYSTEMTIME) -> &'static str {
    DAYS[at.wDayOfWeek as usize % 7]
}

pub fn date(at: &SYSTEMTIME) -> String {
    format!("{} {}", at.wDay, &MONTHS[(at.wMonth as usize).clamp(1, 12) - 1][..3])
}

static MEDIA: Mutex<Media> = Mutex::new(Media { title: String::new(), artist: String::new(), playing: false });
static MEDIA_ORDERS: Mutex<Option<Sender<Order>>> = Mutex::new(None);

#[derive(Clone, Copy)]
pub enum Order {
    Refresh,
    Toggle,
    Next,
    Previous,
}

pub fn media(order: Order) {
    if let Some(orders) = &*MEDIA_ORDERS.lock().unwrap() {
        let _ = orders.send(order);
    }
}

/// Whoever follows the players is told here what they should do.
pub fn take_orders() -> Receiver<Order> {
    let (sender, orders) = channel();
    *MEDIA_ORDERS.lock().unwrap() = Some(sender);
    orders
}

/// Whether the music is another one than before.
pub fn plays(now: Media) -> bool {
    let mut known = MEDIA.lock().unwrap();
    std::mem::replace(&mut *known, now.clone()) != now
}
