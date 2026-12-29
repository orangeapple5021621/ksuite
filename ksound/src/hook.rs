//! Puts the plugin at the end of Equalizer APO's own list of effects for the microphone.
//! Only ever adds one line to the user's `config.txt`; everything else there stays theirs.

use crate::device;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

const LINE: &str = "Include: ksound.txt";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Problem {
    /// Equalizer APO is not on this PC.
    NotInstalled,
    /// It is, but it was not switched on for the microphone in use.
    NotOnMicrophone,
    /// Its folder or our own plugin could not be used.
    NoAccess,
}

impl Problem {
    /// What helps against it: a website, or Equalizer APO's own window for choosing microphones.
    pub fn remedy(self) -> Option<PathBuf> {
        match self {
            Problem::NotInstalled => Some("https://sourceforge.net/projects/equalizerapo/".into()),
            // Its older versions call it Configurator.
            Problem::NotOnMicrophone => ["DeviceSelector.exe", "Configurator.exe"].map(|name| folder("InstallPath").unwrap_or_default().join(name)).into_iter().find(|program| program.exists()),
            Problem::NoAccess => None,
        }
    }
}

/// A folder that Equalizer APO wrote down for others.
fn folder(name: &str) -> Option<PathBuf> {
    let path = kit::registry::string(HKEY_LOCAL_MACHINE, r"SOFTWARE\EqualizerAPO", name)?;
    Some(PathBuf::from(path)).filter(|folder| folder.is_dir())
}

/// Equalizer APO keeps a note for every device it was switched on for.
fn is_on(microphone: &str) -> bool {
    let Some(guid) = microphone.rsplit('.').next() else { return false };
    let path = HSTRING::from(format!("SOFTWARE\\EqualizerAPO\\Child APOs\\{guid}"));
    let mut key = HKEY::default();
    unsafe {
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(path.as_ptr()), None, KEY_READ, &mut key).is_ok();
        let _ = RegCloseKey(key);
        found
    }
}

/// Makes sure the microphone in use carries the plugin. Equalizer APO notices the change by itself.
pub fn attach() -> Result<(), Problem> {
    let folder = folder("ConfigPath").ok_or(Problem::NotInstalled)?;
    let microphone = device::default_id(true).ok_or(Problem::NotOnMicrophone)?;
    if !is_on(&microphone) {
        return Err(Problem::NotOnMicrophone);
    }
    let program = std::env::current_exe().map_err(|_| Problem::NoAccess)?;
    install(&folder, &program.with_file_name("kmic.dll"), &kit::settings::folder()).map_err(|_| Problem::NoAccess)
}

fn install(folder: &Path, plugin: &Path, backups: &Path) -> std::io::Result<()> {
    // A plugin in use cannot be replaced, so every version gets a name of its own.
    let bytes = fs::read(plugin)?;
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let name = format!("ksound-{:08x}.dll", hash.finish() as u32);
    let target = folder.join(&name);
    if !target.exists() {
        fs::write(&target, bytes)?;
    }

    let list = folder.join("ksound.txt");
    let text = format!("# Written by the Soundboard: adds its music to the microphone.\r\nStage: capture\r\nDevice: all\r\nChannel: all\r\nVSTPlugin: Library \"{}\"\r\nStage: post-mix capture\r\n", target.display());
    if fs::read_to_string(&list).ok().as_ref() != Some(&text) {
        fs::write(&list, text)?;
    }

    let config = folder.join("config.txt");
    let before = fs::read(&config).unwrap_or_default();
    if !lines(&before).any(|line| line == LINE.as_bytes()) {
        let backup = backups.join("equalizer config before.txt");
        if !backup.exists() {
            fs::write(backup, &before)?;
        }
        let gap = if before.is_empty() || before.ends_with(b"\n") { "" } else { "\r\n" };
        fs::OpenOptions::new().append(true).create(true).open(&config)?.write_all(format!("{gap}{LINE}\r\n").as_bytes())?;
    }

    let old = |file: &fs::DirEntry| {
        let file = file.file_name().to_string_lossy().into_owned();
        file.starts_with("ksound-") && file.ends_with(".dll") && file != name
    };
    fs::read_dir(folder)?.flatten().filter(old).for_each(|file| _ = fs::remove_file(file.path()));
    Ok(())
}

fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|byte| *byte == b'\n').map(|line| line.trim_ascii())
}

/// Takes the line and the plugin out again.
pub fn detach() -> std::io::Result<()> {
    folder("ConfigPath").map_or(Ok(()), |folder| uninstall(&folder))
}

fn uninstall(folder: &Path) -> std::io::Result<()> {
    let config = folder.join("config.txt");
    let before = fs::read(&config)?;
    if lines(&before).any(|line| line == LINE.as_bytes()) {
        let keep: Vec<&[u8]> = before.split_inclusive(|byte| *byte == b'\n').filter(|line| line.trim_ascii() != LINE.as_bytes()).collect();
        fs::write(&config, keep.concat())?;
    }
    for file in fs::read_dir(folder)?.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name == "ksound.txt" || name.starts_with("ksound-") && name.ends_with(".dll") {
            let _ = fs::remove_file(file.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn adds_one_line_and_takes_it_out_again() {
        let folder = std::env::temp_dir().join("ksound-test-hook");
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let (plugin, config) = (folder.join("made.bin"), folder.join("config.txt"));
        let theirs: &[u8] = b"file:///C:/x.txt\r\nInclude: voice.txt\r\n# Include: \xff\xfe\r\nInclude: pan.txt";
        fs::write(&config, theirs).unwrap();
        fs::write(&plugin, "one").unwrap();
        install(&folder, &plugin, &folder).unwrap();
        install(&folder, &plugin, &folder).unwrap();
        let after = fs::read(&config).unwrap();
        assert_eq!(after, [theirs, b"\r\nInclude: ksound.txt\r\n"].concat());
        assert_eq!(fs::read(folder.join("equalizer config before.txt")).unwrap(), theirs);

        fs::write(&plugin, "two").unwrap();
        install(&folder, &plugin, &folder).unwrap();
        let plugins = || fs::read_dir(&folder).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "dll")).count();
        assert_eq!(plugins(), 1);
        uninstall(&folder).unwrap();
        assert_eq!(fs::read(&config).unwrap(), [theirs, b"\r\n"].concat());
        assert_eq!(plugins(), 0);
        let _ = fs::remove_dir_all(&folder);
    }

    /// Plays a quiet tone into the real microphone and listens for it there. Gives up if any
    /// other app has the microphone open. `cargo test -p ksound real_microphone -- --ignored --nocapture`
    #[test]
    #[ignore = "changes this PC's Equalizer APO and opens its microphone"]
    fn real_microphone() {
        device::join_audio();
        let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("..\\target\\release\\kmic.dll");
        assert!(device::default_id(true).as_deref().is_some_and(is_on));
        install(&folder("ConfigPath").unwrap(), &plugin, &kit::settings::folder()).unwrap();
        let song = std::env::temp_dir().join("ksound-test-tone.wav");
        let made = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=500:duration=20"]).arg(&song).status();
        assert!(made.unwrap().success());

        let mut engine = crate::engine::Engine::start(std::env::temp_dir().join("ksound-test-note-3.txt"));
        for _ in 0..3 {
            engine.check(None);
            std::thread::sleep(Duration::from_millis(400));
        }
        assert!(!engine.mic_in_use(), "another app is listening");

        let microphone = device::Listener::microphone(&device::default_id(true).unwrap()).unwrap();
        // How much of a 500 Hz tone two seconds of the microphone hold, after half a second to settle.
        let listen = |engine: &mut crate::engine::Engine, voice| {
            let (mut sound, start) = (Vec::new(), Instant::now());
            while start.elapsed().as_secs_f32() < 2.5 {
                engine.check(voice);
                let at = Instant::now();
                while at.elapsed().as_millis() < 500 {
                    let settled = start.elapsed().as_secs_f32() > 0.5;
                    microphone.hear(|part| sound.extend(part.iter().filter(|_| settled).map(|frame| frame[0]))).unwrap();
                }
            }
            // Short pieces, because the two clocks drift apart by whole waves over seconds.
            let turn = |i: usize| i as f32 * 500.0 / kmic::RATE as f32 * std::f32::consts::TAU;
            let strength = |piece: &[f32]| {
                let sum = |wave: fn(f32) -> f32| piece.iter().enumerate().map(|(i, v)| v * wave(turn(i % 96))).sum::<f32>();
                2.0 * sum(f32::sin).hypot(sum(f32::cos)) / piece.len() as f32
            };
            let mut pieces: Vec<f32> = sound.chunks_exact(960).map(strength).collect();
            pieces.sort_by(f32::total_cmp);
            let tone = pieces[pieces.len() / 2];
            println!("weakest {:.5}, strongest {:.5}", pieces[0], pieces[pieces.len() - 1]);
            println!("{} frames, in use {}, tone {tone:.5}, voice level {:.4}", sound.len(), engine.mic_in_use(), engine.levels()[2]);
            tone
        };
        let before = listen(&mut engine, None);
        engine.set(Default::default(), 0.0, 1.0, 0.0, Some(1.0));
        engine.play(1, song.clone(), 0.4, false);
        let during = listen(&mut engine, Some(1.0));
        engine.stop(None);
        engine.set(Default::default(), 0.0, 1.0, 0.0, None);
        let after = listen(&mut engine, None);
        let _ = fs::remove_file(song);
        assert!((0.045..0.055).contains(&during) && before < 0.003 && after < 0.003, "{before} {during} {after}");
    }

    /// `cargo test -p ksound this_pc -- --ignored --nocapture`
    #[test]
    #[ignore = "describes this PC"]
    fn this_pc() {
        device::join_audio();
        let microphone = device::default_id(true);
        println!("folder {:?}\nmicrophone {microphone:?}\nswitched on {}", folder("ConfigPath"), microphone.as_deref().is_some_and(is_on));
        device::speakers().iter().for_each(|(id, name)| println!("{name}  {id}"));
    }
}
