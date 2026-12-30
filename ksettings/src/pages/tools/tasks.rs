//! What Windows starts at certain times, instead of `taskschd.msc`.

use super::{ask, List};
use crate::dates;
use crate::picker;
use crate::rows::{Group, Row};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

const WHEN: [&str; 3] = ["When you sign in", "Every day", "Every week"];

static LIST: List = List::new();
/// The new task that is being put together: its name, program, when, and at what time.
static DRAFT: Mutex<(String, String, usize, String)> = Mutex::new((String::new(), String::new(), 0, String::new()));

struct Task {
    name: String,
    path: String,
    on: bool,
    runs: bool,
    last: f64,
    next: f64,
}

pub fn read() -> Vec<Group> {
    let mut all = Vec::new();
    if let Ok(top) = unsafe { folder("\\") } {
        unsafe { collect(&top, &mut all) };
    }
    all.sort_by_key(|task| task.name.to_lowercase());
    all.retain(|task| LIST.fits(&task.path));
    let (theirs, own): (Vec<Task>, Vec<Task>) = all.into_iter().partition(|task| task.path.starts_with(r"\Microsoft\"));
    vec![
        Group::new("", vec![LIST.search("Name of a task")]),
        Group::new("From your programs", own.iter().flat_map(rows).collect()),
        Group::new("From Windows", theirs.iter().flat_map(rows).collect()),
        Group::new("A new one", draft()),
    ]
}

fn rows(task: &Task) -> Vec<Row> {
    let note = match (task.on, task.runs) {
        (_, true) => "Runs right now".into(),
        (false, _) => "Off".into(),
        _ if task.next > 1.0 => format!("Next: {}", when(task.next)),
        _ => "Waits for something to happen".to_string(),
    };
    LIST.entry(&task.path, if task.on { "\u{E823}" } else { "\u{E8D8}" }, task.name.clone(), note, || {
        let act = |what: &'static str| {
            let path = task.path.clone();
            // Tasks of one's own need no administrator.
            move || if set(&path, what).is_err() { ask(&["task", &path, what]) }
        };
        let (on, off) = (act("on"), act("off"));
        let mut rows = vec![Row::switch("", "On", task.on, move |to| if to { on() } else { off() })];
        if let Ok((about, does)) = unsafe { more(&task.path) } {
            if !about.is_empty() {
                rows.insert(0, Row::value("", "What it is for", "").note(about));
            }
            rows.push(Row::value("", "Starts", "").note(does));
        }
        rows.push(Row::value("", "Last time", if task.last > 40_000.0 { when(task.last) } else { "Never".into() }));
        rows.push(if task.runs { Row::button("", "End it", "End", act("stop")) } else { Row::button("", "Run it now", "Run", act("run")) });
        rows.push(Row::careful("", "Remove it for good", "Remove", act("remove")));
        rows
    })
}

fn draft() -> Vec<Row> {
    let (name, program, chosen, time) = DRAFT.lock().unwrap().clone();
    let mut rows = vec![
        Row::field("\u{E710}", "Name", name.clone(), "What it is called", |text| DRAFT.lock().unwrap().0 = text.into()),
        Row::button("\u{ECAA}", "Program", "Choose", || {
            if let Some(file) = picker::ask(picker::PROGRAMS) {
                DRAFT.lock().unwrap().1 = file;
            }
        }).note(if program.is_empty() { "Nothing yet".into() } else { program.clone() }),
        Row::pick("\u{E823}", "Starts", WHEN.map(String::from).to_vec(), chosen, |i| DRAFT.lock().unwrap().2 = i),
    ];
    if chosen > 0 {
        rows.push(Row::field("\u{E823}", "At", time.clone(), "18:30", |text| DRAFT.lock().unwrap().3 = text.into()));
    }
    if is_name(&name) && !program.is_empty() && (chosen == 0 || clock(&time).is_some()) {
        rows.push(Row::button("\u{E73E}", "All set", "Add", move || {
            let when = if chosen == 0 { "sign in".into() } else { format!("{} {time}", ["", "daily", "weekly"][chosen]) };
            ask(&["new task", &name, &program, &when]);
            *DRAFT.lock().unwrap() = Default::default();
        }));
    }
    rows
}

fn when(days: f64) -> String {
    let parts = dates::parts(dates::from_days(days));
    format!("{} {:02}:{:02}", dates::date(&parts, None), parts.wHour, parts.wMinute)
}

unsafe fn folder(path: &str) -> Result<ITaskFolder> {
    let tasks: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
    let nothing = VARIANT::default();
    tasks.Connect(&nothing, &nothing, &nothing, &nothing)?;
    tasks.GetFolder(&BSTR::from(path))
}

/// Everything in a folder and those below it. What the user may not see is left out.
unsafe fn collect(folder: &ITaskFolder, into: &mut Vec<Task>) {
    if let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) {
        let one = |i: i32| -> Result<Task> {
            let task = tasks.get_Item(&VARIANT::from(i))?;
            Ok(Task {
                name: task.Name()?.to_string(),
                path: task.Path()?.to_string(),
                on: task.Enabled()?.as_bool(),
                runs: task.State()? == TASK_STATE_RUNNING,
                last: task.LastRunTime().unwrap_or(0.0),
                next: task.NextRunTime().unwrap_or(0.0),
            })
        };
        into.extend((1..=tasks.Count().unwrap_or(0)).filter_map(|i| one(i).ok()));
    }
    if let Ok(below) = folder.GetFolders(0) {
        (1..=below.Count().unwrap_or(0)).filter_map(|i| below.get_Item(&VARIANT::from(i)).ok()).for_each(|next| collect(&next, into));
    }
}

unsafe fn task(path: &str) -> Result<(ITaskFolder, IRegisteredTask, BSTR)> {
    let (place, name) = path.rsplit_once('\\').ok_or(Error::empty())?;
    let (folder, name) = (folder(if place.is_empty() { "\\" } else { place })?, BSTR::from(name));
    let task = folder.GetTask(&name)?;
    Ok((folder, task, name))
}

/// What a task is for, and what it starts.
unsafe fn more(path: &str) -> Result<(String, String)> {
    let about = task(path)?.1.Definition()?;
    let mut words = BSTR::new();
    let _ = about.RegistrationInfo()?.Description(&mut words);
    let actions = about.Actions()?;
    let mut does = Vec::new();
    let mut count = 0;
    actions.Count(&mut count)?;
    for i in 1..=count {
        let action = actions.get_Item(i)?;
        does.push(match action.cast::<IExecAction>() {
            Ok(program) => {
                let (mut path, mut arguments) = (BSTR::new(), BSTR::new());
                program.Path(&mut path)?;
                let _ = program.Arguments(&mut arguments);
                format!("{path} {arguments}").trim().to_string()
            }
            Err(_) => "A part of Windows".into(),
        });
    }
    // Windows' own descriptions may only name a text in a library.
    let words = words.to_string();
    Ok((if words.starts_with("$(@") { String::new() } else { words.replace(['\r', '\n'], " ") }, does.join(", ")))
}

pub fn set(path: &str, what: &str) -> Result<()> {
    unsafe {
        let (folder, task, name) = task(path)?;
        match what {
            "on" | "off" => task.SetEnabled(VARIANT_BOOL::from(what == "on")),
            "run" => task.Run(&VARIANT::default()).map(|_| ()),
            "stop" => task.Stop(0),
            "remove" => folder.DeleteTask(&name, 0),
            _ => Err(Error::empty()),
        }
    }
}

/// This runs with administrator rights.
pub fn remove(paths: &[&str]) -> bool {
    paths.iter().map(|path| set(path, "remove").is_ok()).fold(!paths.is_empty(), |all, done| all & done)
}

pub fn exists(path: &str) -> bool {
    unsafe { task(path) }.is_ok()
}

/// Every task that starts a program of its own: its path, that program, and all about it in the words of Windows.
pub fn with_programs() -> Vec<(String, String, String)> {
    let mut all = Vec::new();
    if let Ok(top) = unsafe { folder("\\") } {
        unsafe { collect(&top, &mut all) };
    }
    let program = |path: &str| unsafe {
        let task = task(path).ok()?.1;
        let actions = task.Definition().ok()?.Actions().ok()?;
        let mut count = 0;
        actions.Count(&mut count).ok()?;
        // With several, one that is gone does not make the task useless.
        let action = (count == 1).then(|| actions.get_Item(1).ok()?.cast::<IExecAction>().ok()).flatten()?;
        let mut program = BSTR::new();
        action.Path(&mut program).ok()?;
        Some((program.to_string(), task.Xml().ok()?.to_string()))
    };
    all.iter().filter_map(|task| program(&task.path).map(|(program, words)| (task.path.clone(), program, words))).collect()
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() < 100 && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
}

fn clock(time: &str) -> Option<(u8, u8)> {
    let (hour, minute) = time.split_once(':')?;
    let read = |text: &str| text.parse::<u8>().ok();
    Some((read(hour)?, read(minute)?)).filter(|(hour, minute)| *hour < 24 && *minute < 60)
}

/// This runs with administrator rights, but the program will only have those of the user.
pub fn add(name: &str, program: &str, when: &str) -> Result<()> {
    let text = plan(program, when, &dates::stamp(dates::now())[..10]).filter(|_| is_name(name)).ok_or(Error::empty())?;
    let nothing = VARIANT::default();
    unsafe { folder("\\")?.RegisterTask(&BSTR::from(name), &BSTR::from(text), TASK_CREATE.0, &nothing, &nothing, TASK_LOGON_INTERACTIVE_TOKEN, &nothing) }.map(|_| ())
}

/// The new task as Windows wants it described.
fn plan(program: &str, when: &str, today: &str) -> Option<String> {
    let program = program.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let trigger = match when.split_once(' ')? {
        ("sign", "in") => "<LogonTrigger/>".into(),
        (kind, time) => {
            let (hour, minute) = clock(time)?;
            let days = "<Monday/><Tuesday/><Wednesday/><Thursday/><Friday/><Saturday/><Sunday/>";
            let how = match kind {
                "daily" => "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".into(),
                "weekly" => format!("<ScheduleByWeek><WeeksInterval>1</WeeksInterval><DaysOfWeek>{}</DaysOfWeek></ScheduleByWeek>", weekday(today, days)?),
                _ => return None,
            };
            format!("<CalendarTrigger><StartBoundary>{today}T{hour:02}:{minute:02}:00</StartBoundary>{how}</CalendarTrigger>")
        }
    };
    Some(format!("<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\"><Triggers>{trigger}</Triggers>\
        <Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\
        <StartWhenAvailable>true</StartWhenAvailable><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>\
        <Actions><Exec><Command>{program}</Command></Exec></Actions></Task>"))
}

/// The day of the week of a date, picked from `days`, which begins with Monday.
fn weekday<'a>(date: &str, days: &'a str) -> Option<&'a str> {
    let parts = dates::parts(dates::read_stamp(&format!("{date} 12:00"))?);
    let at = (parts.wDayOfWeek as usize + 6) % 7;
    days.split_inclusive('>').nth(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_found_and_described() {
        crate::worker::prepare();
        let mut all = Vec::new();
        unsafe { collect(&folder("\\").unwrap(), &mut all) };
        let clock = all.iter().find(|task| task.path.ends_with(r"\Time Synchronization\SynchronizeTime")).unwrap();
        assert!(all.len() > 40 && !unsafe { more(&clock.path) }.unwrap().1.is_empty());
        assert!(set(r"\no such task", "run").is_err() && set(&clock.path, "explode").is_err());
    }

    #[test]
    fn new_tasks_are_described_well() {
        let text = plan(r"C:\a & b\c.exe", "weekly 18:05", "2026-12-29").unwrap();
        assert!(text.contains(r"C:\a &amp; b\c.exe") && text.contains("<Tuesday/></DaysOfWeek>") && text.contains("2026-12-29T18:05:00"));
        assert!(plan("a", "sign in", "2026-12-29").unwrap().contains("<LogonTrigger/>"));
        assert!(plan("a", "daily 25:00", "2026-12-29").is_none() && plan("a", "hourly 1:00", "2026-12-29").is_none() && !is_name(r"a\b"));
    }
}
