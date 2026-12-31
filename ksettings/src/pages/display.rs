//! Resolution, refresh rate, scale, brightness and HDR of every screen, and what they show together.

pub mod calibrate;
mod colours;
mod letters;
mod together;

use crate::night::{self, Night};
use crate::rows::{percent, Group, Row};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::ColorSystem::{WCS_PROFILE_MANAGEMENT_SCOPE, WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER};

/// Colour profiles are chosen for this person alone.
const MINE: WCS_PROFILE_MANAGEMENT_SCOPE = WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER;

/// How long a new picture stays without a yes. Afterwards the old one comes back by itself.
const TRIAL: Duration = Duration::from_secs(12);

/// What waits for a yes, and until when.
static WAITING: Mutex<Option<(Trial, Instant)>> = Mutex::new(None);

enum Trial {
    /// A screen whose new picture is not written down yet.
    Picture(String),
    /// What the screens have shown together before.
    Together(DISPLAYCONFIG_TOPOLOGY_ID),
}

const TURNS: [&str; 4] = ["Not at all", "A quarter to the left", "Upside down", "A quarter to the right"];
const SIDES: [&str; 4] = ["Left of the main one", "Right of the main one", "Above the main one", "Below the main one"];
const EVENINGS: [(u8, u8); 4] = [(20, 6), (21, 7), (22, 7), (23, 8)];

const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// Windows' own Settings reads and writes the scale with these two; they were never documented.
const GET_SCALE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(-3);
const SET_SCALE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(-4);

/// Steps are counted from the scale Windows recommends for the screen.
#[repr(C)]
#[derive(Default)]
struct ScaleSteps {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    lowest: i32,
    now: i32,
    highest: i32,
}

#[repr(C)]
#[derive(Default)]
struct NewScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    step: i32,
}

#[derive(Clone)]
struct Screen {
    /// Such as `\\.\DISPLAY1`.
    device: String,
    name: String,
    source: (LUID, u32),
    target: (LUID, u32),
}

pub fn read() -> Vec<Group> {
    let screens = screens();
    let mut groups: Vec<Group> = screens.iter().map(|screen| {
        let mut rows = rows(screen);
        rows.extend(place(screen, &screens));
        Group::new(screen.name.clone(), rows)
    }).collect();
    if let Some(row) = together::row() {
        groups.insert(0, Group::new("", vec![row]));
    }
    groups.push(Group::new("In the evening", night_light()));
    groups.push(Group::new("Letters", letters::rows()));
    groups
}

/// Each screen's name, how often a second it shows a new picture, and how often it could at this resolution.
pub fn rates() -> Vec<(String, u32, u32)> {
    screens().into_iter().filter_map(|screen| {
        let now = mode(&screen.device, ENUM_CURRENT_SETTINGS)?;
        let same = |other: &DEVMODEW| (other.dmPelsWidth, other.dmPelsHeight) == (now.dmPelsWidth, now.dmPelsHeight);
        let most = modes(&screen.device).into_iter().filter(same).map(|mode| mode.dmDisplayFrequency).max()?;
        Some((screen.name, now.dmDisplayFrequency, most.max(now.dmDisplayFrequency)))
    }).collect()
}

fn night_light() -> Vec<Row> {
    let now = night::read();
    let span = (night::COOLEST - night::WARMEST) as f32;
    let hours: Vec<Option<(u8, u8)>> = [None].into_iter().chain(EVENINGS.map(Some)).collect();
    let words = |hours: &Option<(u8, u8)>| hours.map_or("Never".into(), |(from, to)| format!("{from}:00 to {to}:00"));
    let mut choices = hours.clone();
    if !choices.contains(&now.hours) {
        choices.push(now.hours);
    }
    let chosen = choices.iter().position(|hours| *hours == now.hours).unwrap_or(0);
    vec![
        Row::switch("\u{F08C}", "Night light", now.on, move |on| night::write(Night { on, ..night::read() })).note("Warmer colours, easier on the eyes"),
        Row::level("\u{E706}", "How warm", (night::COOLEST - now.kelvin) as f32 / span, percent, move |at| {
            night::write(Night { kelvin: night::COOLEST - (at * span) as u16, ..night::read() });
        }),
        Row::pick("\u{E823}", "By itself", choices.iter().map(words).collect(), chosen, move |i| night::write(Night { hours: choices[i], ..night::read() })),
    ]
}

/// Where a screen stands, seen from the main one, and whether it is the main one.
fn place(screen: &Screen, all: &[Screen]) -> Vec<Row> {
    let area = |device: &str| mode(device, ENUM_CURRENT_SETTINGS).map(|mode| unsafe {
        let at = mode.Anonymous1.Anonymous2.dmPosition;
        (at.x, at.y, mode.dmPelsWidth as i32, mode.dmPelsHeight as i32)
    });
    let areas: Vec<(String, (i32, i32, i32, i32))> = all.iter().filter_map(|screen| Some((screen.device.clone(), area(&screen.device)?))).collect();
    let (Some(own), Some(main)) = (areas.iter().find(|(device, _)| *device == screen.device), areas.iter().find(|(_, area)| (area.0, area.1) == (0, 0))) else { return Vec::new() };
    if areas.len() < 2 {
        return Vec::new();
    }
    if own.0 == main.0 {
        return vec![Row::value("\u{E7F4}", "Main screen", "Yes")];
    }
    let (own, main) = (own.clone(), main.1);
    let side = side(own.1, main);
    let device = screen.device.clone();
    vec![
        Row::pick("\u{E7F4}", "Stands", SIDES.map(String::from).to_vec(), side, move |i| {
            if i != side {
                arrange(&[(device.clone(), beside(i, own.1, main))], None);
            }
        }),
        Row::button("\u{E7F4}", "Main screen", "Make it that", {
            let device = screen.device.clone();
            move || {
                let (x, y) = (own.1.0, own.1.1);
                let moved: Vec<(String, (i32, i32))> = areas.iter().map(|(device, area)| (device.clone(), (area.0 - x, area.1 - y))).collect();
                arrange(&moved, Some(&device));
            }
        }).note("New windows and games open there"),
    ]
}

fn side(own: (i32, i32, i32, i32), main: (i32, i32, i32, i32)) -> usize {
    match own {
        (x, _, w, _) if x + w <= main.0 => 0,
        (x, ..) if x >= main.0 + main.2 => 1,
        (_, y, _, h) if y + h <= main.1 => 2,
        _ => 3,
    }
}

fn beside(side: usize, own: (i32, i32, i32, i32), main: (i32, i32, i32, i32)) -> (i32, i32) {
    match side {
        0 => (main.0 - own.2, main.1),
        1 => (main.0 + main.2, main.1),
        2 => (main.0, main.1 - own.3),
        _ => (main.0, main.1 + main.3),
    }
}

/// Writes all places down first, so that Windows moves everything at once.
fn arrange(places: &[(String, (i32, i32))], main: Option<&str>) {
    for (device, (x, y)) in places {
        let mut new = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, dmFields: DM_POSITION, ..Default::default() };
        new.Anonymous1.Anonymous2.dmPosition = POINTL { x: *x, y: *y };
        let first = if main == Some(device) { CDS_SET_PRIMARY } else { CDS_TYPE(0) };
        unsafe { ChangeDisplaySettingsExW(&HSTRING::from(device.as_str()), Some(&new), None, CDS_UPDATEREGISTRY | CDS_NORESET | first, None) };
    }
    unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
}

fn rows(screen: &Screen) -> Vec<Row> {
    let mut rows = Vec::new();
    let modes = modes(&screen.device);
    if let Some(now) = mode(&screen.device, ENUM_CURRENT_SETTINGS) {
        let size = (now.dmPelsWidth, now.dmPelsHeight);
        let mut sizes: Vec<(u32, u32)> = modes.iter().map(|m| (m.dmPelsWidth, m.dmPelsHeight)).filter(|s| s.0 >= 1024 && s.1 >= 720).collect();
        sizes.push(size);
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        sizes.dedup();
        let options = sizes.iter().map(|(w, h)| format!("{w} \u{D7} {h}")).collect();
        let chosen = sizes.iter().position(|s| *s == size).unwrap_or(0);
        let (all, device) = (modes.clone(), screen.device.clone());
        rows.push(Row::pick("\u{E9A6}", "Resolution", options, chosen, move |i| {
            let fitting = all.iter().filter(|m| (m.dmPelsWidth, m.dmPelsHeight) == sizes[i]);
            let same = |m: &&DEVMODEW| (m.dmDisplayFrequency == now.dmDisplayFrequency, m.dmDisplayFrequency);
            if let Some(mode) = fitting.max_by_key(same) {
                try_out(&device, mode);
            }
        }));

        let mut rates: Vec<u32> = modes.iter().filter(|m| (m.dmPelsWidth, m.dmPelsHeight) == size).map(|m| m.dmDisplayFrequency).collect();
        rates.push(now.dmDisplayFrequency);
        rates.sort_unstable_by(|a, b| b.cmp(a));
        rates.dedup();
        let options = rates.iter().map(|rate| format!("{rate} Hz")).collect();
        let chosen = rates.iter().position(|rate| *rate == now.dmDisplayFrequency).unwrap_or(0);
        let device = screen.device.clone();
        rows.push(Row::pick("\u{E916}", "Refresh rate", options, chosen, move |i| {
            if let Some(mode) = modes.iter().find(|m| (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency) == (size.0, size.1, rates[i])) {
                try_out(&device, mode);
            }
        }));
    }
    rows.extend(scale(screen));
    rows.extend(dial(screen, "\u{E706}", "Brightness", Dial::Brightness));
    rows.extend(hdr(screen));
    rows.extend(turned(screen));
    rows.extend(colours::rows(screen));
    rows
}

/// For screens that stand on their side.
fn turned(screen: &Screen) -> Option<Row> {
    let now = mode(&screen.device, ENUM_CURRENT_SETTINGS)?;
    let turn = unsafe { now.Anonymous1.Anonymous2.dmDisplayOrientation.0 };
    let device = screen.device.clone();
    // Not every graphics card can do it.
    let quarter = turn_to(now, (turn + 1) % 4);
    if unsafe { ChangeDisplaySettingsExW(&HSTRING::from(device.as_str()), Some(&quarter), None, CDS_TEST, None) } != DISP_CHANGE_SUCCESSFUL {
        return None;
    }
    Some(Row::pick("\u{E7AD}", "Turned", TURNS.map(String::from).to_vec(), turn.min(3) as usize, move |i| try_out(&device, &turn_to(now, i as u32))))
}

/// The same picture, lying or standing. What was wide is high after a quarter.
fn turn_to(now: DEVMODEW, turn: u32) -> DEVMODEW {
    let mut new = now;
    let before = unsafe { now.Anonymous1.Anonymous2.dmDisplayOrientation.0 };
    if before % 2 != turn % 2 {
        (new.dmPelsWidth, new.dmPelsHeight) = (now.dmPelsHeight, now.dmPelsWidth);
    }
    new.Anonymous1.Anonymous2.dmDisplayOrientation = DEVMODE_DISPLAY_ORIENTATION(turn);
    new.dmFields |= DM_DISPLAYORIENTATION | DM_PELSWIDTH | DM_PELSHEIGHT;
    new
}

/// Shows a mode without saving it, until `keep` or `go_back`.
fn try_out(device: &str, mode: &DEVMODEW) {
    let shown = unsafe { ChangeDisplaySettingsExW(&HSTRING::from(device), Some(mode), None, CDS_TYPE(0), None) };
    if shown == DISP_CHANGE_SUCCESSFUL {
        wait_for_yes(Trial::Picture(device.into()));
    }
}

fn wait_for_yes(trial: Trial) {
    *WAITING.lock().unwrap() = Some((trial, Instant::now() + TRIAL));
}

/// Seconds left to say yes to a new picture.
pub fn seconds_left() -> Option<u64> {
    let waiting = WAITING.lock().unwrap();
    waiting.as_ref().map(|(_, until)| until.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64)
}

pub fn keep() {
    if let Some((Trial::Picture(device), _)) = WAITING.lock().unwrap().take() {
        if let Some(now) = mode(&device, ENUM_CURRENT_SETTINGS) {
            unsafe { ChangeDisplaySettingsExW(&HSTRING::from(device), Some(&now), None, CDS_UPDATEREGISTRY, None) };
        }
    }
}

pub fn go_back() {
    match WAITING.lock().unwrap().take() {
        // Without a mode Windows returns to the saved one.
        Some((Trial::Picture(device), _)) => _ = unsafe { ChangeDisplaySettingsExW(&HSTRING::from(device), None, None, CDS_TYPE(0), None) },
        Some((Trial::Together(before), _)) => _ = together::show(before),
        None => {}
    }
}

fn mode(device: &str, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(&HSTRING::from(device), which, &mut mode) }.as_bool().then_some(mode)
}

fn modes(device: &str) -> Vec<DEVMODEW> {
    (0..).map_while(|i| mode(device, ENUM_DISPLAY_SETTINGS_MODE(i))).filter(|m| m.dmBitsPerPel == 32).collect()
}

fn header<T>(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, (adapter, id): (LUID, u32)) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size_of::<T>() as u32, adapterId: adapter, id }
}

fn screens() -> Vec<Screen> {
    let (mut paths, mut modes) = (Vec::new(), Vec::new());
    unsafe {
        let (mut path_count, mut mode_count) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count).is_err() {
            return Vec::new();
        }
        paths.resize(path_count as usize, DISPLAYCONFIG_PATH_INFO::default());
        modes.resize(mode_count as usize, DISPLAYCONFIG_MODE_INFO::default());
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None).is_err() {
            return Vec::new();
        }
        paths.truncate(path_count as usize);
    }
    let words = |units: &[u16]| String::from_utf16_lossy(units).trim_end_matches('\0').to_string();
    let describe = |path: &DISPLAYCONFIG_PATH_INFO| {
        let source = (path.sourceInfo.adapterId, path.sourceInfo.id);
        let target = (path.targetInfo.adapterId, path.targetInfo.id);
        let mut from = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, source),
            ..Default::default()
        };
        let mut to = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, target),
            ..Default::default()
        };
        let found = unsafe { DisplayConfigGetDeviceInfo(&mut from.header) == 0 };
        let named = unsafe { DisplayConfigGetDeviceInfo(&mut to.header) == 0 };
        let name = if named { words(&to.monitorFriendlyDeviceName) } else { String::new() };
        found.then(|| Screen {
            device: words(&from.viewGdiDeviceName),
            name: if name.is_empty() { "Screen".into() } else { name },
            source,
            target,
        })
    };
    paths.iter().filter_map(describe).collect()
}

fn scale(screen: &Screen) -> Option<Row> {
    let mut steps = ScaleSteps { header: header::<ScaleSteps>(GET_SCALE, screen.source), ..Default::default() };
    if unsafe { DisplayConfigGetDeviceInfo(&mut steps.header) } != 0 {
        return None;
    }
    let recommended = steps.lowest.unsigned_abs() as usize;
    let count = (recommended + steps.highest.max(0) as usize + 1).min(SCALES.len());
    let chosen = (recommended as i32 + steps.now.clamp(steps.lowest, steps.highest.max(steps.lowest))) as usize;
    let word = |(i, scale): (usize, &u32)| if i == recommended { format!("{scale}% (best)") } else { format!("{scale}%") };
    let options: Vec<String> = SCALES[..count].iter().enumerate().map(word).collect();
    let source = screen.source;
    (chosen < options.len()).then(|| Row::pick("\u{E8E9}", "Size of text and apps", options, chosen, move |i| {
        let new = NewScale { header: header::<NewScale>(SET_SCALE, source), step: i as i32 - recommended as i32 };
        unsafe { DisplayConfigSetDeviceInfo(&new.header) };
    }))
}

fn hdr(screen: &Screen) -> Option<Row> {
    let kind = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
    let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(kind, screen.target),
        ..Default::default()
    };
    let answered = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == 0;
    let bits = unsafe { info.Anonymous.value };
    let target = screen.target;
    (answered && bits & 1 != 0).then(|| Row::switch("\u{E793}", "HDR", bits & 2 != 0, move |on| {
        let kind = DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
        let mut state = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
            header: header::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>(kind, target),
            ..Default::default()
        };
        state.Anonymous.value = on as u32;
        unsafe { DisplayConfigSetDeviceInfo(&state.header) };
    }))
}

/// What a screen has buttons for itself.
#[derive(Clone, Copy)]
enum Dial {
    Brightness,
    Contrast,
}

impl Dial {
    /// The lowest, the present and the highest value.
    fn read(self, monitor: HANDLE) -> Option<(u32, u32, u32)> {
        let (mut lowest, mut now, mut highest) = (0, 0, 0);
        let done = unsafe {
            match self {
                Self::Brightness => GetMonitorBrightness(monitor, &mut lowest, &mut now, &mut highest),
                Self::Contrast => GetMonitorContrast(monitor, &mut lowest, &mut now, &mut highest),
            }
        };
        (done != 0).then_some((lowest, now, highest))
    }

    fn set(self, monitor: HANDLE, value: u32) {
        unsafe {
            match self {
                Self::Brightness => SetMonitorBrightness(monitor, value),
                Self::Contrast => SetMonitorContrast(monitor, value),
            }
        };
    }
}

/// Set through the cable of the screen. Not every screen listens.
fn dial(screen: &Screen, glyph: &'static str, title: &str, dial: Dial) -> Option<Row> {
    let (lowest, now, highest) = with_monitor(&screen.device, |monitor| dial.read(monitor))??;
    let span = highest.checked_sub(lowest).filter(|span| *span > 0)? as f32;
    let device = screen.device.clone();
    let at = now.saturating_sub(lowest) as f32 / span;
    Some(Row::level(glyph, title, at, percent, move |at| {
        with_monitor(&device, |monitor| dial.set(monitor, lowest + (at * span).round() as u32));
    }))
}

/// What people want close at hand: how bright each screen is, and what they show together.
pub fn at_hand() -> Vec<Row> {
    let screens = screens();
    let title = |screen: &Screen| if screens.len() == 1 { "Brightness".to_string() } else { format!("Brightness of {}", screen.name) };
    screens.iter().filter_map(|screen| dial(screen, "\u{E706}", &title(screen), Dial::Brightness)).chain(together::row()).collect()
}

fn with_monitor<T>(device: &str, job: impl FnOnce(HANDLE) -> T) -> Option<T> {
    unsafe {
        let at = mode(device, ENUM_CURRENT_SETTINGS)?.Anonymous1.Anonymous2.dmPosition;
        let screen = MonitorFromPoint(POINT { x: at.x, y: at.y }, MONITOR_DEFAULTTONEAREST);
        let mut monitors = [PHYSICAL_MONITOR::default()];
        GetPhysicalMonitorsFromHMONITOR(screen, &mut monitors).ok()?;
        let result = job(monitors[0].hPhysicalMonitor);
        let _ = DestroyPhysicalMonitors(&monitors);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn_swaps_the_sides() {
        let now = DEVMODEW { dmPelsWidth: 2560, dmPelsHeight: 1440, ..Default::default() };
        let shape = |mode: &DEVMODEW| (mode.dmPelsWidth, mode.dmPelsHeight, unsafe { mode.Anonymous1.Anonymous2.dmDisplayOrientation.0 });
        let left = turn_to(now, 1);
        assert_eq!([shape(&left), shape(&turn_to(left, 3)), shape(&turn_to(left, 2)), shape(&turn_to(now, 2))], [(1440, 2560, 1), (1440, 2560, 3), (2560, 1440, 2), (2560, 1440, 2)]);
    }

    #[test]
    fn a_screen_stands_where_it_was_put() {
        let (main, own) = ((0, 0, 2560, 1440), (2560, 200, 1920, 1080));
        assert_eq!(side(own, main), 1);
        for i in 0..4 {
            let (x, y) = beside(i, own, main);
            assert_eq!(side((x, y, own.2, own.3), main), i);
        }
    }
}
