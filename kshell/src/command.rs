//! Win+R: a line for a command, a path or an address, with those from before under it.

use kit::window::{key_down, pointer, screen_at};
use kit::{rgba, theme, Align, Button, Canvas, Event, Hit, Input, Rect, Spring, Style, Text, View, Win};
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Windows keeps the same list, so what was typed there before is still known.
const HISTORY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU";
const ORDER: &str = "MRUList";
const END: &str = "\\1";
/// What people have always typed here, and our program for it.
const KNOWN: [(&str, &str); 14] = [
    ("explorer", "kfiles.exe"), ("mspaint", "kpaint.exe"), ("pbrush", "kpaint.exe"), ("notepad", "knote.exe"),
    ("snippingtool", "ksnip.exe"), ("taskmgr", "ktask.exe"), ("wt", "kterm.exe"), ("write", "kwrite.exe"),
    ("wordpad", "kwrite.exe"), ("calc", "kcalc.exe"), ("control", "kcontrol.exe"),
    ("wfs", "kpage.exe"), ("hh", "kread.exe"), ("quickassist", "khelp.exe"),
];
/// The same for pages of Settings. Windows Home has only the first of these programs.
const PAGES: [(&str, &str); 3] = [("regedit", "registry"), ("gpedit.msc", "policies"), ("secpol.msc", "rules")];
const MOST: usize = 26;
const ROWS: usize = 5;
const SHADE: f32 = 36.0;
const CARD: f32 = 460.0;
const LINE: f32 = 54.0;
const ROW: f32 = 34.0;

pub fn show() {
    kit::window::init();
    kit::settings::Settings::load();
    let Ok(win) = Win::overlay("kshell run", WS_EX_TOPMOST, Box::new(Command::new(history()))) else { return };
    let (area, scale) = screen_at(pointer(), true);
    let (w, h) = size();
    win.lay(Rect::new(area.x + (area.w - w) / 2.0, area.y + area.h * 0.24, w, h), scale);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

fn size() -> (f32, f32) {
    (CARD + SHADE * 2.0, LINE + ROW * ROWS as f32 + 8.0 + SHADE * 2.0)
}

struct Command {
    line: Input,
    before: Vec<String>,
    /// One of the lines from before, or the one that is typed.
    chosen: Option<usize>,
    said: String,
    text: Text,
    seen: Spring,
    high: Spring,
}

impl Command {
    fn new(before: Vec<String>) -> Self {
        let last = before.first().cloned().unwrap_or_default();
        let mut new = Self { line: Input::new(&last, last.len()), before, chosen: None, said: String::new(), text: Text::new(), seen: Spring { to: 1.0, ..Default::default() }, high: Spring::default() };
        new.high.jump(new.wanted());
        new
    }

    /// Those from before that fit what is typed.
    fn fitting(&self) -> Vec<&str> {
        let typed = self.line.text().to_lowercase();
        let is_all = self.before.first().is_some_and(|last| *last == self.line.text());
        self.before.iter().filter(|line| is_all || line.to_lowercase().contains(&typed)).map(String::as_str).take(ROWS).collect()
    }

    fn wanted(&self) -> f32 {
        let rows = if self.said.is_empty() { self.fitting().len() } else { 1 };
        LINE + rows as f32 * ROW + if rows > 0 { 8.0 } else { 0.0 }
    }

    fn row(&self, i: usize) -> Rect {
        Rect::new(SHADE + 8.0, SHADE + LINE + i as f32 * ROW, CARD - 16.0, ROW)
    }

    fn at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.fitting().len()).filter(|_| self.said.is_empty()).find(|i| self.row(*i).has(x, y))
    }

    fn go(&mut self, win: Win, as_administrator: bool) {
        let line = self.chosen.and_then(|i| self.fitting().get(i).map(|line| line.to_string())).unwrap_or_else(|| self.line.text().trim().to_string());
        if line.is_empty() {
            return;
        }
        if run(&line, as_administrator) {
            remember(&line, &self.before);
            self.leave(win);
        } else {
            self.said = format!("Nothing here is called \u{201C}{line}\u{201D}");
            win.redraw();
        }
    }

    fn leave(&mut self, win: Win) {
        self.seen.to = 0.0;
        win.redraw();
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let card = Rect::new(SHADE, SHADE - 10.0 * (1.0 - self.seen.x), CARD, self.high.x);
        c.shadow(Rect { y: card.y + 8.0, ..card }, 16.0, 26.0, theme::shadow(80).fade(seen));
        c.fill(card, 16.0, theme::card().fade(seen));
        c.stroke(card, 16.0, 1.0, theme::shade(20).fade(seen));
        let y = card.y + LINE / 2.0;
        self.text.draw(c, "\u{E756}", Style::icon(16.0), (card.x + 28.0, y), Align::Centre, theme::accent().fade(seen));
        let field = Rect::new(card.x + 50.0, card.y + 12.0, card.w - 68.0, LINE - 24.0);
        if self.line.is_empty() {
            self.text.draw(c, "A program, a folder or an address", Style::ui(15.0, 400), (field.x, y), Align::Left, theme::faint().fade(seen));
        }
        self.line.draw(c, &mut self.text, Style::ui(15.0, 400), field, theme::ink().fade(seen));
        let rows: Vec<String> = if self.said.is_empty() { self.fitting().into_iter().map(String::from).collect() } else { vec![self.said.clone()] };
        for (i, line) in rows.iter().enumerate() {
            let row = self.row(i);
            // The card may still be growing.
            if row.bottom() > card.bottom() + 1.0 {
                break;
            }
            if self.said.is_empty() && self.chosen == Some(i) {
                c.fill(row, 9.0, theme::hover().fade(seen));
            }
            let ink = if self.said.is_empty() { theme::muted() } else { theme::danger() };
            self.text.draw_fit(c, line, Style::ui(13.0, 400), (row.x + 42.0, row.centre().1), row.w - 56.0, ink.fade(seen));
        }
    }
}

impl View for Command {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => self.leave(win),
                VK_RETURN => self.go(win, key_down(VK_CONTROL) && key_down(VK_SHIFT)),
                VK_DOWN | VK_UP => {
                    let count = self.fitting().len();
                    self.chosen = match (self.chosen, VIRTUAL_KEY(key) == VK_DOWN) {
                        (None, true) if count > 0 => Some(0),
                        (Some(i), true) => Some((i + 1).min(count - 1)),
                        (Some(i), false) if i > 0 => Some(i - 1),
                        _ => None,
                    };
                }
                _ => {
                    if self.line.key(key) {
                        (self.chosen, self.said) = (None, String::new());
                    }
                }
            },
            // Enter also arrives as a letter, and must not wipe away the answer to it.
            Event::Char(c) if !c.is_control() => {
                self.line.char(c);
                (self.chosen, self.said) = (None, String::new());
            }
            Event::Move(x, y) => self.chosen = self.at(x, y),
            Event::Down(Button::Left, x, y) => match self.at(x, y) {
                Some(i) => {
                    self.chosen = Some(i);
                    self.go(win, false);
                }
                None => self.line.click(&mut self.text, Style::ui(15.0, 400), SHADE + 50.0, x),
            },
            Event::Active(false) => self.leave(win),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        self.high.to = self.wanted();
        let moving = self.seen.step(dt, 0.2, 0.86) | self.high.step(dt, 0.2, 0.9);
        self.draw(canvas);
        if self.seen.to == 0.0 && self.seen.x < 0.03 {
            win.hide();
            kit::window::quit();
        }
        moving
    }

    fn hit(&self, _: f32, _: f32) -> Hit {
        Hit::Client
    }
}

/// Splits what was typed into what to open and what to tell it.
fn split(line: &str, exists: impl Fn(&str) -> bool) -> (String, String) {
    if let Some((target, rest)) = line.strip_prefix('"').and_then(|line| line.split_once('"')) {
        return (target.into(), rest.trim().into());
    }
    if exists(line) || line.contains("://") {
        return (line.into(), String::new());
    }
    let ends: Vec<usize> = line.match_indices(' ').map(|(at, _)| at).collect();
    let end = ends.iter().rev().find(|end| exists(&line[..**end])).or(ends.first()).copied().unwrap_or(line.len());
    (line[..end].into(), line[end..].trim().into())
}

fn with_variables(line: &str) -> String {
    let line = HSTRING::from(line);
    let mut long = vec![0u16; 4096];
    let length = unsafe { ExpandEnvironmentStringsW(&line, Some(&mut long)) } as usize;
    if length == 0 || length > long.len() { line.to_string() } else { String::from_utf16_lossy(&long[..length - 1]) }
}

fn run(line: &str, as_administrator: bool) -> bool {
    let line = with_variables(line);
    let (target, words) = split(&line, |path| path.contains('\\') && Path::new(path).exists());
    let open = |target: &str| {
        let (target, words) = (HSTRING::from(target), HSTRING::from(&words));
        let home = HSTRING::from(std::env::var_os("USERPROFILE").unwrap_or_default());
        let mut what = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: HWND::default(),
            lpVerb: if as_administrator { w!("runas") } else { PCWSTR::null() },
            lpFile: PCWSTR(target.as_ptr()),
            lpParameters: PCWSTR(words.as_ptr()),
            lpDirectory: PCWSTR(home.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // Somebody who says no to Windows' question for more rights knows that it is there.
        unsafe { ShellExecuteExW(&mut what) }.map_or_else(|problem| problem.code() == ERROR_CANCELLED.to_hresult(), |()| true)
    };
    if crate::apps::page(&target).is_some() {
        crate::apps::open(&target, "open");
        return true;
    }
    let name = target.to_lowercase();
    if let Some((_, page)) = PAGES.iter().find(|(known, _)| words.is_empty() && *known == name.trim_end_matches(".exe")) {
        if kit::sibling("ksettings.exe").is_some_and(|settings| std::process::Command::new(settings).arg(page).spawn().is_ok()) {
            return true;
        }
    }
    if words.is_empty() && name.trim_end_matches(".exe") == "charmap" {
        crate::spawn(&["--insert", "symbols"]);
        return true;
    }
    let ours = KNOWN.iter().find(|(known, _)| *known == name.trim_end_matches(".exe")).and_then(|(_, program)| kit::sibling(program));
    let target = ours.unwrap_or(target);
    let is_site = !line.contains([' ', '\\']) && line.contains('.');
    open(&target) || is_site && open(&format!("https://{line}"))
}

/// The newest first.
fn history() -> Vec<String> {
    use kit::registry::{string, USER};
    let order = string(USER, HISTORY, ORDER).unwrap_or_default();
    order.chars().filter_map(|name| string(USER, HISTORY, &name.to_string())).map(|line| line.trim_end_matches(END).to_string()).filter(|line| !line.is_empty()).collect()
}

fn remember(line: &str, before: &[String]) {
    let lines = std::iter::once(line).chain(before.iter().map(String::as_str).filter(|known| *known != line)).take(MOST);
    let mut order = String::new();
    for (name, line) in ('a'..='z').zip(lines) {
        kit::registry::set_text(HISTORY, &name.to_string(), &format!("{line}{END}"));
        order.push(name);
    }
    kit::registry::set_text(HISTORY, ORDER, &order);
}

/// `--shot-command`
pub fn shot(path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut command = Command::new(["%appdata%", "cmd /k ipconfig", "devmgmt.msc"].map(String::from).into());
    (command.seen, command.chosen) = (Spring::at(1.0), Some(1));
    let (w, h) = size();
    let mut canvas = Canvas::new(w as i32, h as i32);
    command.draw(&mut canvas);
    canvas.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_split_where_the_program_ends() {
        let there = |path: &str| [r"C:\Program Files\a b\c.exe", r"C:\Program Files"].contains(&path);
        let split = |line| split(line, there);
        assert_eq!(split("cmd /k dir"), ("cmd".into(), "/k dir".into()));
        assert_eq!(split(r"C:\Program Files\a b\c.exe -x y"), (r"C:\Program Files\a b\c.exe".into(), "-x y".into()));
        assert_eq!(split(r#""C:\x y.exe" 1"#), (r"C:\x y.exe".into(), "1".into()));
        assert_eq!(split(r"C:\Program Files"), (r"C:\Program Files".into(), String::new()));
        assert_eq!(split("https://a.b/c d"), ("https://a.b/c d".into(), String::new()));
        assert_eq!(with_variables(r"%SystemRoot%\x").to_lowercase(), r"c:\windows\x");
    }

    #[test]
    fn typing_narrows_what_was_there_before() {
        let mut command = Command::new(["cmd", "regedit", "services.msc"].map(String::from).into());
        assert_eq!(command.fitting().len(), 3, "the last line is only a suggestion");
        "reg".chars().for_each(|c| command.line.char(c));
        assert_eq!((command.line.text(), command.fitting()), ("reg", vec!["regedit"]));
    }

    #[test]
    fn the_answer_to_enter_stays_until_something_is_typed() {
        let (mut command, nowhere) = (Command::new(Vec::new()), Win { hwnd: HWND::default() });
        command.said = "Nothing".into();
        command.event(nowhere, Event::Char('\r'));
        assert_eq!(command.said, "Nothing");
        command.event(nowhere, Event::Char('a'));
        assert_eq!((command.said.as_str(), command.line.text()), ("", "a"));
    }
}
