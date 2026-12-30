//! Whether a stolen drive can be read, instead of "BitLocker" and `tpm.msc`.

use super::{ask, complain};
use crate::admin;
use crate::picker;
use crate::rows::{Group, Row};
use crate::wmi::{Directory, Thing};
use kit::registry::{number, MACHINE};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows::Win32::System::TpmBaseServices::{Tbsi_GetDeviceInfo, TPM_DEVICE_INFO};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};

const PLACE: &str = r"root\cimv2\Security\MicrosoftVolumeEncryption";
const SAFE_START: &str = r"SYSTEM\CurrentControlSet\Control\SecureBoot\State";
/// How many letters Windows wants a password for a drive to have at least.
const SHORTEST: usize = 8;
/// Windows' numbers for the state of a drive, and for the kind of a key.
const DECRYPTED: u64 = 0;
const RECOVERY_KEY: u32 = 3;
const TPM_2: u32 = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    On,
    Off,
    Encrypting,
    Decrypting,
    Paused,
    Locked,
    Unfinished,
    Impossible,
}

pub fn read() -> Vec<Group> {
    let drives = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate().filter(|(at, _)| drives >> at & 1 == 1).map(|(_, letter)| letter);
    let mut groups: Vec<Group> = letters.filter_map(|letter| Some(Group::new(format!("Drive {letter}"), drive(letter, state(letter)?)))).collect();
    groups.push(Group::new("What the PC brings along for it", vec![chip(), safe_start()]));
    groups
}

fn drive(letter: char, state: State) -> Vec<Row> {
    let act = move |what: &'static str| move || ask(&["encryption", &letter.to_string(), what, "", ""]);
    let (title, note) = match state {
        State::On => ("Encrypted", "Nobody can read it in another PC without the recovery key"),
        State::Off => ("Not encrypted", "Whoever has the drive can read everything on it"),
        State::Encrypting => ("Is being encrypted\u{2026}", "The PC can be used and switched off meanwhile"),
        State::Decrypting => ("Is being decrypted\u{2026}", "The PC can be used and switched off meanwhile"),
        State::Paused => ("Encrypted, but open", "The key lies next to it until protection goes on"),
        State::Locked => ("Locked", "It opens with its password or its recovery key"),
        State::Unfinished => ("Encrypted, but open", "Windows encrypted it by itself, and nobody has a recovery key yet"),
        State::Impossible => return vec![Row::value("\u{E72E}", "Cannot be encrypted", "")],
    };
    let mut rows = vec![Row::value("\u{E72E}", title, "").note(note)];
    let save = || Row::button("", "Save the recovery key", "Choose where", move || with_folder(letter, |folder| ask(&["encryption", &letter.to_string(), "save key", folder, ""])));
    match state {
        State::Off if letter == home() => {
            rows.push(Row::careful("", "Encrypt it", "Choose where the key goes", move || with_folder(letter, |folder| {
                ask(&["encryption", &letter.to_string(), "encrypt", folder, ""]);
            })).note("First a recovery key is written to a place that you choose, on another drive. Without this PC and that key, everything is lost. Begins with a restart"));
        }
        State::Off => {
            rows.push(Row::secret("", "Encrypt it with a password", "At least 8 characters", move |password| {
                if password.chars().count() < SHORTEST {
                    return complain("The password needs at least 8 characters");
                }
                let password = admin::seal(password);
                with_folder(letter, |folder| ask(&["encryption", &letter.to_string(), "encrypt", folder, &password]));
            }).note("Asks next where to write the recovery key. Without the password and that key, everything on the drive is lost"));
        }
        State::Locked => {
            rows.push(Row::secret("", "Open it", "Password or recovery key", move |key| if !key.is_empty() && !admin::ask(&["encryption", &letter.to_string(), "open", "", &admin::seal(key)]) {
                complain("That is neither its password nor its recovery key");
            }));
        }
        State::On => {
            rows.push(save());
            rows.push(Row::button("", "Leave it open for one restart", "Pause", act("pause")).note("Before a new BIOS or new parts, so that the PC does not ask for the recovery key"));
            if letter != home() {
                rows.push(Row::button("", "Lock it now", "Lock", act("lock")).note("Closes what is open on it"));
            }
        }
        State::Paused => {
            rows.push(Row::button("", "Protect it again", "Go on", act("go on")));
            rows.push(save());
        }
        _ => {}
    }
    if matches!(state, State::On | State::Paused | State::Unfinished | State::Encrypting) {
        rows.push(Row::careful("", "Take the encryption away", "Decrypt", act("decrypt")).note("The files stay. Takes from minutes to hours"));
    }
    rows
}

/// The recovery key must not lie on the drive that it opens.
fn with_folder(letter: char, then: impl FnOnce(&str)) {
    match picker::folder() {
        Some(folder) if is_on(&folder, letter) => complain("The recovery key has to go to another drive than the one it opens"),
        Some(folder) => then(&folder),
        None => {}
    }
}

fn is_on(folder: &str, letter: char) -> bool {
    folder.chars().next().is_some_and(|first| first.eq_ignore_ascii_case(&letter)) && folder[1..].starts_with(':')
}

fn home() -> char {
    std::env::var("SystemDrive").ok().and_then(|drive| drive.chars().next()).unwrap_or('C').to_ascii_uppercase()
}

/// Windows tells this much without administrator rights.
fn state(letter: char) -> Option<State> {
    let state = unsafe {
        let drive: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!(r"{letter}:\")), None).ok()?;
        let mut key = Default::default();
        PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut key).ok()?;
        drive.GetUInt32(&key).ok()?
    };
    Some(match state {
        1 => State::On,
        2 => State::Off,
        3 => State::Encrypting,
        4 => State::Decrypting,
        5 => State::Paused,
        6 => State::Locked,
        8 => State::Unfinished,
        _ => State::Impossible,
    })
}

fn chip() -> Row {
    let mut about = TPM_DEVICE_INFO::default();
    let found = unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut about).cast()) } == 0;
    let row = Row::value("\u{E950}", "A chip that keeps keys", match about.tpmVersion {
        _ if !found => "None",
        TPM_2 => "TPM 2.0",
        _ => "TPM 1.2",
    });
    if found { row.note("It is emptied in the PC's BIOS") } else { row.note("It may be switched off in the PC's BIOS") }
}

fn safe_start() -> Row {
    let on = number(MACHINE, SAFE_START, "UEFISecureBootEnabled") == Some(1);
    Row::value("\u{E72E}", "Starts only what is signed", if on { "On" } else { "Off" }).note("Secure Boot, switched in the PC's BIOS")
}

/// This runs with administrator rights.
pub fn set(letter: &str, what: &str, folder: &str, secret: &str) -> Result<()> {
    let letter = letter.chars().next().filter(char::is_ascii_alphabetic).ok_or_else(Error::empty)?.to_ascii_uppercase();
    let directory = Directory::open(PLACE)?;
    let drive = directory.find(&format!("SELECT * FROM Win32_EncryptableVolume WHERE DriveLetter = '{letter}:'"))?.into_iter().next().ok_or_else(Error::empty)?;
    let have = |does: &str, with: &[(&str, VARIANT)]| directory.have(&drive, does, with);
    match what {
        "encrypt" => encrypt(&directory, &drive, letter, folder, secret),
        "save key" => save(&directory, &drive, letter, folder),
        "open" => {
            let secret = admin::unseal(secret).ok_or_else(Error::empty)?;
            match as_recovery_key(&secret) {
                Some(key) => have("UnlockWithNumericalPassword", &[("NumericalPassword", VARIANT::from(key.as_str()))]),
                None => have("UnlockWithPassphrase", &[("Passphrase", VARIANT::from(secret.as_str()))]),
            }.map(drop)
        }
        "pause" => have("DisableKeyProtectors", &[("DisableCount", VARIANT::from(1i32))]).map(drop),
        "go on" => have("EnableKeyProtectors", &[]).map(drop),
        "lock" if letter != home() => have("Lock", &[("ForceDismount", VARIANT::from(true))]).map(drop),
        "decrypt" => have("Decrypt", &[]).map(drop),
        _ => Err(Error::empty()),
    }
}

/// Nothing on the drive changes before its recovery key lies safely in a file.
fn encrypt(directory: &Directory, drive: &Thing, letter: char, folder: &str, secret: &str) -> Result<()> {
    if directory.have(drive, "GetConversionStatus", &[])?.number("ConversionStatus") != DECRYPTED || is_on(folder, letter) {
        return Err(Error::empty());
    }
    let is_home = letter == home();
    let steps = || -> Result<()> {
        directory.have(drive, "ProtectKeyWithNumericalPassword", &[])?;
        save(directory, drive, letter, folder)?;
        if is_home {
            directory.have(drive, "ProtectKeyWithTPM", &[])?;
            directory.have(drive, "EncryptAfterHardwareTest", &[])?;
        } else {
            let password = admin::unseal(secret).filter(|password| password.chars().count() >= SHORTEST).ok_or_else(Error::empty)?;
            directory.have(drive, "ProtectKeyWithPassphrase", &[("PassPhrase", VARIANT::from(password.as_str()))])?;
            directory.have(drive, "Encrypt", &[])?;
        }
        Ok(())
    };
    steps().inspect_err(|_| {
        let _ = directory.have(drive, "DeleteKeyProtectors", &[]);
    })
}

fn save(directory: &Directory, drive: &Thing, letter: char, folder: &str) -> Result<()> {
    if is_on(folder, letter) {
        return Err(Error::empty());
    }
    let ids = directory.have(drive, "GetKeyProtectors", &[("KeyProtectorType", VARIANT::from(RECOVERY_KEY as i32))])?.texts("VolumeKeyProtectorID");
    let keys: Vec<(String, String)> = ids.into_iter().map(|id| {
        let key = directory.have(drive, "GetKeyProtectorNumericalPassword", &[("VolumeKeyProtectorID", VARIANT::from(id.as_str()))])?.text("NumericalPassword");
        Ok((id, key))
    }).collect::<Result<_>>()?;
    let pc = std::env::var("COMPUTERNAME").unwrap_or_default();
    let text = paper(letter, &pc, &keys).ok_or_else(Error::empty)?;
    let file: PathBuf = Path::new(&if folder.ends_with(':') { format!("{folder}\\") } else { folder.into() }).join(format!("Recovery key of drive {letter}, {pc}.txt"));
    std::fs::write(&file, &text)?;
    if std::fs::read_to_string(&file)? == text { Ok(()) } else { Err(Error::empty()) }
}

fn paper(letter: char, pc: &str, keys: &[(String, String)]) -> Option<String> {
    if keys.is_empty() || keys.iter().any(|(_, key)| as_recovery_key(key).is_none()) {
        return None;
    }
    let lines: String = keys.iter().map(|(id, key)| format!("Recovery key:  {key}\r\nIts number:    {}\r\n\r\n", id.trim_matches(['{', '}']))).collect();
    Some(format!("This opens drive {letter} of the PC {pc} when nothing else does.\r\nKeep it in a safe place away from the PC, and show it to nobody.\r\n\r\n{lines}"))
}

/// Eight groups of six digits, with or without lines between them.
fn as_recovery_key(text: &str) -> Option<String> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    let fits = digits.len() == 48 && digits.bytes().all(|byte| byte.is_ascii_digit());
    fits.then(|| digits.as_bytes().chunks(6).map(|six| String::from_utf8_lossy(six).into_owned()).collect::<Vec<_>>().join("-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "111111-222222-333333-444444-555555-666666-777777-888888";

    #[test]
    fn a_recovery_key_is_told_from_a_password() {
        assert_eq!(as_recovery_key(&KEY.replace('-', " ")).as_deref(), Some(KEY));
        assert!(as_recovery_key("a good password").is_none() && as_recovery_key(&KEY[1..]).is_none());
    }

    #[test]
    fn no_paper_without_a_whole_key() {
        let paper_with = |key: &str| paper('D', "PC", &[("{1-2}".into(), key.into())]);
        assert!(paper('D', "PC", &[]).is_none() && paper_with("").is_none());
        assert!(paper_with(KEY).unwrap().contains(KEY));
    }

    #[test]
    fn the_key_never_goes_to_its_own_drive() {
        assert!(is_on(r"d:\keys", 'D') && is_on("D:", 'D') && !is_on(r"E:\keys", 'D') && !is_on(r"\\nas\keys", 'D') && !is_on("", 'D'));
    }

    #[test]
    fn this_pc_answers_without_administrator_rights() {
        crate::worker::prepare();
        assert!(state(home()).is_some());
    }
}
