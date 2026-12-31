//! A film that is already written: looks at single pictures of it, cuts it and turns it into a GIF.

use crate::grab::{together, Shot};
use crate::press::{attributes, SECOND};
use kit::sound::{Frame, RATE};
use std::cell::Cell;
use std::path::Path;
use windows::core::{w, Result, GUID, HSTRING};
use windows::Win32::Foundation::{E_FAIL, GENERIC_WRITE, RECT};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{CAUB, PROPVARIANT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::{VARENUM, VT_UI1, VT_VECTOR};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const ENDS: u32 = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
const CHANGED: u32 = MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32;

/// Runs `job` while Windows is ready for films.
pub fn with_films<T>(job: impl FnOnce() -> Result<T>) -> Result<T> {
    crate::with_com(|| unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let result = job();
        let _ = MFShutdown();
        result
    })
}

pub struct Clip {
    reader: IMFSourceReader,
    lie: Cell<Lie>,
    /// In tenths of a microsecond.
    pub long: i64,
}

impl Clip {
    pub fn open(path: &Path) -> Result<Self> {
        unsafe {
            let ways = attributes(1)?;
            ways.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &ways)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
            let lie = Cell::new(Lie::of(&reader, 4)?);
            let long = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
            Ok(Self { lie, long: u64::try_from(&long).unwrap_or(0) as i64, reader })
        }
    }

    pub fn size(&self) -> (i32, i32) {
        self.lie.get().size
    }

    pub fn go(&self, to: i64) -> Result<()> {
        go(&self.reader, to)
    }

    /// The next picture and when it is seen. Right after `go` that is the last whole one before.
    pub fn next(&self) -> Result<Option<(i64, Shot)>> {
        loop {
            match read(&self.reader, VIDEO)? {
                Read::End => return Ok(None),
                Read::Nothing => continue,
                Read::Sample(at, sample, is_new) => {
                    if is_new {
                        self.lie.set(Lie::of(&self.reader, 4)?);
                    }
                    return Ok(Some((at, picture(&sample, self.lie.get())?)));
                }
            }
        }
    }
}

/// How pictures lie in memory. They are stored in whole squares, of which not all belongs to the picture.
#[derive(Clone, Copy)]
struct Lie {
    size: (i32, i32),
    /// Lines there are, and how far apart; below nought if the last one comes first.
    rows: i32,
    pitch: i32,
}

impl Lie {
    fn of(reader: &IMFSourceReader, bytes: i32) -> Result<Self> {
        unsafe {
            let about = reader.GetCurrentMediaType(VIDEO)?;
            let pair = about.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((pair >> 32) as i32, pair as u32 as i32);
            let mut seen = MFVideoArea::default();
            let room = std::slice::from_raw_parts_mut((&raw mut seen).cast::<u8>(), size_of::<MFVideoArea>());
            let is_told = about.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, room, None).is_ok() && (1..=w).contains(&seen.Area.cx) && (1..=h).contains(&seen.Area.cy);
            let size = if is_told { (seen.Area.cx, seen.Area.cy) } else { (w, h) };
            Ok(Self { size, rows: h, pitch: about.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(w * bytes, |pitch| pitch as i32) })
        }
    }
}

fn go(reader: &IMFSourceReader, to: i64) -> Result<()> {
    unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(to)) }
}

/// The sound of a film, ready for a speaker.
pub struct Sound(IMFSourceReader);

impl Sound {
    pub fn open(path: &Path) -> Result<Self> {
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(SOUND, true)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            wanted.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            wanted.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            reader.SetCurrentMediaType(SOUND, None, &wanted)?;
            Ok(Self(reader))
        }
    }

    /// Goes to a moment and hands over what is heard around it.
    pub fn go(&self, to: i64) -> Result<Option<(i64, Vec<Frame>)>> {
        go(&self.0, to)?;
        self.next()
    }

    pub fn next(&self) -> Result<Option<(i64, Vec<Frame>)>> {
        loop {
            match read(&self.0, SOUND)? {
                Read::End => return Ok(None),
                Read::Nothing => continue,
                Read::Sample(at, sample, _) => unsafe {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut first, mut long) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut first, None, Some(&mut long))?;
                    let frames = std::slice::from_raw_parts(first.cast::<Frame>(), long as usize / size_of::<Frame>()).to_vec();
                    buffer.Unlock()?;
                    return Ok(Some((at, frames)));
                },
            }
        }
    }
}

enum Read {
    /// When it is seen, and whether pictures lie differently from this one on.
    Sample(i64, IMFSample, bool),
    Nothing,
    End,
}

fn read(reader: &IMFSourceReader, stream: u32) -> Result<Read> {
    let (mut flags, mut at, mut sample) = (0, 0, None);
    unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))? };
    Ok(match sample {
        Some(sample) => Read::Sample(at, sample, flags & CHANGED != 0),
        None if flags & ENDS != 0 => Read::End,
        None => Read::Nothing,
    })
}

fn picture(sample: &IMFSample, lie: Lie) -> Result<Shot> {
    let ((w, h), pitch) = (lie.size, lie.pitch);
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut first, mut long) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut first, None, Some(&mut long))?;
        let bytes = std::slice::from_raw_parts(first, long as usize);
        let rows = bytes.chunks_exact(pitch.unsigned_abs().max(4) as usize);
        let row = |row: &[u8], px: &mut Vec<u32>| px.extend(row.chunks_exact(4).take(w as usize).map(|p| u32::from_le_bytes([p[0], p[1], p[2], 255])));
        let mut px = Vec::with_capacity((w * h) as usize);
        if pitch > 0 {
            rows.take(h as usize).for_each(|line| row(line, &mut px));
        } else {
            rows.rev().take(h as usize).for_each(|line| row(line, &mut px));
        }
        buffer.Unlock()?;
        if px.len() == (w * h) as usize { Ok(Shot { w, h, px }) } else { Err(E_FAIL.into()) }
    }
}

/// Writes what lies between two moments into a new film. A film can only begin with a whole picture: if there
/// is none at `from`, the pictures are pressed anew, so that nothing from before stays in the file.
/// `tell` gets how much of it is done, and returns false to stop.
pub fn cut(path: &Path, from: i64, to: i64, out: &Path, mut tell: impl FnMut(f32) -> bool) -> Result<()> {
    unsafe {
        let ways = attributes(1)?;
        ways.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &ways)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(out), None, None)?;
        let from = from.max(0);
        let (whole, lead) = whole_before(&reader, from)?;
        let mut raw = if from - whole > SECOND / 20 { Some(ask_raw(&reader)?) } else { None };
        let (begin, lead) = if raw.is_some() { (from, 0) } else { (whole, lead) };

        let about = reader.GetNativeMediaType(VIDEO, 0)?;
        let video = match &raw {
            Some(lie) => pressed(&writer, &about, lie.size)?,
            None => copied(&writer, &about)?,
        };
        let sound = reader.GetNativeMediaType(SOUND, 0).ok().map(|about| copied(&writer, &about)).transpose()?;
        if sound.is_some() {
            reader.SetStreamSelection(SOUND, true)?;
        }
        writer.BeginWriting()?;
        go(&reader, begin)?;

        let mut open = [Some(video), sound];
        // Both in turn, as the file keeps them side by side.
        while open.iter().any(Option::is_some) {
            let (mut which, mut flags, mut at, mut sample) = (0, 0, 0, None);
            reader.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut which), Some(&mut flags), Some(&mut at), Some(&mut sample))?;
            let is_video = kind(&reader, which)? == MFMediaType_Video;
            if let Some(lie) = raw.as_mut().filter(|_| is_video && flags & CHANGED != 0) {
                *lie = Lie::of(&reader, 1)?;
            }
            let stream = &mut open[!is_video as usize];
            if flags & ENDS != 0 || sample.is_some() && at >= to {
                *stream = None;
                reader.SetStreamSelection(which, false)?;
            }
            let (Some(into), Some(sample)) = (*stream, sample) else { continue };
            // What is still seen at the beginning belongs to it.
            let ends = (at + sample.GetSampleDuration().unwrap_or(0)).min(to);
            let (at, long) = (at.max(begin), ends - at.max(begin));
            if long < SECOND / 1000 {
                continue;
            }
            let sample = match raw.filter(|_| is_video) {
                Some(lie) => trimmed(&sample, lie)?,
                None => sample,
            };
            if let Ok(ready) = sample.GetUINT64(&MFSampleExtension_DecodeTimestamp) {
                sample.SetUINT64(&MFSampleExtension_DecodeTimestamp, (ready as i64 - begin + lead).max(0) as u64)?;
            }
            sample.SetSampleTime(at - begin + lead)?;
            sample.SetSampleDuration(long)?;
            writer.WriteSample(into, &sample)?;
            if is_video && !tell((at - begin) as f32 / (to - begin).max(1) as f32) {
                return Err(E_FAIL.into());
            }
        }
        writer.Finalize()
    }
}

unsafe fn kind(reader: &IMFSourceReader, stream: u32) -> Result<GUID> {
    reader.GetNativeMediaType(stream, 0)?.GetGUID(&MF_MT_MAJOR_TYPE)
}

/// A stream that goes into the new film as it is.
unsafe fn copied(writer: &IMFSinkWriter, about: &IMFMediaType) -> Result<u32> {
    let into = writer.AddStream(about)?;
    writer.SetInputMediaType(into, about, None)?;
    Ok(into)
}

/// When the last picture comes that needs none before it, and how much earlier it has to be ready. Films whose
/// pictures lean on later ones have such a lead.
fn whole_before(reader: &IMFSourceReader, at: i64) -> Result<(i64, i64)> {
    go(reader, at)?;
    loop {
        match read(reader, VIDEO)? {
            Read::Sample(at, sample, ..) => {
                let ready = unsafe { sample.GetUINT64(&MFSampleExtension_DecodeTimestamp) }.map_or(at, |ready| ready as i64);
                return Ok((at, (at - ready).max(0)));
            }
            Read::Nothing => continue,
            Read::End => return Err(E_FAIL.into()),
        }
    }
}

/// Asks for pictures the way an encoder wants them: brightness first, then the colours at half the size.
unsafe fn ask_raw(reader: &IMFSourceReader) -> Result<Lie> {
    let wanted = MFCreateMediaType()?;
    wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
    Lie::of(reader, 1)
}

/// A stream whose pictures are pressed anew.
unsafe fn pressed(writer: &IMFSinkWriter, before: &IMFMediaType, (w, h): (i32, i32)) -> Result<u32> {
    let rate = before.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(30 << 32 | 1);
    let speed = ((rate >> 32) as f32 / (rate as u32).max(1) as f32).round().clamp(1.0, 240.0) as u32;
    let size = (w as u32 & !1, h as u32 & !1);
    let into = writer.AddStream(&crate::press::pressed_kind(size, speed)?)?;
    writer.SetInputMediaType(into, &crate::press::film_kind(&MFVideoFormat_NV12, size, speed)?, None)?;
    Ok(into)
}

/// Leaves out what is stored beyond the edges of a picture.
unsafe fn trimmed(sample: &IMFSample, lie: Lie) -> Result<IMFSample> {
    let buffer = sample.ConvertToContiguousBuffer()?;
    let (mut first, mut long) = (std::ptr::null_mut(), 0);
    buffer.Lock(&mut first, None, Some(&mut long))?;
    let bytes = std::slice::from_raw_parts(first, long as usize);
    let (w, h) = (lie.size.0 & !1, lie.size.1 & !1);
    let rows = (0..h).chain((0..h / 2).map(|y| lie.rows + y)).map(|y| (y * lie.pitch) as usize);
    let all: Vec<u8> = rows.filter_map(|start| bytes.get(start..start + w as usize)).flatten().copied().collect();
    buffer.Unlock()?;
    crate::press::packed(&all)
}

/// So many pictures a second, and no wider than this: a GIF is large for what it shows.
const GIF_STEP: i64 = SECOND / 12;
const GIF_WIDE: i32 = 720;

/// Writes the same part as a GIF. `tell` gets how much of it is done, and returns false to stop.
pub fn gif(path: &Path, from: i64, to: i64, out: &Path, mut tell: impl FnMut(f32) -> bool) -> Result<()> {
    let clip = Clip::open(path)?;
    let (w, h) = clip.size();
    let by = (GIF_WIDE as f32 / w as f32).min(1.0);
    let size = ((w as f32 * by) as i32, (h as f32 * by) as i32);
    clip.go(from)?;
    unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let file = tools.CreateStream()?;
        file.InitializeFromFilename(&HSTRING::from(out), GENERIC_WRITE.0)?;
        let encoder = tools.CreateEncoder(&GUID_ContainerFormatGif, std::ptr::null())?;
        encoder.Initialize(&file, WICBitmapEncoderNoCache)?;
        let about = encoder.GetMetadataQueryWriter()?;
        about.SetMetadataByName(w!("/appext/Application"), &bytes(b"NETSCAPE2.0")?)?;
        // Again and again.
        about.SetMetadataByName(w!("/appext/Data"), &bytes(&[3, 1, 0, 0, 0])?)?;
        let mut shown = Shot { w: size.0, h: size.1, px: vec![0; (size.0 * size.1) as usize] };
        // What was cut out for the next picture, where it goes, and since when it is seen.
        let mut held: Option<(i64, Shot, RECT)> = None;
        let mut due = from;
        while let Some((at, shot)) = clip.next()?.filter(|(at, _)| *at < to) {
            if !tell((at - from) as f32 / (to - from).max(1) as f32) {
                return Err(E_FAIL.into());
            }
            if at < due && held.is_some() {
                continue;
            }
            due = at + GIF_STEP;
            let small = if size == (shot.w, shot.h) { shot } else { Shot { w: size.0, h: size.1, px: crate::card::smaller(&shot, size.0, size.1, 0.0) } };
            let Some(place) = changed(&shown, &small) else { continue };
            if let Some((since, part, place)) = held.take() {
                frame(&tools, &encoder, &part, place, at - since)?;
            }
            held = Some((at.max(from), small.cut(place), place));
            shown = small;
        }
        if let Some((since, part, place)) = held {
            frame(&tools, &encoder, &part, place, to - since)?;
        }
        encoder.Commit()
    }
}

/// Bytes the way that metadata wants them.
fn bytes(all: &[u8]) -> Result<PROPVARIANT> {
    unsafe {
        let copy = CoTaskMemAlloc(all.len()).cast::<u8>();
        if copy.is_null() {
            return Err(E_FAIL.into());
        }
        std::ptr::copy_nonoverlapping(all.as_ptr(), copy, all.len());
        let mut value = PROPVARIANT::default();
        let inside = &mut *value.Anonymous.Anonymous;
        inside.vt = VARENUM(VT_VECTOR.0 | VT_UI1.0);
        inside.Anonymous.caub = CAUB { cElems: all.len() as u32, pElems: copy };
        Ok(value)
    }
}

/// The smallest area in which two pictures differ by more than what pressing a film does to them.
fn changed(before: &Shot, now: &Shot) -> Option<RECT> {
    const NOISE: i32 = 12;
    let differs = |(a, b): (&u32, &u32)| a >> 24 != b >> 24 || [0, 8, 16].iter().any(|shift| ((a >> shift & 255) as i32 - (b >> shift & 255) as i32).abs() > NOISE);
    let mut area: Option<RECT> = None;
    for y in 0..now.h {
        let (a, b) = (before.row(y), now.row(y));
        if a == b {
            continue;
        }
        let Some(left) = a.iter().zip(b).position(differs) else { continue };
        let right = a.iter().zip(b).rposition(differs).unwrap_or(left) as i32 + 1;
        let row = RECT { left: left as i32, top: y, right, bottom: y + 1 };
        area = Some(area.map_or(row, |area| together(area, row)));
    }
    area
}

/// Adds a picture that lies on the ones before.
unsafe fn frame(tools: &IWICImagingFactory, encoder: &IWICBitmapEncoder, shot: &Shot, place: RECT, long: i64) -> Result<()> {
    let (w, h) = (shot.w, shot.h);
    let (colours, which) = crate::few::few(&shot.px);
    let colours: Vec<u32> = colours.iter().map(|colour| colour | 0xFF00_0000).collect();
    let palette = tools.CreatePalette()?;
    palette.InitializeCustom(&colours)?;
    let picture = tools.CreateBitmapFromMemory(w as u32, h as u32, &GUID_WICPixelFormat8bppIndexed, w as u32, &which)?;
    picture.SetPalette(&palette)?;
    let mut made = None;
    encoder.CreateNewFrame(&mut made, std::ptr::null_mut())?;
    let frame = made.ok_or(E_FAIL)?;
    frame.Initialize(None)?;
    frame.SetSize(w as u32, h as u32)?;
    frame.SetPixelFormat(&mut GUID_WICPixelFormat8bppIndexed.clone())?;
    frame.SetPalette(&palette)?;
    let about = frame.GetMetadataQueryWriter()?;
    let wait = (long * 100 / SECOND).clamp(2, 6000) as u16;
    about.SetMetadataByName(w!("/grctlext/Delay"), &PROPVARIANT::from(wait))?;
    about.SetMetadataByName(w!("/grctlext/Disposal"), &PROPVARIANT::from(1u8))?;
    about.SetMetadataByName(w!("/imgdesc/Left"), &PROPVARIANT::from(place.left as u16))?;
    about.SetMetadataByName(w!("/imgdesc/Top"), &PROPVARIANT::from(place.top as u16))?;
    frame.WriteSource(&picture, std::ptr::null())?;
    frame.Commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::press::Press;

    trait HasSound {
        fn has_sound(&self) -> bool;
    }

    impl HasSound for IMFSourceReader {
        fn has_sound(&self) -> bool {
            unsafe { self.GetNativeMediaType(SOUND, 0).is_ok() }
        }
    }

    fn clip_reader(path: &Path) -> Result<IMFSourceReader> {
        unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path), None) }
    }

    #[test]
    #[ignore = "makes a GIF of the film in KSNIP_FILM"]
    fn gif_of_a_real_film() {
        let film = std::path::PathBuf::from(std::env::var_os("KSNIP_FILM").unwrap());
        with_films(|| gif(&film, 0, Clip::open(&film)?.long, &film.with_extension("gif"), |_| true)).unwrap();
    }

    #[test]
    fn only_what_changed_is_written() {
        let before = Shot { w: 40, h: 30, px: vec![0xFF80_8080; 1200] };
        let mut now = before.clone();
        assert!(changed(&before, &now).is_none());
        now.px[5 * 40 + 7] = 0xFF82_8080;
        assert!(changed(&before, &now).is_none(), "that is only noise");
        now.px[6 * 40 + 8] = 0xFFFF_8080;
        now.px[9 * 40 + 20] = 0xFF00_8080;
        assert_eq!(changed(&before, &now), Some(RECT { left: 8, top: 6, right: 21, bottom: 10 }));
        assert_eq!(changed(&Shot { px: vec![0; 1200], ..before.clone() }, &now), Some(RECT { left: 0, top: 0, right: 40, bottom: 30 }));
    }

    /// Films made-up pictures, cuts the film and makes a GIF of it.
    #[test]
    fn a_film_is_cut_where_it_was_asked() {
        let folder = std::env::temp_dir().join(format!("ksnip film {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [film, short, gif_file] = ["film.mp4", "short.mp4", "film.gif"].map(|name| folder.join(name));
        with_films(|| {
            Press::sample(&film, (320, 200), 30, 6.0)?;
            let whole = Clip::open(&film)?;
            assert!((whole.long - 6 * SECOND).abs() < SECOND / 5, "{}", whole.long);
            let (at, first) = whole.next()?.unwrap();
            assert_eq!((whole.size(), first.w, first.h), ((320, 200), 320, 200));
            // Without a graphics card that films, Windows begins a picture later.
            assert!(at < SECOND / 20, "{at}");
            let part = |p: u32| (p & 255) as i32;
            assert!(part(first.at(10, 10)) < 40, "{:x}", first.at(10, 10));
            let (keys, _) = whole_before(&clip_reader(&film)?, 3 * SECOND)?;
            for (from, blue) in [(keys, keys / SECOND * 40), (3 * SECOND + SECOND / 10, 120)] {
                cut(&film, from, 5 * SECOND, &short, |_| true)?;
                let clip = Clip::open(&short)?;
                assert!((clip.long - (5 * SECOND - from)).abs() < SECOND / 8, "{} from {from}", clip.long);
                let (at, first) = clip.next()?.unwrap();
                // The pictures get bluer by the second.
                assert!(at < SECOND / 20 && (part(first.at(10, 10)) - blue as i32).abs() < 14, "{at} {:x}, {blue}", first.at(10, 10));
                assert!(clip_reader(&short)?.has_sound());
            }
            let sound = Sound::open(&film)?;
            let (at, frames) = sound.go(2 * SECOND)?.unwrap();
            assert!((at - 2 * SECOND).abs() < SECOND / 10 && frames.len() > 400, "{at} {}", frames.len());
            let mut told = 0;
            assert!(cut(&film, 0, 5 * SECOND, &short, |_| { told += 1; told < 4 }).is_err() && told == 4);
            gif(&film, 0, 2 * SECOND, &gif_file, |_| true)?;
            let bytes = std::fs::read(&gif_file).unwrap();
            // Three colours, a second each, and what does not change is not written again.
            assert!(bytes.len() < 60_000, "{}", bytes.len());
            assert!(bytes.starts_with(b"GIF89a") && bytes.windows(11).any(|part| part == b"NETSCAPE2.0"), "{}", bytes.len());
            Ok(())
        })
        .unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
