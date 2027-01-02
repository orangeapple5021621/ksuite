//! Pages as they come from `scanimage`, kept as PNGs with no more colours than they have.

use crate::pdf::{self, Ink, Leaf};
use crate::picture::{Kind, Page, Seen};
use image::codecs::jpeg::{JpegEncoder, PixelDensity};
use image::ExtendedColorType;
use png::{BitDepth, ColorType, PixelDimensions, Transformations, Unit};
use std::fs::File;
use std::io::{BufReader, BufWriter, Error, Result, Write};
use std::path::Path;

const QUALITY: u8 = 90;
const INCHES_IN_A_METRE: f32 = 39.3701;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Colours {
    Black,
    Grey,
    All,
}

/// A page with a byte for each dot, or three.
struct Sheet {
    w: usize,
    h: usize,
    colours: Colours,
    px: Vec<u8>,
}

fn damaged() -> Error {
    Error::other("The page is damaged")
}

impl Sheet {
    fn each(&self) -> usize {
        if self.colours == Colours::All { 3 } else { 1 }
    }

    /// Reads what begins with `P5 2480 3508 255`, and then has the dots from the top left on.
    fn raw(bytes: &[u8]) -> Result<Self> {
        let mut at = 2;
        let mut number = || {
            while let Some(sign) = bytes.get(at) {
                match sign {
                    b'#' => at += bytes[at..].iter().position(|sign| *sign == b'\n').unwrap_or(bytes.len() - at),
                    sign if sign.is_ascii_digit() => break,
                    _ => at += 1,
                }
            }
            let long = bytes.get(at..)?.iter().take_while(|sign| sign.is_ascii_digit()).count();
            let number = std::str::from_utf8(&bytes[at..at + long]).ok()?.parse::<usize>().ok();
            at += long;
            number
        };
        let colours = match bytes.get(..2) {
            Some(b"P4") => Colours::Black,
            Some(b"P5") => Colours::Grey,
            Some(b"P6") => Colours::All,
            _ => return Err(damaged()),
        };
        let (w, h) = number().zip(number()).filter(|(w, h)| (1..1 << 20).contains(w) && (1..1 << 20).contains(h)).ok_or_else(damaged)?;
        let brightest = if colours == Colours::Black { 1 } else { number().ok_or_else(damaged)? };
        // One sign ends the numbers.
        let rest = bytes.get(at + 1..).ok_or_else(damaged)?;
        let px = match colours {
            Colours::Black => {
                let row = w.div_ceil(8);
                let rows = rest.get(..row * h).ok_or_else(damaged)?.chunks_exact(row);
                // Here the ink is the one, and there it is the nought.
                rows.flat_map(|row| (0..w).map(|x| if row[x / 8] >> (7 - x % 8) & 1 == 1 { 0 } else { 255 })).collect()
            }
            _ => {
                let count = w * h * if colours == Colours::All { 3 } else { 1 };
                // With more than 255 steps each number takes two bytes, the larger one first.
                let wide = if brightest > 255 { 2 } else { 1 };
                rest.get(..count * wide).ok_or_else(damaged)?.iter().step_by(wide).copied().collect()
            }
        };
        Ok(Self { w, h, colours, px })
    }

    fn open(file: &Path) -> Result<Self> {
        let mut decoder = png::Decoder::new(BufReader::new(File::open(file)?));
        decoder.set_transformations(Transformations::EXPAND);
        let mut reader = decoder.read_info().map_err(Error::other)?;
        let is_black = reader.info().bit_depth == BitDepth::One;
        let mut px = vec![0; reader.output_buffer_size().ok_or_else(damaged)?];
        let about = reader.next_frame(&mut px).map_err(Error::other)?;
        let colours = match about.color_type {
            ColorType::Grayscale if is_black => Colours::Black,
            ColorType::Grayscale => Colours::Grey,
            ColorType::Rgb => Colours::All,
            _ => return Err(damaged()),
        };
        Ok(Self { w: about.width as usize, h: about.height as usize, colours, px })
    }

    /// Quarters to the right.
    fn turned(self, turns: u32) -> Self {
        let (w, h) = (self.w, self.h);
        let (wide, tall) = if turns % 2 == 1 { (h, w) } else { (w, h) };
        let from = |x: usize, y: usize| match turns % 4 {
            1 => (y, h - 1 - x),
            2 => (w - 1 - x, h - 1 - y),
            _ => (w - 1 - y, x),
        };
        if turns.is_multiple_of(4) {
            return self;
        }
        let each = self.each();
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..tall {
            for x in 0..wide {
                let (x, y) = from(x, y);
                px.extend_from_slice(&self.px[(y * w + x) * each..][..each]);
            }
        }
        Self { w: wide, h: tall, px, ..self }
    }

    fn png(&self, to: impl Write, dots: f32) -> Result<()> {
        let mut encoder = png::Encoder::new(to, self.w as u32, self.h as u32);
        encoder.set_color(if self.colours == Colours::All { ColorType::Rgb } else { ColorType::Grayscale });
        encoder.set_depth(if self.colours == Colours::Black { BitDepth::One } else { BitDepth::Eight });
        let metre = (dots * INCHES_IN_A_METRE).round() as u32;
        encoder.set_pixel_dims(Some(PixelDimensions { xppu: metre, yppu: metre, unit: Unit::Meter }));
        let mut writer = encoder.write_header().map_err(Error::other)?;
        let bits = |row: &[u8]| -> Vec<u8> { row.chunks(8).map(|dots| dots.iter().enumerate().fold(0, |byte, (i, dot)| byte | (dot >> 7) << (7 - i))).collect() };
        if self.colours == Colours::Black {
            writer.write_image_data(&self.px.chunks_exact(self.w).flat_map(bits).collect::<Vec<u8>>())
        } else {
            writer.write_image_data(&self.px)
        }.map_err(Error::other)?;
        writer.finish().map_err(Error::other)
    }

    fn jpeg(&self, to: impl Write, dots: f32) -> Result<()> {
        let mut encoder = JpegEncoder::new_with_quality(to, QUALITY);
        encoder.set_pixel_density(PixelDensity::dpi(dots as u16));
        let kind = if self.colours == Colours::All { ExtendedColorType::Rgb8 } else { ExtendedColorType::L8 };
        encoder.encode(&self.px, self.w as u32, self.h as u32, kind).map_err(Error::other)
    }

    /// Each dot is the middle of all that it stands for.
    fn smaller(&self, w: usize, h: usize) -> Vec<u32> {
        let each = self.each();
        let parts = |from: usize, to: usize| -> Vec<(usize, usize)> { (0..to).map(|i| (i * from / to, ((i + 1) * from).div_ceil(to).max(i * from / to + 1).min(from))).collect() };
        let columns = parts(self.w, w);
        let mut px = Vec::with_capacity(w * h);
        for (top, bottom) in parts(self.h, h) {
            for (left, right) in &columns {
                let mut sums = [0u32; 3];
                for y in top..bottom {
                    let row = &self.px[(y * self.w + left) * each..(y * self.w + right) * each];
                    row.chunks_exact(each).for_each(|dot| (0..each).for_each(|i| sums[i] += dot[i] as u32));
                }
                let count = ((bottom - top) * (right - left)) as u32;
                let [r, g, b] = if each == 3 { sums } else { [sums[0]; 3] }.map(|sum| sum / count);
                px.push(0xFF00_0000 | r << 16 | g << 8 | b);
            }
        }
        px
    }
}

/// Makes what came from the scanner smaller without losing anything.
pub fn pack(from: &Path, to: &Path, dots: f32) -> Result<()> {
    Sheet::raw(&std::fs::read(from)?)?.png(BufWriter::new(File::create(to)?), dots)?;
    std::fs::remove_file(from)
}

/// The page as large as fits, in the pixels of the screen. A first look is shown as it came.
pub fn see(page: &Path, turns: u32, room: (i32, i32)) -> Result<Seen> {
    let is_raw = page.extension().is_some_and(|ending| ending == "pnm");
    let sheet = if is_raw { Sheet::raw(&std::fs::read(page)?)? } else { Sheet::open(page)? };
    let room = if turns % 2 == 1 { (room.1, room.0) } else { room };
    let by = (room.0.max(1) as f32 / sheet.w as f32).min(room.1.max(1) as f32 / sheet.h as f32);
    let (w, h) = (((sheet.w as f32 * by) as usize).max(1), ((sheet.h as f32 * by) as usize).max(1));
    let bytes: Vec<u8> = sheet.smaller(w, h).iter().flat_map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8]).collect();
    let small = Sheet { w, h, colours: Colours::All, px: bytes }.turned(turns);
    let px = small.px.chunks_exact(3).map(|dot| 0xFF00_0000 | (dot[0] as u32) << 16 | (dot[1] as u32) << 8 | dot[2] as u32).collect();
    Ok(Seen { w: small.w as i32, h: small.h as i32, px })
}

pub fn leaf(page: &Page) -> Result<Leaf> {
    let sheet = Sheet::open(&page.file)?.turned(page.turns);
    let mut bytes = Vec::new();
    let ink = match sheet.colours {
        Colours::Black => {
            sheet.png(&mut bytes, page.dots)?;
            Ink::Black(pdf::rows_of(&bytes))
        }
        colours => {
            sheet.jpeg(&mut bytes, page.dots)?;
            if colours == Colours::Grey { Ink::Grey(bytes) } else { Ink::Colour(bytes) }
        }
    };
    Ok(Leaf { w: sheet.w as u32, h: sheet.h as u32, dots: page.dots, ink })
}

/// A page as one picture, turned as it was wanted.
pub fn write_page(page: &Page, to: &Path, kind: Kind) -> Result<()> {
    let sheet = Sheet::open(&page.file)?.turned(page.turns);
    let mut to = BufWriter::new(File::create(to)?);
    if kind == Kind::Jpeg { sheet.jpeg(&mut to, page.dots) } else { sheet.png(&mut to, page.dots) }?;
    to.flush()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The top left quarter is dark, the rest is light. As a scanner sends it, with so many bits for each dot.
    pub fn scanned(w: usize, h: usize, bits: usize) -> Vec<u8> {
        let is_dark = |x: usize, y: usize| x < w / 2 && y < h / 2;
        let dots = |y: usize| (0..w).map(move |x| is_dark(x, y));
        match bits {
            1 => [format!("P4\n# SANE data follows\n{w} {h}\n").into_bytes(), (0..h).flat_map(|y| dots(y).collect::<Vec<_>>().chunks(8).map(|eight| eight.iter().enumerate().fold(0, |byte, (i, dark)| byte | (*dark as u8) << (7 - i))).collect::<Vec<u8>>()).collect()].concat(),
            8 => [format!("P5\n# SANE data follows\n{w} {h}\n255\n").into_bytes(), (0..h).flat_map(|y| dots(y).map(|dark| if dark { 20 } else { 240 })).collect()].concat(),
            _ => [format!("P6\n# SANE data follows\n{w} {h}\n255\n").into_bytes(), (0..h).flat_map(|y| dots(y).flat_map(|dark| if dark { [200, 20, 20] } else { [240, 240, 240] })).collect()].concat(),
        }
    }

    /// Its size, and how many dots an inch has.
    pub fn measured(picture: &Path) -> ((u32, u32), f64) {
        let bytes = std::fs::read(picture).unwrap();
        let flat = kit::pictures::read(&bytes).unwrap();
        ((flat.w as u32, flat.h as u32), flat.dpi.round() as f64)
    }

    #[test]
    fn two_bytes_for_each_dot_are_read_too() {
        let sheet = Sheet::raw(b"P5 2 1 65535\n\x80\x12\xFF\xFF").unwrap();
        assert_eq!((sheet.w, sheet.h, sheet.px), (2, 1, vec![0x80, 0xFF]));
        assert!(Sheet::raw(b"P5 2 1 65535\n\x80\x12\xFF").is_err() && Sheet::raw(b"P6 9").is_err() && Sheet::raw(b"").is_err());
    }
}
