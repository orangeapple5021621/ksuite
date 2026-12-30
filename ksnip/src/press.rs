//! Presses pictures and sound into an MP4 with the encoder of the graphics card.

use crate::eye::{copy_part, read, staging};
use kit::sound::{Frame, RATE};
use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::path::Path;
use windows::core::{Interface, Result, GUID, HSTRING};
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Variant::VARIANT;

/// Media Foundation counts in tenths of a microsecond.
pub const SECOND: i64 = 10_000_000;
/// No encoder for this kind of film takes more.
const WIDEST: u32 = 4096;
const TALLEST: u32 = 2304;

pub struct Press {
    writer: IMFSinkWriter,
    video: u32,
    sound: Option<u32>,
    way: Way,
    crop: RECT,
    size: (u32, u32),
    /// Tells the encoder to begin anew, and when it last did.
    encoder: Option<ICodecAPI>,
    whole_at: Cell<i64>,
}

/// Every two seconds comes a picture that needs none before it: there a player can jump to and a film be cut.
const WHOLE: i64 = 2 * SECOND;

enum Way {
    /// Everything stays on the card, which cuts, shrinks and changes the colours in one go.
    Card { samples: IMFVideoSampleAllocatorEx, device: ID3D11VideoDevice, context: ID3D11VideoContext, about: ID3D11VideoProcessorEnumerator, processor: ID3D11VideoProcessor },
    Memory { context: ID3D11DeviceContext, copy: ID3D11Texture2D },
}

/// Even numbers that keep the shape and that an encoder takes.
pub fn film_size(w: u32, h: u32) -> (u32, u32) {
    let by = (WIDEST as f32 / w as f32).min(TALLEST as f32 / h as f32).min(1.0);
    let even = |long: u32| ((long as f32 * by) as u32 / 2 * 2).max(64);
    (even(w), even(h))
}

/// Bits a second: enough for sharp text, and no more.
fn bits(w: u32, h: u32, speed: u32) -> u32 {
    ((w as u64 * h as u64 * (speed as u64 + 30) * 7 / 100) as u32).clamp(1_500_000, 45_000_000)
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

pub unsafe fn film_kind(kind: &GUID, (w, h): (u32, u32), speed: u32) -> Result<IMFMediaType> {
    let about = MFCreateMediaType()?;
    about.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    about.SetGUID(&MF_MT_SUBTYPE, kind)?;
    about.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
    about.SetUINT64(&MF_MT_FRAME_RATE, pair(speed, 1))?;
    about.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
    about.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    Ok(about)
}

/// Turns pixels into what an encoder wants: the brightness of each, then two colours for every four. Windows
/// can do that too, but its rounding gives white a tint.
fn film_colours(px: &[u32], pitch: usize, w: usize, h: usize) -> Vec<u8> {
    const HALF: i32 = 1 << 15;
    let parts = |p: u32| [(p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32];
    let mut all = Vec::with_capacity(w * h * 3 / 2);
    for y in 0..h {
        all.extend(px[y * pitch..][..w].iter().map(|p| {
            let [r, g, b] = parts(*p);
            (16 + ((11966 * r + 40254 * g + 4064 * b + HALF) >> 16)) as u8
        }));
    }
    for y in (0..h).step_by(2) {
        let (upper, lower) = (&px[y * pitch..][..w], &px[(y + 1).min(h - 1) * pitch..][..w]);
        all.extend(upper.chunks_exact(2).zip(lower.chunks_exact(2)).flat_map(|(a, b)| {
            let [r, g, b] = [a[0], a[1], b[0], b[1]].map(parts).into_iter().fold([0; 3], |sum, p| [sum[0] + p[0], sum[1] + p[1], sum[2] + p[2]]);
            let colour = |sum: i32| (128 + ((sum + HALF * 4) >> 18)) as u8;
            [colour(28785 * b - 6596 * r - 22189 * g), colour(28785 * r - 26145 * g - 2640 * b)]
        }));
    }
    all
}

/// How the pictures lie in the finished film.
pub unsafe fn pressed_kind(size: (u32, u32), speed: u32) -> Result<IMFMediaType> {
    let about = film_kind(&MFVideoFormat_H264, size, speed)?;
    about.SetUINT32(&MF_MT_AVG_BITRATE, bits(size.0, size.1, speed))?;
    about.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
    usual_colours(&about)?;
    Ok(about)
}

/// Says that colours are written like those of every other film today.
unsafe fn usual_colours(about: &IMFMediaType) -> Result<()> {
    about.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    about.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    about.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    about.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
}

unsafe fn sound_kind(kind: &GUID, bytes: u32) -> Result<IMFMediaType> {
    let about = MFCreateMediaType()?;
    about.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    about.SetGUID(&MF_MT_SUBTYPE, kind)?;
    about.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    about.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
    about.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    about.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
    if *kind == MFAudioFormat_PCM {
        about.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
    }
    Ok(about)
}

impl Press {
    /// Takes the part `crop` of what `device` shows. Uses the processor where the card can't do it.
    pub fn new(path: &Path, device: &ID3D11Device, crop: RECT, speed: u32, has_sound: bool) -> Result<Self> {
        unsafe { Self::on_card(path, device, crop, speed, has_sound) }.or_else(|_| unsafe { Self::in_memory(path, device, crop, speed, has_sound) })
    }

    unsafe fn on_card(path: &Path, device: &ID3D11Device, crop: RECT, speed: u32, has_sound: bool) -> Result<Self> {
        let size = film_size((crop.right - crop.left) as u32, (crop.bottom - crop.top) as u32);
        let (mut token, mut manager) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager: IMFDXGIDeviceManager = manager.ok_or(E_FAIL)?;
        manager.ResetDevice(device, token)?;

        let films: ID3D11VideoDevice = device.cast()?;
        let rate = DXGI_RATIONAL { Numerator: speed, Denominator: 1 };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: (crop.right - crop.left) as u32,
            InputHeight: (crop.bottom - crop.top) as u32,
            OutputFrameRate: rate,
            OutputWidth: size.0,
            OutputHeight: size.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let about = films.CreateVideoProcessorEnumerator(&content)?;
        let processor = films.CreateVideoProcessor(&about, 0)?;
        let context: ID3D11VideoContext = device.GetImmediateContext()?.cast()?;
        // Bits: 2 is the matrix of BT.709, 4 and 5 the range of the brightness.
        context.VideoProcessorSetStreamColorSpace(&processor, 0, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 });
        context.VideoProcessorSetOutputColorSpace(&processor, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 | 1 << 4 });
        context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&crop));
        context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);

        let given = film_kind(&MFVideoFormat_NV12, size, speed)?;
        usual_colours(&given)?;
        let mut samples = std::ptr::null_mut();
        MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut samples)?;
        let samples = IMFVideoSampleAllocatorEx::from_raw(samples);
        samples.SetDirectXManager(&manager)?;
        let wanted = attributes(2)?;
        wanted.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32)?;
        wanted.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
        samples.InitializeSampleAllocatorEx(8, 24, &wanted, &given)?;

        let ways = attributes(4)?;
        ways.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
        ways.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        ways.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let way = Way::Card { samples, device: films, context, about, processor };
        Self::begin(path, &ways, &given, way, crop, size, speed, has_sound)
    }

    unsafe fn in_memory(path: &Path, device: &ID3D11Device, mut crop: RECT, speed: u32, has_sound: bool) -> Result<Self> {
        // Nothing shrinks it here, so what is too large or odd is left out at the edges.
        crop.right = crop.left + ((crop.right - crop.left) / 2 * 2).min(WIDEST as i32);
        crop.bottom = crop.top + ((crop.bottom - crop.top) / 2 * 2).min(TALLEST as i32);
        let size = ((crop.right - crop.left) as u32, (crop.bottom - crop.top) as u32);
        let given = film_kind(&MFVideoFormat_NV12, size, speed)?;
        usual_colours(&given)?;
        let ways = attributes(2)?;
        ways.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        ways.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let way = Way::Memory { context: device.GetImmediateContext()?, copy: staging(device, size.0, size.1)? };
        Self::begin(path, &ways, &given, way, crop, size, speed, has_sound)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn begin(path: &Path, ways: &IMFAttributes, given: &IMFMediaType, way: Way, crop: RECT, size: (u32, u32), speed: u32, has_sound: bool) -> Result<Self> {
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, ways)?;
        let video = writer.AddStream(&pressed_kind(size, speed)?)?;
        let orders = attributes(1)?;
        orders.SetUINT32(&CODECAPI_AVEncMPVGOPSize, speed * 2)?;
        writer.SetInputMediaType(video, given, &orders).or_else(|_| writer.SetInputMediaType(video, given, None))?;
        let sound = if has_sound {
            const BYTES: u32 = 24_000;
            let sound = writer.AddStream(&sound_kind(&MFAudioFormat_AAC, BYTES)?)?;
            writer.SetInputMediaType(sound, &sound_kind(&MFAudioFormat_PCM, RATE * 4)?, None)?;
            Some(sound)
        } else {
            None
        };
        writer.BeginWriting()?;
        let mut encoder = std::ptr::null_mut();
        let encoder = writer.GetServiceForStream(video, &GUID::zeroed(), &ICodecAPI::IID, &mut encoder).ok().map(|_| ICodecAPI::from_raw(encoder));
        Ok(Self { writer, video, sound, way, crop, size, encoder, whole_at: Cell::new(0) })
    }

    /// Adds a picture that is seen from `at` for so long.
    pub fn picture(&self, texture: &ID3D11Texture2D, at: i64, long: i64) -> Result<()> {
        unsafe {
            let sample = match &self.way {
                Way::Card { samples, .. } => {
                    // All in use: the encoder is behind, and leaving one out is better than waiting.
                    let Ok(sample) = samples.AllocateSample() else { return Ok(()) };
                    self.convert(texture, &sample)?;
                    sample
                }
                Way::Memory { context, copy } => {
                    copy_part(context, texture, copy, self.crop);
                    let (w, h) = (self.size.0 as usize, self.size.1 as usize);
                    packed(&read(context, copy, |px, pitch| film_colours(px, pitch, w, h))?)?
                }
            };
            self.write(&sample, at, long)
        }
    }

    unsafe fn write(&self, sample: &IMFSample, at: i64, long: i64) -> Result<()> {
        if let Some(encoder) = self.encoder.as_ref().filter(|_| at - self.whole_at.get() >= WHOLE) {
            // Counting pictures is not enough: few come while nothing moves.
            let _ = encoder.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            self.whole_at.set(at);
        }
        sample.SetSampleTime(at)?;
        sample.SetSampleDuration(long)?;
        self.writer.WriteSample(self.video, sample)
    }

    unsafe fn convert(&self, texture: &ID3D11Texture2D, sample: &IMFSample) -> Result<()> {
        let Way::Card { device, context, about, processor, .. } = &self.way else { return Err(E_FAIL.into()) };
        let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
        let mut to = std::ptr::null_mut();
        buffer.GetResource(&ID3D11Texture2D::IID, &mut to)?;
        let to = ID3D11Texture2D::from_raw(to);
        let layer = buffer.GetSubresourceIndex()?;
        let (mut from_view, mut to_view) = (None, None);
        let from_about = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
        device.CreateVideoProcessorInputView(texture, about, &from_about, Some(&mut from_view))?;
        let to_about = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: if layer == 0 { D3D11_VPOV_DIMENSION_TEXTURE2D } else { D3D11_VPOV_DIMENSION_TEXTURE2DARRAY },
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: layer, ArraySize: 1 } },
        };
        device.CreateVideoProcessorOutputView(&to, about, &to_about, Some(&mut to_view))?;
        let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(from_view), ..Default::default() }];
        let done = context.VideoProcessorBlt(processor, to_view.as_ref(), 0, &streams);
        ManuallyDrop::drop(&mut streams[0].pInputSurface);
        done?;
        let buffer: IMFMediaBuffer = buffer.cast()?;
        buffer.SetCurrentLength(buffer.GetMaxLength()?)
    }

    /// Adds the sound from `at` on.
    pub fn sound(&self, frames: &[Frame], at: i64) -> Result<()> {
        let Some(stream) = self.sound.filter(|_| !frames.is_empty()) else { return Ok(()) };
        unsafe {
            let sample = packed(&crate::mix::small(frames))?;
            sample.SetSampleTime(at)?;
            sample.SetSampleDuration(frames.len() as i64 * SECOND / RATE as i64)?;
            self.writer.WriteSample(stream, &sample)
        }
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }

    /// A film of plain pictures that get bluer by the second.
    #[cfg(test)]
    pub fn sample(path: &Path, (w, h): (i32, i32), speed: u32, seconds: f32) -> Result<()> {
        let device = crate::eye::device()?.0;
        let press = unsafe { Self::in_memory(path, &device, RECT { left: 0, top: 0, right: w, bottom: h }, speed, true)? };
        let step = SECOND / speed as i64;
        for i in 0..(seconds * speed as f32) as i64 {
            let blue = (i * step / SECOND * 40) as u8;
            let px = vec![0xFF80_2000 | blue as u32; (w * h) as usize];
            unsafe {
                let sample = packed(&film_colours(&px, w as usize, w as usize, h as usize))?;
                press.write(&sample, i * step, step)?;
            }
            press.sound(&vec![[0.1; 2]; (RATE / speed) as usize], i * step)?;
        }
        press.finish()
    }
}

pub unsafe fn attributes(count: u32) -> Result<IMFAttributes> {
    let mut made = None;
    MFCreateAttributes(&mut made, count)?;
    made.ok_or_else(|| E_FAIL.into())
}

pub unsafe fn packed(bytes: &[u8]) -> Result<IMFSample> {
    let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
    let mut to = std::ptr::null_mut();
    buffer.Lock(&mut to, None, None)?;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
    buffer.Unlock()?;
    buffer.SetCurrentLength(bytes.len() as u32)?;
    let sample = MFCreateSample()?;
    sample.AddBuffer(&buffer)?;
    Ok(sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_stays_grey() {
        for (p, wanted) in [(0xFFF9_F9F9, [230, 128, 128]), (0xFFFF_FFFF, [235, 128, 128]), (0xFF00_0000, [16, 128, 128]), (0xFFFF_0000, [63, 102, 240]), (0xFF00_00FF, [32, 240, 118])] {
            let film = film_colours(&[p; 6 * 4], 6, 4, 4);
            assert_eq!((film.len(), [film[0], film[16], film[17]]), (24, wanted), "{p:x}");
        }
    }

    /// Looks at what comes out of both ways to press a film, on the card of this PC too.
    #[test]
    fn colours_come_back_as_they_were() {
        const COLOURS: [u32; 5] = [0xFFF9_F9F9, 0xFFFF_7A1A, 0xFF20_2124, 0xFF0A_84FF, 0xFFFF_FFFF];
        let folder = std::env::temp_dir().join(format!("ksnip colours {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        crate::clip::with_films(|| unsafe {
            let device = crate::eye::device()?.0;
            let area = RECT { left: 10, top: 6, right: 650, bottom: 366 };
            let (w, h) = (800, 480);
            let px: Vec<u32> = (0..w * h).map(|i| COLOURS[(i / w / 48) % COLOURS.len()]).collect();
            let about = D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                ..Default::default()
            };
            let start = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: w as u32 * 4, SysMemSlicePitch: 0 };
            let mut texture = None;
            device.CreateTexture2D(&about, Some(&start), Some(&mut texture))?;
            let texture = texture.unwrap();
            for (name, press) in [
                ("memory", Press::in_memory(&folder.join("memory.mp4"), &device, area, 30, false)),
                ("card", Press::on_card(&folder.join("card.mp4"), &device, area, 30, false)),
            ] {
                let Ok(press) = press else {
                    println!("{name}: not possible on this PC");
                    continue;
                };
                for i in 0..30 {
                    press.picture(&texture, i * SECOND / 30, SECOND / 30)?;
                }
                press.finish()?;
                let clip = crate::clip::Clip::open(&folder.join(name).with_extension("mp4"))?;
                let shot = clip.next()?.unwrap().1;
                for (i, colour) in COLOURS.iter().enumerate() {
                    let seen = shot.at(320, i as i32 * 48 + 18);
                    let off = [0, 8, 16].map(|shift| (seen >> shift & 255) as i32 - (colour >> shift & 255) as i32);
                    println!("{name}: {colour:x} came back as {seen:x}");
                    assert!(off.iter().all(|off| off.abs() <= 6), "{name}: {colour:x} {seen:x}");
                    let is_grey = [0, 8, 16].map(|shift| colour >> shift & 255).windows(2).all(|two| two[0] == two[1]);
                    assert!(!is_grey || off.iter().max().unwrap() - off.iter().min().unwrap() <= 2, "{name}: {colour:x} has a tint: {seen:x}");
                }
            }
            Ok(())
        })
        .unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sizes_suit_the_encoder() {
        assert_eq!(film_size(1281, 721), (1280, 720));
        assert_eq!(film_size(5120, 1440), (4096, 1152));
        assert_eq!(film_size(3, 3), (64, 64));
        assert!(bits(2560, 1440, 60) < 30_000_000 && bits(200, 100, 30) == 1_500_000);
    }
}
