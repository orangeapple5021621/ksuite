//! Looks at a screen with the graphics card, which also sees games that have the screen to themselves.

use crate::grab::{both, moved, Shot};
use std::time::{Duration, Instant};
use windows::core::{Interface, Result};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{E_FAIL, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

pub struct Eye {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pub size: (i32, i32),
}

/// What it saw. The card may paint over it once this is dropped.
pub struct Look {
    frame: Direct3D11CaptureFrame,
    pub texture: ID3D11Texture2D,
}

impl Drop for Look {
    fn drop(&mut self) {
        let _ = self.frame.Close();
    }
}

pub fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let plain = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let mut problem = E_FAIL.into();
    for (kind, flags) in [(D3D_DRIVER_TYPE_HARDWARE, plain | D3D11_CREATE_DEVICE_VIDEO_SUPPORT), (D3D_DRIVER_TYPE_HARDWARE, plain), (D3D_DRIVER_TYPE_WARP, plain)] {
        let (mut device, mut context) = (None, None);
        let made = unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)) };
        match (made, device, context) {
            (Ok(()), Some(device), Some(context)) => return Ok((device, context)),
            (Err(new), ..) => problem = new,
            _ => {}
        }
    }
    Err(problem)
}

impl Eye {
    pub fn open(screen: HMONITOR, pointer: bool) -> Result<Self> {
        let items = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        Self::on(unsafe { items.CreateForMonitor(screen) }?, pointer)
    }

    fn on(item: GraphicsCaptureItem, pointer: bool) -> Result<Self> {
        let (device, context) = device()?;
        // The encoder works with the same card from threads of its own.
        let _ = unsafe { device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
        let size = item.Size()?;
        let theirs: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()? };
        const PICTURES: i32 = 3;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&theirs, DirectXPixelFormat::B8G8R8A8UIntNormalized, PICTURES, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(pointer);
        // Windows draws a yellow line around what is watched unless it is asked first.
        if let Ok(asked) = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless) {
            let _ = asked.join();
        }
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture()?;
        Ok(Self { device, context, pool, session, size: (size.Width, size.Height) })
    }

    /// The newest picture, if there is one that was not handed out yet.
    pub fn look(&self) -> Option<Look> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            let texture = || unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface::<ID3D11Texture2D>() };
            newest = texture().ok().map(|texture| Look { frame, texture });
        }
        newest
    }

    /// Waits for the first picture.
    pub fn wait(&self) -> Result<Look> {
        const PATIENCE: Duration = Duration::from_secs(3);
        let begin = Instant::now();
        while begin.elapsed() < PATIENCE {
            if let Some(look) = self.look() {
                return Ok(look);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        Err(E_FAIL.into())
    }

    /// Fetches a part of the picture from the card.
    pub fn fetch(&self, look: &Look, part: RECT) -> Result<Shot> {
        let part = both(part, RECT { left: 0, top: 0, right: self.size.0, bottom: self.size.1 });
        let copy = staging(&self.device, (part.right - part.left) as u32, (part.bottom - part.top) as u32)?;
        copy_part(&self.context, &look.texture, &copy, part);
        read(&self.context, &copy, |rows, pitch| {
            let (w, h) = (part.right - part.left, part.bottom - part.top);
            let px = (0..h as usize).flat_map(|y| rows[y * pitch..][..w as usize].iter().map(|p| p | 0xFF00_0000)).collect();
            Shot { w, h, px }
        })
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// A picture that the processor can read.
pub fn staging(device: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
    use windows::Win32::Graphics::Dxgi::Common::*;
    let about = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut made = None;
    unsafe { device.CreateTexture2D(&about, None, Some(&mut made))? };
    made.ok_or_else(|| E_FAIL.into())
}

pub fn copy_part(context: &ID3D11DeviceContext, from: &ID3D11Texture2D, to: &ID3D11Texture2D, part: RECT) {
    let part = D3D11_BOX { left: part.left as u32, top: part.top as u32, front: 0, right: part.right as u32, bottom: part.bottom as u32, back: 1 };
    unsafe { context.CopySubresourceRegion(to, 0, 0, 0, 0, from, 0, Some(&part)) };
}

/// Hands over the lines of a picture and how many pixels one line takes.
pub fn read<T>(context: &ID3D11DeviceContext, from: &ID3D11Texture2D, use_it: impl FnOnce(&[u32], usize) -> T) -> Result<T> {
    let (mut about, mut open) = (D3D11_TEXTURE2D_DESC::default(), D3D11_MAPPED_SUBRESOURCE::default());
    unsafe {
        from.GetDesc(&mut about);
        context.Map(from, 0, D3D11_MAP_READ, 0, Some(&mut open))?;
        let pitch = open.RowPitch as usize / 4;
        let result = use_it(std::slice::from_raw_parts(open.pData.cast(), pitch * about.Height as usize), pitch);
        context.Unmap(from, 0);
        Ok(result)
    }
}

/// One picture of a whole screen, even with a game on it that lets nothing else through.
pub fn still(screen: HMONITOR) -> Result<Shot> {
    let eye = Eye::open(screen, false)?;
    let look = eye.wait()?;
    eye.fetch(&look, moved(RECT { left: 0, top: 0, right: eye.size.0, bottom: eye.size.1 }, 0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    /// Looks once at the screen and once at the window in front, and keeps nothing of it.
    #[test]
    #[ignore]
    fn windows_lets_us_look() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let screen = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        let items = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().unwrap();
        for (what, item) in [("screen", unsafe { items.CreateForMonitor(screen) }), ("window", unsafe { items.CreateForWindow(GetForegroundWindow()) })] {
            let eye = item.and_then(|item| Eye::on(item, false)).unwrap_or_else(|why| panic!("the {what} may not be captured: {why}"));
            let look = eye.wait().unwrap_or_else(|why| panic!("no picture of the {what}: {why}"));
            let shot = eye.fetch(&look, RECT { left: 0, top: 0, right: eye.size.0, bottom: eye.size.1 }).unwrap();
            assert!(shot.px.iter().any(|pixel| *pixel != shot.px[0]), "the picture of the {what} is empty");
        }
    }
    /// Somebody has to close the window in front meanwhile.
    #[test]
    #[ignore]
    fn a_closed_window_says_so() {
        use windows::Foundation::TypedEventHandler;
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, IsWindow, PeekMessageW, MSG, PM_REMOVE};
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let items = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().unwrap();
        let window = unsafe { GetForegroundWindow() };
        let item: GraphicsCaptureItem = unsafe { items.CreateForWindow(window) }.unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        item.Closed(&TypedEventHandler::new(move |_, _| {
            let _ = tell.send(());
            Ok(())
        }))
        .unwrap();
        let eye = Eye::on(item.clone(), false).unwrap();
        let (begin, mut pictures, mut said, mut message) = (Instant::now(), 0, None, MSG::default());
        while begin.elapsed() < Duration::from_secs(10) && said.is_none() {
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            pictures += usize::from(eye.look().is_some());
            said = told.try_recv().ok().map(|_| begin.elapsed());
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("{pictures} pictures, said after {said:?}");
        assert!(said.is_some() && !unsafe { IsWindow(Some(window)) }.as_bool());
    }
}
