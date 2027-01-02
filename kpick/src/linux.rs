//! Lets the user choose files where there is no Windows: in Files, or else in the window that the desktop has for it.

use crate::files::{read, Answer, Wish};
use kit::bus::{Bus, Sort, Value};
use kit::window;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, TryRecvError};
use std::time::Duration;
use windows::core::Result;
use windows::Win32::Foundation::HWND;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PLACE: &str = "/org/freedesktop/portal/desktop";
/// Longer than anybody looks for a file.
const DAY: Duration = Duration::from_secs(86_400);

/// Does `job` on another thread while the windows of this program go on drawing.
fn aside<T: Send + 'static>(owner: HWND, job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (say, heard) = channel();
    std::thread::spawn(move || {
        let _ = say.send(job());
        window::wake();
    });
    let mut answer = None;
    let found = std::cell::RefCell::new(&mut answer);
    window::while_asked(owner, || match heard.try_recv() {
        Ok(value) => {
            **found.borrow_mut() = Some(value);
            true
        }
        Err(TryRecvError::Empty) => false,
        Err(TryRecvError::Disconnected) => true,
    });
    answer
}

pub fn ask(owner: HWND, request: &str) -> Answer {
    let Some(files) = kit::sibling("kfiles") else { return Answer::None };
    let request = format!("process\t{}\n{request}", std::process::id());
    let text = aside(owner, move || {
        let mut files = Command::new(files).arg("--pick").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        files.stdin.take()?.write_all(request.as_bytes()).ok()?;
        let mut text = String::new();
        files.stdout.take()?.read_to_string(&mut text).ok()?;
        let _ = files.wait();
        Some(text)
    });
    text.flatten().map_or(Answer::None, |text| read(&text))
}

/// What is left of a wish once it goes to another thread.
struct Plan {
    mode: String,
    title: String,
    folder: Option<PathBuf>,
    name: String,
    types: Vec<(String, String)>,
    kind: usize,
}

impl Wish<'_> {
    /// Does without Files.
    pub(crate) fn ask_system(&self, owner: HWND) -> Result<Vec<PathBuf>> {
        let plan = Plan {
            mode: self.mode.into(),
            title: self.title.into(),
            folder: self.near.and_then(Path::parent).filter(|folder| folder.is_dir()).map(Path::to_path_buf),
            name: self.name.into(),
            types: self.types.iter().map(|(label, patterns)| (label.to_string(), patterns.to_string())).collect(),
            kind: self.kind,
        };
        aside(owner, move || plan.ask_portal().or_else(|_| plan.ask_program())).unwrap_or_else(|| Err("nobody asked".into()))
    }
}

impl Plan {
    /// The window of the desktop, which every program may ask for.
    fn ask_portal(&self) -> Result<Vec<PathBuf>> {
        let mut bus = Bus::session()?;
        let token = format!("ksuite{}", std::process::id());
        bus.watch("type='signal',interface='org.freedesktop.portal.Request',member='Response'")?;
        let mut options = vec![("handle_token", Value::from(&*token)), ("multiple", (self.mode == "many").into()), ("directory", (self.mode == "folder").into())];
        if let Some(folder) = &self.folder {
            let bytes = [std::os::unix::ffi::OsStrExt::as_bytes(folder.as_os_str()), &[0]].concat();
            options.push(("current_folder", Value::bytes(&bytes)));
        }
        if self.mode == "save" {
            options.push(("current_name", (&*self.name).into()));
        }
        let kinds: Vec<Value> = self.types.iter().map(|(label, patterns)| {
            let patterns = patterns.split(';').map(|pattern| Value::Group(vec![0u32.into(), Value::Text(any_case(&pattern.replace("*.*", "*")))])).collect();
            Value::Group(vec![(&**label).into(), Value::List("(us)".into(), patterns)])
        }).collect();
        if let Some(first) = kinds.get(self.kind).filter(|_| self.mode != "folder").cloned() {
            options.extend([("filters", Value::List("(sa(us))".into(), kinds)), ("current_filter", first)]);
        }
        let name = if self.mode == "save" { "SaveFile" } else { "OpenFile" };
        let handle = bus.ask(PORTAL, PLACE, "org.freedesktop.portal.FileChooser", name, &["".into(), (&*self.title).into(), Value::options(options)])?;
        let handle = handle.first().map(Value::text).unwrap_or_default();
        while let Some(message) = bus.next(DAY)? {
            if message.sort != Sort::Signal || message.name != "Response" || message.path != handle {
                continue;
            }
            let [how, results] = &message.values[..] else { break };
            return match how.as_int() {
                Some(0) => Ok(results.get("uris").map_or(&[][..], Value::items).iter().filter_map(|uri| kit::uri::to_path(uri.as_text()?)).collect()),
                Some(1) => Ok(Vec::new()),
                _ => Err("the desktop could not ask".into()),
            };
        }
        Err("the desktop did not answer".into())
    }

    /// What KDE and the others have for scripts.
    fn ask_program(&self) -> Result<Vec<PathBuf>> {
        let start = self.folder.clone().unwrap_or_else(|| std::env::var_os("HOME").unwrap_or_default().into());
        let start = if self.mode == "folder" { start } else { start.join(&self.name) };
        let kdialog = || {
            let mut command = Command::new("kdialog");
            command.args(["--title", &self.title]).args(match &*self.mode {
                "save" => &["--getsavefilename"][..],
                "folder" => &["--getexistingdirectory"],
                "many" => &["--multiple", "--separate-output", "--getopenfilename"],
                _ => &["--getopenfilename"],
            });
            command.arg(&start);
            if self.mode != "folder" {
                let kinds: Vec<String> = self.types.iter().map(|(label, patterns)| format!("{} ({})", label.replace(['(', ')', '|'], ""), patterns.replace(';', " "))).collect();
                command.arg(kinds.join("|"));
            }
            command
        };
        let zenity = || {
            let mut command = Command::new("zenity");
            command.args(["--file-selection", "--separator=\n", "--title", &self.title]).arg("--filename").arg(&start);
            command.args(match &*self.mode {
                "save" => &["--save"][..],
                "folder" => &["--directory"],
                "many" => &["--multiple"],
                _ => &[],
            });
            command.args(self.types.iter().map(|(label, patterns)| format!("--file-filter={label} | {}", patterns.replace("*.*", "*").replace(';', " "))));
            command
        };
        let output = kdialog().output().or_else(|_| zenity().output()).map_err(|_| "there is nothing here to choose files with")?;
        Ok(String::from_utf8_lossy(&output.stdout).lines().filter(|line| line.starts_with('/')).map(PathBuf::from).collect())
    }
}

/// "*.txt" as "*.[tT][xX][tT]": the desktop takes the size of letters seriously.
fn any_case(pattern: &str) -> String {
    pattern.chars().map(|letter| if letter.is_ascii_alphabetic() { format!("[{}{}]", letter.to_ascii_lowercase(), letter.to_ascii_uppercase()) } else { letter.into() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_fit_either_way() {
        assert_eq!(any_case("*.7z"), "*.7[zZ]");
        assert_eq!(any_case("*"), "*");
    }
}
