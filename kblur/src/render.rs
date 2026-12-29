//! GPU side: a click-through DirectComposition surface covering every monitor.

use crate::cursor::Sprite;
use crate::trail::{Stamp, MAX_STAMPS};
use windows::core::{Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// Shaders are compiled by build.rs, so the app never loads the shader compiler.
macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
    };
}

const ONE_SAMPLE: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };

#[repr(C)]
struct Frame {
    viewport: [f32; 2],
    sprite: [f32; 2],
    origin: [f32; 2],
    strength: f32,
    pad: f32,
}

struct Cursor {
    view: ID3D11ShaderResourceView,
    size: [f32; 2],
    hotspot: (f32, f32),
}

/// Where stamps are added up. Grows to the largest trail seen, not the whole desktop.
struct Sum {
    target: ID3D11RenderTargetView,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
}

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swapchain: IDXGISwapChain2,
    pub frame_ready: HANDLE,
    _composition: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
    back_buffer: Option<ID3D11RenderTargetView>,
    sum: Option<Sum>,
    stamp_buffer: ID3D11Buffer,
    stamp_view: Option<ID3D11ShaderResourceView>,
    frame_buffer: ID3D11Buffer,
    stamp_vs: Option<ID3D11VertexShader>,
    stamp_ps: Option<ID3D11PixelShader>,
    resolve_vs: Option<ID3D11VertexShader>,
    resolve_ps: Option<ID3D11PixelShader>,
    origin: (i32, i32),
    size: (u32, u32),
    cursor: Option<Cursor>,
    previous: Option<RECT>,
    first: bool,
}

impl Renderer {
    /// `bounds` is the virtual desktop; `window` must already cover it.
    pub fn new(window: HWND, bounds: RECT) -> Result<Self> {
        let size = ((bounds.right - bounds.left) as u32, (bounds.bottom - bounds.top) as u32);
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_SINGLETHREADED
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context) = (device.unwrap(), context.unwrap());
            let dxgi: IDXGIDevice1 = device.cast()?;
            let _ = dxgi.SetGPUThreadPriority(7);

            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let swapchain_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: ONE_SAMPLE,
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let swapchain: IDXGISwapChain2 =
                factory.CreateSwapChainForComposition(&dxgi, &swapchain_desc, None)?.cast()?;
            swapchain.SetMaximumFrameLatency(1)?;

            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(window, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swapchain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            let mut back_buffer = None;
            let texture: ID3D11Texture2D = swapchain.GetBuffer(0)?;
            device.CreateRenderTargetView(&texture, None, Some(&mut back_buffer))?;

            let stamp_size = size_of::<Stamp>();
            let stamp_buffer =
                dynamic_buffer(&device, MAX_STAMPS * stamp_size, D3D11_BIND_SHADER_RESOURCE, stamp_size)?;
            let frame_buffer = dynamic_buffer(&device, size_of::<Frame>(), D3D11_BIND_CONSTANT_BUFFER, 0)?;
            let mut stamp_view = None;
            device.CreateShaderResourceView(&stamp_buffer, None, Some(&mut stamp_view))?;

            let (mut stamp_vs, mut stamp_ps, mut resolve_vs, mut resolve_ps) = (None, None, None, None);
            device.CreateVertexShader(shader!("stamp_vs"), None, Some(&mut stamp_vs))?;
            device.CreatePixelShader(shader!("stamp_ps"), None, Some(&mut stamp_ps))?;
            device.CreateVertexShader(shader!("resolve_vs"), None, Some(&mut resolve_vs))?;
            device.CreatePixelShader(shader!("resolve_ps"), None, Some(&mut resolve_ps))?;

            bind_fixed_state(&device, &context, &frame_buffer)?;

            Ok(Self {
                frame_ready: swapchain.GetFrameLatencyWaitableObject(),
                device,
                context,
                swapchain,
                _composition: (composition, target, visual),
                back_buffer,
                sum: None,
                stamp_buffer,
                stamp_view,
                frame_buffer,
                stamp_vs,
                stamp_ps,
                resolve_vs,
                resolve_ps,
                origin: (bounds.left, bounds.top),
                size,
                cursor: None,
                previous: None,
                first: true,
            })
        }
    }

    pub fn set_cursor(&mut self, sprite: &Sprite) -> Result<()> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: sprite.width,
            Height: sprite.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: ONE_SAMPLE,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: sprite.pixels.as_ptr() as *const _,
            SysMemPitch: sprite.width * 4,
            SysMemSlicePitch: 0,
        };
        let (mut texture, mut view) = (None, None);
        unsafe {
            self.device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
            self.device.CreateShaderResourceView(&texture.unwrap(), None, Some(&mut view))?;
        }
        self.cursor = Some(Cursor {
            view: view.unwrap(),
            size: [sprite.width as f32, sprite.height as f32],
            hotspot: sprite.hotspot,
        });
        Ok(())
    }

    /// Draws and presents one frame. No stamps means a cleared screen.
    /// Stamps arrive in desktop coordinates and are shifted in place.
    pub fn draw(&mut self, stamps: &mut [Stamp], strength: f32) -> Result<()> {
        let area = self.place(stamps);
        if let Some(area) = area {
            self.fit_sum(((area.right - area.left) as u32, (area.bottom - area.top) as u32))?;
        }
        unsafe {
            let c = &self.context;
            c.ClearRenderTargetView(self.back_buffer.as_ref().unwrap(), &[0.0; 4]);
            if let (Some(area), Some(cursor), Some(sum)) = (area, &self.cursor, &self.sum) {
                let frame = Frame {
                    viewport: [sum.size.0 as f32, sum.size.1 as f32],
                    sprite: cursor.size,
                    origin: [area.left as f32, area.top as f32],
                    strength,
                    pad: 0.0,
                };
                self.upload(&self.stamp_buffer, stamps)?;
                self.upload(&self.frame_buffer, &[frame])?;

                let whole_sum = RECT { left: 0, top: 0, right: sum.size.0 as i32, bottom: sum.size.1 as i32 };
                c.RSSetViewports(Some(&[viewport(sum.size)]));
                c.RSSetScissorRects(Some(&[whole_sum]));
                c.PSSetShaderResources(0, Some(&[None]));
                c.ClearRenderTargetView(&sum.target, &[0.0; 4]);
                c.OMSetRenderTargets(Some(&[Some(sum.target.clone())]), None);
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                c.VSSetShader(self.stamp_vs.as_ref(), None);
                c.VSSetShaderResources(0, Some(&[self.stamp_view.clone()]));
                c.PSSetShader(self.stamp_ps.as_ref(), None);
                c.PSSetShaderResources(0, Some(&[Some(cursor.view.clone())]));
                c.DrawInstanced(4, stamps.len() as u32, 0, 0);

                c.RSSetViewports(Some(&[viewport(self.size)]));
                c.RSSetScissorRects(Some(&[area]));
                c.OMSetRenderTargets(Some(&[self.back_buffer.clone()]), None);
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.VSSetShader(self.resolve_vs.as_ref(), None);
                c.PSSetShader(self.resolve_ps.as_ref(), None);
                c.PSSetShaderResources(0, Some(&[Some(sum.view.clone())]));
                c.Draw(3, 0);
            }

            // Only the changed area is recomposed by the desktop.
            let nothing = RECT { left: 0, top: 0, right: 1, bottom: 1 };
            let mut dirty = union(area, self.previous).unwrap_or(nothing);
            let mut parameters = DXGI_PRESENT_PARAMETERS::default();
            if !self.first {
                parameters.DirtyRectsCount = 1;
                parameters.pDirtyRects = &mut dirty;
            }
            self.swapchain.Present1(1, DXGI_PRESENT(0), &parameters).ok()?;
        }
        self.previous = area;
        self.first = false;
        Ok(())
    }

    fn fit_sum(&mut self, needed: (u32, u32)) -> Result<()> {
        let current = self.sum.as_ref().map_or((0, 0), |sum| sum.size);
        if needed.0 <= current.0 && needed.1 <= current.1 {
            return Ok(());
        }
        let grow = |needed: u32, current: u32| needed.max(current).next_multiple_of(256);
        let size = (grow(needed.0, current.0), grow(needed.1, current.1));
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: ONE_SAMPLE,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let (mut texture, mut target, mut view) = (None, None, None);
        unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.unwrap();
            self.device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
        }
        self.sum = Some(Sum { target: target.unwrap(), view: view.unwrap(), size });
        Ok(())
    }

    /// Makes stamps relative to the surface and returns the area they cover.
    fn place(&self, stamps: &mut [Stamp]) -> Option<RECT> {
        let cursor = self.cursor.as_ref()?;
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for s in stamps.iter_mut() {
            s.x -= cursor.hotspot.0 + self.origin.0 as f32;
            s.y -= cursor.hotspot.1 + self.origin.1 as f32;
            (left, top) = (left.min(s.x), top.min(s.y));
            (right, bottom) = (right.max(s.x + cursor.size[0]), bottom.max(s.y + cursor.size[1]));
        }
        let area = RECT {
            left: (left - 2.0).max(0.0) as i32,
            top: (top - 2.0).max(0.0) as i32,
            right: (right + 2.0).min(self.size.0 as f32) as i32,
            bottom: (bottom + 2.0).min(self.size.1 as f32) as i32,
        };
        (area.left < area.right && area.top < area.bottom).then_some(area)
    }

    unsafe fn upload<T>(&self, buffer: &ID3D11Buffer, data: &[T]) -> Result<()> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), mapped.pData as *mut T, data.len());
        self.context.Unmap(buffer, 0);
        Ok(())
    }

    /// Number of the last frame shown and the time it was shown, for `--demo`.
    pub fn last_shown(&self) -> Option<(u32, i64)> {
        let mut stats = DXGI_FRAME_STATISTICS::default();
        unsafe { self.swapchain.GetFrameStatistics(&mut stats) }.ok()?;
        Some((stats.PresentCount, stats.SyncQPCTime))
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.frame_ready);
            self.context.ClearState();
            // Without a flush the old surface stays allocated after a rebuild.
            self.context.Flush();
        }
    }
}

fn viewport(size: (u32, u32)) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }
}

/// State that never changes, bound once instead of every frame.
unsafe fn bind_fixed_state(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    frame_buffer: &ID3D11Buffer,
) -> Result<()> {
    let sampler_desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_BORDER,
        AddressV: D3D11_TEXTURE_ADDRESS_BORDER,
        AddressW: D3D11_TEXTURE_ADDRESS_BORDER,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        ..Default::default()
    };
    let mut sampler = None;
    device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;

    let mut blend_desc = D3D11_BLEND_DESC::default();
    blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_ONE,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_ONE,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut additive = None;
    device.CreateBlendState(&blend_desc, Some(&mut additive))?;

    let raster_desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: true.into(),
        ScissorEnable: true.into(),
        ..Default::default()
    };
    let mut raster = None;
    device.CreateRasterizerState(&raster_desc, Some(&mut raster))?;

    context.RSSetState(raster.as_ref());
    context.OMSetBlendState(additive.as_ref(), None, u32::MAX);
    context.PSSetSamplers(0, Some(&[sampler]));
    context.VSSetConstantBuffers(0, Some(&[Some(frame_buffer.clone())]));
    context.PSSetConstantBuffers(0, Some(&[Some(frame_buffer.clone())]));
    Ok(())
}

/// A `stride` above zero makes a structured buffer.
unsafe fn dynamic_buffer(
    device: &ID3D11Device,
    bytes: usize,
    bind: D3D11_BIND_FLAG,
    stride: usize,
) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: if stride > 0 { D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32 } else { 0 },
        StructureByteStride: stride as u32,
    };
    let mut buffer = None;
    device.CreateBuffer(&desc, None, Some(&mut buffer))?;
    Ok(buffer.unwrap())
}

fn union(a: Option<RECT>, b: Option<RECT>) -> Option<RECT> {
    match (a, b) {
        (Some(a), Some(b)) => Some(RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        }),
        (a, b) => a.or(b),
    }
}
