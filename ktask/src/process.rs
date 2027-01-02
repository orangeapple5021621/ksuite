//! What one process is, and the few things that can be changed about it.

use crate::actions;
use crate::native::ask_as_admin;
pub use crate::native::process::{cores, PRIORITIES};
use crate::native::process::{is_still, make};
use crate::sample::Process;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Priority(usize),
    Cores(usize),
    Pause(bool),
}

#[derive(Default)]
pub struct About {
    pub title: String,
    pub command: String,
    /// Started when and by whom, for how many bits, and with which rights.
    pub facts: String,
    pub priority: Option<usize>,
    pub cores: Option<usize>,
}

/// Changes a process, as administrator where that is needed.
pub fn change(process: &Process, change: Change) {
    if !actions::is_needed(&process.file) && !make(process, change) {
        let (what, value) = match change {
            Change::Priority(to) => ("priority", to),
            Change::Cores(to) => ("cores", to),
            Change::Pause(on) => ("pause", on as usize),
        };
        ask_as_admin(["--change".into(), what.into(), value.to_string(), process.id.to_string(), process.started.to_string()]);
    }
}

/// The other end of `change`, with administrator rights.
pub fn change_as_admin(arguments: &[&str]) {
    let [what, value, id, started] = arguments else { return };
    let (Ok(value), Ok(id), Ok(started)) = (value.parse(), id.parse(), started.parse()) else { return };
    let change = match *what {
        "priority" => Change::Priority(value),
        "cores" => Change::Cores(value),
        "pause" => Change::Pause(value == 1),
        _ => return,
    };
    make(&Process { id, started, ..Default::default() }, change);
}

/// Ends a process, and everything it started if `with_children`.
pub fn end(process: &Process, all: &[Process], with_children: bool) {
    let mut doomed = vec![process];
    if with_children {
        let mut next = 0;
        while let Some(parent) = doomed.get(next).copied() {
            doomed.extend(children(parent, all));
            next += 1;
        }
    }
    let doomed = doomed.into_iter().filter(|one| !actions::is_needed(&one.file) && is_still(one));
    actions::end_each(doomed.map(|one| one.id));
}

/// What a process started itself and is still there.
pub fn children<'a>(parent: &'a Process, all: &'a [Process]) -> impl Iterator<Item = &'a Process> {
    all.iter().filter(|one| one.parent == parent.id && one.id != parent.id && one.started >= parent.started)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{Focus, Sampler};
    use std::process::{Child, Command};

    fn find(sampler: &mut Sampler, id: u32) -> Option<Process> {
        sampler.sample(Focus::Processes);
        sampler.processes.iter().find(|process| process.id == id).cloned()
    }

    /// Starts a shell that waits for something it has started.
    #[cfg(windows)]
    fn some_process() -> Child {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        Command::new("cmd.exe").args(["/c", "ping -n 60 127.0.0.1 >nul"]).creation_flags(NO_WINDOW).spawn().unwrap()
    }

    #[cfg(not(windows))]
    fn some_process() -> Child {
        Command::new("sh").args(["-c", "sleep 60; exit 3"]).spawn().unwrap()
    }

    #[cfg(windows)]
    const NAMES: [&str; 3] = ["cmd.exe", "ping.exe", "ping -n 60"];
    #[cfg(not(windows))]
    const NAMES: [&str; 3] = ["sh", "sleep", "sleep 60"];

    #[test]
    fn a_process_can_be_read_changed_and_ended() {
        let _alone = crate::ALONE.lock();
        let mut child = some_process();
        std::thread::sleep(std::time::Duration::from_millis(400));
        let mut sampler = Sampler::new();
        let own = find(&mut sampler, child.id()).unwrap();
        assert_eq!((own.parent, own.file.as_str()), (std::process::id(), NAMES[0]));
        assert!(std::path::Path::new(&own.path).is_absolute() && !own.user.is_empty() && !own.is_paused);
        let about = About::read(&own, &sampler.processes);
        println!("{} | {} | {}", about.title, about.command, about.facts);
        let own_name = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert!(about.command.contains(NAMES[2]) && about.facts.contains("64-bit") && about.facts.contains(&format!("by {own_name}")));
        assert!(about.priority.is_some() && about.cores == Some(0));

        for wanted in [Change::Priority(1), Change::Cores(cores().len() - 1), Change::Pause(true)] {
            assert!(make(&own, wanted), "{wanted:?}");
        }
        let after = find(&mut sampler, child.id()).unwrap();
        let now = About::read(&after, &sampler.processes);
        assert_eq!((after.is_paused, now.priority, now.cores), (true, Some(1), Some(cores().len() - 1)));
        assert!(make(&own, Change::Pause(false)) && !find(&mut sampler, child.id()).unwrap().is_paused);

        let stranger = Process { started: own.started + 1, ..own.clone() };
        assert!(!make(&stranger, Change::Priority(2)), "another process with the same id is left alone");
        let ping = children(&own, &sampler.processes).find(|one| one.file.eq_ignore_ascii_case(NAMES[1])).unwrap().id;
        end(&own, &sampler.processes, true);
        child.wait().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(find(&mut sampler, ping).is_none(), "what it started is gone too");
    }

    #[test]
    fn the_system_itself_is_left_alone() {
        let process = Process { id: 4, file: crate::native::NEEDED[4].into(), ..Default::default() };
        change(&process, Change::Pause(true));
        end(&process, &[], true);
    }
}
