//! Live pictures of windows that Windows' compositor moves about, all on the graphics card.

use super::swing::{Feel, Swing};
use kit::ghost::Paper;
use kit::{Canvas, Rect};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// The functions that Windows' own Alt+Tab is made of. They have no names, only numbers, and give a
/// picture that can be cut, rounded and turned, where the official ones only fill a rectangle.
struct Thumbnails {
    create: unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT,
    size: unsafe extern "system" fn(HWND, BOOL, *mut SIZE) -> HRESULT,
}

const CREATE: usize = 147;
const SIZE_OF: usize = 162;

fn thumbnails() -> Option<&'static Thumbnails> {
    static FOUND: OnceLock<Option<Thumbnails>> = OnceLock::new();
    let find = || unsafe {
        let library = LoadLibraryExW(w!("dwmapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let find = |number: usize| GetProcAddress(library, PCSTR(number as *const u8));
        Some(Thumbnails { create: std::mem::transmute(find(CREATE)?), size: std::mem::transmute(find(SIZE_OF)?) })
    };
    FOUND.get_or_init(find).as_ref()
}

/// False on a Windows without them, which then keeps its own overview.
pub fn is_possible() -> bool {
    thumbnails().is_some()
}

/// How large a window's picture is, or None if there is none.
pub fn picture_size(window: HWND) -> Option<(f32, f32)> {
    let mut size = SIZE::default();
    unsafe { (thumbnails()?.size)(window, false.into(), &mut size) }.ok().ok()?;
    (size.cx > 0 && size.cy > 0).then_some((size.cx as f32, size.cy as f32))
}

/// How far inside a window its picture begins: to the left and above lies an edge that nobody sees, for resizing.
fn unseen_edge(window: HWND) -> (i32, i32) {
    let (mut all, mut seen) = (RECT::default(), RECT::default());
    unsafe {
        let _ = GetWindowRect(window, &mut all);
        let into = &mut seen as *mut _ as *mut _;
        match DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, into, size_of::<RECT>() as u32) {
            Ok(()) => ((seen.left - all.left).clamp(0, 32), (seen.top - all.top).clamp(0, 32)),
            Err(_) => (0, 0),
        }
    }
}

/// Everything on one screen. Places are in the measures of a screen at 100 %, and so are parts of drawings.
pub struct Stage {
    host: HWND,
    scale: f32,
    device: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    papers: Vec<Paper>,
}

/// A picture, or a part of one, that can be anywhere and as large as it likes.
pub struct Plate {
    outer: IDCompositionVisual2,
    scale: IDCompositionScaleTransform,
    clip: IDCompositionRectangleClip,
    fade: IDCompositionEffectGroup,
    /// The part of the picture that is shown, in its own pixels.
    part: Rect,
    /// Left, top, width, height, opacity and roundness on the screen, in real pixels.
    now: [Swing; 6],
    thumbnail: Option<isize>,
    /// That of the screen it is on.
    grown: f32,
}

/// Where a plate is, how much of it can be seen, and how round its corners are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub at: Rect,
    pub seen: f32,
    pub round: f32,
}

impl Pose {
    fn numbers(self, scale: f32) -> [f32; 6] {
        [self.at.x * scale, self.at.y * scale, self.at.w * scale, self.at.h * scale, self.seen, self.round * scale]
    }
}

impl Stage {
    pub fn new(host: HWND, scale: f32) -> Result<Self> {
        unsafe {
            let device = device()?;
            let target = device.CreateTargetForHwnd(host, true)?;
            let root = device.CreateVisual()?;
            target.SetRoot(&root)?;
            Ok(Self { host, scale, device, _target: target, root, papers: Vec::new() })
        }
    }

    /// Keeps a drawing for plates that show it, or parts of it.
    pub fn drawing(&mut self, canvas: &Canvas) -> Result<IUnknown> {
        let paper = Paper::new(self.host)?;
        paper.print(canvas, 0, 0);
        let surface = unsafe { self.device.CreateSurfaceFromHwnd(paper.hwnd) }?;
        self.papers.push(paper);
        Ok(surface)
    }

    // To the compositor, "not above nothing" is what puts something in front of all the others.

    /// Puts a part of a drawing in front of everything so far.
    pub fn plate(&self, drawing: &IUnknown, part: Rect, pose: Pose) -> Result<Plate> {
        let part = Rect::new(part.x * self.scale, part.y * self.scale, part.w * self.scale, part.h * self.scale);
        self.add(part, pose, None, |inner| unsafe { inner.SetContent(drawing) })
    }

    /// Puts the live picture of a window in front of everything so far. `part` is in real pixels.
    pub fn window(&self, window: HWND, part: Rect, pose: Pose) -> Result<Plate> {
        const LIVE: u32 = 2;
        const LIES_ANYWHERE: u32 = 0x0400_0000;
        let (w, h) = picture_size(window).ok_or_else(Error::empty)?;
        let whole = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        let (x, y) = unseen_edge(window);
        let wanted = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY | LIES_ANYWHERE,
            rcDestination: whole,
            rcSource: RECT { left: x, top: y, right: whole.right + x, bottom: whole.bottom + y },
            opacity: 255,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
        };
        let (mut picture, mut id) = (std::ptr::null_mut(), 0);
        let known = thumbnails().ok_or_else(Error::empty)?;
        let picture: IDCompositionVisual2 = unsafe {
            (known.create)(self.host, window, LIVE, &wanted, self.device.as_raw(), &mut picture, &mut id).ok()?;
            Interface::from_raw(picture)
        };
        self.add(part, pose, Some(id), |inner| unsafe { inner.AddVisual(&picture, false, None) })
    }

    fn add(&self, part: Rect, pose: Pose, thumbnail: Option<isize>, fill: impl FnOnce(&IDCompositionVisual2) -> Result<()>) -> Result<Plate> {
        unsafe {
            let (outer, inner) = (self.device.CreateVisual()?, self.device.CreateVisual()?);
            let (scale, clip, fade) = (self.device.CreateScaleTransform()?, self.device.CreateRectangleClip()?, self.device.CreateEffectGroup()?);
            fill(&inner)?;
            clip.SetLeft2(part.x)?;
            clip.SetTop2(part.y)?;
            clip.SetRight2(part.right())?;
            clip.SetBottom2(part.bottom())?;
            inner.SetClip(&clip)?;
            inner.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            outer.SetTransform(&scale)?;
            outer.SetEffect(&fade)?;
            outer.AddVisual(&inner, false, None)?;
            self.root.AddVisual(&outer, false, None)?;
            let mut plate = Plate { outer, scale, clip, fade, part, now: pose.numbers(self.scale).map(Swing::at), thumbnail, grown: self.scale };
            plate.put(pose)?;
            Ok(plate)
        }
    }

    /// Blurs a plate more and more.
    pub fn soften(&self, plate: &Plate, feel: Feel, amount: f32) -> Result<IDCompositionGaussianBlurEffect> {
        unsafe {
            let blur = self.device.cast::<IDCompositionDevice3>()?.CreateGaussianBlurEffect()?;
            blur.SetBorderMode(D2D1_BORDER_MODE_HARD)?;
            plate.outer.SetEffect(&blur)?;
            self.blur(&blur, 0.0, amount, feel)?;
            Ok(blur)
        }
    }

    pub fn blur(&self, blur: &IDCompositionGaussianBlurEffect, from: f32, to: f32, feel: Feel) -> Result<()> {
        let mut swing = Swing::at(from);
        swing.go(to, feel, Instant::now());
        let play = self.play(swing.long(), |t| swing.after(t).max(0.0))?;
        unsafe { blur.SetStandardDeviation(&play) }
    }

    /// Sends a plate somewhere. It gets there by itself after the next `commit`.
    pub fn send(&self, plate: &mut Plate, pose: Pose, feel: Feel, now: Instant) -> Result<()> {
        let to = pose.numbers(self.scale);
        if plate.now.iter().zip(to).all(|(swing, to)| swing.to == to) {
            return Ok(());
        }
        plate.now.iter_mut().zip(to).for_each(|(swing, to)| swing.go(to, feel, now));
        let (swings, part) = (plate.now, plate.part);
        let long = swings.iter().map(Swing::long).fold(0.0, f32::max);
        let play = |value: &dyn Fn(&[f32; 6]) -> f32| self.play(long, |t| value(&swings.map(|swing| swing.after(t))));
        let wide = |now: &[f32; 6]| (now[2] / part.w).max(1e-5);
        let tall = |now: &[f32; 6]| (now[3] / part.h).max(1e-5);
        unsafe {
            plate.outer.SetOffsetX(&play(&|now| now[0] - part.x * wide(now))?)?;
            plate.outer.SetOffsetY(&play(&|now| now[1] - part.y * tall(now))?)?;
            plate.scale.SetScaleX(&play(&wide)?)?;
            plate.scale.SetScaleY(&play(&tall)?)?;
            plate.fade.SetOpacity(&play(&|now| now[4].clamp(0.0, 1.0))?)?;
            let (x, y) = (play(&|now| now[5].max(0.0) / wide(now))?, play(&|now| now[5].max(0.0) / tall(now))?);
            plate.clip.SetTopLeftRadiusX(&x)?;
            plate.clip.SetTopRightRadiusX(&x)?;
            plate.clip.SetBottomLeftRadiusX(&x)?;
            plate.clip.SetBottomRightRadiusX(&x)?;
            plate.clip.SetTopLeftRadiusY(&y)?;
            plate.clip.SetTopRightRadiusY(&y)?;
            plate.clip.SetBottomLeftRadiusY(&y)?;
            plate.clip.SetBottomRightRadiusY(&y)
        }
    }

    /// Writes down how a value goes on, in short curves that join smoothly.
    fn play(&self, long: f32, value: impl Fn(f32) -> f32) -> Result<IDCompositionAnimation> {
        const STEP: f32 = 1.0 / 40.0;
        const NEAR: f32 = 0.0005;
        let speed = |t: f32| (value(t + NEAR) - value((t - NEAR).max(0.0))) / (NEAR + t.min(NEAR));
        unsafe {
            let play = self.device.CreateAnimation()?;
            let count = (long / STEP).ceil() as usize;
            for i in 0..count {
                let (t, next) = (i as f32 * STEP, (i + 1) as f32 * STEP);
                let ((a, b), (va, vb)) = ((value(t), value(next)), (speed(t), speed(next)));
                let square = (3.0 * (b - a) / STEP - 2.0 * va - vb) / STEP;
                let cubic = (2.0 * (a - b) / STEP + va + vb) / (STEP * STEP);
                play.AddCubic(t as f64, a, va, square, cubic)?;
            }
            // A value that rests needs a curve as well.
            if count == 0 {
                play.AddCubic(0.0, value(0.0), 0.0, 0.0, 0.0)?;
            }
            play.End((count.max(1) as f32 * STEP) as f64, value(f32::MAX.min(60.0)))?;
            Ok(play)
        }
    }

    pub fn raise(&self, plate: &Plate) -> Result<()> {
        unsafe {
            self.root.RemoveVisual(&plate.outer)?;
            self.root.AddVisual(&plate.outer, false, None)
        }
    }

    pub fn remove(&self, plate: &Plate) {
        let _ = unsafe { self.root.RemoveVisual(&plate.outer) };
    }

    pub fn empty(&self) {
        let _ = unsafe { self.root.RemoveAllVisuals().and_then(|()| self.device.Commit()) };
    }

    pub fn commit(&self) {
        let _ = unsafe { self.device.Commit() };
    }

    /// Waits until everything so far has reached the compositor.
    pub fn settle(&self) {
        let _ = unsafe { self.device.Commit().and_then(|()| self.device.WaitForCommitCompletion()) };
    }
}

impl Plate {
    /// Where it is on its way to.
    pub fn goal(&self) -> Pose {
        let ([x, y, w, h, seen, round], scale) = (self.now.map(|swing| swing.to), self.grown);
        Pose { at: Rect::new(x / scale, y / scale, w / scale, h / scale), seen, round: round / scale }
    }

    pub fn width(&self) -> f32 {
        self.part.w / self.grown
    }

    pub fn jump(&mut self, pose: Pose) -> Result<()> {
        self.put(pose)
    }

    fn put(&mut self, pose: Pose) -> Result<()> {
        let [x, y, w, h, seen, round] = pose.numbers(self.grown);
        self.now = [x, y, w, h, seen, round].map(Swing::at);
        let (wide, tall) = ((w / self.part.w).max(1e-5), (h / self.part.h).max(1e-5));
        unsafe {
            self.outer.SetOffsetX2(x - self.part.x * wide)?;
            self.outer.SetOffsetY2(y - self.part.y * tall)?;
            self.scale.SetScaleX2(wide)?;
            self.scale.SetScaleY2(tall)?;
            self.fade.SetOpacity2(seen)?;
            let (x, y) = (round / wide, round / tall);
            self.clip.SetTopLeftRadiusX2(x)?;
            self.clip.SetTopRightRadiusX2(x)?;
            self.clip.SetBottomLeftRadiusX2(x)?;
            self.clip.SetBottomRightRadiusX2(x)?;
            self.clip.SetTopLeftRadiusY2(y)?;
            self.clip.SetTopRightRadiusY2(y)?;
            self.clip.SetBottomLeftRadiusY2(y)?;
            self.clip.SetBottomRightRadiusY2(y)
        }
    }

    /// The seconds until it rests.
    pub fn long(&self) -> f32 {
        self.now.iter().map(Swing::long).fold(0.0, f32::max)
    }
}

impl Drop for Plate {
    fn drop(&mut self) {
        if let Some(id) = self.thumbnail {
            let _ = unsafe { DwmUnregisterThumbnail(id) };
        }
    }
}

/// Found by name, so the library is only loaded once somebody wants to see the overview.
unsafe fn device() -> Result<IDCompositionDesktopDevice> {
    type Create = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    let library = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let create = GetProcAddress(library, s!("DCompositionCreateDevice3")).ok_or_else(Error::from_thread)?;
    let create: Create = std::mem::transmute(create);
    let mut device = std::ptr::null_mut();
    create(std::ptr::null_mut(), &IDCompositionDesktopDevice::IID, &mut device).ok()?;
    Ok(Interface::from_raw(device))
}
