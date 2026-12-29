//! One shell with everything it has written.

use crate::pty::{Pty, Start};
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::Processor;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Something happened in one of the shells.
pub const NEWS: u32 = WM_APP + 1;

/// What the window has to do for a shell.
pub enum Wish {
    Title(Option<String>),
    Folder(String),
    Copy(String),
    Bell,
    Blink,
    Colour(usize, Arc<dyn Fn(alacritty_terminal::vte::ansi::Rgb) -> String + Sync + Send>),
    Size(Arc<dyn Fn(WindowSize) -> String + Sync + Send>),
    Ended(u32),
}

/// Carries what is heard on the shell's threads to the window.
#[derive(Clone)]
pub struct Ear(Arc<Inner>);

struct Inner {
    window: isize,
    wishes: Mutex<Vec<Wish>>,
    /// The window knows already that there is something new.
    told: AtomicBool,
    /// Something was written since the last look.
    wrote: AtomicBool,
    out: OnceLock<std::sync::mpsc::Sender<Vec<u8>>>,
}

impl Ear {
    fn new(window: HWND) -> Self {
        Self(Arc::new(Inner { window: window.0 as isize, wishes: Mutex::default(), told: false.into(), wrote: false.into(), out: OnceLock::new() }))
    }

    /// One that nobody listens to.
    #[cfg(test)]
    pub fn nobody() -> Self {
        Self::new(HWND::default())
    }

    fn tell(&self) {
        if !self.0.told.swap(true, AcqRel) {
            let _ = unsafe { PostMessageW(Some(HWND(self.0.window as *mut _)), NEWS, WPARAM(0), LPARAM(0)) };
        }
    }

    fn wish(&self, wish: Wish) {
        if let Ok(mut wishes) = self.0.wishes.lock() {
            wishes.push(wish);
        }
        self.tell();
    }
}

impl EventListener for Ear {
    fn send_event(&self, event: Event) {
        self.wish(match event {
            Event::PtyWrite(answer) => {
                if let Some(out) = self.0.out.get() {
                    let _ = out.send(answer.into_bytes());
                }
                return;
            }
            Event::Title(title) => Wish::Title(Some(title)),
            Event::ResetTitle => Wish::Title(None),
            Event::ClipboardStore(_, text) => Wish::Copy(text),
            Event::ColorRequest(index, answer) => Wish::Colour(index, answer),
            Event::TextAreaSizeRequest(answer) => Wish::Size(answer),
            Event::CursorBlinkingChange => Wish::Blink,
            Event::Bell => Wish::Bell,
            _ => return,
        });
    }
}

/// Columns and rows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size(pub usize, pub usize);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

type Reader = Processor<alacritty_terminal::vte::ansi::StdSyncHandler>;

pub struct Session {
    pub term: Arc<FairMutex<Term<Ear>>>,
    pub pty: Pty,
    reader: Arc<Mutex<Reader>>,
    ear: Ear,
    pub size: Size,
}

impl Session {
    pub fn new(window: HWND, start: &Start, config: Config) -> Result<Self> {
        let ear = Ear::new(window);
        let size = Size(start.size.0 as usize, start.size.1 as usize);
        let term = Arc::new(FairMutex::new(Term::new(config, &size, ear.clone())));
        let (screen, news, end) = (term.clone(), ear.clone(), ear.clone());
        let reader = Arc::new(Mutex::new(Reader::new()));
        let (reads, mut places) = (reader.clone(), Places::default());
        let heard = move |bytes: &[u8]| {
            if let Ok(mut reader) = reads.lock() {
                reader.advance(&mut *screen.lock(), bytes);
            }
            if let Some(folder) = places.find(bytes) {
                news.wish(Wish::Folder(folder));
            }
            news.0.wrote.store(true, Release);
            news.tell();
        };
        let pty = Pty::new(start, heard, move |code| end.wish(Wish::Ended(code)))?;
        let _ = ear.0.out.set(pty.sender());
        Ok(Self { term, pty, reader, ear, size })
    }

    /// What there is to do, and whether anything was written.
    pub fn news(&self) -> (Vec<Wish>, bool) {
        self.ear.0.told.store(false, Release);
        let wishes = self.ear.0.wishes.lock().map(|mut wishes| std::mem::take(&mut *wishes)).unwrap_or_default();
        (wishes, self.ear.0.wrote.swap(false, AcqRel))
    }

    /// Programs can hold their picture back until it is complete. If one never says that it is, it shows
    /// anyway once its time is over, which is returned.
    pub fn settle(&self) -> Option<Instant> {
        let mut reader = self.reader.lock().ok()?;
        let until = reader.sync_timeout().sync_timeout()?;
        if until > Instant::now() {
            return Some(until);
        }
        reader.stop_sync(&mut *self.term.lock());
        None
    }

    pub fn resize(&mut self, size: Size) {
        if self.size != size {
            self.size = size;
            self.term.lock().resize(size);
            self.pty.resize((size.0 as u16, size.1 as u16));
        }
    }
}

/// Finds in what a shell writes the folder it says it is in, so that a new tab can start there.
#[derive(Default)]
struct Places(Vec<u8>);

impl Places {
    const LONGEST: usize = 2048;

    fn find(&mut self, bytes: &[u8]) -> Option<String> {
        let mut found = None;
        let mut rest = bytes;
        while !rest.is_empty() {
            if self.0.is_empty() {
                let Some(at) = rest.iter().position(|b| *b == 0x1B) else { break };
                self.0.push(0x1B);
                rest = &rest[at + 1..];
                continue;
            }
            let next = rest[0];
            rest = &rest[1..];
            self.0.push(next);
            let so_far = &self.0[..];
            let starts = |mark: &[u8]| so_far.starts_with(&mark[..mark.len().min(so_far.len())]);
            if !(starts(b"\x1b]9;9;") || starts(b"\x1b]7;")) || so_far.len() > Self::LONGEST {
                self.0.clear();
                if next == 0x1B {
                    self.0.push(next);
                }
            } else if next == 7 || so_far.ends_with(b"\x1b\\") {
                found = folder(&String::from_utf8_lossy(so_far)).or(found);
                self.0.clear();
            }
        }
        found
    }
}

/// `9;9;` is followed by a path, `7;` by the address of a file.
fn folder(mark: &str) -> Option<String> {
    let text = mark.strip_suffix('\x07').or_else(|| mark.strip_suffix("\x1b\\"))?;
    if let Some(path) = text.strip_prefix("\x1b]9;9;") {
        return Some(path.trim_matches('"').to_string()).filter(|path| !path.is_empty());
    }
    let address = text.strip_prefix("\x1b]7;file://")?;
    let path = plain(&address[address.find('/')?..]);
    let letters = path.as_bytes();
    let is_drive = letters.len() > 2 && letters[2] == b':';
    Some(if is_drive { path[1..].replace('/', "\\") } else { path })
}

/// Turns `%20` back into a space.
pub fn plain(address: &str) -> String {
    let (mut out, mut rest) = (Vec::new(), address.as_bytes());
    while let [first, more @ ..] = rest {
        let code = more.get(..2).filter(|_| *first == b'%').and_then(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok());
        out.push(code.unwrap_or(*first));
        rest = if code.is_some() { &more[2..] } else { more };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn folders_are_found_even_when_they_come_in_pieces() {
        let mut places = Places::default();
        assert_eq!(places.find(b"a\x1b[0mb\x1b]9;9;\"C:\\My Files\"\x1b\\ >"), Some("C:\\My Files".into()));
        assert_eq!(places.find(b"\x1b\x1b]9;"), None);
        assert_eq!(places.find(b"9;C:\\x\x07\x1b]0;title\x07"), Some("C:\\x".into()));
        assert_eq!(places.find(b"\x1b]7;file://pc/C:/a%20b\x07"), Some("C:\\a b".into()));
        assert_eq!(places.find(b"\x1b]7;file://pc/home/me\x1b\\"), Some("/home/me".into()));
        assert_eq!(places.find(b"\x1b]9;4;1;50\x07"), None);
    }

    fn text(session: &Session) -> String {
        let term = session.term.lock();
        let grid = term.grid();
        let lines = -(grid.history_size() as i32)..grid.screen_lines() as i32;
        let line = |line: i32| (0..grid.columns()).map(|column| grid[alacritty_terminal::index::Line(line)][alacritty_terminal::index::Column(column)].c).collect::<String>().trim_end().to_string();
        lines.map(line).collect::<Vec<_>>().join("\n")
    }

    fn wait(session: &Session, wanted: &str) -> String {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(15) {
            let text = text(session);
            if text.contains(wanted) {
                return text;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no {wanted:?} in {:?}", text(session));
    }

    fn start<'a>(command: &'a str, more: &'a [(&'a str, &'a str)]) -> Session {
        let start = Start { command, folder: Some("C:\\Windows"), more, size: (90, 24) };
        Session::new(HWND::default(), &start, Config::default()).unwrap()
    }

    #[test]
    fn a_shell_answers_and_ends() {
        let mut session = start("cmd.exe /d /k", &[("PROMPT", "$e]9;9;$P$e\\$P$G"), ("KTERM_TEST", "here")]);
        wait(&session, "C:\\Windows>");
        session.pty.write("echo %KTERM_TEST%-%PROMPT:~0,3%\r");
        wait(&session, "here-$e]");
        session.resize(Size(120, 30));
        session.pty.write("mode con\r");
        let text = wait(&session, "Code page");
        assert!(text.contains("120") && text.contains("30"), "{text}");
        session.pty.write("cd ..\r");
        wait(&session, "C:\\>");
        let folder = session.news().0.into_iter().filter_map(|wish| if let Wish::Folder(folder) = wish { Some(folder) } else { None }).last();
        assert_eq!(folder.as_deref(), Some("C:\\"));
        session.pty.write("exit 7\r");
        std::thread::sleep(Duration::from_millis(500));
        assert!(session.news().0.iter().any(|wish| matches!(wish, Wish::Ended(7))));
    }

    #[test]
    fn a_program_that_does_not_exist_is_an_error() {
        let start = Start { command: "no such program here", folder: None, more: &[], size: (80, 24) };
        assert!(Session::new(HWND::default(), &start, Config::default()).is_err());
    }

    #[test]
    fn typing_reaches_the_shell() {
        use crate::keys::{pasted, told, typed};
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let session = start("cmd.exe /d /k", &[("PROMPT", "$G")]);
        wait(&session, ">");
        "echo Grüße €uro 日本".chars().for_each(|c| session.pty.write(typed(c)));
        session.pty.write(told(VK_LEFT, 0, false, false, false).repeat(2));
        "x".chars().for_each(|c| session.pty.write(typed(c)));
        session.pty.write(told(VK_RETURN, 13, false, false, false));
        let text = wait(&session, "\nGrüße €uro");
        assert!(text.lines().any(|line| line.starts_with("Grüße €urox") || line.starts_with("Grüße €uro x")), "{text}");
        session.pty.write(pasted("echo one\r\necho two\r\n", false));
        wait(&session, "\ntwo");
        session.pty.write("ping -n 30 127.0.0.1\r");
        wait(&session, "TTL");
        session.pty.write(told(VK_C, 3, true, false, false));
        wait(&session, "^C");
    }

    /// Run by hand: what Windows passes on of keys, the mouse and marks.
    #[test]
    #[ignore]
    fn what_windows_passes_on() {
        let session = start("powershell.exe -NoProfile -NoLogo", &[]);
        wait(&session, "PS C:\\Windows>");
        session.pty.write("$k=[Console]::ReadKey($true); \"$($k.Key) $($k.Modifiers) $([int]$k.KeyChar)\"\r");
        std::thread::sleep(Duration::from_millis(600));
        session.pty.write("\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_");
        println!("{}", wait(&session, "Enter Shift 13"));
        let grid = |session: &Session| *session.term.lock().mode();
        println!("{:?}", grid(&session));
        session.pty.write("[Console]::Write(\"$([char]27)[?1002h$([char]27)[?1006h$([char]27)[38;2;1;2;3mX$([char]27)[4:3mcurl$([char]27)[0m\")\r");
        std::thread::sleep(Duration::from_millis(900));
        println!("{:?}", grid(&session));
        println!("{}", text(&session));
    }
}
