//! Answers whoever speaks with the guard. Everybody may ask and make it stricter; loosening it takes an
//! administrator.

use crate::events::Event;
use crate::guard::{edition, fingerprint, judge, Guard};
use crate::known::find;
use crate::scanner::{Answer, Verdict};
use crate::{connections, hooks, news, process, sweep, wall};
use kguard::options::LISTS;
use kguard::talk::pipe;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Error, Read, Result, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;

/// Windows' core, administrators, and everybody who signed in, who may not open a pipe of the same name.
const WHO: PCWSTR = w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12019b;;;AU)");
const MOST_TEXT: usize = 16 << 20;
const PATIENCE: Duration = Duration::from_secs(50);
/// More at the same time have to wait, or somebody could use up all the memory with questions.
const MOST_TALKS: usize = 200;
/// Of one program, or it could take every place and sit there in silence, and nobody would look at scripts any more.
const MOST_OF_ONE: usize = 32;
/// The processes at the other ends.
static TALKS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

type Lines = Vec<Vec<String>>;

pub fn serve(guard: &Arc<Guard>) -> Result<()> {
    let name = HSTRING::from(pipe());
    let mut is_first = true;
    let mut rights = PSECURITY_DESCRIPTOR::default();
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(WHO, SDDL_REVISION_1, &mut rights, None) }.map_err(Error::other)?;
    let rights = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: rights.0, bInheritHandle: false.into() };
    while !guard.is_ending.load(Relaxed) {
        let first = if std::mem::take(&mut is_first) { FILE_FLAG_FIRST_PIPE_INSTANCE } else { Default::default() };
        let line = unsafe {
            let line = CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX | first, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 1 << 16, 1 << 16, 0, Some(&rights));
            if line.is_invalid() {
                return Err(Error::last_os_error());
            }
            let came = ConnectNamedPipe(line, None);
            let line = File::from_raw_handle(line.0);
            if came.is_err_and(|problem| problem.code() != ERROR_PIPE_CONNECTED.to_hresult()) {
                continue;
            }
            line
        };
        let mut who = 0;
        let _ = unsafe { GetNamedPipeClientProcessId(HANDLE(line.as_raw_handle()), &mut who) };
        let mut talks = TALKS.lock().unwrap();
        if !has_room(&talks, who) {
            drop(talks);
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        talks.push(who);
        drop(talks);
        let guard = guard.clone();
        std::thread::spawn(move || {
            talk(&guard, line);
            let mut talks = TALKS.lock().unwrap();
            if let Some(place) = talks.iter().position(|other| *other == who) {
                talks.swap_remove(place);
            }
        });
    }
    Ok(())
}

fn has_room(talks: &[u32], who: u32) -> bool {
    talks.len() < MOST_TALKS && talks.iter().filter(|other| **other == who).count() < MOST_OF_ONE
}

fn talk(guard: &Arc<Guard>, line: File) {
    let Ok(mut to) = line.try_clone() else { return };
    let mut from = BufReader::new(line);
    let mut asked = String::new();
    while { asked.clear(); (&mut from).take(1 << 16).read_line(&mut asked).is_ok_and(|read| read > 0) } {
        let words: Vec<&str> = asked.trim_end_matches(['\r', '\n']).split('\t').collect();
        let answer = match words[..] {
            ["text", title, size] => {
                let mut content = vec![0; size.parse().unwrap_or(0).min(MOST_TEXT)];
                if from.read_exact(&mut content).is_err() {
                    return;
                }
                Ok(vec![script(guard, title, &content)])
            }
            _ => answer(guard, &words, from.get_ref()),
        };
        let lines = answer.unwrap_or_else(|problem| vec![vec!["error".into(), problem.to_string()]]);
        let clean = |line: &Vec<String>| line.iter().map(|field| field.replace(['\t', '\r', '\n'], " ")).collect::<Vec<_>>().join("\t") + "\n";
        if to.write_all((lines.iter().map(clean).collect::<String>() + "\n").as_bytes()).is_err() {
            return;
        }
    }
}

/// Whoever is at the other end, for as long as this exists.
struct Caller;

impl Caller {
    fn be(line: &File) -> Result<Self> {
        unsafe { ImpersonateNamedPipeClient(HANDLE(line.as_raw_handle())) }.map_err(Error::other)?;
        Ok(Self)
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        if unsafe { RevertToSelf() }.is_err() {
            // Going on under another name would be worse than ending.
            std::process::abort();
        }
    }
}

fn is_admin(line: &File) -> bool {
    let Ok(_caller) = Caller::be(line) else { return false };
    let (mut room, mut size, mut is) = ([0u64; 9], 72, BOOL(0));
    let group = PSID(room.as_mut_ptr().cast());
    unsafe { CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(group), &mut size).and_then(|_| CheckTokenMembership(None, group, &mut is)) }.is_ok() && is.as_bool()
}

fn answer(guard: &Arc<Guard>, words: &[&str], line: &File) -> Result<Lines> {
    let admin = || if is_admin(line) { Ok(()) } else { Err(Error::other("admin")) };
    // The guard may read everything. Those who ask may not. As long as the answer is there, nothing else can take the
    // place of what they may read.
    let may_read = |path: &str| Caller::be(line).and_then(|_caller| OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path));
    let done = || Ok(vec![vec!["done".to_string()]]);
    match *words {
        ["state"] => Ok(state(guard)),
        ["last"] => Ok(vec![vec![guard.events.last().to_string()]]),
        ["events", after] => Ok(tell(guard.events.after(after.parse().unwrap_or(0)))),
        ["wait", after] => Ok(tell(guard.events.wait(after.parse().unwrap_or(0), PATIENCE))),
        ["clear"] => admin().map(|_| guard.events.clear()).and_then(|_| done()),
        ["busy", on] => {
            guard.be_busy(on == "1");
            done()
        }
        ["scan", what] => {
            if !["quick", "full"].contains(&what) {
                may_read(what)?;
            }
            if sweep::start(guard, what) { done() } else { Err(Error::other("Another scan is running.")) }
        }
        ["stop"] => {
            guard.sweep.stop();
            done()
        }
        ["look", path] => {
            let _held = may_read(path)?;
            Ok(looked(&guard.scanner.look(Path::new(path)), guard))
        }
        ["set", name, value] => {
            if !is_harmless(name, value) {
                admin()?;
            }
            let (mut is_known, before) = (false, guard.options().get("wall").to_string());
            if name == "wall" && ["ask", "closed"].contains(&value) && !["ask", "closed"].contains(&before.as_str()) {
                wall::learn(guard);
            }
            guard.change(|options| is_known = options.set(name, value));
            if !is_known {
                return Err(Error::other("There is no such option."));
            }
            if ["wall", "home", "reporters"].contains(&name) {
                guard.wall.apply(&guard.options())?;
            }
            done()
        }
        ["unset", name, value] => {
            if name != "skip" {
                admin()?;
            }
            guard.change(|options| options.unset(name, value));
            guard.known.forget();
            done()
        }
        ["rules", "fetch"] => news::fetch(guard).map(|is_new| vec![vec![if is_new { "new" } else { "same" }.to_string()]]),
        ["rules", "build"] => admin().and_then(|_| news::build(guard)).and_then(|_| done()),
        ["kept"] => Ok(guard.store.list().into_iter().map(|kept| vec!["kept".into(), kept.id, kept.time.to_string(), kept.size.to_string(), kept.path.to_string_lossy().into_owned(), kept.reason]).collect()),
        ["back", id] => {
            admin()?;
            // It would be put away again at once.
            if let Some(print) = fingerprint(guard.store.open(id)?.1) {
                guard.change(|options| _ = options.set("allow", &print));
            }
            guard.store.give_back(id).map(|path| vec![vec!["done".into(), path.to_string_lossy().into_owned()]])
        }
        ["drop", id] => admin().and_then(|_| guard.store.delete(id)).and_then(|_| done()),
        ["away", path] => {
            admin()?;
            let (path, mark) = find(Path::new(path)).ok_or(Error::other("It is not there."))?;
            process::end(&path);
            guard.store.put(&path, &mark, "Put away by hand").and_then(|_| done())
        }
        ["held", path, what @ ("go" | "end")] => {
            if what == "go" {
                admin()?;
            }
            let is_it = |held: &Path| held.as_os_str().eq_ignore_ascii_case(path);
            // Everybody may ask for an end, so only those that stand still can be ended.
            if !guard.burst.held.lock().unwrap().iter().any(|(held, _)| is_it(held)) {
                return Err(Error::other("it does not stand still"));
            }
            if what == "end" {
                process::end(Path::new(path));
            }
            guard.burst.held.lock().unwrap().retain(|(held, _)| !is_it(held));
            done()
        }
        ["hooks"] => Ok(listed(guard)),
        ["unhook", place] => admin().and_then(|_| hooks::cut(place).map_err(Error::other)).and_then(|_| done()),
        ["wall"] => Ok(walls(guard)),
        ["wall", "set", program, may] => {
            admin()?;
            let signer = guard.scanner.signer(Path::new(program)).unwrap_or_default();
            guard.wall.set(&guard.options(), Path::new(program), may, &signer).and_then(|_| done())
        }
        ["wall", "cut", on] => {
            if on != "1" {
                admin()?;
            }
            guard.wall.cut(&guard.options(), on == "1").and_then(|_| done())
        }
        ["wall", "take over"] => admin().map(|_| vec![vec![wall::take_over(guard).to_string()]]),
        _ => Err(Error::other("That is not understood.")),
    }
}

/// Turning on what protects, and when the scans run, is nobody's harm.
fn is_harmless(name: &str, value: &str) -> bool {
    let is_time = ["hour", "speed", "deep"].contains(&name) || name == "daily" && value != "off";
    let protects = ["files", "programs", "hold", "scripts", "changes", "locking", "fetch", "reporters"].contains(&name) && value == "on";
    !LISTS.contains(&name) && (is_time || protects)
}

fn state(guard: &Guard) -> Lines {
    let options = guard.options();
    let mut lines = vec![vec!["guard".into(), env!("CARGO_PKG_VERSION").into(), edition(&guard.home)], guard.sweep.line()];
    lines.extend(kguard::options::CHOICES.iter().map(|choice| vec!["option".into(), choice.name.into(), options.get(choice.name).into()]));
    lines.extend(LISTS.iter().flat_map(|list| options.list(list).map(|entry| vec![list.to_string(), entry.to_string()]).collect::<Vec<_>>()));
    lines.push(vec!["kept".into(), guard.store.list().len().to_string()]);
    lines.push(vec!["last scan".into(), std::fs::read_to_string(guard.home.join("last scan.txt")).unwrap_or_default().trim().into()]);
    lines.push(vec!["cut".into(), (guard.wall.is_cut() as u8).to_string(), guard.wall.count().to_string()]);
    lines
}

fn tell(events: Vec<Event>) -> Lines {
    events.iter().map(|event| event.line().split('\t').map(str::to_string).collect()).collect()
}

fn looked(answer: &Answer, guard: &Guard) -> Lines {
    let verdict = format!("{:?}", judge(answer, guard.options().limit())).to_lowercase();
    let mut lines = vec![vec!["verdict".into(), verdict, answer.points.to_string(), answer.signer.clone()]];
    lines.extend(answer.reasons.iter().map(|(points, text)| vec!["reason".into(), points.to_string(), text.clone()]));
    lines.extend(answer.facts.iter().map(|(title, value)| vec!["fact".into(), title.clone(), value.clone()]));
    lines
}

/// Programs hand over their scripts before they run them.
fn script(guard: &Guard, title: &str, content: &[u8]) -> Vec<String> {
    let options = guard.options();
    if !options.is("scripts") || content.is_empty() || guard.scripts.has(content) {
        return vec!["fine".into()];
    }
    let answer = guard.scanner.text(title, content);
    if judge(&answer, options.limit()) != Verdict::Bad {
        guard.scripts.add(content);
        return vec!["fine".into()];
    }
    let why = answer.reasons.first().map(|(_, text)| text.clone()).unwrap_or_default();
    let is_stopped = options.get("act") != "tell";
    let what = if is_stopped { "was stopped before it ran" } else { "is dangerous" };
    let name = Path::new(title).file_name().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.is_empty()).unwrap_or("A script".into());
    guard.events.add("script", format!("{name} {what}"), why.clone(), title);
    vec![if is_stopped { "bad" } else { "fine" }.into(), why]
}

fn listed(guard: &Guard) -> Lines {
    let mut signers: BTreeMap<PathBuf, String> = BTreeMap::new();
    hooks::all().into_iter().map(|hook| {
        let target = hook.target();
        let signer = target.as_ref().map(|target| signers.entry(target.clone()).or_insert_with(|| guard.scanner.signer(target).unwrap_or_default()).clone()).unwrap_or_default();
        vec!["hook".into(), hook.how.into(), hook.name, hook.command, hook.place, target.map(|target| target.to_string_lossy().into_owned()).unwrap_or_default(), signer]
    }).collect()
}

fn walls(guard: &Guard) -> Lines {
    let rules = guard.wall.rules().into_iter().map(|rule| vec!["rule".into(), rule.may, rule.program.to_string_lossy().into_owned(), rule.signer]);
    let mut online: BTreeMap<PathBuf, BTreeMap<String, usize>> = BTreeMap::new();
    for connection in connections::all() {
        if let Some(program) = process::path(connection.process) {
            *online.entry(program).or_default().entry(format!("{}:{}", connection.address, connection.port)).or_default() += 1;
        }
    }
    let online = online.into_iter().map(|(program, places)| vec!["online".into(), program.to_string_lossy().into_owned(), places.values().sum::<usize>().to_string(), places.into_keys().take(8).collect::<Vec<_>>().join(", ")]);
    let dropped: Vec<Vec<String>> = guard.wall.dropped.lock().unwrap().iter().map(|(time, dropped)| vec!["dropped".into(), time.to_string(), format!("{:?}", dropped.way).to_lowercase(), dropped.program.to_string_lossy().into_owned(), dropped.address.clone(), dropped.port.to_string()]).collect();
    rules.chain(online).chain(dropped).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_takes_every_place() {
        let mut talks = vec![7; MOST_OF_ONE];
        assert!(!has_room(&talks, 7) && has_room(&talks, 8));
        talks.extend(100..100 + (MOST_TALKS - MOST_OF_ONE) as u32);
        assert!(!has_room(&talks, 8));
    }

    #[test]
    fn only_stricter_is_for_everybody() {
        for (name, value, harmless) in [("files", "on", true), ("files", "off", false), ("daily", "full", true), ("daily", "off", false), ("skip", r"C:\", false), ("allow", "x", false), ("act", "away", false), ("wall", "off", false)] {
            assert_eq!(is_harmless(name, value), harmless, "{name} {value}");
        }
    }
}
