//! The lowest window of all: it shows the wallpaper, and Windows and other programs take it for the desktop.
//! It carries the names that Explorer's own has, because moving wallpapers look for those.

use crate::native::board::MENU;
use kit::Win;
use std::cell::Cell;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Asks for a window between the wallpaper and the icons.
const MAKE_ROOM: u32 = 0x052C;
const DESKTOP: &str = r"Control Panel\Desktop";
const CLAIM: usize = 1;

thread_local! {
    static BOARD: Cell<Option<Win>> = const { Cell::new(None) };
}

pub fn lay(board: Win) -> Result<HWND> {
    BOARD.set(Some(board));
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        for (name, answer) in [(w!("Progman"), Some(on_message as unsafe extern "system" fn(_, _, _, _) -> _)), (w!("WorkerW"), Some(on_room_message as _))] {
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: answer, hInstance: instance, hCursor: cursor, lpszClassName: name, ..Default::default() });
        }
        let RECT { left, top, right, bottom } = everything();
        let ground =
            CreateWindowExW(WS_EX_TOOLWINDOW, w!("Progman"), w!("Program Manager"), WS_POPUP, left, top, right - left, bottom - top, None, None, Some(instance), None)?;
        let _ = SetPropW(ground, kit::sight::OWN_DESKTOP, Some(HANDLE(ground.0)));
        if !become_the_desktop(ground) {
            SetTimer(Some(ground), CLAIM, 300, None);
        }
        let _ = ShowWindow(ground, SW_SHOWNOACTIVATE);
        Ok(ground)
    }
}

/// There is only one place for it, and an Explorer that is still ending keeps that for a while.
unsafe fn become_the_desktop(ground: HWND) -> bool {
    let is_free = GetShellWindow().is_invalid();
    if is_free {
        kit::window::appoint(s!("SetShellWindow"), ground);
        hide_minimised(ground);
    }
    is_free
}

/// Without this, Windows turns minimised windows into small title bars in the corner of the screen.
unsafe fn hide_minimised(ground: HWND) {
    let mut how = MINIMIZEDMETRICS { cbSize: size_of::<MINIMIZEDMETRICS>() as u32, ..Default::default() };
    let _ = SystemParametersInfoW(SPI_GETMINIMIZEDMETRICS, how.cbSize, Some((&raw mut how).cast()), Default::default());
    how.iArrange = MINIMIZEDMETRICS_ARRANGE(how.iArrange.0 | ARW_HIDE);
    let _ = SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, how.cbSize, Some((&raw mut how).cast()), Default::default());
    // It only hides them while there is something that could show them instead, and takes that from the desktop alone.
    kit::window::appoint(s!("SetTaskmanWindow"), ground);
}

/// All screens together.
fn everything() -> RECT {
    let [left, top, wide, high] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|what| unsafe { GetSystemMetrics(what) });
    RECT { left, top, right: left + wide, bottom: top + high }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER if w.0 == CLAIM => {
            if become_the_desktop(window) {
                let _ = KillTimer(Some(window), CLAIM);
            }
        }
        WM_WINDOWPOSCHANGING => {
            let to = &mut *(l.0 as *mut WINDOWPOS);
            to.hwndInsertAfter = HWND_BOTTOM;
            to.flags &= !SWP_NOZORDER;
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(window, &mut paint);
            show_wallpaper(dc);
            let _ = EndPaint(window, &paint);
        }
        WM_ERASEBKGND => return LRESULT(1),
        // The Windows key alone, pressed where the bar can't hear it: while a window of an administrator is in front.
        WM_SYSCOMMAND if w.0 as u32 & 0xFFF0 == SC_TASKLIST => {
            if let Some(bar) = kit::sibling("kshell.exe") {
                let _ = std::process::Command::new(bar).arg("--toggle").spawn();
            }
        }
        MAKE_ROOM => make_room(window),
        WM_DISPLAYCHANGE => fit(window),
        WM_SETTINGCHANGE if w.0 == SPI_SETDESKWALLPAPER.0 as usize => _ = InvalidateRect(Some(window), None, false),
        // Only screens without icons get to here.
        WM_RBUTTONUP => {
            let mut at = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let _ = ClientToScreen(window, &mut at);
            BOARD.get().iter().for_each(|board| board.post(MENU, at.x as usize, at.y as isize));
        }
        WM_LBUTTONDOWN => BOARD.get().iter().for_each(|board| board.focus()),
        // Closing the desktop means shutting down to some programs, but nobody asked for that here.
        WM_CLOSE => {}
        _ => return DefWindowProcW(window, message, w, l),
    }
    LRESULT(0)
}

/// Whoever asked for the room draws in it, and what they leave out shows the wallpaper.
unsafe extern "system" fn on_room_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(window, message, w, l),
    }
}

unsafe fn make_room(ground: HWND) {
    if FindWindowExW(Some(ground), None, w!("WorkerW"), None).is_err() {
        let RECT { left, top, right, bottom } = everything();
        // Clicks go through whatever wallpaper programs put in here.
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_DISABLED;
        let _ = CreateWindowExW(WS_EX_TRANSPARENT, w!("WorkerW"), None, style, 0, 0, right - left, bottom - top, Some(ground), None, None, None);
    }
}

unsafe fn fit(ground: HWND) {
    let RECT { left, top, right, bottom } = everything();
    let _ = SetWindowPos(ground, None, left, top, right - left, bottom - top, SWP_NOACTIVATE);
    if let Ok(room) = FindWindowExW(Some(ground), None, w!("WorkerW"), None) {
        let _ = SetWindowPos(room, None, 0, 0, right - left, bottom - top, SWP_NOACTIVATE | SWP_NOZORDER);
    }
    let _ = InvalidateRect(Some(ground), None, false);
}

/// How Windows was told to fit the picture to the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fit {
    Fill,
    Within,
    Stretch,
    Centre,
    Tile,
    /// Over all screens at once.
    Span,
}

fn chosen() -> (Option<PathBuf>, Fit, u32) {
    let text = |key: &str, name: &str| kit::registry::text(HKEY_CURRENT_USER, key, name).unwrap_or_default();
    let fit = match text(DESKTOP, "WallpaperStyle").as_str() {
        "0" if text(DESKTOP, "TileWallpaper") == "1" => Fit::Tile,
        "0" => Fit::Centre,
        "2" => Fit::Stretch,
        "6" => Fit::Within,
        "22" => Fit::Span,
        _ => Fit::Fill,
    };
    let copy = || PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    let named = Some(text(DESKTOP, "WallPaper")).filter(|name| !name.is_empty());
    let picture = named.map(PathBuf::from).map(|path| if path.is_file() { path } else { copy() });
    let colour = text(r"Control Panel\Colors", "Background").split(' ').filter_map(|part| part.parse::<u8>().ok()).fold(0, |all, part| all << 8 | part as u32);
    (picture, fit, colour)
}

/// The size to draw the picture at and where its corner goes, seen from the corner of the screen.
fn placed(fit: Fit, picture: (u32, u32), screen: (u32, u32)) -> ((u32, u32), (i32, i32)) {
    let (across, down) = (screen.0 as f64 / picture.0 as f64, screen.1 as f64 / picture.1 as f64);
    let by = match fit {
        Fit::Fill | Fit::Span => across.max(down),
        Fit::Within => across.min(down),
        Fit::Stretch => return (screen, (0, 0)),
        Fit::Centre => 1.0,
        Fit::Tile => return (picture, (0, 0)),
    };
    let size = ((picture.0 as f64 * by).round().max(1.0) as u32, (picture.1 as f64 * by).round().max(1.0) as u32);
    (size, ((screen.0 as i32 - size.0 as i32) / 2, (screen.1 as i32 - size.1 as i32) / 2))
}

unsafe fn show_wallpaper(dc: HDC) {
    let (picture, fit, colour) = chosen();
    let all = everything();
    let screens = if fit == Fit::Span { vec![all] } else { kit::window::screens() };
    let brush = CreateSolidBrush(COLORREF((colour & 0xFF) << 16 | colour & 0xFF00 | colour >> 16 & 0xFF));
    FillRect(dc, &RECT { left: 0, top: 0, right: all.right - all.left, bottom: all.bottom - all.top }, brush);
    let _ = DeleteObject(brush.into());
    let Some(picture) = picture else { return };
    for screen in screens {
        let at = (screen.left - all.left, screen.top - all.top);
        let _ = draw(dc, &picture, fit, at, ((screen.right - screen.left) as u32, (screen.bottom - screen.top) as u32));
    }
}

unsafe fn draw(dc: HDC, picture: &std::path::Path, fit: Fit, at: (i32, i32), screen: (u32, u32)) -> Result<()> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let decoder = tools.CreateDecoderFromFilename(&HSTRING::from(picture.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
    let frame = decoder.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let (size, (x, y)) = placed(fit, (w.max(1), h.max(1)), screen);
    let scaler = tools.CreateBitmapScaler()?;
    scaler.Initialize(&frame, size.0, size.1, WICBitmapInterpolationModeFant)?;
    // What reaches over the edge would only cost memory.
    let part = WICRect { X: (-x).max(0), Y: (-y).max(0), Width: size.0.min(screen.0) as i32, Height: size.1.min(screen.1) as i32 };
    let clipper = tools.CreateBitmapClipper()?;
    clipper.Initialize(&scaler, &part)?;
    let converter = tools.CreateFormatConverter()?;
    converter.Initialize(&clipper, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
    let (wide, high) = (part.Width as usize, part.Height as usize);
    let mut px = vec![0u8; wide * high * 4];
    converter.CopyPixels(std::ptr::null(), wide as u32 * 4, &mut px)?;
    let head = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide as i32, biHeight: -(high as i32), biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let (across, down) = if fit == Fit::Tile { (screen.0.div_ceil(size.0) as i32, screen.1.div_ceil(size.1) as i32) } else { (1, 1) };
    let _ = SaveDC(dc);
    IntersectClipRect(dc, at.0, at.1, at.0 + screen.0 as i32, at.1 + screen.1 as i32);
    for (column, row) in (0..across).flat_map(|column| (0..down).map(move |row| (column, row))) {
        let (left, top) = (at.0 + x.max(0) + column * wide as i32, at.1 + y.max(0) + row * high as i32);
        SetDIBitsToDevice(dc, left, top, wide as u32, high as u32, 0, 0, 0, high as u32, px.as_ptr().cast(), &head, DIB_RGB_COLORS);
    }
    let _ = RestoreDC(dc, -1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_fitted_like_windows_does() {
        let (wide, screen) = ((4000, 1000), (1000, 1000));
        assert_eq!(placed(Fit::Fill, wide, screen), ((4000, 1000), (-1500, 0)));
        assert_eq!(placed(Fit::Within, wide, screen), ((1000, 250), (0, 375)));
        assert_eq!(placed(Fit::Stretch, wide, screen), (screen, (0, 0)));
        assert_eq!(placed(Fit::Centre, (200, 100), screen), ((200, 100), (400, 450)));
        assert_eq!(placed(Fit::Tile, (200, 100), screen), ((200, 100), (0, 0)));
    }
}
