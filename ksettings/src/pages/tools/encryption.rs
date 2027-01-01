//! Whether a stolen drive can be read, instead of "BitLocker" and `tpm.msc`.

use super::complain;
use crate::admin;
use crate::picker;
use crate::rows::{Group, Row};
use crate::wmi::{Directory, Thing};
use kit::registry::{number, MACHINE};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{FVE_E_BAD_PARTITION_SIZE, FVE_E_BOOTABLE_CDDVD, FVE_E_NOT_ALLOWED_IN_SAFE_MODE, FVE_E_POLICY_INVALID_PASSPHRASE_LENGTH, FVE_E_POLICY_PASSPHRASE_TOO_SIMPLE};
use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyExW, HKEY, KEY_WRITE, REG_OPTION_VOLATILE};
use windows::Win32::System::TpmBaseServices::{Tbsi_GetDeviceInfo, TPM_DEVICE_INFO};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

const PLACE: &str = r"root\cimv2\Security\MicrosoftVolumeEncryption";
const SAFE_START: &str = r"SYSTEM\CurrentControlSet\Control\SecureBoot\State";
/// How many letters Windows wants a password for a drive to have at least.
const SHORTEST: usize = 8;
/// What was seen the last time that somebody looked with administrator rights. It goes with the next restart.
const SEEN: &str = r"SOFTWARE\K Suite\Drives";
/// Windows' numbers for the state of a drive, and for the kind of a key.
const DECRYPTED: u64 = 0;
const PENDING: u64 = 2;
const RECOVERY_KEY: u32 = 3;
const TPM_2: u32 = 2;
/// Explorer has no number for this.
const WAITS: u32 = 9;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    On,
    Off,
    Encrypting,
    Decrypting,
    Paused,
    Locked,
    Unfinished,
    Waits,
    Impossible,
}

impl State {
    /// Explorer's numbers.
    fn of(number: u32) -> Self {
        match number {
            1 => Self::On,
            2 => Self::Off,
            3 => Self::Encrypting,
            4 => Self::Decrypting,
            5 => Self::Paused,
            6 => Self::Locked,
            8 => Self::Unfinished,
            WAITS => Self::Waits,
            _ => Self::Impossible,
        }
    }
}

pub fn read() -> Vec<Group> {
    let drives = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate().filter(|(at, _)| drives >> at & 1 == 1).map(|(_, letter)| letter);
    let told = is_told();
    let state_of = |letter: char| match number(MACHINE, SEEN, &letter.to_string()) {
        Some(WAITS) => Some(State::Waits),
        seen => if told { state(letter) } else { seen.map(State::of) },
    };
    let mut groups: Vec<Group> = letters.filter_map(|letter| Some(Group::new(format!("Drive {letter}"), drive(letter, state_of(letter)?)))).collect();
    if !told {
        let title = if groups.is_empty() { "Is a drive encrypted?" } else { "Something else may have changed since" };
        groups.push(Group::new("", vec![Row::button("\u{E72E}", title, "Look", || have("", "look", "", "")).note("Without Explorer, Windows only tells that with administrator rights")]));
    }
    groups.push(super::hidden::group());
    groups.push(Group::new("What the PC brings along for it", vec![chip(), safe_start()]));
    groups
}

/// Has it done with administrator rights, and says why Windows would not.
fn have(letter: &str, what: &str, folder: &str, secret: &str) {
    if let Err(error) = admin::attempt(&["encryption", letter, what, folder, secret]) {
        complain(reason(error.code()));
    }
}

fn reason(code: HRESULT) -> &'static str {
    match code {
        FVE_E_BOOTABLE_CDDVD => "Windows does not begin while a CD or DVD is in the PC. Take it out, restart and try again",
        FVE_E_NOT_ALLOWED_IN_SAFE_MODE => "Windows was started safely and cannot do that now. Restart and try again",
        FVE_E_POLICY_INVALID_PASSPHRASE_LENGTH => "A rule on this PC wants a longer password",
        FVE_E_POLICY_PASSPHRASE_TOO_SIMPLE => "A rule on this PC wants a password with capitals, digits and other signs",
        FVE_E_BAD_PARTITION_SIZE => "The drive has no room for what Windows has to add",
        _ => "That did not work, or it was not allowed",
    }
}

fn drive(letter: char, state: State) -> Vec<Row> {
    let act = move |what: &'static str| move || have(&letter.to_string(), what, "", "");
    let (title, note) = match state {
        State::On => ("Encrypted", "Nobody can read it in another PC without the recovery key"),
        State::Off => ("Not encrypted", "Whoever has the drive can read everything on it"),
        State::Encrypting => ("Is being encrypted\u{2026}", "The PC can be used and switched off meanwhile"),
        State::Decrypting => ("Is being decrypted\u{2026}", "The PC can be used and switched off meanwhile"),
        State::Paused => ("Encrypted, but open", "The key lies next to it until protection goes on"),
        State::Locked => ("Locked", "It opens with its password or its recovery key"),
        State::Unfinished => ("Encrypted, but open", "Windows encrypted it by itself, and nobody has a recovery key yet"),
        State::Waits => ("Begins with the next restart", "Windows first sees whether the PC can read the key when it starts"),
        State::Impossible => return vec![Row::value("\u{E72E}", "Cannot be encrypted", "")],
    };
    let mut rows = vec![Row::value("\u{E72E}", title, "").note(note)];
    let save = || Row::button("", "Save the recovery key", "Choose where", move || with_folder(letter, |folder| have(&letter.to_string(), "save key", folder, "")));
    match state {
        State::Off if letter == home() && chip_version().is_none() => {
            rows.push(Row::value("", "Nothing can keep its key", "").note("For the drive with Windows, Windows wants a chip that does. See below"));
        }
        State::Off if letter == home() => {
            rows.push(Row::careful("", "Encrypt it", "Choose where the key goes", move || with_folder(letter, |folder| {
                have(&letter.to_string(), "encrypt", folder, "");
            })).note("First a recovery key is written to a place that you choose, on another drive. Without this PC and that key, everything is lost. Begins with a restart"));
        }
        State::Off => {
            rows.push(Row::secret("", "Encrypt it with a password", "At least 8 characters", move |password| {
                if password.chars().count() < SHORTEST {
                    return complain("The password needs at least 8 characters");
                }
                let password = admin::seal(password);
                with_folder(letter, |folder| have(&letter.to_string(), "encrypt", folder, &password));
            }).note("Asks next where to write the recovery key. Without the password and that key, everything on the drive is lost"));
        }
        State::Locked => {
            rows.push(Row::secret("", "Open it", "Password or recovery key", move |key| if !key.is_empty() && !admin::ask(&["encryption", &letter.to_string(), "open", "", &admin::seal(key)]) {
                complain("That is neither its password nor its recovery key");
            }));
        }
        State::On => {
            rows.push(save());
            rows.push(if letter == home() {
                Row::button("", "Leave it open for one restart", "Pause", act("pause")).note("Before a new BIOS or new parts, so that the PC does not ask for the recovery key")
            } else {
                Row::button("", "Lock it now", "Lock", act("lock")).note("Closes what is open on it")
            });
        }
        State::Waits => rows.push(Row::button("", "Leave it as it is after all", "Call it off", act("forget")).note("Nothing has changed on the drive yet. The file with the recovery key is of no use then")),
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

/// Explorer keeps the state of all drives up to date. Without it, Windows tells an old one or none.
fn is_told() -> bool {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut id)) };
    kit::program::path_of(id).to_lowercase().ends_with(r"\explorer.exe")
}

/// This much comes without administrator rights.
fn state(letter: char) -> Option<State> {
    unsafe {
        let drive: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!(r"{letter}:\")), None).ok()?;
        let mut key = Default::default();
        PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut key).ok()?;
        drive.GetUInt32(&key).ok().map(State::of)
    }
}

fn chip_version() -> Option<u32> {
    let mut about = TPM_DEVICE_INFO::default();
    let found = unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut about).cast()) } == 0;
    found.then_some(about.tpmVersion)
}

fn chip() -> Row {
    let version = chip_version();
    let row = Row::value("\u{E950}", "A chip that keeps keys", match version {
        None => "None",
        Some(TPM_2) => "TPM 2.0",
        Some(_) => "TPM 1.2",
    });
    if version.is_some() { row.note("It is emptied in the PC's BIOS") } else { row.note("It may be switched off in the PC's BIOS") }
}

fn safe_start() -> Row {
    let on = number(MACHINE, SAFE_START, "UEFISecureBootEnabled") == Some(1);
    Row::value("\u{E72E}", "Starts only what is signed", if on { "On" } else { "Off" }).note("Secure Boot, switched in the PC's BIOS")
}

/// This runs with administrator rights.
pub fn set(letter: &str, what: &str, folder: &str, secret: &str) -> Result<()> {
    let directory = Directory::open(PLACE)?;
    if what == "look" {
        return look(&directory);
    }
    let letter = letter.chars().next().filter(char::is_ascii_alphabetic).ok_or_else(Error::empty)?.to_ascii_uppercase();
    let drive = directory.find(&format!("SELECT * FROM Win32_EncryptableVolume WHERE DriveLetter = '{letter}:'"))?.into_iter().next().ok_or_else(Error::empty)?;
    let have = |does: &str, with: &[(&str, VARIANT)]| directory.have(&drive, does, with);
    let done = match what {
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
        "forget" if is_waiting(&directory, &drive) => have("DeleteKeyProtectors", &[]).map(drop),
        _ => Err(Error::empty()),
    };
    let _ = look(&directory);
    done.inspect_err(admin::because)
}

/// Leaves the state of every drive where everybody may read it, and only administrators may write.
fn look(directory: &Directory) -> Result<()> {
    let drives = directory.find("SELECT * FROM Win32_EncryptableVolume")?;
    let mut key = HKEY::default();
    unsafe { RegCreateKeyExW(MACHINE, &HSTRING::from(SEEN), None, None, REG_OPTION_VOLATILE, KEY_WRITE, None, &mut key, None) }.ok()?;
    let _ = unsafe { RegCloseKey(key) };
    for drive in &drives {
        let Some(letter) = drive.text("DriveLetter").chars().next() else { continue };
        let ask = |does: &str, answer: &str| directory.have(drive, does, &[]).map(|said| said.number(answer)).ok();
        let seen = if is_waiting(directory, drive) { WAITS } else { numbers(ask("GetLockStatus", "LockStatus"), ask("GetConversionStatus", "ConversionStatus"), ask("GetProtectionStatus", "ProtectionStatus")) };
        admin::write_number(SEEN, &letter.to_string(), seen);
    }
    Ok(())
}

/// It has its keys and begins once the PC has restarted.
fn is_waiting(directory: &Directory, drive: &Thing) -> bool {
    let has_key = || directory.have(drive, "GetKeyProtectors", &[]).is_ok_and(|all| !all.texts("VolumeKeyProtectorID").is_empty());
    directory.have(drive, "GetHardwareTestStatus", &[]).is_ok_and(|test| test.number("TestStatus") == PENDING) && has_key()
}

/// The three answers of a drive as the one number that Explorer would have for it.
fn numbers(lock: Option<u64>, conversion: Option<u64>, protection: Option<u64>) -> u32 {
    match (lock, conversion, protection) {
        (Some(1), ..) => 6,
        (_, Some(0), _) => 2,
        (_, Some(2 | 4), _) => 3,
        (_, Some(3 | 5), _) => 4,
        (_, Some(1), Some(1)) => 1,
        (_, Some(1), _) => 5,
        _ => 0,
    }
}

/// Nothing on the drive changes before its recovery key lies safely in a file.
fn encrypt(directory: &Directory, drive: &Thing, letter: char, folder: &str, secret: &str) -> Result<()> {
    if directory.have(drive, "GetConversionStatus", &[])?.number("ConversionStatus") != DECRYPTED || is_on(folder, letter) || is_waiting(directory, drive) {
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
        assert!(!is_told() || state(home()).is_some());
    }

    #[test]
    fn three_answers_make_one_state() {
        let of = |lock, conversion, protection| State::of(numbers(lock, conversion, protection));
        assert_eq!(of(Some(1), None, Some(2)), State::Locked);
        assert_eq!(of(Some(0), Some(0), Some(0)), State::Off);
        assert_eq!((of(Some(0), Some(2), Some(0)), of(Some(0), Some(3), Some(0))), (State::Encrypting, State::Decrypting));
        assert_eq!((of(Some(0), Some(1), Some(1)), of(Some(0), Some(1), Some(0))), (State::On, State::Paused));
        assert_eq!(of(None, None, None), State::Impossible);
    }
}
