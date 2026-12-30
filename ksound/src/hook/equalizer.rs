//! For PCs where Equalizer APO already looks after the microphone: puts the plugin at the end of its list of effects.
//! Only ever adds one line to the user's `config.txt`; everything else there stays theirs.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

const LINE: &str = "Include: ksound.txt";

/// A folder that Equalizer APO wrote down for others.
fn folder(name: &str) -> Option<PathBuf> {
    let path = kit::registry::string(HKEY_LOCAL_MACHINE, r"SOFTWARE\EqualizerAPO", name)?;
    Some(PathBuf::from(path)).filter(|folder| folder.is_dir())
}

/// Equalizer APO keeps a note for every device it was switched on for.
pub fn is_on(guid: &str) -> bool {
    let path = HSTRING::from(format!("SOFTWARE\\EqualizerAPO\\Child APOs\\{guid}"));
    let mut key = HKEY::default();
    unsafe {
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(path.as_ptr()), None, KEY_READ, &mut key).is_ok();
        let _ = RegCloseKey(key);
        found
    }
}

/// Equalizer APO notices the change by itself.
pub fn attach() -> std::io::Result<()> {
    let folder = folder("ConfigPath").ok_or(std::io::ErrorKind::NotFound)?;
    install(&folder, &std::env::current_exe()?.with_file_name("kmic.dll"), &kit::settings::folder())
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
}
