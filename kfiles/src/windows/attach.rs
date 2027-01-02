//! Images of discs and drives, which Windows attaches as if they had been put into the PC. Explorer does it where it runs.

use crate::native::shell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::Storage::Vhd::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// The word with which this program does it as administrator.
pub const SWITCH: &str = "--attach-now";
/// Windows gives a drive its letter shortly after it is there.
const PATIENCE: Duration = Duration::from_secs(8);

/// Discs are only ever read, and everybody may attach them.
fn is_disc(file: &Path) -> bool {
    file.extension().is_some_and(|kind| ["iso", "img"].iter().any(|known| kind.eq_ignore_ascii_case(known)))
}

/// Attaches an image if it is not there yet, and returns the folder it is then seen in.
pub fn show(file: &Path) -> Option<PathBuf> {
    let error = match attached(file) {
        Ok(Some(drive)) => return Some(drive),
        Ok(None) => return say(file, "It is attached now, but nothing in it can be shown. It may have no drive that Windows can read."),
        Err(error) => error.code(),
    };
    match error {
        _ if error == ERROR_CANCELLED.to_hresult() => None,
        _ if error == ERROR_FILE_CORRUPT.to_hresult() || error == ERROR_VIRTDISK_NOT_VIRTUAL_DISK.to_hresult() => say(file, "The file is damaged, or it is not an image of a disc or drive."),
        _ if error == ERROR_SHARING_VIOLATION.to_hresult() => say(file, "Another program is using this file."),
        _ if error == ERROR_VIRTDISK_UNSUPPORTED_DISK_SECTOR_SIZE.to_hresult() || error == ERROR_INVALID_PARAMETER.to_hresult() => say(file, "Windows can only attach images that are kept whole on an NTFS or ReFS drive."),
        _ => say(file, &error.message()),
    }
}

fn say(file: &Path, why: &str) -> Option<PathBuf> {
    let name = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
    shell::say(&format!("{name} cannot be opened"), why);
    None
}

fn attached(file: &Path) -> windows::core::Result<Option<PathBuf>> {
    if let Some(drive) = drive_of(file) {
        return Ok(Some(drive));
    }
    if is_disc(file) { attach(file) } else { as_administrator(file) }?;
    let end = Instant::now() + PATIENCE;
    loop {
        match drive_of(file) {
            None if Instant::now() < end => std::thread::sleep(Duration::from_millis(150)),
            drive => return Ok(drive),
        }
    }
}

fn open(file: &Path, access: VIRTUAL_DISK_ACCESS_MASK) -> windows::core::Result<Handle> {
    // For images of drives, Windows finds out itself which of its formats it is.
    let (device, maker) = if is_disc(file) { (VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT) } else { (VIRTUAL_STORAGE_TYPE_DEVICE_UNKNOWN, GUID::zeroed()) };
    let mut disk = HANDLE::default();
    unsafe { OpenVirtualDisk(&VIRTUAL_STORAGE_TYPE { DeviceId: device, VendorId: maker }, &HSTRING::from(file), access, OPEN_VIRTUAL_DISK_FLAG_NONE, None, &mut disk) }.ok()?;
    Ok(Handle(disk))
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// It stays until somebody ejects it or the PC is switched off.
fn attach(file: &Path) -> windows::core::Result<()> {
    let only_read = is_disc(file) || std::fs::metadata(file)?.permissions().readonly();
    let access = if only_read { VIRTUAL_DISK_ACCESS_ATTACH_RO } else { VIRTUAL_DISK_ACCESS_ATTACH_RW };
    let way = if only_read { ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY } else { ATTACH_VIRTUAL_DISK_FLAG_NONE };
    let disk = open(file, access | VIRTUAL_DISK_ACCESS_GET_INFO)?;
    unsafe { AttachVirtualDisk(disk.0, None, way | ATTACH_VIRTUAL_DISK_FLAG_PERMANENT_LIFETIME, 0, None, None) }.ok()
}

fn as_administrator(file: &Path) -> windows::core::Result<()> {
    let program = HSTRING::from(std::env::current_exe().unwrap_or_default().as_os_str());
    let words = HSTRING::from(format!("{SWITCH} \"{}\"", file.display()));
    let mut start = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(words.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut start)?;
        let (process, mut code) = (Handle(start.hProcess), 1);
        WaitForSingleObject(process.0, INFINITE);
        GetExitCodeProcess(process.0, &mut code)?;
        HRESULT(code as i32).ok()
    }
}

/// What the program started by `as_administrator` does. The number tells what went wrong.
pub fn attach_now(file: &Path) -> i32 {
    attach(file).map_or_else(|error| error.code().0, |()| 0)
}

/// The drive an attached image is seen as.
fn drive_of(file: &Path) -> Option<PathBuf> {
    let disk = open(file, VIRTUAL_DISK_ACCESS_GET_INFO).ok()?;
    let (mut name, mut size) = ([0u16; 260], 520);
    unsafe { GetVirtualDiskPhysicalPath(disk.0, &mut size, PWSTR(name.as_mut_ptr())) }.ok().ok()?;
    let wanted = number(&String::from_utf16_lossy(name.split(|unit| *unit == 0).next()?))?;
    let there = unsafe { GetLogicalDrives() };
    let mut letters = (0..26u8).filter(|at| there & (1 << at) != 0).map(|at| char::from(b'A' + at));
    letters.find(|letter| number(&format!(r"\\.\{letter}:")) == Some(wanted)).map(|letter| format!(r"{letter}:\").into())
}

/// Which device of Windows is behind a path.
fn number(path: &str) -> Option<(u32, u32)> {
    let mut number = STORAGE_DEVICE_NUMBER::default();
    unsafe {
        let device = Handle(CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?);
        DeviceIoControl(device.0, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, 0, Some((&raw mut number).cast()), size_of_val(&number) as u32, Some(&mut 0), None).ok()?;
    }
    Some((number.DeviceType, number.DeviceNumber))
}
