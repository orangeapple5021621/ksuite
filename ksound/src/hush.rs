//! Turns a program's own sound down to nothing while the Soundboard plays the changed version of
//! it instead. Windows hands over what is left at full precision, so nothing is lost by it.
//!
//! Windows remembers a program's volume, even after both are closed. So whatever happens, the
//! volume has to be given back: when this is dropped, or else by `repair`.

use crate::apps;
use kmic::{peak, Frame};
use std::path::{Path, PathBuf};
use windows::core::Interface;
use windows::Win32::Media::Audio::{AudioSessionStateActive, ISimpleAudioVolume};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE};

/// 80 dB down. An odd number, so nobody else sets it by chance.
const QUIET: f32 = 1.03e-4;

#[derive(PartialEq, Debug)]
pub enum Hold {
    /// Everything was quiet already.
    Same,
    /// Something was turned down just now, which takes Windows a moment.
    Changed,
    /// The program cannot be turned down.
    Refused,
}

struct Held {
    instance: String,
    name: String,
    control: ISimpleAudioVolume,
    before: f32,
}

pub struct Hush {
    held: Vec<Held>,
    /// The volume the program would have now.
    volume: f32,
    note: Note,
}

impl Hush {
    pub fn new(note: PathBuf) -> Self {
        Self { held: Vec::new(), volume: 1.0, note: Note::read(note) }
    }

    /// Turns down every sound connection of the program behind `process`.
    pub fn hold(&mut self, process: u32) -> Hold {
        let (mut changed, mut refused) = (false, false);
        for connection in apps::connections(process) {
            let Ok(control) = connection.cast::<ISimpleAudioVolume>() else { continue };
            let Ok(now) = (unsafe { control.GetMasterVolume() }) else { continue };
            let (instance, name) = (apps::instance(&connection), apps::name(&connection));
            // Still quiet from a time when it was never given back.
            let before = if now == QUIET { self.note.volume(&name).unwrap_or(1.0) } else { now };
            if now != QUIET {
                // Written down first, in case the next line is the last this process runs.
                self.note.add(&name, before);
                if unsafe { control.SetMasterVolume(QUIET, std::ptr::null()) }.is_err() {
                    refused = true;
                    continue;
                }
                changed = true;
            }
            let playing = unsafe { connection.GetState() } == Ok(AudioSessionStateActive);
            let at = self.held.iter().position(|held| held.instance == instance).unwrap_or(self.held.len());
            match self.held.get_mut(at) {
                Some(held) if now != QUIET => held.before = before,
                Some(_) => {}
                None => self.held.push(Held { instance, name, control, before }),
            }
            if playing || self.held.len() == 1 {
                self.volume = self.held[at].before;
            }
        }
        match (refused, changed) {
            (true, _) => Hold::Refused,
            (_, true) => Hold::Changed,
            _ => Hold::Same,
        }
    }

    /// Whether this sound cannot have come from a program that is held.
    pub fn escaped(&self, sound: &[Frame]) -> bool {
        let most = if self.held.is_empty() { 0.0 } else { QUIET * 2.0 };
        sound.iter().any(|frame| peak(*frame) > most)
    }

    /// Makes the sound as loud as the program would have been.
    pub fn undo(&self, sound: &mut [Frame]) {
        let gain = self.volume / QUIET;
        sound.iter_mut().for_each(|frame| *frame = frame.map(|sample| sample * gain));
    }
}

impl Drop for Hush {
    fn drop(&mut self) {
        for Held { name, control, before, .. } in &self.held {
            give_back(control, *before);
            self.note.remove(name);
        }
        self.note.write();
    }
}

/// Leaves a volume alone that someone has changed since.
fn give_back(control: &ISimpleAudioVolume, before: f32) -> bool {
    unsafe { control.GetMasterVolume() == Ok(QUIET) && control.SetMasterVolume(before, std::ptr::null()).is_ok() }
}

/// The volumes to give back, on disk so that they outlive a crash.
struct Note {
    file: PathBuf,
    volumes: Vec<(String, f32)>,
}

impl Note {
    fn read(file: PathBuf) -> Self {
        let line = |line: &str| {
            let (volume, name) = line.split_once(' ')?;
            let volume = volume.parse().ok().filter(|volume| (0.0..=1.0).contains(volume))?;
            Some((name.to_string(), volume))
        };
        let volumes = std::fs::read_to_string(&file).unwrap_or_default().lines().filter_map(line).collect();
        Self { file, volumes }
    }

    fn volume(&self, name: &str) -> Option<f32> {
        self.volumes.iter().find(|known| known.0 == name).map(|known| known.1)
    }

    fn remove(&mut self, name: &str) {
        self.volumes.retain(|known| known.0 != name);
    }

    fn add(&mut self, name: &str, volume: f32) {
        self.remove(name);
        self.volumes.push((name.into(), volume));
        self.write();
    }

    fn write(&self) {
        let text: String = self.volumes.iter().map(|(name, volume)| format!("{volume} {name}\r\n")).collect();
        let _ = if text.is_empty() { std::fs::remove_file(&self.file) } else { std::fs::write(&self.file, text) };
    }
}

pub fn note() -> PathBuf {
    kit::settings::folder().join("app volume.txt")
}

/// Gives back every volume that a Soundboard which crashed or was ended has left down. A program
/// that is closed now stays in the note and gets its volume back another time.
pub fn repair(file: &Path) {
    let mut note = Note::read(file.into());
    if note.volumes.is_empty() {
        return;
    }
    let mut found = Vec::new();
    for connection in apps::all_connections() {
        let name = apps::name(&connection);
        let (Some(before), Ok(control)) = (note.volume(&name), connection.cast()) else { continue };
        give_back(&control, before);
        found.push(name);
    }
    found.iter().for_each(|name| note.remove(name));
    note.write();
}

/// Waits for the Soundboard to end, however it does, and then repairs.
pub fn guard(soundboard: u32) {
    crate::device::join_audio();
    kit::window::trim_memory();
    if let Ok(process) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, soundboard) } {
        unsafe { WaitForSingleObject(process, INFINITE) };
        repair(&note());
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::device::{self, Listener, Speaker};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    /// A sound device nobody hears, for one test at a time, as they would record each other.
    pub fn silent_device() -> Option<(String, MutexGuard<'static, ()>)> {
        static ONE: Mutex<()> = Mutex::new(());
        device::join_audio();
        let Some(id) = quiet_id() else {
            println!("skipped: this PC has no silent sound device");
            return None;
        };
        Some((id, ONE.lock().unwrap_or_else(|broken| broken.into_inner())))
    }

    fn quiet_id() -> Option<String> {
        device::speakers().into_iter().find(|(_, name)| name.contains("Steam Streaming")).map(|found| found.0)
    }

    /// The program the other tests turn down: a 500 Hz tone at half strength.
    #[test]
    #[ignore = "started by the other tests"]
    pub fn plays_a_tone() {
        device::join_audio();
        let speaker = Speaker::open(&quiet_id().unwrap()).unwrap();
        let (mut at, start) = (0, Instant::now());
        while start.elapsed().as_secs() < 30 {
            let next = |frame: &mut Frame| {
                *frame = [(at as f32 / 96.0 * std::f32::consts::TAU).sin() * 0.5; 2];
                at = (at + 1) % 96;
            };
            speaker.play(|out| out.iter_mut().for_each(next)).unwrap();
        }
    }

    pub struct Player(Child, PathBuf);

    impl Player {
        /// Its own file name makes it another program than the tests.
        pub fn start(name: &str) -> Self {
            let program = std::env::temp_dir().join(name);
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
            let child = Command::new(&program).args(["plays_a_tone", "--ignored"]).stdout(Stdio::null()).spawn().unwrap();
            let start = Instant::now();
            while apps::connections(child.id()).is_empty() && start.elapsed().as_secs() < 5 {
                std::thread::sleep(Duration::from_millis(50));
            }
            Self(child, program)
        }

        pub fn volume(&self) -> ISimpleAudioVolume {
            apps::connections(self.0.id())[0].cast().unwrap()
        }

        pub fn at(&self) -> f32 {
            unsafe { self.volume().GetMasterVolume().unwrap() }
        }

        fn sound(&self) -> Vec<Frame> {
            record(self.0.id())
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
            let _ = std::fs::remove_file(&self.1);
        }
    }

    /// What a process and those it started play in a third of a second.
    pub fn record(process: u32) -> Vec<Frame> {
        let listener = Listener::open(process).unwrap();
        let (mut sound, start) = (Vec::new(), Instant::now());
        while start.elapsed().as_millis() < 500 {
            let settled = start.elapsed().as_millis() > 200;
            listener.hear(|part| if settled { sound.extend_from_slice(part) }).unwrap();
        }
        sound
    }

    pub fn loudest(sound: &[Frame]) -> f32 {
        sound.iter().fold(0.0, |most, frame| most.max(peak(*frame)))
    }

    #[test]
    fn a_program_goes_quiet_and_comes_back() {
        let Some(_silent) = silent_device() else { return };
        let note = std::env::temp_dir().join("ksound-test-volume.txt");
        let _ = std::fs::remove_file(&note);
        let player = Player::start("ksound-test-player-1.exe");
        unsafe { player.volume().SetMasterVolume(0.8, std::ptr::null()).unwrap() };

        let mut hush = Hush::new(note.clone());
        assert!(hush.escaped(&[[1e-6; 2]]), "nothing is held yet, so any sound is the program's own");
        assert_eq!((hush.hold(player.0.id()), hush.hold(player.0.id())), (Hold::Changed, Hold::Same));
        let mut sound = player.sound();
        assert!(!hush.escaped(&sound) && loudest(&sound) < 1e-4, "still {}", loudest(&sound));
        hush.undo(&mut sound);
        assert!((loudest(&sound) - 0.4).abs() < 0.001, "came back at {}", loudest(&sound));

        // Someone moves the volume in Windows' own mixer.
        unsafe { player.volume().SetMasterVolume(0.5, std::ptr::null()).unwrap() };
        assert!(hush.escaped(&player.sound()));
        assert_eq!(hush.hold(player.0.id()), Hold::Changed);
        drop(hush);
        assert_eq!(player.at(), 0.5);
        assert!(!note.exists());

        // The program ends first; Windows must not remember the quiet.
        let mut hush = Hush::new(note.clone());
        hush.hold(player.0.id());
        drop(player);
        drop(hush);
        let player = Player::start("ksound-test-player-1.exe");
        assert_eq!(player.at(), 0.5);

        // The Soundboard is killed: nothing is dropped, and the next start repairs. Another
        // program's volume in the same note waits for that program.
        std::fs::write(&note, "0.25 a program that is closed\n").unwrap();
        let mut hush = Hush::new(note.clone());
        hush.hold(player.0.id());
        std::mem::forget(hush);
        assert_eq!(player.at(), QUIET);
        repair(&note);
        assert_eq!(player.at(), 0.5);
        unsafe { player.volume().SetMasterVolume(1.0, std::ptr::null()).unwrap() };
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "0.25 a program that is closed\r\n");
        std::fs::remove_file(note).unwrap();
    }
}
