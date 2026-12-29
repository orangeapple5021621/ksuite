//! Reads Photoshop files with their layers, as far as they are made of pixels in red, green and blue or grey.

use crate::area::Area;
use crate::blend::Blend;
use crate::pdn::Reader;
use crate::picture::{Layer, Picture};
use crate::plane::Plane;

struct Head {
    w: usize,
    h: usize,
    /// Bytes of one value.
    deep: usize,
    grey: bool,
}

fn blending(key: &[u8]) -> Blend {
    match key {
        b"mul " => Blend::Multiply,
        b"dark" => Blend::Darken,
        b"idiv" => Blend::Burn,
        b"scrn" => Blend::Screen,
        b"lite" => Blend::Lighten,
        b"div " => Blend::Dodge,
        b"lddg" => Blend::Add,
        b"over" => Blend::Overlay,
        b"sLit" => Blend::SoftLight,
        b"hLit" => Blend::HardLight,
        b"diff" => Blend::Difference,
        b"smud" => Blend::Exclusion,
        b"hue " => Blend::Hue,
        b"sat " => Blend::Saturation,
        b"colr" => Blend::Colour,
        b"lum " => Blend::Luminosity,
        _ => Blend::Normal,
    }
}

/// Rows packed by counting what repeats.
fn unpack(input: &mut Reader, longs: &[usize], wide: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(longs.len() * wide);
    for long in longs {
        let mut row = Reader { rest: input.take(*long)? };
        let end = out.len() + wide;
        while out.len() < end {
            match row.byte()? as i8 {
                -128 => {}
                count @ 0.. => out.extend(row.take(count as usize + 1)?),
                count => {
                    let byte = row.byte()?;
                    out.extend(std::iter::repeat_n(byte, (1 - count as isize) as usize));
                }
            }
        }
        out.truncate(end);
    }
    Some(out)
}

/// The values of one channel, one byte each.
fn channel(bytes: &[u8], w: usize, h: usize, deep: usize, large: bool) -> Option<Vec<u8>> {
    let mut input = Reader { rest: bytes };
    let wide = w * deep;
    let mut raw = match input.short()? {
        0 => input.take(wide * h)?.to_vec(),
        1 => {
            let longs = (0..h).map(|_| if large { input.big().map(|x| x as usize) } else { input.short().map(|x| x as usize) }).collect::<Option<Vec<_>>>()?;
            unpack(&mut input, &longs, wide)?
        }
        kind @ (2 | 3) => {
            let mut raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(input.rest, wide * h).ok()?;
            if kind == 3 {
                raw.chunks_mut(wide.max(1)).for_each(|row| undo_steps(row, deep));
            }
            raw
        }
        _ => return None,
    };
    raw.resize(wide * h, 0);
    Some(if deep == 1 { raw } else { raw.chunks_exact(deep).map(|value| value[0]).collect() })
}

/// Every value was written as the step from the one before.
fn undo_steps(row: &mut [u8], deep: usize) {
    if deep == 1 {
        (1..row.len()).for_each(|at| row[at] = row[at].wrapping_add(row[at - 1]));
    } else {
        for at in (2..row.len().saturating_sub(1)).step_by(2) {
            let value = u16::from_be_bytes([row[at], row[at + 1]]).wrapping_add(u16::from_be_bytes([row[at - 2], row[at - 1]]));
            row[at..at + 2].copy_from_slice(&value.to_be_bytes());
        }
    }
}

fn join(count: usize, grey: bool, find: impl Fn(i16) -> Option<Vec<u8>>) -> Option<Vec<u32>> {
    let first = find(0)?;
    let (second, third) = if grey { (None, None) } else { (Some(find(1)?), Some(find(2)?)) };
    let clear = find(-1);
    let one = |all: &Option<Vec<u8>>, at: usize, other: u8| all.as_ref().map_or(other, |all| all[at]);
    Some((0..count).map(|at| u32::from_be_bytes([one(&clear, at, 255), first[at], one(&second, at, first[at]), one(&third, at, first[at])])).collect())
}

fn layer(input: &mut Reader, head: &Head, large: bool) -> Option<(Layer, Area, Vec<(i16, usize)>, bool)> {
    let side = |input: &mut Reader| input.big().map(|x| x as i32);
    let (y0, x0, y1, x1) = (side(input)?, side(input)?, side(input)?, side(input)?);
    let count = input.short()?;
    let mut channels = Vec::new();
    for _ in 0..count {
        let id = input.short()? as i16;
        if large {
            input.big()?;
        }
        channels.push((id, input.big()? as usize));
    }
    input.take(4)?;
    let how = blending(input.take(4)?);
    let (strength, _, flags, _) = (input.byte()?, input.byte()?, input.byte()?, input.byte()?);
    let long = input.big()? as usize;
    let mut more = Reader { rest: input.take(long)? };
    for _ in 0..2 {
        let skip = more.big()? as usize;
        more.take(skip)?;
    }
    let short = more.byte()? as usize;
    let mut name = String::from_utf8_lossy(more.take(short)?).into_owned();
    more.take((4 - (short + 1) % 4) % 4)?;
    // Groups are layers without pixels.
    let mut is_group = false;
    while more.rest.len() >= 12 {
        more.take(4)?;
        let key = more.take(4)?;
        let long = more.big()? as usize;
        let Some(data) = more.take(long) else { break };
        if long % 2 == 1 {
            more.take(1);
        }
        match key {
            b"luni" => {
                let units: Vec<u16> = data.get(4..)?.chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
                name = String::from_utf16_lossy(&units).trim_end_matches('\0').to_string();
            }
            b"lsct" | b"lsdk" => is_group = true,
            _ => {}
        }
    }
    let hidden = flags & 2 != 0;
    let layer = Layer { id: 0, name, plane: Plane::new(head.w, head.h), visible: !hidden, strength, how };
    Some((layer, Area::new(x0, y0, x1, y1), channels, is_group))
}

fn layers(bytes: &[u8], head: &Head, large: bool) -> Option<Vec<Layer>> {
    let mut input = Reader { rest: bytes };
    if large {
        input.big()?;
    }
    let long = input.big()? as usize;
    let mut input = Reader { rest: input.take(long)? };
    let count = (input.short()? as i16).unsigned_abs();
    let found = (0..count).map(|_| layer(&mut input, head, large)).collect::<Option<Vec<_>>>()?;
    let mut all = Vec::new();
    for (mut layer, area, channels, is_group) in found {
        const MOST: usize = 65_536;
        let mut parts = Vec::new();
        for (id, long) in channels {
            parts.push((id, input.take(long)?));
        }
        if is_group {
            continue;
        }
        if !area.is_empty() && area.w() <= MOST && area.h() <= MOST {
            let find = |wanted: i16| parts.iter().find(|(id, _)| *id == wanted).and_then(|(_, bytes)| channel(bytes, area.w(), area.h(), head.deep, large));
            layer.plane.write(area, &join(area.count(), head.grey, find)?);
        }
        layer.id = all.len() as u32 + 1;
        all.push(layer);
    }
    Some(all)
}

pub fn read(bytes: &[u8], name: &str) -> Option<Picture> {
    let mut input = Reader { rest: bytes.strip_prefix(b"8BPS")? };
    let large = input.short()? == 2;
    input.take(6)?;
    let channels = input.short()? as usize;
    let (h, w) = (input.big()? as usize, input.big()? as usize);
    let (bits, mode) = (input.short()?, input.short()?);
    let head = Head { w, h, deep: bits as usize / 8, grey: mode == 1 };
    const MOST: usize = 65_536;
    if !matches!(bits, 8 | 16) || !matches!(mode, 1 | 3) || !(1..=MOST).contains(&w) || !(1..=MOST).contains(&h) {
        return None;
    }
    for _ in 0..2 {
        let long = input.big()? as usize;
        input.take(long)?;
    }
    if large {
        input.big()?;
    }
    let long = input.big()? as usize;
    let part = input.take(long)?;
    let mut all = if long > 4 { layers(part, &head, large).unwrap_or_default() } else { Vec::new() };
    if all.is_empty() {
        // Everything together is there as well, one channel after the other.
        let kind = input.short()?;
        let wide = w * head.deep;
        let raw = match kind {
            0 => input.take(wide * h * channels)?.to_vec(),
            1 => {
                let longs = (0..h * channels).map(|_| if large { input.big().map(|x| x as usize) } else { input.short().map(|x| x as usize) }).collect::<Option<Vec<_>>>()?;
                unpack(&mut input, &longs, wide)?
            }
            _ => return None,
        };
        let colours = if head.grey { 1 } else { 3 };
        let find = |id: i16| {
            let at = if id < 0 { colours } else { id as usize };
            (at < channels).then(|| raw.get(at * wide * h..(at + 1) * wide * h)).flatten().map(|raw| raw.chunks_exact(head.deep).map(|value| value[0]).collect())
        };
        let px = join(w * h, head.grey, find)?;
        all.push(Layer { id: 1, name: "Background".into(), plane: Plane::from_pixels(w, h, &px), visible: true, strength: 255, how: Blend::Normal });
    }
    Some(Picture::new(w, h, all, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(out: &mut Vec<u8>, x: u16) {
        out.extend(x.to_be_bytes());
    }

    fn long(out: &mut Vec<u8>, x: u32) {
        out.extend(x.to_be_bytes());
    }

    /// A small file with one packed layer at 2, 1.
    fn file() -> Vec<u8> {
        let mut out = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        word(&mut out, 3);
        [6, 8].iter().for_each(|x| long(&mut out, *x));
        [8, 3].iter().for_each(|x| word(&mut out, *x));
        [0, 0].iter().for_each(|x| long(&mut out, *x));
        let mut info = Vec::new();
        word(&mut info, 1);
        [1, 2, 3, 7].iter().for_each(|x| long(&mut info, *x));
        word(&mut info, 4);
        for id in [-1i16, 0, 1, 2] {
            word(&mut info, id as u16);
            long(&mut info, 2 + 2 * 2 + 2 * 2);
        }
        info.extend(b"8BIMmul \x80\0\x02\0");
        let mut more = Vec::new();
        [0, 0].iter().for_each(|x| long(&mut more, *x));
        more.extend(b"\x03Ink");
        long(&mut info, more.len() as u32);
        info.extend(more);
        for value in [255, 10, 20, 30] {
            word(&mut info, 1);
            [2, 2].iter().for_each(|x| word(&mut info, *x));
            // Five times the same, twice.
            info.extend([(-4i8) as u8, value, (-4i8) as u8, value]);
        }
        long(&mut out, info.len() as u32 + 4);
        long(&mut out, info.len() as u32);
        out.extend(info);
        out
    }

    #[test]
    fn a_layer_is_read() {
        let picture = read(&file(), "x").unwrap();
        let layer = picture.state.layer();
        assert_eq!((picture.state.w, picture.state.h, layer.name.as_str(), layer.how, layer.strength, layer.visible), (8, 6, "Ink", Blend::Multiply, 128, false));
        assert_eq!(layer.plane.bounds(), Area::new(2, 1, 7, 3));
        assert_eq!(layer.plane.at(4, 2), 0xFF0A_141E);
        let bytes = file();
        (0..bytes.len()).for_each(|cut| _ = read(&bytes[..cut], ""));
    }

    #[test]
    fn steps_are_undone() {
        let mut row = [1, 2, 3, 250];
        undo_steps(&mut row, 1);
        assert_eq!(row, [1, 3, 6, 0]);
        let mut wide = [0, 255, 0, 1];
        undo_steps(&mut wide, 2);
        assert_eq!(wide, [0, 255, 1, 0]);
    }
}
