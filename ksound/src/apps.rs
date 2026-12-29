//! Which programs are playing sound, and which process to listen to for one of them.

use crate::device;
use std::collections::HashMap;
use windows::core::{Interface, Result, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

pub const SPOTIFY: &str = "spotify.exe";

/// The suite's own window around Spotify's web player counts as Spotify too.
const SPOTIFY_LIGHT: &str = "kmusic.exe";

/// Windows' web engine plays for the program that opened it.
const WEB_ENGINE: &str = "msedgewebview2.exe";

struct Process {
    parent: u32,
    file: String,
}

type Processes = HashMap<u32, Process>;

fn processes() -> Processes {
    let mut all = HashMap::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut entry);
        while more.is_ok() {
            let file = PWSTR(entry.szExeFile.as_mut_ptr()).to_string().unwrap_or_default().to_lowercase();
            all.insert(entry.th32ProcessID, Process { parent: entry.th32ParentProcessID, file });
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    all
}

/// The process that started all the others of the same program.
fn root(all: &Processes, mut id: u32) -> u32 {
    for _ in 0..16 {
        let Some(process) = all.get(&id) else { break };
        match all.get(&process.parent) {
            Some(parent) if process.parent != id && (parent.file == process.file || process.file == WEB_ENGINE) => id = process.parent,
            _ => break,
        }
    }
    id
}

/// Every program's connection to the speakers, on every device.
pub fn all_connections() -> Vec<IAudioSessionControl2> {
    let mut found = Vec::new();
    let _ = gather(&mut found);
    found
}

fn gather(found: &mut Vec<IAudioSessionControl2>) -> Result<()> {
    unsafe {
        let all = device::devices()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let manager: IAudioSessionManager2 = all.Item(i)?.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            for j in 0..list.GetCount()? {
                found.push(list.GetSession(j)?.cast()?);
            }
        }
    }
    Ok(())
}

/// The process behind a connection; Windows' own sounds have none.
fn owner(connection: &IAudioSessionControl2) -> u32 {
    unsafe { connection.GetProcessId() }.unwrap_or(0)
}

/// What tells one connection from all others.
pub fn instance(connection: &IAudioSessionControl2) -> String {
    text(unsafe { connection.GetSessionInstanceIdentifier() })
}

/// The name under which Windows remembers a volume: a program on one device.
pub fn name(connection: &IAudioSessionControl2) -> String {
    text(unsafe { connection.GetSessionIdentifier() })
}

fn text(given: Result<PWSTR>) -> String {
    let Ok(given) = given else { return String::new() };
    unsafe {
        let text = given.to_string().unwrap_or_default();
        CoTaskMemFree(Some(given.0.cast()));
        text
    }
}

/// The connections of the program that `process` started.
pub fn connections(process: u32) -> Vec<IAudioSessionControl2> {
    let all = processes();
    all_connections().into_iter().filter(|connection| root(&all, owner(connection)) == process).collect()
}

/// Processes with a connection, those playing at this moment first.
fn with_connection() -> Vec<u32> {
    let playing = |connection: &IAudioSessionControl2| unsafe { connection.GetState() } == Ok(AudioSessionStateActive);
    let mut all = all_connections();
    all.sort_by_key(|connection| !playing(connection));
    all.iter().map(owner).collect()
}

/// Programs that have sound, as file names, those playing now first.
pub fn with_sound() -> Vec<String> {
    let all = processes();
    let mut names: Vec<String> = Vec::new();
    for id in with_connection().into_iter().filter(|id| *id != 0 && *id != std::process::id()) {
        let name = all.get(&root(&all, id)).map_or("", |process| &process.file);
        let name = if name == SPOTIFY_LIGHT { SPOTIFY } else { name };
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.into());
        }
    }
    names
}

/// The process to listen to for program `file`: the one that is playing if several are open.
pub fn find(file: &str) -> Option<u32> {
    let all = processes();
    let wanted = |id: &u32| {
        let name = all.get(id).map_or("", |process| &process.file);
        name == file || file == SPOTIFY && name == SPOTIFY_LIGHT
    };
    let heard = with_connection().into_iter().map(|id| root(&all, id)).find(|id| wanted(id));
    heard.or_else(|| all.keys().copied().filter(|id| wanted(id)).map(|id| root(&all, id)).min())
}

/// "chrome.exe" as people call it.
pub fn title(file: &str) -> String {
    let name = file.trim_end_matches(".exe");
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Tells when a process has ended.
pub struct Watch(HANDLE);

impl Watch {
    pub fn new(process: u32) -> Option<Self> {
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, process) }.ok().map(Self)
    }

    pub fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_program_behind_a_helper_process() {
        let list = [(10, 1, "explorer.exe"), (20, 10, "spotify.exe"), (21, 20, "spotify.exe"), (30, 10, "kmusic.exe"), (31, 30, WEB_ENGINE), (32, 31, WEB_ENGINE)];
        let all: Processes = list.iter().map(|(id, parent, file)| (*id, Process { parent: *parent, file: file.to_string() })).collect();
        assert_eq!([21, 20, 32, 10, 99].map(|id| root(&all, id)), [20, 20, 30, 10, 99]);
        assert_eq!(title("chrome.exe"), "Chrome");
    }

    #[test]
    #[ignore = "a measurement"]
    fn look_cost() {
        device::join_audio();
        for _ in 0..2 {
            let start = std::time::Instant::now();
            (0..20).for_each(|_| _ = processes());
            let a = start.elapsed().as_secs_f64() * 50.0;
            let start = std::time::Instant::now();
            (0..20).for_each(|_| _ = all_connections());
            println!("processes {a:.2} ms, connections {:.2} ms", start.elapsed().as_secs_f64() * 50.0);
        }
    }

    /// `cargo test -p ksound spotify_volume -- --ignored --nocapture`: only looks.
    #[test]
    #[ignore = "needs Spotify to be open"]
    fn spotify_volume() {
        use windows::Win32::Media::Audio::ISimpleAudioVolume;
        device::join_audio();
        let process = find(SPOTIFY).expect("Spotify is not open");
        for connection in connections(process) {
            let volume = unsafe { connection.cast::<ISimpleAudioVolume>().unwrap().GetMasterVolume().unwrap() };
            println!("Spotify's volume in Windows is {volume}, state {}", unsafe { connection.GetState().unwrap().0 });
        }
    }

    /// `cargo test -p ksound hear_spotify -- --ignored --nocapture`
    #[test]
    #[ignore = "needs Spotify to be open"]
    fn hear_spotify() {
        device::join_audio();
        println!("programs with sound: {:?}", with_sound());
        let process = find(SPOTIFY).expect("Spotify is not open");
        let listener = device::Listener::open(process).unwrap();
        let (mut frames, mut loudest) = (0, 0.0f32);
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 3 {
            let hear = |sound: &[kmic::Frame]| {
                frames += sound.len();
                loudest = sound.iter().fold(loudest, |most, frame| most.max(kmic::peak(*frame)));
            };
            listener.hear(hear).unwrap();
        }
        println!("process {process}: {frames} frames in 3 seconds, loudest {loudest:.3}");
    }
}
