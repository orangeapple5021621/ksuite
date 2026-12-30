//! Puts pictures into files and on the clipboard.

use crate::grab::Shot;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use windows::core::{w, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::*;

/// The folder where Windows keeps such pictures too.
pub fn pictures() -> PathBuf {
    known(&FOLDERID_Screenshots).unwrap_or_else(|| known(&FOLDERID_Pictures).unwrap_or_default().join("Screenshots"))
}

pub fn films() -> PathBuf {
    known(&FOLDERID_Videos).unwrap_or_default().join("Screen Recordings")
}

fn known(which: &GUID) -> Option<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(which, KF_FLAG_DEFAULT, None).ok()? };
    let text = unsafe { path.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    text.map(PathBuf::from)
}

/// Such as `Screenshot 2026-12-29 065012.png`, the way Windows names them. Never one that is there already.
pub fn name(folder: &Path, what: &str, kind: &str) -> PathBuf {
    let SYSTEMTIME { wYear, wMonth, wDay, wHour, wMinute, wSecond, .. } = unsafe { GetLocalTime() };
    let name = format!("{what} {wYear}-{wMonth:02}-{wDay:02} {wHour:02}{wMinute:02}{wSecond:02}");
    let free = |number: u32| folder.join(if number == 1 { format!("{name}.{kind}") } else { format!("{name} {number}.{kind}") });
    (1..).map(free).find(|path| !path.exists()).unwrap_or_default()
}

/// The bytes of a picture file, a JPEG or a PNG.
pub fn encoded(shot: &Shot, jpeg: bool) -> Result<Vec<u8>> {
    unsafe { encode(shot, jpeg) }.map_err(|problem| Error::other(problem.message()))
}

unsafe fn encode(shot: &Shot, jpeg: bool) -> windows::core::Result<Vec<u8>> {
    let is_solid = jpeg || shot.px.iter().all(|p| p >> 24 == 255);
    let bytes: Vec<u8> = if is_solid { shot.px.iter().flat_map(|p| [*p as u8, (p >> 8) as u8, (p >> 16) as u8]).collect() } else { shot.px.iter().flat_map(|p| p.to_le_bytes()).collect() };
    let (mut kind, deep) = if is_solid { (GUID_WICPixelFormat24bppBGR, 3) } else { (GUID_WICPixelFormat32bppBGRA, 4) };
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let memory = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
    let encoder = tools.CreateEncoder(if jpeg { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng }, std::ptr::null())?;
    encoder.Initialize(&memory, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
    let frame = frame.ok_or_else(windows::core::Error::empty)?;
    frame.Initialize(None)?;
    frame.SetSize(shot.w as u32, shot.h as u32)?;
    frame.SetPixelFormat(&mut kind)?;
    frame.WritePixels(shot.h as u32, shot.w as u32 * deep, &bytes)?;
    frame.Commit()?;
    encoder.Commit()?;
    let mut about = STATSTG::default();
    memory.Stat(&mut about, STATFLAG_NONAME)?;
    memory.Seek(0, STREAM_SEEK_SET, None)?;
    let mut bytes = vec![0; about.cbSize as usize];
    memory.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, None).ok()?;
    Ok(bytes)
}

/// Reads any picture file that Windows knows.
pub fn open(path: &Path) -> Result<Shot> {
    let read = || unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let file = tools.CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let picture = tools.CreateFormatConverter()?;
        picture.Initialize(&file.GetFrame(0)?, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        picture.GetSize(&mut w, &mut h)?;
        let mut px = vec![0u32; w as usize * h as usize];
        picture.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
        Ok(Shot { w: w as i32, h: h as i32, px })
    };
    read().map_err(|problem: windows::core::Error| Error::other(problem.message()))
}

/// Both as a PNG, which keeps what is transparent, and as the old kind that every program reads.
pub fn copy(shot: &Shot, png: &[u8]) -> bool {
    let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: shot.w, biHeight: shot.h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let mut dib = Vec::with_capacity(size_of_val(&head) + shot.px.len() * 4);
    dib.extend_from_slice(unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) });
    // Its lines go from the bottom to the top. White stands for what is transparent.
    (0..shot.h).rev().for_each(|y| dib.extend(shot.row(y).iter().flat_map(|p| on_white(*p).to_le_bytes())));
    let png_kind = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    put(&[(png_kind, png), (CF_DIB.0 as u32, &dib)])
}

/// Puts a file itself there, to be pasted into a folder or a chat.
pub fn copy_file(path: &Path) -> bool {
    let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let names: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let mut bytes = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) }.to_vec();
    bytes.extend(names.iter().flat_map(|unit| unit.to_le_bytes()));
    put(&[(CF_HDROP.0 as u32, &bytes)])
}

fn put(all: &[(u32, &[u8])]) -> bool {
    /// Another program may be looking at it just now.
    const TRIES: u32 = 10;
    unsafe {
        if !(0..TRIES).any(|_| OpenClipboard(None).inspect_err(|_| std::thread::sleep(std::time::Duration::from_millis(15))).is_ok()) {
            return false;
        }
        let _ = EmptyClipboard();
        let done = all.iter().filter(|(kind, bytes)| {
            let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(*kind, Some(HANDLE(memory.0))).is_ok()
        }).count();
        let _ = CloseClipboard();
        done == all.len()
    }
}

pub fn on_white(p: u32) -> u32 {
    let a = p >> 24;
    [0, 8, 16].iter().fold(0, |all, shift| all | (((p >> shift & 255) * a + 255 * (255 - a) + 127) / 255) << shift)
}

/// Opens something with the program that Windows has for it.
pub fn start(what: &Path, with: Option<&str>) {
    let (what, arguments) = match with {
        Some(program) => (HSTRING::from(program), HSTRING::from(format!("\"{}\"", what.display()))),
        None => (HSTRING::from(what), HSTRING::new()),
    };
    let arguments = if arguments.is_empty() { PCWSTR::null() } else { PCWSTR(arguments.as_ptr()) };
    unsafe { ShellExecuteW(None, w!("open"), &what, arguments, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
}

/// Hands a picture to the suite's own printing.
pub fn print(path: &Path, name: &str) -> bool {
    kit::sibling("kprint.exe").is_some_and(|program| std::process::Command::new(program).args(["--once", "--name", name]).arg(path).spawn().is_ok())
}

/// Opens the folder of a file, with the file marked in it.
pub fn show(path: &Path) {
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(path));
        if !item.is_null() {
            let _ = SHOpenFolderAndSelectItems(item, None, 0);
            ILFree(Some(item));
        }
    }
}

/// Moves a file into the bin.
pub fn throw_away(path: &Path) -> bool {
    let bin = || unsafe {
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        work.SetOperationFlags(FOF_ALLOWUNDO | FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI)?;
        work.DeleteItem(&SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None)?, None)?;
        work.PerformOperations()
    };
    bin().is_ok() && !path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_say_what_they_are_told() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = std::env::temp_dir().join(format!("ksnip {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = name(&folder, "Screenshot", "png");
        assert!(first.file_name().unwrap().to_string_lossy().starts_with("Screenshot 20"));
        for see_through in [false, true] {
            let mut shot = Shot { w: 7, h: 3, px: (0..21).map(|i| 0xFF00_0000 | i * 0x0A_0B0C).collect() };
            if see_through {
                shot.px[4] = 0;
            }
            std::fs::write(&first, encoded(&shot, false).unwrap()).unwrap();
            assert_eq!(open(&first).unwrap(), shot);
        }
        assert_ne!(name(&folder, "Screenshot", "png"), first);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!((on_white(0), on_white(0xFF12_3456), on_white(0x8000_0000)), (0xFF_FFFF, 0x12_3456, 0x7F_7F7F));
    }

    /// `cargo test --profile fast -p ksnip cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn cost() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let begin = std::time::Instant::now();
        let desk = crate::grab::Desk::take();
        println!("taken in {:?}: {} x {}", begin.elapsed(), desk.shot.w, desk.shot.h);
        let begin = std::time::Instant::now();
        let bytes = encoded(&desk.shot, false).unwrap();
        println!("written in {:?}: {} KB", begin.elapsed(), bytes.len() / 1024);
        let begin = std::time::Instant::now();
        println!("{} windows in {:?}", crate::grab::windows().len(), begin.elapsed());
    }
}
