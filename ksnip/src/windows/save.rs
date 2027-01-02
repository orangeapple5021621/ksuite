//! Picture files and the clipboard of Windows.

use crate::grab::Shot;
use std::io::{Error, Result};
use std::path::Path;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::Win32::UI::Shell::*;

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
    (0..shot.h).rev().for_each(|y| dib.extend(shot.row(y).iter().flat_map(|p| crate::save::on_white(*p).to_le_bytes())));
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

/// Opens something with the program that Windows has for it.
pub fn start(what: &Path, with: Option<&str>) {
    let (what, arguments) = match with {
        Some(program) => (HSTRING::from(program), HSTRING::from(format!("\"{}\"", what.display()))),
        None => (HSTRING::from(what), HSTRING::new()),
    };
    let arguments = if arguments.is_empty() { PCWSTR::null() } else { PCWSTR(arguments.as_ptr()) };
    unsafe { ShellExecuteW(None, w!("open"), &what, arguments, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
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
