//! Spotify keeps hundreds of megabytes from its start that it never looks at again. While its window is not in use, all
//! of it goes back to Windows; what the music and the window still need is there again at once.

use crate::apps;
use kit::program::path_of;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::Owned;

/// Less than this is not worth the effort.
const MUCH: usize = 300 << 20;
const PAUSE: Duration = Duration::from_secs(120);

/// The processes that were there the last time, and when they gave something back.
static KNOWN: Mutex<(Vec<u32>, Option<Instant>)> = Mutex::new((Vec::new(), None));

/// To be called now and then. It works beside the bar, which never waits for it.
pub fn see_to_spotify() {
    let work = || {
        let Some(program) = apps::dressed_spotify() else { return };
        let Ok(mut known) = KNOWN.try_lock() else { return };
        let (all, given) = (running(&program), known.1);
        // One that has just started still needs what it loads.
        let is_settled = !all.is_empty() && all.first() == known.0.first();
        let is_due = given.is_none_or(|given| given.elapsed() > PAUSE);
        if is_settled && is_due && !all.contains(&in_front()) && all.iter().map(|process| held(*process)).sum::<usize>() > MUCH {
            all.iter().for_each(|process| give_back(*process));
            known.1 = Some(Instant::now());
        }
        known.0 = all;
    };
    let _ = std::thread::Builder::new().name("thrift".into()).stack_size(128 * 1024).spawn(work);
}

/// The processes of a program, the first one first.
fn running(program: &str) -> Vec<u32> {
    let name = program.rsplit('\\').next().unwrap_or_default();
    // Each with the one that started it.
    let mut all = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Vec::new() };
        let list = Owned::new(list);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*list, &mut entry).is_ok();
        while more {
            if String::from_utf16_lossy(&entry.szExeFile).trim_end_matches('\0').eq_ignore_ascii_case(name) && path_of(entry.th32ProcessID).eq_ignore_ascii_case(program) {
                all.push((entry.th32ParentProcessID, entry.th32ProcessID));
            }
            more = Process32NextW(*list, &mut entry).is_ok();
        }
    }
    let ids: Vec<u32> = all.iter().map(|(_, id)| *id).collect();
    all.sort_by_key(|(parent, _)| ids.contains(parent));
    all.into_iter().map(|(_, id)| id).collect()
}

fn in_front() -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
    process
}

fn open(process: u32) -> Option<Owned<HANDLE>> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, process).ok().map(|process| Owned::new(process)) }
}

fn held(process: u32) -> usize {
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let read = open(process).map(|process| unsafe { GetProcessMemoryInfo(*process, &mut memory, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) });
    if read.is_some_and(|read| read.is_ok()) { memory.WorkingSetSize } else { 0 }
}

fn give_back(process: u32) {
    let _ = open(process).map(|process| unsafe { SetProcessWorkingSetSize(*process, usize::MAX, usize::MAX) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_gives_back_what_it_does_not_use() {
        let folder = std::env::temp_dir().join(format!("kshell thrift {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("rests.exe");
        std::fs::copy(std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\PING.EXE"), &program).unwrap();
        let mut child = std::process::Command::new(&program).args(["-n", "20", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let found = running(&program.to_string_lossy());
        let before = held(child.id());
        give_back(child.id());
        let after = held(child.id());
        let still = child.try_wait().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        let _ = std::fs::remove_dir_all(folder);
        assert_eq!(found, [child.id()]);
        assert!(before > 0 && after < before && still.is_none(), "{before} {after} {still:?}");
    }
}
