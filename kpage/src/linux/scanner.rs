//! Scanners through `scanimage`, which SANE brings along.

use crate::scanner::{Abilities, Bed, Choices, Colour, Heard, Known, Source, USUAL_DOTS};
use rustix::process::{kill_process, Pid, Signal};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::{Error, Result};

const PROGRAM: &str = "scanimage";
const MM: f32 = 25.4;
/// SANE's own words.
const IS_EMPTY: &str = "out of documents";
/// It has asked for all pages, whatever became of them.
const IS_OVER: &str = "Batch terminated";
const IS_AWAY: &str = "no such scanner";

fn program() -> Result<Command> {
    let path = kit::apps::find(PROGRAM).ok_or("Scanning needs the program scanimage, which is not installed. It is in sane-utils on Mint, and in sane on Arch")?;
    let mut command = Command::new(path);
    // What it says is read here, so it must not be translated.
    command.env("LC_ALL", "C").stdin(Stdio::null());
    Ok(command)
}

fn said(mut command: Command) -> Result<String> {
    let done = command.output()?;
    if !done.status.success() {
        return Err(complaint(&String::from_utf8_lossy(&done.stderr)).into());
    }
    Ok(String::from_utf8_lossy(&done.stdout).into_owned())
}

/// The last thing that it says about itself: `scanimage: sane_start: Document feeder jammed`.
fn complaint(said: &str) -> String {
    /// How it cleans up afterwards, and that a scanner only knows certain sizes.
    const ASIDE: [&str; 4] = ["received signal", "trying to stop", "aborting", "rounded value"];
    let own = said.split(['\n', '\r']).filter_map(|line| line.split_once("scanimage: ")).map(|(_, words)| words).rfind(|words| !ASIDE.iter().any(|aside| words.starts_with(aside)));
    own.unwrap_or("The scanner did not do it").trim().to_string()
}

pub fn all() -> Result<Vec<Known>> {
    let mut command = program()?;
    command.args(["-f", "%d%n%v %m%n"]);
    Ok(listed(&said(command)?))
}

/// Two lines for each. Webcams are in there, too, and a scanner that can be reached in two ways is there twice.
fn listed(said: &str) -> Vec<Known> {
    let lines: Vec<&str> = said.lines().collect();
    let pairs = lines.chunks_exact(2).filter(|pair| !pair[0].starts_with("v4l:"));
    let mut all: Vec<Known> = pairs.map(|pair| Known { id: pair[0].into(), name: pair[1].replace('_', " ").trim().into() }).collect();
    let names: Vec<String> = all.iter().map(|one| one.name.clone()).collect();
    for one in all.iter_mut().filter(|one| names.iter().filter(|name| **name == one.name).count() > 1) {
        one.name = format!("{} ({})", one.name, one.id);
    }
    all
}

/// Something that can be chosen, and what it may be.
#[derive(Clone, PartialEq, Debug)]
struct Choice {
    name: String,
    may_be: String,
    now: String,
}

impl Choice {
    fn values(&self) -> impl Iterator<Item = &str> {
        self.may_be.split('|').map(str::trim).filter(|value| !value.is_empty())
    }

    /// The number before a word such as `dpi`.
    fn number(text: &str) -> Option<f32> {
        let end = text.find(|sign: char| !sign.is_ascii_digit() && sign != '.' && sign != '-').unwrap_or(text.len());
        text[..end].trim_end_matches('.').parse().ok()
    }

    /// From the first to the last of `0..215.9mm`, or of a list.
    fn range(&self) -> Option<(f32, f32)> {
        if let Some((least, most)) = self.may_be.split_once("..") {
            return Some((Self::number(least)?, Self::number(most)?));
        }
        let all: Vec<f32> = self.values().filter_map(Self::number).collect();
        Some((all.iter().copied().reduce(f32::min)?, all.iter().copied().reduce(f32::max)?))
    }
}

/// Reads lines such as `    --resolution 75|150|300dpi [75]`. What cannot be chosen now is left out.
fn choices(said: &str) -> Vec<Choice> {
    said.lines().filter_map(|line| {
        let (words, now) = line.strip_prefix("    -")?.trim_end().strip_suffix(']')?.rsplit_once('[')?;
        let (name, may_be) = words.split_once([' ', '=', '[']).unwrap_or((words, ""));
        let may_be = may_be.split(" (in steps").next().unwrap_or_default().trim_matches(['(', ')', ' ', '=', '[', ']']);
        (now != "inactive").then(|| Choice { name: name.trim_start_matches('-').into(), may_be: may_be.into(), now: now.into() })
    }).collect()
}

fn named<'a>(all: &'a [Choice], name: &str) -> Option<&'a Choice> {
    all.iter().find(|choice| choice.name == name)
}

/// Scanners name their ways in words of their own.
fn colour_of(mode: &str) -> Option<Colour> {
    let mode = mode.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| mode.contains(word));
    match () {
        _ if has(&["color", "colour"]) => Some(Colour::Colour),
        _ if has(&["gray", "grey"]) => Some(Colour::Grey),
        _ if has(&["lineart", "black", "binary", "monochrome", "threshold"]) => Some(Colour::Black),
        _ => None,
    }
}

fn is_feeder(source: &str) -> bool {
    let source = source.to_lowercase();
    ["adf", "feeder"].iter().any(|word| source.contains(word))
}

fn is_both_sides(source: &str) -> bool {
    source.to_lowercase().contains("duplex")
}

/// One place to scan from, and what has to be said to do so.
#[derive(Clone, PartialEq, Debug, Default)]
struct Place {
    bed: Bed,
    source: Vec<String>,
    /// The same for both sides of a sheet.
    both_sides: Vec<String>,
    modes: Vec<(Colour, String)>,
    /// Whether these can be chosen: how fine a colour is, and a quick look.
    has_depth: bool,
    has_look: bool,
}

impl Place {
    fn of(all: &[Choice], source: Vec<String>, both_sides: Vec<String>) -> Self {
        let long = |name| named(all, name).and_then(Choice::range).map_or(0.0, |(_, most)| most / MM);
        let size = (long("x"), long("y"));
        let mut modes: Vec<(Colour, String)> = Vec::new();
        for mode in named(all, "mode").iter().flat_map(|choice| choice.values()) {
            if let Some(colour) = colour_of(mode).filter(|colour| modes.iter().all(|(own, _)| own != colour)) {
                modes.push((colour, mode.into()));
            }
        }
        modes.sort_by_key(|(colour, _)| *colour as u8);
        let colours = if modes.is_empty() { vec![Colour::Colour] } else { modes.iter().map(|(colour, _)| *colour).collect() };
        Self {
            bed: Bed {
                size: (if size.0 > 0.5 { size.0 } else { 8.5 }, if size.1 > 0.5 { size.1 } else { 11.7 }),
                dots: named(all, "resolution").map_or(vec![300], dots),
                colours,
                both_sides: !both_sides.is_empty(),
            },
            source,
            both_sides,
            modes,
            has_depth: named(all, "depth").is_some_and(|depth| depth.values().any(|value| Choice::number(value) == Some(8.0))),
            has_look: named(all, "preview").is_some(),
        }
    }
}

fn dots(choice: &Choice) -> Vec<i32> {
    let found: Vec<i32> = if choice.may_be.contains("..") {
        let (least, most) = choice.range().unwrap_or((300.0, 300.0));
        USUAL_DOTS.into_iter().filter(|dots| (least as i32..=most as i32).contains(dots)).collect()
    } else {
        let all: Vec<i32> = choice.values().filter_map(Choice::number).map(|dots| dots as i32).collect();
        let usual: Vec<i32> = USUAL_DOTS.into_iter().filter(|dots| all.contains(dots)).collect();
        if usual.is_empty() { all } else { usual }
    };
    if found.is_empty() { vec![Choice::number(&choice.now).map_or(300, |now| now as i32)] } else { found }
}

pub struct Scanner {
    id: String,
    glass: Option<Place>,
    feeder: Option<Place>,
    pub can: Abilities,
}

/// What a scanner can do, once it is asked to take pages from somewhere.
fn asked(id: &str, source: &[String]) -> Result<Vec<Choice>> {
    let mut command = program()?;
    command.args(["-d", id]).args(source).arg("-A");
    Ok(choices(&said(command)?))
}

/// What has to be said for the glass, for the feeder, and for both sides of what is in there.
fn places(all: &[Choice]) -> (Option<Vec<String>>, Option<(Vec<String>, Vec<String>)>) {
    let say = |name: &str, value: &str| vec![format!("--{name}={value}")];
    let Some(source) = named(all, "source").filter(|source| source.values().next().is_some()) else { return (Some(Vec::new()), None) };
    let glass = source.values().find(|value| !is_feeder(value)).map(|value| say("source", value));
    let one = source.values().find(|value| is_feeder(value) && !is_both_sides(value)).or_else(|| source.values().find(|value| is_feeder(value)));
    let feeder = one.map(|one| {
        let own = say("source", one);
        // Some have a source of its own for that, others something else to choose.
        let both = source.values().find(|value| is_feeder(value) && is_both_sides(value)).map(|value| say("source", value));
        let mode = || named(all, "adf-mode")?.values().find(|value| is_both_sides(value)).map(|value| [own.clone(), say("adf-mode", value)].concat());
        (own.clone(), both.or_else(mode).unwrap_or_default())
    });
    (glass, feeder)
}

impl Scanner {
    pub fn open(id: &str) -> Result<Self> {
        let all = asked(id, &[])?;
        let (glass, feeder) = places(&all);
        // Sizes and dots are often others there.
        let place = |source: Vec<String>, both: Vec<String>| -> Result<Place> {
            let own = if source.is_empty() { all.clone() } else { asked(id, &source)? };
            // What else there is to choose may only be there with this source.
            let both = if both.is_empty() { places(&own).1.map(|(_, both)| both).filter(|_| source.iter().any(|word| is_feeder(word))).unwrap_or_default() } else { both };
            Ok(Place::of(&own, source, both))
        };
        let glass = glass.map(|source| place(source, Vec::new())).transpose()?;
        let feeder = feeder.map(|(source, both)| place(source, both)).transpose()?;
        let can = Abilities { glass: glass.as_ref().map(|place| place.bed.clone()), feeder: feeder.as_ref().map(|place| place.bed.clone()) };
        Ok(Self { id: id.into(), glass, feeder, can })
    }

    /// Reads what lies there into files, one for each page. `tell` hears how far it is, and of each page that is done.
    pub fn read(&self, choices: &Choices, folder: &Path, is_look: bool, stop: Arc<AtomicBool>, tell: impl Fn(Heard) + Send + Sync + 'static) -> Result<()> {
        let place = match choices.source {
            Source::Glass => &self.glass,
            Source::Feeder => &self.feeder,
        };
        let place = place.as_ref().ok_or(IS_AWAY)?;
        let mut command = program()?;
        command.args(["-d", &self.id]).args(words(place, choices, is_look)).args(["--format=pnm", "--progress", "--batch=%d.pnm", "--batch-print"]);
        if choices.source == Source::Glass {
            command.arg("--batch-count=1");
        }
        let mut child = command.current_dir(folder).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let (names, mut err) = (child.stdout.take().ok_or(IS_AWAY)?, child.stderr.take().ok_or(IS_AWAY)?);
        let tell = Arc::new(tell);
        let (own, folder, is_over) = (tell.clone(), folder.to_path_buf(), Arc::new(AtomicBool::new(false)));
        let over = is_over.clone();
        let pages = std::thread::spawn(move || BufReader::new(names).lines().map_while(std::io::Result::ok).for_each(|name| own(Heard::Page(folder.join(name.trim())))));
        let listener = std::thread::spawn(move || {
            let (mut progress, mut bytes, mut said) = (Progress::default(), [0; 512], String::new());
            while let Ok(count @ 1..) = err.read(&mut bytes) {
                let text = String::from_utf8_lossy(&bytes[..count]);
                if let Some((page, part)) = progress.hear(&text) {
                    tell(Heard::Part(page, part));
                }
                said += &text;
                over.store(said.contains(IS_OVER), Relaxed);
            }
            said
        });
        let end = ended(&mut child, &stop, &is_over)?;
        let (said, _) = (listener.join().unwrap_or_default(), pages.join());
        let why = complaint(&said);
        match () {
            _ if stop.load(Relaxed) => Ok(()),
            // It may end as if all were well although the scanner has given up, and the other way round.
            _ if (end.success() || is_over.load(Relaxed)) && !why.starts_with("sane_") => Ok(()),
            _ => Err(why.into()),
        }
    }
}

/// Waits until it is done, or stops it. It may end the page that it is at, or some scanners do not listen any more afterwards.
fn ended(child: &mut std::process::Child, stop: &AtomicBool, is_over: &AtomicBool) -> Result<std::process::ExitStatus> {
    /// It can get stuck while it cleans up.
    const PATIENCE: Duration = Duration::from_secs(5);
    let mut since: Option<Instant> = None;
    loop {
        if let Some(end) = child.try_wait()? {
            return Ok(end);
        }
        match since {
            None if stop.load(Relaxed) => {
                let _ = kill_process(Pid::from_child(child), Signal::INT);
                since = Some(Instant::now());
            }
            None if is_over.load(Relaxed) => since = Some(Instant::now()),
            Some(since) if since.elapsed() > PATIENCE => child.kill()?,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// How a scan is asked for.
fn words(place: &Place, choices: &Choices, is_look: bool) -> Vec<String> {
    let mut words = if choices.both_sides && !place.both_sides.is_empty() { place.both_sides.clone() } else { place.source.clone() };
    words.extend(place.modes.iter().find(|(colour, _)| *colour == choices.colour).map(|(_, mode)| format!("--mode={mode}")));
    if place.has_depth && choices.colour != Colour::Black {
        words.push("--depth=8".into());
    }
    if place.has_look && is_look {
        words.push("--preview=yes".into());
    }
    words.push(format!("--resolution={}", choices.dots));
    let (w, h) = place.bed.size;
    let [x, y, w, h] = choices.area.map_or([0.0, 0.0, w, h], |[x, y, own_w, own_h]| [x.clamp(0.0, (w - own_w).max(0.0)), y.clamp(0.0, (h - own_h).max(0.0)), own_w.min(w), own_h.min(h)]);
    for (name, inches) in [("-l", x), ("-t", y), ("-x", w), ("-y", h)] {
        words.extend([name.to_string(), format!("{:.2}", inches * MM)]);
    }
    words
}

/// Which page it is at, and how much of it is there.
#[derive(Default)]
struct Progress {
    pages: usize,
    /// The beginning of a line whose end is still to come.
    rest: String,
}

impl Progress {
    fn hear(&mut self, said: &str) -> Option<(usize, f32)> {
        self.rest += said;
        let whole = self.rest.rfind(['\r', '\n'])?;
        let lines: String = self.rest.drain(..=whole).collect();
        let mut part = None;
        for line in lines.split(['\r', '\n']) {
            if line.starts_with("Scanned page") {
                self.pages += 1;
            } else if let Some(now) = line.strip_prefix("Progress: ").and_then(Choice::number) {
                part = Some((self.pages, (now / 100.0).clamp(0.0, 1.0)));
            }
        }
        part
    }
}

/// What to say of one that is not there any more.
pub fn offline() -> Error {
    IS_AWAY.into()
}

/// Whether that only means that the feeder is empty.
pub fn is_end(problem: &Error) -> bool {
    problem.to_string().contains(IS_EMPTY)
}

pub fn in_words(problem: &Error) -> String {
    const WORDS: [(&str, &str); 9] = [
        (IS_EMPTY, "There is no paper in the feeder"),
        ("feeder jammed", "Paper is stuck in the scanner"),
        ("cover is open", "The scanner is open"),
        ("Device busy", "The scanner is busy"),
        ("during device I/O", "The scanner does not answer"),
        ("Access to resource has been denied", "This user may not use the scanner"),
        (IS_AWAY, "The scanner is switched off or not connected"),
        ("open of device", "The scanner is switched off or not connected"),
        ("not supported", "The scanner can't do that"),
    ];
    let said = problem.to_string();
    WORDS.iter().find(|(own, _)| said.contains(own)).map_or_else(|| said.rsplit(": ").next().unwrap_or(&said).to_string(), |(_, words)| (*words).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "Output format is not set, using pnm as a default.\n\nAll options specific to device `x':\n  Scan Mode:\n    --mode Lineart|Gray|Color [Lineart]\n        Selects the scan mode (e.g., lineart, monochrome, or color).\n    --depth 1|8|16 [8]\n    --resolution 75|150|300|301|600dpi [75]\n    --source Flatbed|ADF|ADF Duplex [Flatbed]\n    --test[=(yes|no)] [no]\n    --speed[=(yes|no)] [inactive]\n  Geometry:\n    -l 0..215.9mm (in steps of 0.1) [0]\n    -x 0..215.9mm (in steps of 0.1) [215.9]\n    -y 0..297mm [297]\n";

    #[test]
    fn what_a_scanner_can_do_is_read() {
        let all = choices(SAID);
        assert_eq!(all.iter().map(|choice| &*choice.name).collect::<Vec<_>>(), ["mode", "depth", "resolution", "source", "test", "l", "x", "y"]);
        assert_eq!(all[4], Choice { name: "test".into(), may_be: "yes|no".into(), now: "no".into() });
        let (glass, feeder) = places(&all);
        assert_eq!((glass.clone().unwrap(), feeder.unwrap()), (vec!["--source=Flatbed".to_string()], (vec!["--source=ADF".into()], vec!["--source=ADF Duplex".into()])));
        let place = Place::of(&all, glass.unwrap(), Vec::new());
        assert_eq!((place.bed.dots, place.bed.colours, place.has_depth, place.has_look), (vec![75, 150, 300, 600], vec![Colour::Colour, Colour::Grey, Colour::Black], true, false));
        assert!((place.bed.size.0 - 8.5).abs() < 0.01 && (place.bed.size.1 - 11.69).abs() < 0.01);
    }

    #[test]
    fn a_scan_is_asked_for_in_its_own_words() {
        let place = Place::of(&choices(SAID), vec!["--source=ADF".into()], vec!["--source=ADF Duplex".into()]);
        let all = Choices { source: Source::Feeder, both_sides: true, colour: Colour::Black, dots: 300, area: None };
        assert_eq!(words(&place, &all, true).join(" "), "--source=ADF Duplex --mode=Lineart --resolution=300 -l 0.00 -t 0.00 -x 215.90 -y 297.00");
        let part = Choices { both_sides: false, colour: Colour::Grey, area: Some([7.0, 1.0, 3.0, 2.0]), ..all };
        assert_eq!(words(&place, &part, false).join(" "), "--source=ADF --mode=Gray --depth=8 --resolution=300 -l 139.70 -t 25.40 -x 76.20 -y 50.80", "pushed back onto it");
    }

    #[test]
    fn a_scanner_without_choices_has_a_glass() {
        let place = |said: &str| Place::of(&choices(said), places(&choices(said)).0.unwrap(), Vec::new());
        assert_eq!(place("    --resolution 1..1200dpi (in steps of 1) [50]\n").bed.dots, USUAL_DOTS);
        assert_eq!(place("    --resolution 240dpi [240]\n").bed.dots, [240]);
        assert_eq!((place("").bed.dots, place("").bed.size, place("").bed.colours), (vec![300], (8.5, 11.7), vec![Colour::Colour]));
    }

    #[test]
    fn both_sides_may_be_something_else_to_choose() {
        let all = choices("    --source Flatbed|Automatic Document Feeder [Flatbed]\n    --adf-mode Simplex|Duplex [Simplex]\n");
        assert_eq!(places(&all).1.unwrap().1, ["--source=Automatic Document Feeder", "--adf-mode=Duplex"]);
    }

    #[test]
    fn it_is_heard_how_far_a_scan_is() {
        let mut progress = Progress::default();
        assert_eq!(progress.hear("Scanning page 1\nProgress: 12"), None);
        assert_eq!(progress.hear(".5%\rProgress: 50.0%\rProg"), Some((0, 0.5)));
        assert_eq!(progress.hear("ress: 100.0%\rScanned page 1. (scanner status = 5)\nScanning page 2\nProgress: 1.0%\r"), Some((1, 0.01)));
    }

    #[test]
    fn complaints_are_put_into_words() {
        let of = |said: &str| in_words(&complaint(said).into());
        assert_eq!(of("Progress: 0.0%scanimage: sane_read: Document feeder jammed\nscanimage: received signal 13\nscanimage: trying to stop scanner\nscanimage: aborting\n"), "Paper is stuck in the scanner");
        assert_eq!(of("scanimage: open of device a:b failed: Invalid argument"), "The scanner is switched off or not connected");
        assert_eq!(of("scanimage: sane_start: Something new"), "Something new");
        assert!(is_end(&complaint("Scanning page 3\nscanimage: sane_start: Document feeder out of documents\n").into()));
    }

    #[test]
    fn webcams_are_no_scanners() {
        let all = listed("test:0\nNoname frontend-tester\nv4l:/dev/video0\nNoname vivid\ntest:1\nNoname frontend-tester\nepson2:libusb:1:4\nEpson GT_1500\n");
        assert_eq!(all.iter().map(|one| &*one.name).collect::<Vec<_>>(), ["Noname frontend-tester (test:0)", "Noname frontend-tester (test:1)", "Epson GT 1500"]);
    }
}
