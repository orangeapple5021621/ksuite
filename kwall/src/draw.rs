//! The graphics card's side: draws the picture, and after that only the places that move.

use crate::ready::{Plane, Ready};
use std::f64::consts::TAU;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

const CELL: usize = 32;
/// Movement below this many pixels cannot be seen.
const VISIBLE: f32 = 0.06;
/// How far smaller screens use the smaller picture. All the way is smooth but soft.
const SHARP: f32 = 0.5;
/// Pictures the screen takes turns with. All of them need the still parts once.
const TURNS: u32 = 2;

/// Everything about one moment that is the same for all screens.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Moment {
    cycles: [f32; 4],
    turn: [f32; 2],
    swing: f32,
    stream: f32,
    noise_scale: f32,
    _unused: [f32; 3],
}

pub struct Painter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    moment: ID3D11Buffer,
}

/// One screen's picture.
pub struct Surface {
    chain: Option<IDXGISwapChain1>,
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    size: (u32, u32),
    screen: ID3D11Buffer,
    corners: ID3D11Buffer,
    count: u32,
    drawn: u32,
}

impl Surface {
    /// True until every picture the screen takes turns with has been drawn whole.
    pub fn is_new(&self) -> bool {
        self.drawn < TURNS
    }

    /// False for a picture in which nothing moves.
    pub fn moves(&self) -> bool {
        self.count > 6
    }
}

impl Painter {
    pub fn new(ready: &Ready) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // The card's driver would otherwise start a thread for every core.
        let flags = D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        unsafe {
            let levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
        }
        let (device, context) = (device.unwrap(), context.unwrap());
        let moment = buffer(&device, &[Moment::default()], D3D11_BIND_CONSTANT_BUFFER, D3D11_USAGE_DEFAULT)?;
        let painter = Self { device, context, moment };
        painter.set_up(ready)?;
        Ok(painter)
    }

    fn set_up(&self, ready: &Ready) -> Result<()> {
        let nothing = Plane { width: 1, height: 1, bytes: &[127, 127, 127, 255] };
        let (shake, flow) = (ready.shake(), ready.flow());
        let picture = ready.picture();
        let half = (picture.width / 2, ready.half());
        let views = [
            Some(self.texture(picture, Some(half), DXGI_FORMAT_B8G8R8X8_UNORM)?),
            Some(self.texture(shake.map_or(nothing, |s| s.mask), None, DXGI_FORMAT_R8G8_UNORM)?),
            Some(self.texture(flow.as_ref().map_or(nothing, |f| f.mask), None, DXGI_FORMAT_R8G8_UNORM)?),
            Some(self.texture(flow.as_ref().map_or(nothing, |f| f.noise), None, DXGI_FORMAT_R8G8B8A8_UNORM)?),
        ];
        let sampler = |edge| -> Result<Option<ID3D11SamplerState>> {
            let mut made = None;
            let how = D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: edge, AddressV: edge, AddressW: edge, MaxLOD: f32::MAX, ..Default::default() };
            unsafe { self.device.CreateSamplerState(&how, Some(&mut made))? };
            Ok(made)
        };
        let samplers = [sampler(D3D11_TEXTURE_ADDRESS_CLAMP)?, sampler(D3D11_TEXTURE_ADDRESS_WRAP)?];
        let place = include_bytes!(concat!(env!("OUT_DIR"), "/place.cso"));
        let colour = include_bytes!(concat!(env!("OUT_DIR"), "/colour.cso"));
        let (mut layout, mut placing, mut colouring) = (None, None, None);
        let corner = D3D11_INPUT_ELEMENT_DESC { SemanticName: windows::core::s!("POSITION"), Format: DXGI_FORMAT_R32G32_FLOAT, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, ..Default::default() };
        unsafe {
            self.device.CreateInputLayout(&[corner], place, Some(&mut layout))?;
            self.device.CreateVertexShader(place, None, Some(&mut placing))?;
            self.device.CreatePixelShader(colour, None, Some(&mut colouring))?;
            self.context.IASetInputLayout(layout.as_ref());
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(placing.as_ref(), None);
            self.context.PSSetShader(colouring.as_ref(), None);
            self.context.PSSetShaderResources(0, Some(&views));
            self.context.PSSetSamplers(0, Some(&samplers));
            // Games come first.
            let _ = self.device.cast::<IDXGIDevice>()?.SetGPUThreadPriority(-7);
        }
        Ok(())
    }

    fn texture(&self, plane: Plane, half: Option<(usize, &[u8])>, format: DXGI_FORMAT) -> Result<ID3D11ShaderResourceView> {
        let what = D3D11_TEXTURE2D_DESC {
            Width: plane.width as u32,
            Height: plane.height as u32,
            MipLevels: 1 + half.is_some() as u32,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let each = if format == DXGI_FORMAT_R8G8_UNORM { 2 } else { 4 };
        let data = |width: usize, bytes: &[u8]| D3D11_SUBRESOURCE_DATA { pSysMem: bytes.as_ptr().cast(), SysMemPitch: (width * each) as u32, SysMemSlicePitch: 0 };
        let levels: Vec<_> = [Some(data(plane.width, plane.bytes)), half.map(|(width, bytes)| data(width, bytes))].into_iter().flatten().collect();
        let (mut made, mut view) = (None, None);
        unsafe {
            self.device.CreateTexture2D(&what, Some(levels.as_ptr()), Some(&mut made))?;
            self.device.CreateShaderResourceView(&made.unwrap(), None, Some(&mut view))?;
        }
        Ok(view.unwrap())
    }

    /// A picture for the whole of `window`.
    pub fn window(&self, ready: &Ready, window: HWND, size: (u32, u32)) -> Result<Surface> {
        let what = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: TURNS,
            // Keeps what was drawn before, so still parts are drawn only once. Behind the real desktop
            // the older kind costs the processor nearly three times as much.
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        unsafe {
            let device: IDXGIDevice1 = self.device.cast()?;
            let _ = device.SetMaximumFrameLatency(1);
            let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForHwnd(&self.device, window, &what, None, None)?;
            let texture = chain.GetBuffer(0)?;
            self.surface(ready, texture, Some(chain), size)
        }
    }

    /// A picture that is never shown.
    pub fn hidden(&self, ready: &Ready, size: (u32, u32)) -> Result<Surface> {
        let what = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&what, None, Some(&mut texture))? };
        self.surface(ready, texture.unwrap(), None, size)
    }

    fn surface(&self, ready: &Ready, texture: ID3D11Texture2D, chain: Option<IDXGISwapChain1>, size: (u32, u32)) -> Result<Surface> {
        let mut target = None;
        unsafe { self.device.CreateRenderTargetView(&texture, None, Some(&mut target))? };
        let shown = Shown::on(ready, size);
        let everything = strip(0.0, 0.0, 1.0, 1.0);
        let corners: Vec<[f32; 2]> = everything.into_iter().chain(moving_places(ready, &shown, size)).collect();
        let screen = [shown.scale[0], shown.scale[1], shown.corner[0], shown.corner[1], shown.detail, 0.0, 0.0, 0.0];
        Ok(Surface {
            chain,
            texture,
            target: target.unwrap(),
            size,
            screen: buffer(&self.device, &screen, D3D11_BIND_CONSTANT_BUFFER, D3D11_USAGE_IMMUTABLE)?,
            count: corners.len() as u32,
            corners: buffer(&self.device, &corners, D3D11_BIND_VERTEX_BUFFER, D3D11_USAGE_IMMUTABLE)?,
            drawn: 0,
        })
    }

    /// Sets how far everything has moved `seconds` after the start.
    pub fn set_time(&self, ready: &Ready, seconds: f64) {
        let moment = moment(ready, seconds);
        unsafe { self.context.UpdateSubresource(&self.moment, 0, None, (&raw const moment).cast(), 0, 0) };
    }

    /// Draws the moment that was set last, and shows it if the surface belongs to a window.
    pub fn draw(&self, surface: &mut Surface) -> Result<()> {
        let view = D3D11_VIEWPORT { Width: surface.size.0 as f32, Height: surface.size.1 as f32, MaxDepth: 1.0, ..Default::default() };
        let (from, count) = if surface.is_new() { (0, 6) } else { (6, surface.count - 6) };
        unsafe {
            let c = &self.context;
            c.OMSetRenderTargets(Some(&[Some(surface.target.clone())]), None);
            c.RSSetViewports(Some(&[view]));
            c.IASetVertexBuffers(0, 1, Some(&Some(surface.corners.clone())), Some(&8), Some(&0));
            c.VSSetConstantBuffers(0, Some(&[Some(surface.screen.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(surface.screen.clone()), Some(self.moment.clone())]));
            c.Draw(count, from);
            if let Some(chain) = &surface.chain {
                chain.Present(0, DXGI_PRESENT(0)).ok()?;
            }
        }
        surface.drawn = surface.drawn.saturating_add(1);
        Ok(())
    }

    /// Reads a hidden surface back, one number per pixel.
    pub fn read(&self, surface: &Surface) -> Result<Vec<u32>> {
        let mut what = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            surface.texture.GetDesc(&mut what);
            (what.Usage, what.BindFlags, what.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            let mut copy = None;
            self.device.CreateTexture2D(&what, None, Some(&mut copy))?;
            let copy = copy.unwrap();
            self.context.CopyResource(&copy, &surface.texture);
            let mut seen = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut seen))?;
            let lines = (0..surface.size.1 as usize).map(|y| {
                std::slice::from_raw_parts(seen.pData.cast::<u8>().add(y * seen.RowPitch as usize).cast::<u32>(), surface.size.0 as usize)
            });
            let pixels = lines.flatten().copied().collect();
            self.context.Unmap(&copy, 0);
            Ok(pixels)
        }
    }
}

fn buffer<T>(device: &ID3D11Device, content: &[T], bind: D3D11_BIND_FLAG, usage: D3D11_USAGE) -> Result<ID3D11Buffer> {
    let what = D3D11_BUFFER_DESC { ByteWidth: size_of_val(content) as u32, Usage: usage, BindFlags: bind.0 as u32, ..Default::default() };
    let data = D3D11_SUBRESOURCE_DATA { pSysMem: content.as_ptr().cast(), ..Default::default() };
    let mut made = None;
    unsafe { device.CreateBuffer(&what, Some(&data), Some(&mut made))? };
    Ok(made.unwrap())
}

/// The part of the picture a screen shows: as much as fills it, from the middle.
struct Shown {
    scale: [f32; 2],
    corner: [f32; 2],
    detail: f32,
}

impl Shown {
    fn on(ready: &Ready, size: (u32, u32)) -> Self {
        let picture = ready.picture();
        let picture = [picture.width as f32, picture.height as f32];
        let size = [size.0 as f32, size.1 as f32];
        let zoom = (size[0] / picture[0]).max(size[1] / picture[1]);
        let scale = [0, 1].map(|i| (size[i] / (picture[i] * zoom)).min(1.0));
        Self { scale, corner: scale.map(|part| (1.0 - part) / 2.0), detail: (1.0 / zoom).log2().clamp(0.0, 1.0) * SHARP }
    }
}

fn moment(ready: &Ready, seconds: f64) -> Moment {
    let mut moment = Moment::default();
    if let Some(shake) = ready.shake() {
        let angle = (seconds * shake.speed as f64).rem_euclid(TAU) as f32;
        let level = angle.sin() * 0.498 + 0.5;
        let eased = if angle.cos() >= 0.0 { level.powf(shake.friction[1]) } else { 1.0 - (1.0 - level).powf(shake.friction[0]) };
        let [low, high] = shake.bounds;
        moment.swing = (((eased - low) / (high - low)).clamp(0.0, 1.0) * 2.0 - 1.0) * shake.strength * shake.strength;
    }
    if let Some(flow) = ready.flow() {
        let cycle = |later: f64| (seconds * flow.speed as f64 + later).rem_euclid(1.0) as f32;
        let cycles = [cycle(0.0), cycle(0.5), cycle(0.25), cycle(0.75)];
        moment.cycles = cycles.map(|cycle| cycle - 0.5);
        moment.turn = [cycles[0], cycles[2]].map(|cycle| {
            let t = ((2.0 * (cycle - 0.5).abs() - (0.5 - flow.feather)) / (2.0 * flow.feather)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });
        moment.stream = flow.strength * 0.1;
        moment.noise_scale = flow.noise_scale;
    }
    moment
}

/// Two triangles over a part of the screen, from 0 to 1.
fn strip(left: f32, top: f32, right: f32, bottom: f32) -> [[f32; 2]; 6] {
    [[left, top], [right, top], [left, bottom], [left, bottom], [right, top], [right, bottom]]
}

/// Triangles over every place where something moves enough to be seen.
fn moving_places(ready: &Ready, shown: &Shown, size: (u32, u32)) -> Vec<[f32; 2]> {
    let width = size.0 as f32 / shown.scale[0];
    let shake = ready.shake().map(|shake| (shake.mask, shake.strength * shake.strength * width));
    let flow = ready.flow().map(|flow| (flow.mask, flow.strength * 0.1 * 0.5 * width));
    let moves = |area: [f32; 4]| {
        [&shake, &flow].into_iter().flatten().any(|(mask, reach)| strongest(mask, shown, area) as f32 / 127.0 * reach > VISIBLE)
    };
    let side = |count: usize, length: u32| (count * CELL) as f32 / length as f32;
    let (across, down) = ((size.0 as usize).div_ceil(CELL), (size.1 as usize).div_ceil(CELL));
    let mut corners = Vec::new();
    for y in 0..down {
        let (top, bottom) = (side(y, size.1), side(y + 1, size.1).min(1.0));
        let mut open = None;
        for x in 0..=across {
            let left = side(x, size.0).min(1.0);
            let moving = x < across && moves([left, top, side(x + 1, size.0).min(1.0), bottom]);
            match (open, moving) {
                (None, true) => open = Some(left),
                (Some(start), false) => {
                    corners.extend(strip(start, top, left, bottom));
                    open = None;
                }
                _ => {}
            }
        }
    }
    corners
}

/// The largest value of a mask, 0 to 128, within a part of the screen.
fn strongest(mask: &Plane, shown: &Shown, [left, top, right, bottom]: [f32; 4]) -> u8 {
    let range = |low: f32, high: f32, axis: usize, length: usize| {
        let at = |part: f32| (part * shown.scale[axis] + shown.corner[axis]) * length as f32;
        // One more on each side, because neighbours blend.
        (at(low) as usize).saturating_sub(1)..(at(high) as usize + 2).min(length)
    };
    let columns = range(left, right, 0, mask.width);
    let lines = range(top, bottom, 1, mask.height);
    lines.flat_map(|y| &mask.bytes[(y * mask.width + columns.start) * 2..(y * mask.width + columns.end) * 2]).map(|value| value.abs_diff(127)).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ready;
    use std::path::{Path, PathBuf};

    /// A wallpaper made for the test: grey, and only its middle moves.
    fn sample(name: &str, strongest: u8) -> (PathBuf, Ready) {
        let path = std::env::temp_dir().join(format!("kwall test {name} {}", std::process::id()));
        std::fs::write(path.with_extension("pkg"), crate::scene::tests::package(256, 144, strongest)).unwrap();
        ready::prepare(&path.with_extension("pkg"), &path, 256, 144).unwrap();
        let ready = Ready::open(&path).unwrap();
        (path, ready)
    }

    fn clean(path: PathBuf, ready: Ready) {
        drop(ready);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("pkg"));
    }

    #[test]
    fn only_moving_places_are_drawn_again() {
        let (path, ready) = sample("places", 127);
        let size = (1280, 720);
        let places = moving_places(&ready, &Shown::on(&ready, size), size);
        assert!(!places.is_empty() && places.len() % 6 == 0);
        // The mask moves from 3/8 to 5/8; the cells around it may join in.
        assert!(places.iter().flatten().all(|at| (0.3..=0.7).contains(at)), "{places:?}");
        clean(path, ready);
        let (path, ready) = sample("still", 0);
        assert!(moving_places(&ready, &Shown::on(&ready, size), size).is_empty());
        clean(path, ready);
    }

    #[test]
    fn drawing_only_the_moving_places_gives_the_whole_picture() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let (path, ready) = sample("partial", 127);
        let painter = Painter::new(&ready).unwrap();
        let (mut whole, mut partly) = (painter.hidden(&ready, (1280, 720)).unwrap(), painter.hidden(&ready, (1280, 720)).unwrap());
        for step in 0..6 {
            painter.set_time(&ready, step as f64 * 0.7);
            painter.draw(&mut partly).unwrap();
            whole.drawn = 0;
            painter.draw(&mut whole).unwrap();
        }
        assert!(!partly.is_new());
        let (whole, partly) = (painter.read(&whole).unwrap(), painter.read(&partly).unwrap());
        let worst = whole.iter().zip(&partly).flat_map(|(a, b)| a.to_le_bytes().into_iter().zip(b.to_le_bytes())).map(|(a, b)| a.abs_diff(b)).max();
        assert!(worst.unwrap() <= 1, "off by {worst:?}");
        clean(path, ready);
    }

    #[test]
    fn movement_goes_on_smoothly_for_days() {
        let (path, ready) = sample("days", 127);
        for start in [0.0, 1000.0, 30.0 * 86400.0] {
            let steps: Vec<Moment> = (0..400).map(|i| moment(&ready, start + i as f64 / 60.0)).collect();
            for pair in steps.windows(2) {
                assert!((pair[0].swing - pair[1].swing).abs() < 0.0006, "the swing jumps");
                assert!(pair[1].turn.iter().all(|t| (0.0..=1.0).contains(t)));
                for i in 0..4 {
                    // A stream may only start over while the other one of its pair is seen.
                    let hidden = if i % 2 == 0 { 1.0 - pair[0].turn[i / 2] } else { pair[0].turn[i / 2] };
                    let jumps = (pair[0].cycles[i] - pair[1].cycles[i]).abs() > 0.1;
                    assert!(!jumps || hidden < 0.02, "stream {i} jumps while it can be seen");
                }
            }
        }
        clean(path, ready);
    }

    /// `cargo test --release -p kwall cost -- --ignored --nocapture --test-threads=1`, with KWALL set to a package.
    #[test]
    #[ignore = "measures"]
    fn frame_cost() {
        let package = std::env::var("KWALL").expect("KWALL has to name a package");
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let path = std::env::temp_dir().join("kwall cost");
        let time = |what: &str, then: std::time::Instant| println!("{what}: {:.2} ms", then.elapsed().as_secs_f64() * 1e3);
        let then = std::time::Instant::now();
        ready::prepare(Path::new(&package), &path, 2560, 1440).unwrap();
        time("unpacking once", then);
        let then = std::time::Instant::now();
        let ready = Ready::open(&path).unwrap();
        let painter = Painter::new(&ready).unwrap();
        time("starting the graphics card", then);
        for size in [(2560, 1440), (1920, 1080)] {
            let then = std::time::Instant::now();
            let mut surface = painter.hidden(&ready, size).unwrap();
            time("finding the moving places", then);
            let places = moving_places(&ready, &Shown::on(&ready, size), size);
            let share: f32 = places.chunks(6).map(|t| (t[5][0] - t[0][0]) * (t[5][1] - t[0][1])).sum();
            println!("{size:?}: {:.0} % moves, in {} strips", share * 100.0, places.len() / 6);
            for whole in [true, false] {
                let (gpu, cpu) = painter.measure(&ready, &mut surface, whole);
                println!("  {}: graphics card {gpu:.3} ms, processor {cpu:.3} ms", if whole { "everything" } else { "moving places" });
            }
        }
        drop((painter, ready));
        let _ = std::fs::remove_file(path);
    }

    impl Painter {
        /// The middle time of a frame on the graphics card and on the processor.
        fn measure(&self, ready: &Ready, surface: &mut Surface, whole: bool) -> (f64, f64) {
            let query = |kind| {
                let mut made = None;
                unsafe { self.device.CreateQuery(&D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, Some(&mut made)).unwrap() };
                made.unwrap()
            };
            let (span, start, end) = (query(D3D11_QUERY_TIMESTAMP_DISJOINT), query(D3D11_QUERY_TIMESTAMP), query(D3D11_QUERY_TIMESTAMP));
            let (mut gpu, mut cpu) = (Vec::new(), Vec::new());
            for i in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(66));
                unsafe {
                    self.context.Begin(&span);
                    self.context.End(&start);
                    let then = std::time::Instant::now();
                    self.set_time(ready, i as f64 / 15.0);
                    surface.drawn = if whole { 0 } else { TURNS };
                    self.draw(surface).unwrap();
                    self.context.Flush();
                    cpu.push(then.elapsed().as_secs_f64() * 1e3);
                    self.context.End(&end);
                    self.context.End(&span);
                    let read = |query: &ID3D11Query, into: *mut core::ffi::c_void, size: u32| {
                        while self.context.GetData(query, Some(into), size, 0).is_err() || (size == 8 && *into.cast::<u64>() == 0) {
                            std::thread::yield_now();
                        }
                    };
                    let (mut rate, mut a, mut b) = (D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default(), 0u64, 0u64);
                    read(&start, (&raw mut a).cast(), 8);
                    read(&end, (&raw mut b).cast(), 8);
                    while rate.Frequency == 0 {
                        let _ = self.context.GetData(&span, Some((&raw mut rate).cast()), size_of_val(&rate) as u32, 0);
                    }
                    gpu.push((b - a) as f64 / rate.Frequency as f64 * 1e3);
                }
            }
            let middle = |mut all: Vec<f64>| {
                all.sort_by(f64::total_cmp);
                all[all.len() / 2]
            };
            (middle(gpu), middle(cpu))
        }
    }
}
