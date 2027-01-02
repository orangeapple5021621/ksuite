//! Turns the pictures of a camera into the one kind that this program works with.

use crate::frame::{Colours, Lie};
use super::driver::Format;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

/// Kinds that can be read, those first that lose the least and cost the least.
pub const KINDS: [[u8; 4]; 6] = [*b"NV12", *b"YU12", *b"YUYV", *b"UYVY", *b"MJPG", *b"JPEG"];

pub fn is_jpeg(code: [u8; 4]) -> bool {
    code == *b"MJPG" || code == *b"JPEG"
}

/// The size that is used. Colours count for two pixels either way.
pub fn even(format: &Format) -> (usize, usize) {
    (format.w as usize & !1, format.h as usize & !1)
}

pub fn lie(format: &Format) -> Lie {
    let (w, h) = even(format);
    Lie { size: (w as i32, h as i32), rows: h as i32, pitch: w as i32 }
}

pub fn colours(format: &Format) -> Colours {
    const IS_709: u32 = 2;
    const IS_FULL: u32 = 1;
    /// What the camera means if it does not say more.
    const TELEVISION: u32 = 3;
    if is_jpeg(format.code) {
        return Colours { is_full: true, is_wide: false };
    }
    Colours { is_full: format.range == IS_FULL, is_wide: format.matrix == IS_709 || format.matrix == 0 && format.colours == TELEVISION }
}

/// Writes the brightness of all pixels into `into`, then two colours for every four. Returns nothing if the picture is not whole.
pub fn plain(format: &Format, bytes: &[u8], into: &mut Vec<u8>) -> Option<()> {
    let (w, h) = even(format);
    if w == 0 || h == 0 {
        return None;
    }
    into.clear();
    into.reserve(w * h * 3 / 2);
    let pitch = format.pitch as usize;
    match &format.code {
        b"YUYV" | b"UYVY" => {
            let (light, tint) = if format.code == *b"YUYV" { (0, 1) } else { (1, 0) };
            let pitch = pitch.max(format.w as usize * 2);
            let row = |y: usize| bytes.get(y * pitch..y * pitch + w * 2);
            for y in 0..h {
                into.extend(row(y)?.iter().skip(light).step_by(2));
            }
            for y in (0..h).step_by(2) {
                into.extend(row(y)?.iter().skip(tint).step_by(2));
            }
        }
        b"NV12" => {
            let (pitch, tints) = (pitch.max(w), pitch.max(w) * format.h as usize);
            let rows = (0..h).map(|y| y * pitch).chain((0..h / 2).map(|y| tints + y * pitch));
            for from in rows {
                into.extend_from_slice(bytes.get(from..from + w)?);
            }
        }
        b"YU12" => {
            let (pitch, tall) = (pitch.max(w), format.h as usize);
            let (half, first) = (pitch / 2, pitch * tall);
            for y in 0..h {
                into.extend_from_slice(bytes.get(y * pitch..y * pitch + w)?);
            }
            let second = first + half * tall.div_ceil(2);
            for y in 0..h / 2 {
                let part = |from: usize| bytes.get(from + y * half..from + y * half + w / 2);
                into.extend(part(first)?.iter().zip(part(second)?).flat_map(|(u, v)| [*u, *v]));
            }
        }
        _ => jpeg(bytes, (w, h), into)?,
    }
    Some(())
}

fn jpeg(bytes: &[u8], (w, h): (usize, usize), into: &mut Vec<u8>) -> Option<()> {
    let mut decoder = JpegDecoder::new(ZCursor::new(bytes));
    decoder.decode_headers().ok()?;
    let mut raw = decoder.raw_output();
    let (layout, count) = (raw.layout()?, raw.num_components()?);
    let mut planes: Vec<Vec<u8>> = layout[..count].iter().map(|plane| vec![0; plane.byte_size]).collect();
    raw.decode_into_planes(&mut planes.iter_mut().map(Vec::as_mut_slice).collect::<Vec<_>>()).ok()?;
    let light = &layout[0];
    if light.width < w || light.height < h {
        return None;
    }
    (0..h).for_each(|y| into.extend_from_slice(&planes[0][y * light.stride..][..w]));
    if count < 3 {
        into.resize(w * h * 3 / 2, 128);
        return Some(());
    }
    let tint = &layout[1];
    if (layout[2].width, layout[2].height, layout[2].stride) != (tint.width, tint.height, tint.stride) {
        return None;
    }
    // How often colours come depends on the camera.
    let columns: Vec<usize> = (0..w / 2).map(|x| x * 2 * tint.width / light.width).collect();
    for y in 0..h / 2 {
        let from = y * 2 * tint.height / light.height * tint.stride;
        let (u, v) = (&planes[1][from..][..tint.width], &planes[2][from..][..tint.width]);
        into.extend(columns.iter().flat_map(|x| [u[*x], v[*x]]));
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Frame;

    fn asked(code: [u8; 4], (w, h): (u32, u32), pitch: u32) -> Format {
        Format { w, h, code, pitch, ..Format::empty() }
    }

    /// Red above, blue below, as a camera sends it.
    fn sent(code: [u8; 4], (w, h): (usize, usize), pitch: usize) -> Vec<u8> {
        const RED: [u8; 3] = [81, 90, 240];
        const BLUE: [u8; 3] = [41, 240, 110];
        let colour = |y: usize, rows: usize| if y < rows / 2 { RED } else { BLUE };
        let line = |bytes: Vec<u8>, long: usize| -> Vec<u8> { bytes.into_iter().chain(std::iter::repeat(77)).take(long).collect() };
        match &code {
            b"YUYV" => (0..h).flat_map(|y| line({ let [l, u, v] = colour(y, h); [l, u, l, v].repeat(w / 2) }, pitch)).collect(),
            b"UYVY" => (0..h).flat_map(|y| line({ let [l, u, v] = colour(y, h); [u, l, v, l].repeat(w / 2) }, pitch)).collect(),
            b"NV12" => {
                let tints = (0..h / 2).flat_map(|y| line({ let [_, u, v] = colour(y, h / 2); [u, v].repeat(w / 2) }, pitch));
                (0..h).flat_map(|y| line(vec![colour(y, h)[0]; w], pitch)).chain(tints).collect()
            }
            _ => {
                let part = |which: usize| (0..h / 2).flat_map(move |y| line(vec![colour(y, h / 2)[which]; w / 2], pitch / 2));
                (0..h).flat_map(|y| line(vec![colour(y, h)[0]; w], pitch)).chain(part(1)).chain(part(2)).collect()
            }
        }
    }

    fn colours_of(format: &Format, bytes: &[u8]) -> [u32; 2] {
        let mut into = Vec::new();
        plain(format, bytes, &mut into).unwrap();
        let (w, h) = even(format);
        assert_eq!(into.len(), w * h * 3 / 2);
        let seen = Frame { bytes: &into, lie: lie(format), colours: colours(format) }.seen((w, h));
        [seen.px[w / 2], seen.px[(h - 1) * w + w / 2]]
    }

    fn is_near(seen: u32, wanted: u32) -> bool {
        (0..3).all(|part| ((seen >> (part * 8) & 255) as i32 - (wanted >> (part * 8) & 255) as i32).abs() <= 6)
    }

    #[test]
    fn every_kind_shows_the_same_picture() {
        for code in [*b"NV12", *b"YU12", *b"YUYV", *b"UYVY"] {
            let wide = if code[0] == b'Y' && code != *b"YU12" || code[0] == b'U' { 2 } else { 1 };
            for between in [0, 16] {
                let format = asked(code, (32, 16), 32 * wide + between);
                let bytes = sent(code, (32, 16), format.pitch as usize);
                let seen = colours_of(&format, &bytes);
                assert!(is_near(seen[0], 0xFF0000) && is_near(seen[1], 0x0000FF), "{code:?} {between}: {seen:X?}");
                assert!(plain(&format, &bytes[..bytes.len() / 2], &mut Vec::new()).is_none());
            }
        }
    }

    #[test]
    fn jpegs_show_it_too() {
        let px: Vec<u32> = (0..40 * 24).map(|i| if i / 40 < 12 { 0xFFFF_0000 } else { 0xFF00_00FF }).collect();
        let bytes = kit::pictures::write(kit::pictures::Kind::Jpeg(95), (40, 24), &px, false, 96.0).unwrap();
        let format = asked(*b"MJPG", (40, 24), 0);
        let seen = colours_of(&format, &bytes);
        assert!(is_near(seen[0], 0xFE0000) && is_near(seen[1], 0x0000FE), "{seen:X?}");
        assert!(plain(&format, &bytes[..40], &mut Vec::new()).is_none());
        // A camera that sends something else than it said does not bring this down.
        assert!(plain(&asked(*b"MJPG", (80, 24), 0), &bytes, &mut Vec::new()).is_none());
    }
}
