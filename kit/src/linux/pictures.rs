//! Pictures from files and into files, for systems that do not read them themselves.

use image::codecs::gif::GifDecoder;
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, ImageReader, Limits};
use moxcms::{ColorProfile, Layout, TransformOptions};
use std::borrow::Cow;
use std::io::Cursor;

pub const USUAL_DPI: f32 = 96.0;

/// Pixels as 0xAARRGGBB, with what is clear not multiplied in.
pub struct Flat {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
    pub dpi: f32,
}

/// What a picture is to be written as.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Png,
    Bmp,
    Tiff,
    /// With a quality of up to 100.
    Jpeg(u8),
}

fn packed(image: DynamicImage) -> Vec<u32> {
    image.into_rgba8().pixels().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect()
}

pub fn read(bytes: &[u8]) -> Option<Flat> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format()?;
    let mut decoder = reader.into_decoder().ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(4 << 30);
    decoder.set_limits(limits).ok()?;
    let turned = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let own = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(turned);
    let image = own.and_then(|own| as_usual(&own, &image)).unwrap_or(image);
    let (w, h) = (image.width() as usize, image.height() as usize);
    Some(Flat { w, h, px: packed(image), dpi: dpi(bytes, format).filter(|dpi| *dpi > 1.0).unwrap_or(USUAL_DPI) })
}

/// How large a picture is, without reading all of it.
pub fn size(bytes: &[u8]) -> Option<(usize, usize)> {
    let (w, h) = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    Some((w as usize, h as usize))
}

/// Cameras and other programs may have colours of their own, which are turned into the usual ones.
fn as_usual(own: &[u8], image: &DynamicImage) -> Option<DynamicImage> {
    let own = ColorProfile::new_from_slice(own).ok()?;
    let before = image.to_rgba8();
    let mut after = image::RgbaImage::new(before.width(), before.height());
    let change = own.create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, TransformOptions::default()).ok()?;
    change.transform(&before, &mut after).ok()?;
    Some(after.into())
}

/// How many pixels an inch has, as far as the file says so.
fn dpi(bytes: &[u8], format: ImageFormat) -> Option<f32> {
    match format {
        ImageFormat::Png => {
            let at = bytes.get(..4096.min(bytes.len()))?.windows(4).position(|name| name == b"pHYs")? + 4;
            let (across, unit) = (u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?), *bytes.get(at + 8)?);
            (unit == 1).then_some(across as f32 * 0.0254)
        }
        ImageFormat::Jpeg => {
            let head = bytes.get(..20)?;
            let across = u16::from_be_bytes([head[14], head[15]]) as f32;
            match (&head[6..10], head[13]) {
                (b"JFIF", 1) => Some(across),
                (b"JFIF", 2) => Some(across * 2.54),
                _ => None,
            }
        }
        ImageFormat::Bmp => Some(u32::from_le_bytes(bytes.get(38..42)?.try_into().ok()?) as f32 * 0.0254),
        ImageFormat::Tiff => {
            use tiff::tags::Tag;
            let mut decoder = tiff::decoder::Decoder::new(Cursor::new(bytes)).ok()?;
            let across = match decoder.get_tag(Tag::XResolution).ok()? {
                tiff::decoder::ifd::Value::Rational(top, bottom) => top as f32 / bottom.max(1) as f32,
                _ => return None,
            };
            let unit = decoder.get_tag_u32(Tag::ResolutionUnit).unwrap_or(2);
            Some(if unit == 3 { across * 2.54 } else { across })
        }
        _ => None,
    }
}

/// Red, green and blue of every pixel, and how much is seen of it if `is_clear`.
fn parts(px: &[u32], is_clear: bool) -> Vec<u8> {
    px.iter().flat_map(|p| {
        let [a, r, g, b] = p.to_be_bytes();
        [r, g, b, a].into_iter().take(if is_clear { 4 } else { 3 })
    }).collect()
}

/// `px` has nothing clear in it unless `is_clear`.
pub fn write(kind: Kind, (w, h): (usize, usize), px: &[u32], is_clear: bool, dpi: f32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (wide, tall) = (w as u32, h as u32);
    match kind {
        Kind::Png => {
            let mut encoder = png::Encoder::new(&mut out, wide, tall);
            encoder.set_color(if is_clear { png::ColorType::Rgba } else { png::ColorType::Rgb });
            let across = (dpi / 0.0254).round() as u32;
            encoder.set_pixel_dims(Some(png::PixelDimensions { xppu: across, yppu: across, unit: png::Unit::Meter }));
            encoder.write_header().ok()?.write_image_data(&parts(px, is_clear)).ok()?;
        }
        Kind::Jpeg(quality) => {
            use image::codecs::jpeg::{JpegEncoder, PixelDensity};
            let mut encoder = JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
            encoder.set_pixel_density(PixelDensity::dpi(dpi.round().max(1.0) as u16));
            encoder.encode(&parts(px, false), wide, tall, image::ExtendedColorType::Rgb8).ok()?;
        }
        Kind::Tiff => {
            use tiff::encoder::{colortype, Compression, Rational, TiffEncoder};
            use tiff::tags::ResolutionUnit;
            let mut file = Cursor::new(&mut out);
            let mut encoder = TiffEncoder::new(&mut file).ok()?.with_compression(Compression::Lzw);
            let across = Rational { n: (dpi * 100.0).round() as u32, d: 100 };
            if is_clear {
                let mut image = encoder.new_image::<colortype::RGBA8>(wide, tall).ok()?;
                image.resolution(ResolutionUnit::Inch, across);
                image.write_data(&parts(px, true)).ok()?;
            } else {
                let mut image = encoder.new_image::<colortype::RGB8>(wide, tall).ok()?;
                image.resolution(ResolutionUnit::Inch, across);
                image.write_data(&parts(px, false)).ok()?;
            }
        }
        Kind::Bmp => {
            const PLAIN: u32 = 40;
            /// The first kind of BMP that knows what is clear.
            const CLEAR: u32 = 108;
            let (head, bits) = if is_clear { (CLEAR, 32) } else { (PLAIN, 24) };
            let long = (w * bits / 8).next_multiple_of(4);
            let (start, across) = (14 + head, (dpi / 0.0254).round() as u32);
            out.extend(b"BM");
            let whole = (long * h) as u32;
            [start + whole, 0, start, head, wide, tall, 1 | (bits as u32) << 16, if is_clear { 3 } else { 0 }, whole, across, across, 0, 0].iter().for_each(|number| out.extend(number.to_le_bytes()));
            if is_clear {
                [0xFF_0000u32, 0xFF00, 0xFF, 0xFF00_0000].iter().for_each(|mask| out.extend(mask.to_le_bytes()));
                out.extend(b"BGRs");
                out.resize(start as usize, 0);
            }
            for row in px.chunks_exact(w).rev() {
                let from = out.len();
                row.iter().for_each(|p| out.extend(&p.to_le_bytes()[..bits / 8]));
                out.resize(from + long, 0);
            }
        }
    }
    Some(out)
}

/// A PNG that says something about itself.
pub fn with_notes(flat: &Flat, notes: &[(&str, String)]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, flat.w as u32, flat.h as u32);
    encoder.set_color(png::ColorType::Rgba);
    for (name, text) in notes {
        encoder.add_text_chunk(name.to_string(), text.clone()).ok()?;
    }
    encoder.write_header().ok()?.write_image_data(&parts(&flat.px, true)).ok()?;
    Some(out)
}

/// A GIF of one picture. `places` says for each pixel which of the colours it has, of which one may be clear.
pub fn write_gif((w, h): (usize, usize), places: &[u8], colours: &[u32], clear: Option<u8>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let palette = parts(colours, false);
    let mut encoder = gif::Encoder::new(&mut out, w as u16, h as u16, &palette).ok()?;
    let frame = gif::Frame { width: w as u16, height: h as u16, buffer: Cow::Borrowed(places), transparent: clear, ..Default::default() };
    encoder.write_frame(&frame).ok()?;
    drop(encoder);
    Some(out)
}

/// A GIF that moves, one picture after the other, and from the start again after the last one.
pub struct Reel {
    bytes: Vec<u8>,
    frames: Frames<'static>,
}

// SAFETY: its frames come from a decoder that owns what it reads, and nobody else holds a part of it.
unsafe impl Send for Reel {}

fn frames_of(bytes: &[u8]) -> Option<Frames<'static>> {
    Some(GifDecoder::new(Cursor::new(bytes.to_vec())).ok()?.into_frames())
}

impl Reel {
    /// None if it has less than two.
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        if frames_of(&bytes)?.take(2).filter(Result::is_ok).count() < 2 {
            return None;
        }
        Some(Self { frames: frames_of(&bytes)?, bytes })
    }

    /// The next one as it is seen, and for how many thousandths of a second.
    pub fn next(&mut self) -> Option<(Flat, u32)> {
        let frame = match self.frames.next() {
            Some(Ok(frame)) => frame,
            _ => {
                self.frames = frames_of(&self.bytes)?;
                self.frames.next()?.ok()?
            }
        };
        let (top, bottom) = frame.delay().numer_denom_ms();
        let image = DynamicImage::from(frame.into_buffer());
        Some((Flat { w: image.width() as usize, h: image.height() as usize, px: packed(image), dpi: USUAL_DPI }, top / bottom.max(1)))
    }
}

/// How a camera was held, as a number from 1 to 8, in the place where a JPEG or a TIFF keeps it. That is the place of the
/// two bytes, and whether the larger one comes first.
fn held_at(bytes: &[u8]) -> Option<(usize, bool)> {
    let start = if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        loop {
            let [0xFF, kind, high, low] = *bytes.get(at..at + 4)? else { return None };
            if kind == 0xE1 && bytes.get(at + 4..at + 10) == Some(b"Exif\0\0") {
                break at + 10;
            }
            // The picture itself begins, and nothing about it comes after that.
            if kind == 0xDA {
                return None;
            }
            at += 2 + u16::from_be_bytes([high, low]) as usize;
        }
    } else {
        0
    };
    let is_big = match bytes.get(start..start + 2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let word = |at: usize| bytes.get(at..at + 2).map(|two| if is_big { u16::from_be_bytes([two[0], two[1]]) } else { u16::from_le_bytes([two[0], two[1]]) });
    let first = [word(start + 4)?, word(start + 6)?].map(usize::from);
    let list = start + if is_big { first[0] << 16 | first[1] } else { first[1] << 16 | first[0] };
    const HELD: u16 = 0x112;
    let entries = (0..word(list)? as usize).map(|entry| list + 2 + entry * 12);
    entries.filter(|entry| word(*entry) == Some(HELD)).map(|entry| (entry + 8, is_big)).next()
}

/// How a camera was held, if the file says so.
pub fn held(bytes: &[u8]) -> Option<u16> {
    let (at, is_big) = held_at(bytes)?;
    let two = bytes.get(at..at + 2)?.try_into().ok()?;
    Some(if is_big { u16::from_be_bytes(two) } else { u16::from_le_bytes(two) }).filter(|held| (1..=8).contains(held))
}

/// Notes in the file how the camera was held. Nothing of the picture is touched. False if it is no kind that has a place
/// for it.
pub fn hold(bytes: &mut Vec<u8>, held: u16) -> bool {
    if let Some((at, is_big)) = held_at(bytes).filter(|(at, _)| at + 2 <= bytes.len()) {
        bytes[at..at + 2].copy_from_slice(&if is_big { held.to_be_bytes() } else { held.to_le_bytes() });
        return true;
    }
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let [high, low] = held.to_be_bytes();
    let note = [&b"\xFF\xE1\0\x22Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01"[..], &[high, low, 0, 0, 0, 0, 0, 0]].concat();
    // What says that this is a JPEG at all has to stay in front.
    let jfif = bytes.get(2..4) == Some(&[0xFF, 0xE0]);
    let at = if jfif { 4 + u16::from_be_bytes([bytes[4], bytes[5]]) as usize } else { 2 };
    bytes.splice(at..at, note);
    true
}

/// A drawing made of lines, such as an SVG, as large as a square of `size` allows.
#[cfg(feature = "icons")]
fn drawing(bytes: &[u8], size: u32) -> Option<Flat> {
    const PACKED: [u8; 2] = [0x1F, 0x8B];
    let is_drawing = bytes.starts_with(&PACKED) || bytes[..bytes.len().min(2048)].windows(4).any(|part| part == b"<svg");
    let square = is_drawing.then(|| super::icon::lines(bytes, size.max(1) as usize))??;
    let (side, middle) = (square.size, square.size / 2);
    // What it does not fill of the square is clear.
    let ends = |at: &dyn Fn(usize) -> usize| {
        let filled = |i: &usize| square.px[at(*i)] >> 24 > 0;
        Some((0..side).find(filled)?..(0..side).rfind(filled)? + 1)
    };
    let (columns, rows) = (ends(&|x| middle * side + x)?, ends(&|y| y * side + middle)?);
    let plain = |p: u32| match p >> 24 {
        0 => 0,
        a => [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((p >> shift & 255) * 255 / a).min(255)),
    };
    let px = rows.clone().flat_map(|y| square.px[y * side..][columns.clone()].iter().map(|p| plain(*p))).collect();
    Some(Flat { w: columns.len(), h: rows.len(), px, dpi: 96.0 })
}

/// A picture that fits into a square of `size`.
pub fn small(bytes: &[u8], size: u32) -> Option<Flat> {
    #[cfg(feature = "icons")]
    if let Some(flat) = drawing(bytes, size) {
        return Some(flat);
    }
    let flat = read(bytes)?;
    let image = image::RgbaImage::from_raw(flat.w as u32, flat.h as u32, parts(&flat.px, true))?;
    let image = DynamicImage::from(image);
    let image = if image.width().max(image.height()) > size { image.thumbnail(size, size) } else { image };
    Some(Flat { w: image.width() as usize, h: image.height() as usize, px: packed(image), dpi: flat.dpi })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(is_clear: bool) -> Vec<u32> {
        (0..35 * 20).map(|i| (if is_clear && i % 35 < 9 { 0x4000_0000 } else { 0xFF00_0000 }) | i * 7 % 256 | (i / 35 * 12) << 8 | 0x40_0000).collect()
    }

    #[test]
    fn pictures_come_back() {
        for (kind, is_clear) in [(Kind::Png, true), (Kind::Png, false), (Kind::Bmp, true), (Kind::Bmp, false), (Kind::Tiff, true), (Kind::Tiff, false)] {
            let px = picture(is_clear);
            let flat = read(&write(kind, (35, 20), &px, is_clear, 120.0).unwrap()).unwrap();
            assert_eq!((flat.w, flat.h), (35, 20));
            assert!(flat.px == px, "{kind:?} {is_clear} {:x?} {:x?}", &flat.px[..3], &px[..3]);
            assert!((flat.dpi - 120.0).abs() < 1.0, "{kind:?} {}", flat.dpi);
        }
        let flat = read(&write(Kind::Jpeg(95), (35, 20), &picture(false), false, 120.0).unwrap()).unwrap();
        assert_eq!((flat.w, flat.h, flat.dpi), (35, 20, 120.0));
        assert!(read(b"").is_none() && read(b"nothing at all").is_none());
    }

    #[test]
    fn a_camera_held_otherwise_turns_the_picture() {
        let px: Vec<u32> = (0..32 * 16).map(|i| if i % 32 < 16 { 0xFFFF_0000 } else { 0xFF00_00FF }).collect();
        let mut bytes = write(Kind::Jpeg(95), (32, 16), &px, false, 96.0).unwrap();
        assert_eq!(held(&bytes), None);
        assert!(hold(&mut bytes, 6));
        assert_eq!(held(&bytes), Some(6));
        let flat = read(&bytes).unwrap();
        assert_eq!((flat.w, flat.h), (16, 32));
        assert!(flat.px[0] >> 16 & 255 > 200 && flat.px[16 * 31] & 255 > 200);
        let long = bytes.len();
        assert!(hold(&mut bytes, 1) && bytes.len() == long);
        assert_eq!(read(&bytes).unwrap().w, 32);
        for cut in 0..bytes.len().min(200) {
            let _ = held(&bytes[..cut]);
        }
    }
}
