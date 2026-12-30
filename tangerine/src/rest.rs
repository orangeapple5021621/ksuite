//! Lets the browser rest while nobody can see any of its windows: they are minimised, or a game lies over them.

use crate::{page, tabs, web};
use crate::text::*;
use cef::*;
use std::time::Duration;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const LOOK: Duration = Duration::from_secs(if cfg!(feature = "rehearse") { 2 } else { 20 });
/// After this many looks without anybody there.
const SOON: u32 = 6;
const AGAIN: u32 = 45;
/// Tidying takes a moment, and needs the memory that is given back after it.
const TIDY: Duration = Duration::from_secs(5);

/// Watches for as long as the browser is open.
pub fn begin() {
    std::thread::spawn(|| {
        let mut looks = 0;
        loop {
            std::thread::sleep(LOOK);
            looks = if is_seen() { 0 } else { looks + 1 };
            if is_time(looks) {
                post_task(ThreadId::UI, Some(&mut Tidy::new(false)));
                std::thread::sleep(TIDY);
                // Kcord's page lives in the same engine, and somebody may be looking at it or talking through it.
                if web::is_awake() {
                    post_task(ThreadId::UI, Some(&mut Tidy::new(true)));
                } else {
                    give_back();
                }
            }
        }
    });
}

fn is_time(looks: u32) -> bool {
    looks >= SOON && (looks - SOON).is_multiple_of(AGAIN)
}

/// Gives back what a page only keeps in case it is needed again.
pub fn clean(host: &BrowserHost) {
    let mut level = dictionary_value_create();
    if let Some(level) = &level {
        level.set_string(Some(&string("level")), Some(&string("critical")));
    }
    host.execute_dev_tools_method(0, Some(&string("Memory.simulatePressureNotification")), level.as_mut());
    host.execute_dev_tools_method(0, Some(&string("HeapProfiler.collectGarbage")), None);
}

// With `gives_back`, each tab's own process takes out of memory what it doesn't use, instead of all of them at once.
wrap_task! {
    struct Tidy {
        gives_back: bool,
    }

    impl Task {
        fn execute(&self) {
            if !self.gives_back {
                return tabs::hosts().iter().for_each(clean);
            }
            for frame in tabs::hosts().iter().filter_map(|host| host.browser()?.main_frame()) {
                if let Some(mut rests) = process_message_create(Some(&string(page::REST))) {
                    frame.send_process_message(ProcessId::RENDERER, Some(&mut rests));
                }
            }
        }
    }
}

/// Whether a part of one of the browser's windows can be seen.
pub fn is_seen() -> bool {
    unsafe extern "system" fn look(window: HWND, seen: LPARAM) -> BOOL {
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        let is_seen = owner == GetCurrentProcessId() && IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && !kit::sight::is_covered(window);
        *(seen.0 as *mut bool) |= is_seen;
        (!is_seen).into()
    }
    let mut seen = false;
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut seen as isize)) };
    seen
}

/// Takes what is not in use out of memory in every process of the browser. What is still needed comes straight back.
pub fn give_back() {
    for id in family(&processes(), unsafe { GetCurrentProcessId() }) {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, id) {
                let _ = SetProcessWorkingSetSize(process, usize::MAX, usize::MAX);
                let _ = CloseHandle(process);
            }
        }
    }
}

/// Every process with the one that started it.
fn processes() -> Vec<(u32, u32)> {
    let mut all = Vec::with_capacity(512);
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut is_there = Process32FirstW(list, &mut one).is_ok();
        while is_there {
            all.push((one.th32ProcessID, one.th32ParentProcessID));
            is_there = Process32NextW(list, &mut one).is_ok();
        }
        let _ = CloseHandle(list);
    }
    all
}

/// The process, and those it started, directly or not.
fn family(all: &[(u32, u32)], first: u32) -> Vec<u32> {
    let mut found = vec![first];
    let mut at = 0;
    while let Some(parent) = found.get(at).copied() {
        found.extend(all.iter().filter(|(id, from)| *from == parent && !found.contains(id)).map(|(id, _)| *id).collect::<Vec<_>>());
        at += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rests_after_two_minutes_and_every_quarter_of_an_hour() {
        let times: Vec<u32> = (0..100).filter(|looks| is_time(*looks)).map(|looks| looks * LOOK.as_secs() as u32).collect();
        assert_eq!(times, [120, 1020, 1920]);
    }

    #[test]
    fn only_what_the_browser_started_is_its_family() {
        assert_eq!(family(&[(1, 0), (5, 1), (7, 5), (8, 7), (9, 1), (5, 8)], 5), [5, 7, 8]);
    }
}
