//! Sets the colours of a screen right by eye, instead of `dccw.exe`. What comes out is a colour profile, whose curves
//! Windows loads into the graphics card whenever somebody signs in.

use super::{dial, screens, Dial, Screen};
use crate::pages::tools::{ask, complain};
use crate::rows::{percent, Chart, Group, Row};
use kit::registry::{text, USER};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC};
use windows::Win32::UI::ColorSystem::*;

const KEY: &str = r"Software\ksuite\Screens";
/// How far the middle tones go in both directions.
const SPAN: f32 = 0.5;
/// How much of a colour is left at the least.
const LEAST: f32 = 0.7;
const COLOURS: [&str; 3] = ["Red", "Green", "Blue"];

/// What was tried but not kept yet, by the name of the screen.
static TRIED: Mutex<Vec<(String, Tone)>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, PartialEq, Debug)]
struct Tone {
    /// 1 leaves the middle tones as they are, more makes them brighter.
    middle: f32,
    colours: [f32; 3],
}

const PLAIN: Tone = Tone { middle: 1.0, colours: [1.0; 3] };

type Curves = [[u16; 256]; 3];

impl Tone {
    fn curves(&self) -> Curves {
        self.colours.map(|most| std::array::from_fn(|i| ((i as f32 / 255.0).powf(1.0 / self.middle) * most * 65535.0).round() as u16))
    }

    fn written(&self) -> String {
        let [red, green, blue] = self.colours;
        format!("{:.3} {red:.3} {green:.3} {blue:.3}", self.middle)
    }

    fn understood(words: &str) -> Option<Self> {
        let all: Vec<f32> = words.split(' ').map_while(|word| word.parse().ok()).collect();
        let [middle, red, green, blue] = all[..] else { return None };
        Some(Self { middle: middle.clamp(1.0 - SPAN, 1.0 + SPAN), colours: [red, green, blue].map(|most| most.clamp(LEAST, 1.0)) })
    }
}

pub fn read() -> Vec<Group> {
    let mut groups = vec![Group::charts("Move the sliders until the squares are as they should be", vec![
        Row::chart(Chart::Middle, "Middle tones", "The square disappears from a little way off"),
        Row::chart(Chart::Dark, "Dark", "Each square can just be told from the black"),
        Row::chart(Chart::Light, "Light", "Each square can just be told from the white"),
        Row::chart(Chart::Grey, "Grey", "No square looks red, green or blue"),
    ])];
    groups.extend(screens().iter().map(|screen| Group::new(screen.name.clone(), rows(screen))));
    groups
}

fn rows(screen: &Screen) -> Vec<Row> {
    let (now, kept) = (now(screen), kept(screen));
    let change = |how: fn(&mut Tone, usize, f32), which: usize| {
        let screen = screen.clone();
        move |at: f32| {
            let mut tone = self::now(&screen);
            how(&mut tone, which, at);
            attempt(&screen, tone);
        }
    };
    let mut rows: Vec<Row> = [
        dial(screen, "\u{E706}", "Brightness", Dial::Brightness).map(|row| row.note("Of the screen itself. For the dark squares")),
        dial(screen, "\u{E793}", "Contrast", Dial::Contrast).map(|row| row.note("Of the screen itself. For the light squares")),
    ].into_iter().flatten().collect();
    if rows.is_empty() {
        rows.push(Row::value("\u{E706}", "Brightness and contrast", "On the screen").note("This one only takes them from its own buttons. Set them first"));
    }
    let signed = |at: f32| format!("{:+.0}", (at - 0.5) * 100.0);
    rows.push(Row::level("\u{E790}", "Middle tones", (now.middle - 1.0) / (SPAN * 2.0) + 0.5, signed, change(|tone, _, at| tone.middle = 1.0 + (at - 0.5) * SPAN * 2.0, 0)));
    for (i, name) in COLOURS.into_iter().enumerate() {
        rows.push(Row::level("\u{E790}", name, (now.colours[i] - LEAST) / (1.0 - LEAST), |at| percent(LEAST + at * (1.0 - LEAST)), change(|tone, i, at| tone.colours[i] = LEAST + at * (1.0 - LEAST), i)));
    }
    if now != kept.unwrap_or(PLAIN) {
        let screen = screen.clone();
        rows.push(Row::button("\u{E74E}", "Keep it like that", "Keep", move || keep(&screen, now)).note("Otherwise it ends when you sign out"));
    }
    if kept.is_some() || now != PLAIN {
        let screen = screen.clone();
        rows.push(Row::button("\u{E777}", "As it was before", "Take back", move || take_back(&screen)));
    }
    rows
}

fn kept(screen: &Screen) -> Option<Tone> {
    Tone::understood(&text(USER, KEY, &screen.name)?)
}

fn now(screen: &Screen) -> Tone {
    let tried = TRIED.lock().unwrap().iter().find(|(name, _)| *name == screen.name).map(|(_, tone)| *tone);
    tried.or_else(|| kept(screen)).unwrap_or(PLAIN)
}

fn remember(screen: &Screen, tone: Option<Tone>) {
    let mut tried = TRIED.lock().unwrap();
    tried.retain(|(name, _)| *name != screen.name);
    tried.extend(tone.map(|tone| (screen.name.clone(), tone)));
}

fn attempt(screen: &Screen, tone: Tone) {
    if show(screen, &tone.curves()) {
        remember(screen, Some(tone));
    } else {
        complain("This screen takes nothing from the graphics card, or not that much");
    }
}

fn show(screen: &Screen, curves: &Curves) -> bool {
    unsafe {
        let device = HSTRING::from(screen.device.as_str());
        let card = CreateDCW(&device, &device, PCWSTR::null(), None);
        let done = SetDeviceGammaRamp(card, curves.as_ptr().cast()).as_bool();
        let _ = DeleteDC(card);
        done
    }
}

/// Each keeping gets a file of its own, because Windows remembers what a name once stood for.
fn keep(screen: &Screen, tone: Tone) {
    let old = profiles_by_eye(screen);
    let number = (1..).find(|number| !old.contains(&file_name(&screen.name, *number))).unwrap_or(1);
    let file = std::env::temp_dir().join(file_name(&screen.name, number));
    let done = std::fs::write(&file, profile(&screen.name, &tone.curves())).is_ok() && super::colours::add(screen, &file).is_ok();
    let _ = std::fs::remove_file(&file);
    if !done {
        return complain("Windows did not take the colour profile");
    }
    old.iter().for_each(|name| super::colours::remove(screen, name));
    kit::registry::set_text(KEY, &screen.name, &tone.written());
    remember(screen, None);
    let mut loads = BOOL(0);
    if !unsafe { WcsGetCalibrationManagementState(&mut loads) }.as_bool() || !loads.as_bool() {
        ask(&["load colours"]);
    }
    show(screen, &tone.curves());
}

/// Has Windows load the curves of profiles when somebody signs in.
pub fn load_at_start() -> bool {
    unsafe { WcsSetCalibrationManagementState(true) }.as_bool()
}

fn take_back(screen: &Screen) {
    profiles_by_eye(screen).iter().for_each(|name| super::colours::remove(screen, name));
    kit::registry::forget(KEY, &screen.name);
    remember(screen, None);
    show(screen, &PLAIN.curves());
}

fn file_name(screen: &str, number: u32) -> String {
    let name: String = screen.chars().filter(|c| c.is_ascii_alphanumeric() || " -_".contains(*c)).collect();
    format!("{} by eye {number}.icm", if name.trim().is_empty() { "Screen" } else { name.trim() })
}

fn profiles_by_eye(screen: &Screen) -> Vec<String> {
    let begin = file_name(&screen.name, 0).trim_end_matches("0.icm").to_string();
    super::colours::profiles(screen).into_iter().filter(|name| name.starts_with(&begin)).collect()
}

/// A colour profile with the colours of sRGB and these curves for the graphics card.
fn profile(name: &str, curves: &Curves) -> Vec<u8> {
    const HEAD: usize = 128;
    const GAMMA: u16 = 0x0233;
    let place = |x: u32, y: u32, z: u32| [&b"XYZ \0\0\0\0"[..], &x.to_be_bytes(), &y.to_be_bytes(), &z.to_be_bytes()].concat();
    let ascii: Vec<u8> = name.bytes().filter(|byte| byte.is_ascii_graphic() || *byte == b' ').chain(*b" by eye\0").collect();
    let described = [b"desc\0\0\0\0", &(ascii.len() as u32).to_be_bytes()[..], &ascii, &[0; 4 + 4 + 2 + 1 + 67]].concat();
    let curve = [&b"curv\0\0\0\0\0\0\0\x01"[..], &GAMMA.to_be_bytes()].concat();
    let card: Vec<u8> = b"vcgt\0\0\0\0\0\0\0\0\0\x03\x01\0\0\x02".iter().copied().chain(curves.iter().flatten().flat_map(|value| value.to_be_bytes())).collect();
    let tags: [(&[u8; 4], Vec<u8>); 10] = [
        (b"desc", described),
        (b"cprt", b"text\0\0\0\0Free to use\0".to_vec()),
        (b"wtpt", place(0xF351, 0x10000, 0x116CC)),
        (b"rXYZ", place(0x6FA2, 0x38F5, 0x0390)),
        (b"gXYZ", place(0x6299, 0xB785, 0x18DA)),
        (b"bXYZ", place(0x24A0, 0x0F84, 0xB6CF)),
        (b"rTRC", curve.clone()),
        (b"gTRC", curve.clone()),
        (b"bTRC", curve),
        (b"vcgt", card),
    ];
    let (mut list, mut data) = ((tags.len() as u32).to_be_bytes().to_vec(), Vec::new());
    let begin = HEAD + 4 + tags.len() * 12;
    for (tag, bytes) in &tags {
        list.extend(*tag);
        list.extend(((begin + data.len()) as u32).to_be_bytes());
        list.extend((bytes.len() as u32).to_be_bytes());
        data.extend(bytes);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut head = [0u8; HEAD];
    let mut put = |at: usize, bytes: &[u8]| head[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &((begin + data.len()) as u32).to_be_bytes());
    put(8, &[2, 0x10]);
    put(12, b"mntrRGB XYZ ");
    put(24, &[0x07, 0xEA, 0, 12, 0, 30]);
    put(36, b"acspMSFT");
    put(68, &[0, 0, 0xF6, 0xD6, 0, 1, 0, 0, 0, 0, 0xD3, 0x2D]);
    [&head[..], &list, &data].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_curves_change_nothing_and_brighter_ones_only_the_middle() {
        let plain = PLAIN.curves();
        assert!((0..256).all(|i| plain[0][i] == (i * 257) as u16));
        let bright = Tone { middle: 1.2, colours: [1.0, 0.8, 1.0] }.curves();
        assert!(bright[0][0] == 0 && bright[0][255] == 65535 && bright[0][128] > plain[0][128]);
        assert_eq!(bright[1][255], 52428);
    }

    #[test]
    fn a_tone_is_understood_again() {
        let tone = Tone { middle: 1.125, colours: [1.0, 0.85, 0.7] };
        assert_eq!(Tone::understood(&tone.written()), Some(tone));
        assert_eq!((Tone::understood("1 2"), Tone::understood("x")), (None, None));
        assert_eq!(Tone::understood("9 0 1 1"), Some(Tone { middle: 1.5, colours: [0.7, 1.0, 1.0] }));
    }

    #[test]
    fn a_profile_is_whole_and_windows_opens_it() {
        let bytes = profile("AOC 24G2", &PLAIN.curves());
        assert_eq!((u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize, &bytes[36..40]), (bytes.len(), &b"acsp"[..]));
        let about = PROFILE { dwType: PROFILE_MEMBUFFER, pProfileData: bytes.as_ptr() as *mut _, cbDataSize: bytes.len() as u32 };
        unsafe {
            let opened = OpenColorProfileW(&about, PROFILE_READ, 0, 3);
            let mut valid = BOOL(0);
            assert!(opened != 0 && IsColorProfileValid(opened, &mut valid).as_bool() && valid.as_bool());
            let _ = CloseColorProfile(Some(opened));
        }
        assert_eq!(file_name("AOC 24G2/?", 3), "AOC 24G2 by eye 3.icm");
    }

    /// Changes the colours of the first screen for a moment.
    #[test]
    #[ignore]
    fn colours_are_kept_and_taken_back() {
        crate::worker::prepare();
        let screen = screens().remove(0);
        attempt(&screen, Tone { middle: 1.1, colours: [1.0, 0.95, 0.9] });
        println!("the card takes it: {}", now(&screen) != PLAIN);
        for _ in 0..2 {
            keep(&screen, Tone { middle: 1.1, colours: [1.0, 0.95, 0.9] });
            assert_eq!((profiles_by_eye(&screen).len(), kept(&screen).map(|tone| tone.middle)), (1, Some(1.1)));
        }
        println!("{:?}", profiles_by_eye(&screen));
        take_back(&screen);
        assert!(profiles_by_eye(&screen).is_empty() && kept(&screen).is_none());
    }
}
