//! Everything that runs while the window rests: playing sounds, hearing Spotify, and mixing
//! both for the headphones and the microphone. Each thread sleeps while it has nothing to do.

use crate::decode::Reader;
use crate::hush::{self, Hold, Hush};
use crate::tone::{Shaper, Tone};
use crate::{apps, device};
use kmic::link::{Mapped, NAME};
use kmic::ring::{Follower, Ring};
use kmic::{peak, Frame, RATE};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::*;

/// A volume with its switch, and how loud the sound behind it is right now.
#[derive(Default)]
pub struct Dial {
    volume: AtomicU32,
    level: AtomicU32,
}

impl Dial {
    /// Zero is off.
    pub fn set(&self, volume: f32) {
        self.volume.store(volume.to_bits(), Relaxed);
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Relaxed))
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }

    /// Rises at once and falls slowly, so the eye can follow.
    fn show(&self, sound: &[Frame], volume: f32) {
        let loudest = sound.iter().fold(0.0, |most: f32, frame| most.max(peak(*frame))) * volume;
        self.level.store(loudest.max(self.level() * 0.93).to_bits(), Relaxed);
    }
}

/// What is chosen by name rather than by turning something.
#[derive(Clone, Default, PartialEq)]
pub struct Choice {
    pub tone: Tone,
    /// File name of the program to listen to.
    pub app: String,
    /// Id of the device to play on; empty follows Windows.
    pub speaker: String,
    /// Play the app through here too, instead of leaving that to the app itself.
    pub hear_app: bool,
    /// Play the board as loud here as in the microphone, instead of as it is.
    pub hear_board: bool,
}

#[derive(Default)]
struct Shared {
    quit: AtomicBool,
    live: AtomicBool,
    app: Dial,
    board: Dial,
    ear: Dial,
    app_open: AtomicBool,
    hear_app: AtomicBool,
    /// The app itself is quiet now, so the headphones need its sound from here.
    app_held: AtomicBool,
    choice: Mutex<Choice>,
    voices: Mutex<Vec<Voice>>,
    /// Where the app's own volume is written down while it is turned down.
    note: PathBuf,
    link: Mutex<Option<Mapped>>,
    from_app: Ring,
    to_ear: Ring,
}

/// Locks even if another thread broke off while holding it; what is inside stays usable.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// A piece of a sound and where in it the piece starts.
type Piece = (usize, Vec<Frame>);

/// One playing sound. A thread of its own reads the file, so a slow disk never stops the rest.
struct Voice {
    sound: u64,
    feed: Receiver<Piece>,
    piece: Piece,
    at: usize,
    volume: f32,
    repeat: Arc<AtomicBool>,
    leaving: bool,
    fade: f32,
}

const FADE: f32 = 1.0 / 240.0;

impl Voice {
    /// Adds the next frames to `mix`. False once there is nothing left to play.
    fn add(&mut self, mix: &mut [Frame]) -> bool {
        for frame in mix {
            if self.at >= self.piece.1.len() {
                match self.feed.try_recv() {
                    Ok(piece) => (self.piece, self.at) = (piece, 0),
                    Err(TryRecvError::Empty) => return !self.leaving,
                    Err(TryRecvError::Disconnected) => return false,
                }
            }
            if self.leaving {
                self.fade -= FADE;
                if self.fade <= 0.0 {
                    return false;
                }
            }
            let [left, right] = self.piece.1.get(self.at).copied().unwrap_or_default();
            let volume = self.volume * self.fade;
            *frame = [frame[0] + left * volume, frame[1] + right * volume];
            self.at += 1;
        }
        true
    }
}

fn feed(path: PathBuf, repeat: Arc<AtomicBool>, out: SyncSender<Piece>) {
    loop {
        let Some(mut reader) = Reader::open(&path) else { return };
        let mut at = 0;
        while let Some(frames) = reader.next() {
            let count = frames.len();
            if out.send((at, frames)).is_err() {
                return;
            }
            at += count;
        }
        if at == 0 || !repeat.load(Relaxed) {
            return;
        }
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    beats: u32,
    mic_in_use: bool,
}

/// How the program being listened to is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hearing {
    Closed,
    Quiet,
    Playing,
}

impl Engine {
    pub fn start(note: PathBuf) -> Self {
        let shared = Arc::new(Shared { note, ..Default::default() });
        let run = |name: &str, job: Box<dyn FnOnce(&Shared) + Send>| {
            let shared = shared.clone();
            let work = move || {
                device::join_audio();
                job(&shared)
            };
            thread::Builder::new().name(name.into()).stack_size(256 << 10).spawn(work).expect("Windows refused a thread")
        };
        let speaker = run("speaker", Box::new(speak));
        let to_speaker = speaker.thread().clone();
        let mixer = run("mixer", Box::new(move |shared| mix(shared, &to_speaker)));
        let to_mixer = mixer.thread().clone();
        let listener = run("listener", Box::new(move |shared| listen(shared, &to_mixer)));
        Self { threads: vec![mixer, speaker, listener], shared, beats: 0, mic_in_use: false }
    }

    fn wake(&self) {
        self.threads.iter().for_each(|thread| thread.thread().unpark());
    }

    pub fn play(&self, sound: u64, path: PathBuf, volume: f32, repeat: bool) {
        let (send, feed_) = sync_channel(6);
        let repeat = Arc::new(AtomicBool::new(repeat));
        let again = repeat.clone();
        let reader = thread::Builder::new().name("reader".into()).stack_size(512 << 10);
        if reader.spawn(move || feed(path, again, send)).is_ok() {
            let voice = Voice { sound, feed: feed_, piece: (0, Vec::new()), at: 0, volume, repeat, leaving: false, fade: 1.0 };
            lock(&self.shared.voices).push(voice);
            self.wake();
        }
    }

    fn each(&self, sound: Option<u64>, change: impl FnMut(&mut Voice)) {
        lock(&self.shared.voices).iter_mut().filter(|voice| sound.is_none_or(|id| id == voice.sound)).for_each(change);
    }

    /// Stops one sound, or all of them.
    pub fn stop(&self, sound: Option<u64>) {
        self.each(sound, |voice| voice.leaving = true);
    }

    pub fn change(&self, sound: u64, volume: f32, repeat: bool) {
        self.each(Some(sound), |voice| {
            voice.volume = volume;
            voice.repeat.store(repeat, Relaxed);
        });
    }

    /// Playing sounds and how many seconds into each we are; the newest comes last.
    pub fn playing(&self) -> Vec<(u64, f32)> {
        let place = |voice: &Voice| (voice.sound, (voice.piece.0 + voice.at) as f32 / RATE as f32);
        lock(&self.shared.voices).iter().filter(|voice| !voice.leaving).map(place).collect()
    }

    /// `voice` is None while nothing should reach the microphone.
    pub fn set(&self, choice: Choice, app: f32, board: f32, ear: f32, voice: Option<f32>) {
        let shared = &self.shared;
        shared.hear_app.store(choice.hear_app, Relaxed);
        *lock(&shared.choice) = choice;
        shared.app.set(app);
        shared.board.set(board);
        shared.ear.set(ear);
        shared.live.store(voice.is_some(), Relaxed);
        if let Some(link) = &*lock(&shared.link) {
            link.set_voice(voice);
        }
        self.wake();
    }

    /// Finds the plugin, tells it the app is still here, and sees whether any app is using the
    /// microphone. Call about once a second.
    pub fn check(&mut self, voice: Option<f32>) {
        let mut link = lock(&self.shared.link);
        if link.is_none() && voice.is_some() {
            *link = Mapped::open(NAME).ok();
            self.beats = link.as_ref().map_or(0, |link| link.beats());
        }
        if let Some(link) = &*link {
            link.set_voice(voice);
        }
        let beats = link.as_ref().map_or(self.beats, |link| link.beats());
        self.mic_in_use = beats != self.beats;
        self.beats = beats;
    }

    pub fn mic_in_use(&self) -> bool {
        self.mic_in_use
    }

    /// How loud Spotify, the board, the voice and the headphones are.
    pub fn levels(&self) -> [f32; 4] {
        let voice = lock(&self.shared.link).as_ref().filter(|_| self.mic_in_use).map_or(0.0, |link| link.level());
        [self.shared.app.level(), self.shared.board.level(), voice, self.shared.ear.level()]
    }

    /// Whether an app is turned down that will need its volume back.
    pub fn holds_app(&self) -> bool {
        self.shared.app_held.load(Relaxed)
    }

    pub fn hearing(&self) -> Hearing {
        match (self.shared.app_open.load(Relaxed), self.shared.app.level() > 0.001) {
            (false, _) => Hearing::Closed,
            (true, false) => Hearing::Quiet,
            (true, true) => Hearing::Playing,
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.quit.store(true, Relaxed);
        self.wake();
        self.threads.drain(..).for_each(|thread| _ = thread.join());
        if let Some(link) = &*lock(&self.shared.link) {
            link.set_voice(None);
        }
    }
}

impl Shared {
    fn quits(&self) -> bool {
        self.quit.load(Relaxed)
    }

    fn wants_app(&self) -> bool {
        self.hear_app.load(Relaxed) || self.live.load(Relaxed) && self.app.volume() > 0.0
    }

    fn speaker_id(&self) -> Option<String> {
        let chosen = lock(&self.choice).speaker.clone();
        if chosen.is_empty() { device::default_id(false) } else { Some(chosen) }
    }
}

/// Wakes a thread every 10 ms without making Windows' clock run faster for everyone.
struct Beat(HANDLE);

impl Beat {
    fn start() -> Self {
        unsafe {
            let timer = CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0);
            let timer = timer.unwrap_or_default();
            let _ = SetWaitableTimer(timer, &-100_000, 10, None, None, false);
            Self(timer)
        }
    }

    fn wait(&self) {
        // Without a timer this comes back at once, and must still not spin.
        if unsafe { WaitForSingleObject(self.0, 100) } == windows::Win32::Foundation::WAIT_FAILED {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Beat {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Multiplies by a volume that glides to `goal`, so moving a slider does not crackle.
fn turn(sound: &mut [Frame], now: &mut f32, goal: f32) {
    let step = (goal - *now) / sound.len().max(1) as f32;
    for frame in sound {
        *now += step;
        *frame = frame.map(|sample| sample * *now);
    }
    *now = goal;
}

fn add(all: &mut [Frame], more: &[Frame]) {
    all.iter_mut().zip(more).for_each(|(all, more)| *all = [all[0] + more[0], all[1] + more[1]]);
}

fn mix(shared: &Shared, speaker: &Thread) {
    let (mut for_ear, mut for_mic) = (Shaper::default(), Shaper::default());
    let mut app = Follower::new(RATE);
    let (mut app_volume, mut board_volume) = (0.0, 0.0);
    let mut heard = 0;
    while !shared.quits() {
        if lock(&shared.voices).is_empty() && shared.from_app.written() == heard {
            thread::park();
            continue;
        }
        let (beat, start) = (Beat::start(), Instant::now());
        let (mut done, mut quiet) = (0u64, 0);
        // Half a second of silence at the end lets everything ring out.
        while quiet < RATE as u64 / 2 && !shared.quits() {
            beat.wait();
            let mut due = (start.elapsed().as_secs_f64() * RATE) as u64 - done;
            done += due;
            // After the PC slept there is nothing worth catching up on.
            due = due.min(RATE as u64 / 10);
            let count = due as usize;

            let mut board = vec![[0.0; 2]; count];
            let playing = {
                let mut voices = lock(&shared.voices);
                voices.retain_mut(|voice| voice.add(&mut board));
                !voices.is_empty()
            };
            let written = shared.from_app.written();
            quiet = if playing || written != heard { 0 } else { quiet + due };
            heard = written;

            let (tone, hear_board) = {
                let choice = lock(&shared.choice);
                (choice.tone, choice.hear_board)
            };
            for_ear.set(tone);
            for_mic.set(tone);
            shared.board.show(&board, shared.board.volume());

            let mut music = vec![[0.0; 2]; count];
            if app.begin(&shared.from_app, count) {
                music.iter_mut().for_each(|frame| *frame = app.next(&shared.from_app));
            }
            shared.app.show(&music, shared.app.volume());

            let ear = shared.ear.volume();
            let mut sound = if hear_board { Vec::new() } else { board.clone() };
            turn(&mut board, &mut board_volume, shared.board.volume());
            turn(&mut music, &mut app_volume, shared.app.volume());
            if hear_board {
                sound.clone_from(&board);
            }
            if ear > 0.0 {
                if shared.app_held.load(Relaxed) {
                    add(&mut sound, &music);
                }
                for_ear.run(&mut sound, ear);
                shared.ear.show(&sound, 1.0);
                shared.to_ear.write(sound);
                speaker.unpark();
            }
            if let Some(link) = lock(&shared.link).as_ref().filter(|_| shared.live.load(Relaxed)) {
                add(&mut music, &board);
                for_mic.run(&mut music, 1.0);
                link.ring.write(music);
            }
        }
        for dial in [&shared.app, &shared.board, &shared.ear] {
            dial.level.store(0, Relaxed);
        }
    }
}

fn speak(shared: &Shared) {
    let mut follower = Follower::new(RATE);
    let mut heard = 0;
    while !shared.quits() {
        if shared.to_ear.written() == heard {
            thread::park();
            continue;
        }
        let open = |id: Option<String>| device::Speaker::open(&id?).ok();
        // A chosen device that is unplugged gives way to the one Windows uses.
        let Some(speaker) = open(shared.speaker_id()).or_else(|| open(device::default_id(false))) else {
            thread::sleep(Duration::from_millis(500));
            follower.skip(&shared.to_ear);
            heard = shared.to_ear.written();
            continue;
        };
        let wanted = shared.speaker_id();
        let (mut idle, mut calls) = (0, 0);
        while !shared.quits() {
            let played = speaker.play(|out| {
                if follower.begin(&shared.to_ear, out.len()) {
                    out.iter_mut().for_each(|frame| *frame = follower.next(&shared.to_ear));
                    idle = 0;
                } else {
                    out.fill([0.0; 2]);
                    idle += out.len();
                }
            });
            calls += 1;
            if played.is_err() || calls % 100 == 0 && shared.speaker_id() != wanted {
                break;
            }
            // The device stays ready for a few seconds, so the next sound starts at once.
            if idle > RATE as usize * 5 {
                heard = shared.to_ear.written();
                break;
            }
        }
    }
}

/// How long Windows may take until a changed volume can be heard.
const SETTLE: Duration = Duration::from_millis(150);

/// An app that is still loud after this long cannot be turned down.
const PATIENCE: Duration = Duration::from_millis(600);

fn listen(shared: &Shared, mixer: &Thread) {
    hush::repair(&shared.note);
    while !shared.quits() {
        if !shared.wants_app() {
            shared.app_open.store(false, Relaxed);
            thread::park();
            continue;
        }
        let file = lock(&shared.choice).app.clone();
        let found = apps::find(&file).and_then(|id| Some((id, apps::Watch::new(id)?, device::Listener::open(id).ok()?)));
        shared.app_open.store(found.is_some(), Relaxed);
        let Some((id, watch, listener)) = found else {
            thread::park_timeout(Duration::from_secs(2));
            continue;
        };
        let long_ago = Instant::now() - Duration::from_secs(9);
        let (mut loud, mut changed, mut looked) = (long_ago, long_ago, Instant::now());
        let (mut hush, mut escaping, mut refused, mut silent) = (None, None, false, true);
        while !shared.quits() && shared.wants_app() && watch.running() && lock(&shared.choice).app == file {
            let hold = shared.hear_app.load(Relaxed) && !refused;
            if hold != hush.is_some() {
                hush = hold.then(|| Hush::new(shared.note.clone()));
                hush.iter_mut().for_each(|hush| _ = hush.hold(id));
                shared.app_held.store(hold, Relaxed);
                changed = Instant::now();
            }

            let mut sound = Vec::new();
            let heard = listener.hear(|part| sound.extend_from_slice(part));
            let was_silent = silent;
            if !sound.is_empty() {
                silent = sound.iter().all(|frame| peak(*frame) == 0.0);
            }
            if let Some(hush) = hush.as_mut().filter(|_| changed.elapsed() > SETTLE && !silent) {
                // Whatever starts after a silence may be a new connection at full volume, whose
                // soft first notes must not be mistaken for loud ones turned down.
                let escaped = hush.escaped(&sound);
                if escaped || was_silent {
                    match hush.hold(id) {
                        Hold::Changed => changed = Instant::now(),
                        Hold::Same if !escaped => {}
                        Hold::Same => refused = escaping.get_or_insert_with(Instant::now).elapsed() > PATIENCE,
                        Hold::Refused => refused = true,
                    }
                }
                if escaped {
                    sound.clear();
                } else {
                    escaping = None;
                    hush.undo(&mut sound);
                }
            }
            if !refused && changed.elapsed() > SETTLE {
                if sound.iter().any(|frame| peak(*frame) > 1e-5) {
                    loud = Instant::now();
                }
                if loud.elapsed().as_secs_f32() < 1.0 {
                    shared.from_app.write(sound);
                    mixer.unpark();
                }
            }

            // While it is quiet, another copy of the program may be the one that plays.
            let lost = loud.elapsed().as_secs() > 2 && looked.elapsed().as_secs() >= 5 && {
                looked = Instant::now();
                apps::find(&file) != Some(id)
            };
            if heard.is_err() || lost {
                break;
            }
        }
        drop(hush);
        shared.app_held.store(false, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hush::tests::{loudest, record, silent_device, Player};
    use std::process::Command;

    /// The whole way a song goes, on a device nobody hears: this test plays a file, listens to
    /// itself the way it would to Spotify, and checks what arrives where the plugin reads.
    #[test]
    fn a_song_reaches_the_microphone() {
        let Some((silent, _alone)) = silent_device() else { return };
        let path = std::env::temp_dir().join("ksound-test-song.mp3");
        let source = "sine=frequency=500:sample_rate=44100:duration=6";
        let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", source, "-af", "volume=2"]).arg(&path).status();
        assert!(made.unwrap().success());

        let plugin = Mapped::create("ksuite-test-engine").unwrap();
        let mut engine = Engine::start(std::env::temp_dir().join("ksound-test-note-1.txt"));
        *lock(&engine.shared.link) = Mapped::open("ksuite-test-engine").ok();
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        let choice = Choice { app: me, speaker: silent, ..Default::default() };
        // Only what was heard from the "app" goes to the microphone here, not the board itself.
        engine.set(choice, 1.0, 0.0, 1.0, Some(1.0));
        engine.play(1, path.clone(), 1.0, false);

        let mut follower = Follower::new(RATE);
        let (mut heard, start) = (Vec::new(), Instant::now());
        while start.elapsed().as_secs_f32() < 4.0 {
            thread::sleep(Duration::from_millis(10));
            if follower.begin(&plugin.ring, 480) {
                heard.extend((0..480).map(|_| follower.next(&plugin.ring)[0]));
            }
        }
        assert_eq!(engine.playing().len(), 1);
        assert!((engine.playing()[0].1 - 4.0).abs() < 0.3, "{:?}", engine.playing());
        assert_eq!(engine.hearing(), Hearing::Playing);
        assert_eq!(plugin.voice(), Some(1.0));
        assert!(heard.len() > 48_000, "only {} frames arrived", heard.len());
        let part = &heard[heard.len() - 40_000..];
        let turns = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 / (part.len() as f32 / RATE as f32);
        let loudest = part.iter().fold(0.0f32, |most, v| most.max(v.abs()));
        assert!((turns - 500.0).abs() < 3.0 && (0.2..0.3).contains(&loudest), "{turns} Hz at {loudest}");

        engine.stop(None);
        thread::sleep(Duration::from_millis(200));
        assert!(engine.playing().is_empty());
        engine.check(Some(1.0));
        assert!(!engine.mic_in_use());
        plugin.beat(0.5);
        engine.check(Some(1.0));
        assert!(engine.mic_in_use() && engine.levels()[2] == 0.5);
        drop(engine);
        assert_eq!(plugin.voice(), None, "closing the app must leave the microphone alone");
        let _ = std::fs::remove_file(path);
    }

    /// Another program plays a tone at half strength. This test records itself together with
    /// that program, which is all of what someone with headphones hears.
    #[test]
    fn changes_to_an_app_are_heard_instead_of_the_app() {
        let Some((silent, _alone)) = silent_device() else { return };
        const PLAYER: &str = "ksound-test-player-2.exe";
        let player = Player::start(PLAYER);
        // Windows remembers what an earlier test left behind.
        unsafe { player.volume().SetMasterVolume(1.0, std::ptr::null()).unwrap() };
        let engine = Engine::start(std::env::temp_dir().join("ksound-test-note-2.txt"));
        let me = std::process::id();
        let hear = |hear_app: bool, volume: f32, tone: Tone| {
            println!("app heard from here: {hear_app}, volume {volume}, boost {}, its own volume {}", tone.boost, player.at());
            let app = PLAYER.into();
            engine.set(Choice { tone, app, speaker: silent.clone(), hear_app, hear_board: true }, volume, 1.0, 1.0, None);
            thread::sleep(Duration::from_millis(600));
            let heard = loudest(&record(me));
            println!("    {heard}");
            heard
        };
        let near = |heard: f32, wanted: f32| assert!((heard - wanted).abs() < 0.02, "heard {heard}, not {wanted}");
        let boosted = Tone { boost: 6.0, ..Default::default() };

        near(hear(false, 1.0, boosted), 0.5);
        assert!(!engine.holds_app() && player.at() == 1.0);
        near(hear(true, 1.0, Tone::default()), 0.5);
        assert!(engine.holds_app() && player.at() < 0.001);
        near(hear(true, 0.5, Tone::default()), 0.25);
        near(hear(true, 0.5, boosted), 0.5);
        near(hear(true, 0.0, boosted), 0.0);
        let lowered = hear(true, 1.0, Tone { bands: [0.0, 0.0, -12.0, 0.0, 0.0, 0.0, 0.0], ..Default::default() });
        assert!(lowered < 0.3, "the equaliser left it at {lowered}");
        near(hear(false, 1.0, boosted), 0.5);
        assert_eq!(player.at(), 1.0);

        near(hear(true, 1.0, boosted), 0.98);
        drop(engine);
        assert_eq!(player.at(), 1.0, "closing the app gives the volume back");
        near(loudest(&record(me)), 0.5);
    }
}
