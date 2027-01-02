//! What the kernel says about the computer and everything that runs.

use crate::sample::{Process, Program};
use kit::apps;
use rustix::param::{clock_ticks_per_second, page_size};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

/// How much memory is in use, and how much there is.
pub fn memory() -> (u64, u64) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let said = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024;
    let all = said("MemTotal:");
    (all.saturating_sub(said("MemAvailable:")), all)
}

/// How much is free on the disk that matters most, and how large it is.
pub fn disk() -> (u64, u64) {
    let home = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
    rustix::fs::statvfs(&home).map_or((0, 0), |about| (about.f_bavail * about.f_frsize, about.f_blocks * about.f_frsize))
}

/// For how many seconds the computer has been running.
pub fn uptime() -> u64 {
    let text = fs::read_to_string("/proc/uptime").unwrap_or_default();
    text.split('.').next().and_then(|seconds| seconds.parse().ok()).unwrap_or(0)
}

/// How many bytes have come and gone over the network.
pub fn traffic() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/net/dev").ok()?;
    let is_real = |name: &str| Path::new("/sys/class/net").join(name).join("device").exists();
    Some(added(&text, is_real))
}

/// Tunnels and bridges would count traffic twice.
fn added(text: &str, is_real: impl Fn(&str) -> bool) -> (u64, u64) {
    let lines = text.lines().filter_map(|line| line.split_once(':')).filter(|(name, _)| is_real(name.trim()));
    lines.fold((0, 0), |total, (_, numbers)| {
        let number = |at: usize| numbers.split_whitespace().nth(at).and_then(|number| number.parse::<u64>().ok()).unwrap_or(0);
        (total.0 + number(0), total.1 + number(8))
    })
}

pub fn processor_name() -> String {
    let full = kit::cpu::name();
    let short = ["(R)", "(TM)", "(tm)", "Intel ", "AMD ", " Processor"].iter().fold(full, |name, extra| name.replace(extra, ""));
    let short = short.split_once("Gen ").map_or(short.as_str(), |(_, rest)| rest);
    let is_count = |word: &&str| !word.ends_with("-Core");
    let short = short.split(" CPU").next().unwrap_or(short).split(" @").next().unwrap_or(short);
    short.split_whitespace().filter(is_count).collect::<Vec<_>>().join(" ")
}

/// The first line that the kernel writes about a process.
pub struct Line {
    pub id: u32,
    pub word: String,
    pub state: char,
    pub parent: u32,
    is_kernel: bool,
    ticks: u64,
    threads: u32,
    pub started: u64,
}

/// The parts of the kernel count as one process, which is this one.
const KERNEL: u32 = 2;

impl Line {
    pub fn of(id: u32) -> Option<Self> {
        Self::read(&String::from_utf8_lossy(&fs::read(format!("/proc/{id}/stat")).ok()?))
    }

    fn read(text: &str) -> Option<Self> {
        const IS_KERNEL: u64 = 0x0020_0000;
        // A name may have spaces and brackets in it.
        let (id, rest) = text.split_once(" (")?;
        let (word, rest) = rest.rsplit_once(") ")?;
        let all: Vec<&str> = rest.split_whitespace().collect();
        let number = |at: usize| all.get(at)?.parse::<u64>().ok();
        Some(Self {
            id: id.parse().ok()?,
            word: word.into(),
            state: all.first()?.chars().next()?,
            parent: number(1)? as u32,
            is_kernel: number(6)? & IS_KERNEL != 0,
            ticks: number(11)? + number(12)?,
            threads: number(17)? as u32,
            started: number(19)?,
        })
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.state, 'T' | 't')
    }
}

/// What is found out about a process once.
#[derive(Clone)]
struct About {
    /// A process takes another name when it becomes another program.
    word: String,
    file: String,
    path: String,
    user: u32,
}

/// All that runs.
#[derive(Default)]
pub struct Source {
    lines: Vec<Line>,
    /// How long each process had worked, and when that was.
    used: HashMap<(u32, u64), u64>,
    since: Option<Instant>,
    known: HashMap<(u32, u64), About>,
    users: HashMap<u32, String>,
}

impl Source {
    pub fn read(&mut self) -> bool {
        let Ok(all) = fs::read_dir("/proc") else { return false };
        let ids = all.flatten().filter_map(|one| one.file_name().to_str()?.parse::<u32>().ok());
        let (kernel, mut lines): (Vec<Line>, Vec<Line>) = ids.filter_map(Line::of).partition(|line| line.is_kernel);
        if let Some(first) = kernel.iter().find(|line| line.id == KERNEL) {
            lines.push(Line { id: KERNEL, word: "System".into(), state: 'S', parent: 0, is_kernel: true, started: first.started, ticks: kernel.iter().map(|line| line.ticks).sum(), threads: kernel.len() as u32 });
        }
        self.lines = lines;
        true
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.lines.len()
    }

    /// Starts counting anew what each of them does.
    pub fn forget(&mut self) {
        (self.used, self.since) = (HashMap::new(), None);
    }

    /// What every process does, from the last reading.
    pub fn measure(&mut self) -> Vec<Process> {
        let now = Instant::now();
        let seconds = self.since.replace(now).map_or(f64::INFINITY, |since| (now - since).as_secs_f64().max(0.001));
        let cores = std::thread::available_parallelism().map_or(1, |count| count.get());
        let could = seconds * clock_ticks_per_second() as f64 * cores as f64;
        let before = std::mem::take(&mut self.used);
        let mut known = std::mem::take(&mut self.known);
        let mut all = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let key = (line.id, line.started);
            let about = known.remove(&key).filter(|about| about.word == line.word).unwrap_or_else(|| About::find(line));
            let worked = before.get(&key).map_or(0, |before| line.ticks.saturating_sub(*before));
            self.used.insert(key, line.ticks);
            all.push(Process {
                id: line.id,
                parent: line.parent,
                file: about.file.clone(),
                path: about.path.clone(),
                cpu: (worked as f64 / could).min(1.0) as f32,
                memory: memory_of(line),
                threads: line.threads,
                started: line.started,
                is_paused: line.is_paused(),
                ..Default::default()
            });
            self.known.insert(key, about);
        }
        all
    }

    /// Who runs each of them.
    pub fn name(&mut self, all: &mut [Process]) {
        for process in all {
            let Some(about) = self.known.get(&(process.id, process.started)) else { continue };
            process.user = self.users.entry(about.user).or_insert_with(|| name_of(about.user)).clone();
        }
    }
}

/// What it has to itself. Files and libraries that it reads belong to everybody.
fn memory_of(line: &Line) -> u64 {
    if line.is_kernel {
        return 0;
    }
    let text = fs::read_to_string(format!("/proc/{}/statm", line.id)).unwrap_or_default();
    let mut pages = text.split_whitespace().skip(1).map_while(|number| number.parse::<u64>().ok());
    let (held, shared) = (pages.next().unwrap_or(0), pages.next().unwrap_or(0));
    held.saturating_sub(shared) * page_size() as u64
}

/// A user's name, as far as it is known here.
fn name_of(user: u32) -> String {
    let text = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let known = text.lines().find_map(|line| {
        let mut parts = line.split(':');
        let name = parts.next()?;
        (parts.nth(1)?.parse() == Ok(user)).then(|| name.to_string())
    });
    known.or_else(|| {
        // Some are kept elsewhere, such as those of a company.
        let said = std::process::Command::new("id").args(["-un", &user.to_string()]).output().ok()?;
        Some(String::from_utf8_lossy(&said.stdout).trim().to_string()).filter(|name| !name.is_empty())
    }).unwrap_or_else(|| user.to_string())
}

/// Programs that only run others, which are what people know.
fn runs_others(file: &str) -> bool {
    const KNOWN: [&str; 19] = ["python", "perl", "ruby", "node", "bash", "sh", "dash", "zsh", "gjs", "gjs-console", "java", "lua", "php", "mono", "mono-sgen", "busybox", "coreutils", "wine", "wine-preloader"];
    let plain = file.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    KNOWN.contains(&plain) || plain.starts_with("wine64")
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The words that a process was started with.
pub fn words_of(id: u32) -> Vec<String> {
    let all = fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
    let all = String::from_utf8_lossy(&all);
    all.trim_end_matches('\0').split('\0').filter(|_| !all.is_empty()).map(String::from).collect()
}

impl About {
    fn find(line: &Line) -> Self {
        let user = fs::metadata(format!("/proc/{}", line.id)).map_or(0, |about| about.uid());
        let word = line.word.clone();
        if line.is_kernel {
            return Self { file: word.clone(), path: String::new(), word, user: 0 };
        }
        let (file, path) = who(&word, &kit::program::path_of(line.id), &words_of(line.id));
        Self { word, file, path, user }
    }
}

/// What a process is called and where that lies, from its short name, its program and its words.
fn who(word: &str, program: &str, words: &[String]) -> (String, String) {
    // The kernel keeps only so many letters of a name.
    const KEPT: usize = 15;
    let is_it = |path: &str| last(path) == word || word.len() == KEPT && last(path).starts_with(word);
    let absolute = |path: &String| if path.starts_with('/') { path.clone() } else { program.to_string() };
    if !program.is_empty() && !runs_others(last(program)) {
        return (last(program).into(), program.into());
    }
    if !runs_others(word) || program.is_empty() {
        let named = words.iter().take(3).find(|path| is_it(path));
        return named.map_or_else(|| (word.into(), program.into()), |path| (last(path).into(), absolute(path)));
    }
    // A script that was not started by its own name.
    let script = words.iter().skip(1).find(|word| !word.starts_with('-')).filter(|path| path.starts_with('/') && words.get(1) == Some(path));
    script.map_or_else(|| (word.into(), program.into()), |path| (last(path).into(), path.clone()))
}

/// What is known by other names.
fn known_as(file: &str) -> Option<&'static str> {
    Some(match file.to_lowercase().as_str() {
        "system" => "Linux itself",
        "systemd" => "System services",
        "xorg" | "xwayland" => "Display of older programs",
        "kwin_wayland" | "kwin_x11" | "hyprland" | "cinnamon" | "gnome-shell" | "muffin" => "Desktop compositor",
        "plasmashell" => "Panel and desktop",
        "pipewire" | "pipewire-pulse" | "wireplumber" | "pulseaudio" => "Sound",
        "dbus-daemon" | "dbus-broker" | "dbus-broker-launch" => "Messages between programs",
        _ => return None,
    })
}

/// A readable name and the path of a program.
pub fn describe(program: &Program) -> (String, String) {
    let name = known_as(&program.file).map(String::from);
    let name = name.or_else(|| apps::of_program(&program.file).map(|app| app.name)).unwrap_or_else(|| program.file.clone());
    (name, program.path.clone())
}

/// When the computer was started, in milliseconds since 1970.
pub fn began() -> u64 {
    static BEGAN: OnceLock<u64> = OnceLock::new();
    *BEGAN.get_or_init(|| {
        let text = fs::read_to_string("/proc/stat").unwrap_or_default();
        text.lines().find_map(|line| line.strip_prefix("btime ")?.trim().parse::<u64>().ok()).unwrap_or(0) * 1000
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_taken_apart() {
        let line = Line::read("77 (a) b (c) T 5 77 77 0 -1 4194304 99 0 0 0 7 5 0 0 20 0 3 0 320468 5980160 455 1").unwrap();
        assert_eq!((line.id, line.word.as_str(), line.parent, line.ticks, line.threads, line.started), (77, "a) b (c", 5, 12, 3, 320_468));
        assert!(line.is_paused() && !line.is_kernel && Line::read("77 (a").is_none());
    }

    #[test]
    fn programs_get_the_names_people_know() {
        let who = |word: &str, program: &str, words: &[&str]| who(word, program, &words.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        let pair = |file: &str, path: &str| (file.to_string(), path.to_string());
        assert_eq!(who("Isolated Web Co", "/usr/lib/firefox/firefox", &["/usr/lib/firefox/firefox", "-contentproc"]), pair("firefox", "/usr/lib/firefox/firefox"));
        assert_eq!(who("some-long-scrip", "/usr/bin/python3.13", &["/usr/bin/python3", "/usr/bin/some-long-script"]), pair("some-long-script", "/usr/bin/some-long-script"));
        assert_eq!(who("python3", "/usr/bin/python3.13", &["python3", "/home/a/game.py"]), pair("game.py", "/home/a/game.py"));
        assert_eq!(who("python3", "/usr/bin/python3.13", &["python3", "-m", "http.server"]), pair("python3", "/usr/bin/python3.13"));
        assert_eq!(who("game.exe", "/usr/bin/wine64-preloader", &["C:\\game.exe"]), pair("game.exe", "/usr/bin/wine64-preloader"));
        assert_eq!(who("systemd-timesyn", "", &["/usr/lib/systemd/systemd-timesyncd"]), pair("systemd-timesyncd", "/usr/lib/systemd/systemd-timesyncd"));
        assert_eq!(who("sleep", "/usr/bin/coreutils", &["sleep", "5"]), pair("sleep", "/usr/bin/coreutils"));
    }

    #[test]
    fn only_real_networks_count() {
        let text = "Inter-| Receive\n face |bytes\n  lo: 9 1 0 0 0 0 0 0 9 1 0\neth0: 500 3 0 0 0 0 0 0 200 1 0\n wlan0:20 3 0 0 0 0 0 0 30 1 0\n";
        assert_eq!(added(text, |name| name != "lo"), (520, 230));
    }
}
