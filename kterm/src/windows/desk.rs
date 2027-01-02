//! What the window needs from Windows itself.

use crate::backdrop::Picture;
use std::path::PathBuf;
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::WindowsAndMessaging::MB_OK;

/// The program that somebody would lose with this shell. Shells that start themselves once more to do
/// their work, like Git Bash, do not count.
pub fn busy(shell: u32) -> Option<String> {
    let name = |entry: &PROCESSENTRY32W| String::from_utf16_lossy(&entry.szExeFile).trim_end_matches('\0').to_lowercase();
    let all: Vec<(u32, u32, String)> = processes().iter().map(|entry| (entry.th32ProcessID, entry.th32ParentProcessID, name(entry))).collect();
    let mut at = shell;
    loop {
        let own = &all.iter().find(|(id, ..)| *id == at)?.2;
        let helpers = ["conhost.exe", "openconsole.exe", "wslhost.exe"];
        let (id, _, child) = all.iter().find(|(id, parent, name)| *parent == at && *id != at && !helpers.contains(&name.as_str()))?;
        if child != own {
            return Some(child.trim_end_matches(".exe").to_string());
        }
        at = *id;
    }
}

fn processes() -> Vec<PROCESSENTRY32W> {
    let mut all = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut entry);
        while more.is_ok() {
            all.push(entry);
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    all
}

/// Whether a setting does anything here.
pub fn follows(_: &str) -> bool {
    true
}

/// Whether a shell only says with this that it is a shell of this PC.
pub fn is_own_title(_: &str) -> bool {
    false
}

/// Whether Ctrl + V puts in the clipboard, whatever runs in the shell.
pub fn pastes(_: u32) -> bool {
    true
}

/// The path in a `file:` address of this PC.
pub fn file_of(address: &str) -> Option<PathBuf> {
    let rest = address.get(..5).filter(|start| start.eq_ignore_ascii_case("file:")).map(|_| &address[5..])?;
    let path = rest.trim_start_matches('/');
    // Anything else would lead to another PC.
    let is_here = path.as_bytes().get(1) == Some(&b':');
    is_here.then(|| crate::session::plain(path).replace('/', "\\").into())
}

/// Puts the list of an input method, as for Japanese, beside the cursor.
pub fn write_at(window: HWND, (x, y, high): (i32, i32, i32)) {
    unsafe {
        let method = ImmGetContext(window);
        if method.is_invalid() {
            return;
        }
        let form = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x, y }, ..Default::default() };
        let _ = ImmSetCompositionWindow(method, &form);
        let list = CANDIDATEFORM { dwStyle: CFS_EXCLUDE, ptCurrentPos: POINT { x, y }, rcArea: RECT { left: x, top: y, right: x + 1, bottom: y + high }, ..Default::default() };
        let _ = ImmSetCandidateWindow(method, &list);
        let _ = ImmReleaseContext(window, method);
    }
}

pub fn ring() {
    let _ = unsafe { windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_OK) };
}

/// Where the desktop's picture is kept.
pub fn wallpaper() -> Option<PathBuf> {
    let own = kit::settings::folder().join("lock.jpg");
    let chosen = kit::registry::text(kit::registry::USER, r"Control Panel\Desktop", "WallPaper").map(PathBuf::from).filter(|path| path.is_file());
    let copy = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    chosen.or_else(|| [copy, own].into_iter().find(|path| path.is_file()))
}

/// Reads any kind of picture that Windows knows. One that is larger than `largest` becomes smaller.
pub fn still(bytes: &[u8], largest: u32) -> Option<Picture> {
    unsafe { smaller(bytes, largest) }.ok()
}

unsafe fn smaller(bytes: &[u8], largest: u32) -> Result<Picture> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = tools.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let frame = tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let turned = tools.CreateBitmapFlipRotator()?;
    turned.Initialize(&frame, turn(&frame))?;
    let is_sideways = turn(&frame).0 & 1 == 1;
    if is_sideways {
        std::mem::swap(&mut w, &mut h);
    }
    let part = (largest as f32 / w.max(h) as f32).min(1.0);
    let (small_w, small_h) = (((w as f32 * part) as u32).max(1), ((h as f32 * part) as u32).max(1));
    let kind = &GUID_WICPixelFormat32bppPBGRA;
    let mut source: IWICBitmapSource = WICConvertBitmapSource(kind, &turned)?;
    if part < 1.0 {
        let scaler = tools.CreateBitmapScaler()?;
        scaler.Initialize(&source, small_w, small_h, WICBitmapInterpolationModeFant)?;
        source = scaler.cast()?;
    }
    let count = small_w as usize * small_h as usize;
    let mut raw = vec![0u8; count * 4];
    source.CopyPixels(std::ptr::null(), small_w * 4, &mut raw)?;
    if count == 0 {
        return Err(E_FAIL.into());
    }
    let px = raw.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
    Ok(Picture { w: small_w as usize, h: small_h as usize, px })
}

/// How a camera was held is only noted in the file.
unsafe fn turn(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let noted = || {
        let value = frame.GetMetadataQueryReader().ok()?;
        let mut note = PROPVARIANT::default();
        value.GetMetadataByName(w!("System.Photo.Orientation"), &mut note).ok()?;
        u32::try_from(&note).ok()
    };
    match noted() {
        Some(3) => WICBitmapTransformRotate180,
        Some(6) => WICBitmapTransformRotate90,
        Some(8) => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_this_pc_are_shown() {
        assert_eq!(file_of("file:///C:/My%20files/a.txt"), Some(r"C:\My files\a.txt".into()));
        assert_eq!(file_of("file://server/share/a.exe"), None);
        assert_eq!(file_of("https://a.example"), None);
    }

    #[test]
    fn a_program_in_a_shell_is_found() {
        let mut shell = std::process::Command::new("cmd.exe").args(["/c", "ping -n 5 127.0.0.1 > nul"]).spawn().unwrap();
        let found = (0..40).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            busy(shell.id())
        });
        assert_eq!(found.as_deref(), Some("ping"));
        let _ = shell.kill();
        let _ = std::process::Command::new("taskkill").args(["/f", "/t", "/pid", &shell.id().to_string()]).output();
    }
}
