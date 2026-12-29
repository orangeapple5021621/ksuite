//! Who is signed in, and how they sign in.

use super::power;
use crate::admin;
use crate::picker;
use crate::rows::{Group, Row};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::NetworkManagement::NetManagement::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const PICTURES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users";
const PICTURE_SIZES: [u32; 11] = [32, 40, 48, 64, 96, 192, 208, 240, 424, 448, 1080];
const PICTURE: u32 = 448;
const OWN_PICTURE: &str = "ksuite ";
/// Whether the PC asks who is there when it wakes up.
const ASK_WHEN_AWAKE: GUID = GUID::from_u128(0x0e796bdb_100d_47d6_a2d5_f7d2daa51f51);
const NO_GROUP: GUID = GUID::from_u128(0xfea3413e_7e05_4911_9a71_700331f1c294);

/// The old and the new password while they are typed, and what became of the last attempt.
static TYPED: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
static ANSWER: Mutex<&str> = Mutex::new("");

struct Account {
    user: String,
    full_name: String,
    is_admin: bool,
    /// The address of a Microsoft account.
    online: Option<String>,
}

pub fn read() -> Vec<Group> {
    let Some(account) = who() else { return Vec::new() };
    let shown = if account.full_name.is_empty() { account.user.clone() } else { account.full_name.clone() };
    let user = account.user.clone();
    let kind = if account.is_admin { "Administrator" } else { "Standard account" };
    let place = account.online.clone().unwrap_or_else(|| "Only on this PC".into());
    let mut picture = Row::button("\u{E77B}", "Picture", "Choose", || {
        if let (Some(file), Ok(id)) = (picker::ask(picker::PICTURES), own_id()) {
            admin::ask(&["picture", &id, &file]);
        }
    }).note("Shown where you sign in");
    if let Ok(id) = own_id() {
        picture = kit::registry::text(HKEY_LOCAL_MACHINE, &format!(r"{PICTURES}\{id}"), "Image48").map_or(picture.clone(), |file| picture.icon(file));
    }
    let you = vec![
        Row::field("\u{E77B}", "Name", shown, "Your name", move |name| {
            if !name.is_empty() {
                admin::ask(&["full name", &user, name]);
            }
        }).note(format!("{kind}  \u{B7}  {place}")),
        picture,
    ];

    let mut entry = Vec::new();
    if account.online.is_some() {
        entry.push(Row::link("\u{E72E}", "Change the password", "https://account.microsoft.com/security").note("Microsoft keeps it, so this opens its website"));
    } else {
        let typed = |new: bool| if new { TYPED.lock().unwrap().1.len() } else { TYPED.lock().unwrap().0.len() };
        let shown = |row: Row, length: usize| if length > 0 { row.note("Typed, not saved yet") } else { row };
        entry.push(shown(Row::secret("\u{E72E}", "Password now", "Type it here", |text| TYPED.lock().unwrap().0 = text.into()), typed(false)));
        entry.push(shown(Row::secret("\u{E72E}", "New password", "Type it here", |text| TYPED.lock().unwrap().1 = text.into()), typed(true)));
        let user = account.user.clone();
        entry.push(Row::careful("\u{E8D7}", "Change the password", "Change", move || change_password(&user)).note(*ANSWER.lock().unwrap()));
    }
    if let Some(asks) = power::value(NO_GROUP, ASK_WHEN_AWAKE) {
        entry.push(Row::switch("\u{E708}", "Ask who is there after sleep", asks != 0, |on| power::set_value(NO_GROUP, ASK_WHEN_AWAKE, on as u32)));
    }
    entry.push(Row::link("\u{E928}", "PIN, fingerprint and face", "ms-settings:signinoptions").note("Windows lets no other program change these"));
    vec![
        Group::new("You", you),
        Group::new("Signing in", entry),
        Group::new("Others", vec![Row::button("\u{E716}", "Other people on this PC", "Open", || crate::open("netplwiz.exe", ""))]),
    ]
}

fn who() -> Option<Account> {
    let user = std::env::var("USERNAME").ok()?;
    let name = HSTRING::from(user.as_str());
    let words = |text: PWSTR| if text.is_null() { String::new() } else { unsafe { text.to_string() }.unwrap_or_default() };
    unsafe {
        let mut data = std::ptr::null_mut();
        if NetUserGetInfo(PCWSTR::null(), &name, 4, &mut data) != 0 {
            return None;
        }
        let about = &*data.cast::<USER_INFO_4>();
        let (full_name, is_admin) = (words(about.usri4_full_name), about.usri4_priv == USER_PRIV_ADMIN);
        NetApiBufferFree(Some(data.cast()));
        let mut online = None;
        if NetUserGetInfo(PCWSTR::null(), &name, 24, &mut data) == 0 {
            let about = &*data.cast::<USER_INFO_24>();
            online = about.usri24_internet_identity.as_bool().then(|| words(about.usri24_internet_principal_name));
            NetApiBufferFree(Some(data.cast()));
        }
        Some(Account { user, full_name, is_admin, online })
    }
}

fn own_id() -> Result<String> {
    unsafe {
        let mut token = Owned::new(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut *token)?;
        let (mut buffer, mut size) = ([0u64; 32], 0);
        GetTokenInformation(*token, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut size)?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        let id = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(id?)
    }
}

fn change_password(user: &str) {
    let (old, new) = std::mem::take(&mut *TYPED.lock().unwrap());
    let place = HSTRING::from(std::env::var("COMPUTERNAME").unwrap_or_default());
    let status = unsafe { NetUserChangePassword(&place, &HSTRING::from(user), &HSTRING::from(old), &HSTRING::from(new)) };
    *ANSWER.lock().unwrap() = words(status);
}

fn words(status: u32) -> &'static str {
    match status {
        0 => "Your password is changed",
        86 => "The password now is a different one",
        1907 | 2245 => "The new password is too short or was used before",
        5 => "Windows does not allow it for this account",
        1909 => "Too many attempts. Wait a while",
        _ => "Windows did not take it",
    }
}

/// These two run with administrator rights.
pub fn rename(user: &str, name: &str) -> bool {
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let info = USER_INFO_1011 { usri1011_full_name: PWSTR(name.as_mut_ptr()) };
    unsafe { NetUserSetInfo(PCWSTR::null(), &HSTRING::from(user), 1011, (&raw const info).cast(), None) == 0 }
}

pub fn use_picture(user: &str, file: &str) -> bool {
    let is_id = user.starts_with("S-1-") && user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let folder = PathBuf::from(std::env::var_os("PUBLIC").unwrap_or_default()).join("AccountPictures").join(user);
    if !is_id || std::fs::create_dir_all(&folder).is_err() {
        return false;
    }
    // A new name each time, as Windows and this program remember pictures by their names.
    let picture = folder.join(format!("{OWN_PICTURE}{}.png", crate::dates::now()));
    let done = unsafe { square(Path::new(file), &picture).and_then(|()| name_picture(user, &picture)) }.is_ok();
    let ours = |file: &std::fs::DirEntry| file.file_name().to_string_lossy().starts_with(OWN_PICTURE) && file.path() != picture;
    if done {
        std::fs::read_dir(&folder).into_iter().flatten().flatten().filter(ours).for_each(|old| _ = std::fs::remove_file(old.path()));
    }
    done
}

/// Cuts the middle out of a picture.
unsafe fn square(from: &Path, to: &Path) -> Result<()> {
    let maker: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let frame = maker.CreateDecoderFromFilename(&HSTRING::from(from.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let side = w.min(h);
    let middle = WICRect { X: (w - side) as i32 / 2, Y: (h - side) as i32 / 2, Width: side as i32, Height: side as i32 };
    let cut = maker.CreateBitmapClipper()?;
    cut.Initialize(&frame, &middle)?;
    let scaled = maker.CreateBitmapScaler()?;
    scaled.Initialize(&cut, PICTURE, PICTURE, WICBitmapInterpolationModeFant)?;

    let stream = maker.CreateStream()?;
    stream.InitializeFromFilename(&HSTRING::from(to.as_os_str()), GENERIC_WRITE.0)?;
    let file = maker.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    file.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut page = None;
    file.CreateNewFrame(&mut page, std::ptr::null_mut())?;
    let page = page.ok_or(E_FAIL)?;
    page.Initialize(None)?;
    page.WriteSource(&scaled, std::ptr::null())?;
    page.Commit()?;
    file.Commit()
}

/// Only Windows may write to the entries of some accounts, unless a program uses the rights for backups.
unsafe fn name_picture(user: &str, picture: &Path) -> Result<()> {
    let mut token = Owned::new(HANDLE::default());
    OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut *token)?;
    for right in [SE_RESTORE_NAME, SE_BACKUP_NAME] {
        let mut wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        wanted.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        LookupPrivilegeValueW(None, right, &mut wanted.Privileges[0].Luid)?;
        AdjustTokenPrivileges(*token, false, Some(&wanted), 0, None, None)?;
    }
    let mut key = Owned::new(HKEY::default());
    let path = HSTRING::from(format!(r"{PICTURES}\{user}"));
    RegCreateKeyExW(HKEY_LOCAL_MACHINE, &path, None, PCWSTR::null(), REG_OPTION_BACKUP_RESTORE, KEY_WRITE, None, &mut *key, None).ok()?;
    let units: Vec<u8> = picture.to_string_lossy().encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    for size in PICTURE_SIZES {
        RegSetValueExW(*key, &HSTRING::from(format!("Image{size}")), None, REG_SZ, Some(&units)).ok()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_becomes_a_square() {
        crate::worker::prepare();
        let folder = std::env::temp_dir();
        let (wide, done) = (folder.join(format!("ksettings wide {}.png", std::process::id())), folder.join(format!("ksettings square {}.png", std::process::id())));
        kit::Canvas::new(300, 120).save(&wide.to_string_lossy()).unwrap();
        unsafe { square(&wide, &done) }.unwrap();
        let head = std::fs::read(&done).unwrap();
        assert_eq!((&head[1..4], &head[16..24]), (&b"PNG"[..], &[0, 0, 1, 192, 0, 0, 1, 192][..]));
        assert!(!use_picture(r"..\..\somewhere", "x.png"), "only the id of an account names the folder");
        [wide, done].iter().for_each(|file| std::fs::remove_file(file).unwrap());
    }

    #[test]
    fn the_account_is_found() {
        let account = who().unwrap();
        assert!(!account.user.is_empty() && own_id().unwrap().starts_with("S-1-5-"));
        let place = HSTRING::from(std::env::var("COMPUTERNAME").unwrap());
        let nobody = unsafe { NetUserChangePassword(&place, w!("nobody of that name"), w!("a"), w!("b")) };
        assert!(nobody != 0 && !words(nobody).is_empty());
    }
}
