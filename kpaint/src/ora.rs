//! Pictures with layers in the OpenRaster format, which Krita, GIMP and others read as well: a zip file with a
//! list of layers and a PNG for each.

use crate::area::Area;
use crate::blend::Blend;
use crate::files;
use crate::picture::{Layer, Picture, State};
use crate::plane::Plane;
use std::io::{Error, Result};

const KIND: &[u8] = b"image/openraster";

fn check(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let (mut c, mut bit) = (i as u32, 0);
            while bit < 8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 };
                bit += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |c, byte| TABLE[(c as u8 ^ byte) as usize] ^ c >> 8)
}

/// A zip file whose contents are not packed once more; pictures are already.
#[derive(Default)]
struct Zip {
    bytes: Vec<u8>,
    list: Vec<u8>,
    count: u16,
}

impl Zip {
    fn add(&mut self, name: &str, data: &[u8]) {
        let mut head = Vec::new();
        let long = data.len() as u32;
        // Version, flags, not packed, time, day (1980-01-01), check sum, both sizes, length of the name, nothing extra.
        [20u16, 0, 0, 0, 0x21].iter().for_each(|x| head.extend(x.to_le_bytes()));
        [check(data), long, long].iter().for_each(|x| head.extend(x.to_le_bytes()));
        [name.len() as u16, 0].iter().for_each(|x| head.extend(x.to_le_bytes()));
        let at = self.bytes.len() as u32;
        self.bytes.extend(b"PK\x03\x04");
        self.bytes.extend(&head);
        self.bytes.extend(name.as_bytes());
        self.bytes.extend(data);
        self.list.extend(b"PK\x01\x02\x14\0");
        self.list.extend(&head);
        self.list.extend([0; 10]);
        self.list.extend(at.to_le_bytes());
        self.list.extend(name.as_bytes());
        self.count += 1;
    }

    fn end(mut self) -> Vec<u8> {
        let at = self.bytes.len() as u32;
        self.bytes.extend(&self.list);
        self.bytes.extend(b"PK\x05\x06\0\0\0\0");
        [self.count; 2].iter().for_each(|x| self.bytes.extend(x.to_le_bytes()));
        [self.list.len() as u32, at].iter().for_each(|x| self.bytes.extend(x.to_le_bytes()));
        self.bytes.extend([0; 2]);
        self.bytes
    }
}

/// One file in a zip.
fn find(zip: &[u8], name: &str) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u16::from_le_bytes(zip.get(at..at + 2)?.try_into().ok()?) as usize);
    let long = |at: usize| Some(u32::from_le_bytes(zip.get(at..at + 4)?.try_into().ok()?) as usize);
    let end = (0..zip.len().saturating_sub(21)).rev().take(66_000).find(|at| zip[*at..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (word(end + 10)?, long(end + 16)?);
    for _ in 0..count {
        if !zip.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (packed, size, whole, name_long) = (word(at + 10)?, long(at + 20)?, long(at + 24)?, word(at + 28)?);
        if zip.get(at + 46..at + 46 + name_long)? == name.as_bytes() {
            let head = long(at + 42)?;
            let start = head + 30 + word(head + 26)? + word(head + 28)?;
            let data = zip.get(start..start + size)?;
            const MOST: usize = 1 << 30;
            return match packed {
                0 => Some(data.to_vec()),
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, whole.min(MOST)).ok(),
                _ => None,
            };
        }
        at += 46 + name_long + word(at + 30)? + word(at + 32)?;
    }
    None
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

pub fn write(state: &State, dpi: f32) -> Result<Vec<u8>> {
    let mut zip = Zip::default();
    zip.add("mimetype", KIND);
    let mut list = String::new();
    for (at, layer) in state.layers.iter().enumerate().rev() {
        let area = Some(layer.plane.bounds()).filter(|area| !area.is_empty()).unwrap_or(Area::of(1, 1));
        let file = format!("data/layer{at}.png");
        let way = Blend::ALL[layer.how as usize].2;
        let seen = if layer.visible { "visible" } else { "hidden" };
        let chosen = if at == state.at { " selected=\"true\"" } else { "" };
        list += &format!(
            "  <layer name=\"{}\" src=\"{file}\" x=\"{}\" y=\"{}\" opacity=\"{:.4}\" visibility=\"{seen}\" composite-op=\"{way}\"{chosen}/>\n",
            escaped(&layer.name), area.x0, area.y0, layer.strength as f32 / 255.0
        );
        zip.add(&file, &files::png(area.w(), area.h(), &layer.plane.read(area), dpi)?);
    }
    let (w, h, dpi) = (state.w, state.h, dpi.round() as u32);
    let stack = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<image version=\"0.0.3\" w=\"{w}\" h=\"{h}\" xres=\"{dpi}\" yres=\"{dpi}\">\n <stack>\n{list} </stack>\n</image>\n");
    zip.add("stack.xml", stack.as_bytes());
    let whole = state.merged(state.whole());
    let (small_w, small_h, small) = crate::sizes::thumb(|x, y| whole[y as usize * w + x as usize], (w, h), 256.min(w.max(h)));
    let small: Vec<u32> = small.into_iter().map(crate::blend::dry).collect();
    zip.add("Thumbnails/thumbnail.png", &files::png(small_w, small_h, &small, 96.0)?);
    zip.add("mergedimage.png", &files::png(w, h, &whole, dpi as f32)?);
    Ok(zip.end())
}

/// The values in the tags of a list of layers. Groups are opened up, and their own values are left out.
fn tags(stack: &str) -> impl Iterator<Item = (&str, impl Fn(&str) -> Option<String> + '_)> {
    stack.split('<').skip(1).filter_map(|tag| {
        let tag = tag.split_once('>')?.0;
        let name = tag.split([' ', '\n', '\t', '\r', '/']).next()?;
        let value = move |wanted: &str| {
            let at = [" ", "\n", "\t"].iter().find_map(|gap| tag.find(&format!("{gap}{wanted}=")))?;
            let rest = &tag[at + wanted.len() + 2..];
            let quote = rest.chars().next()?;
            rest[1..].split(quote).next().map(plain)
        };
        Some((name, value))
    })
}

pub fn read(bytes: &[u8], name: &str) -> Result<Picture> {
    let broken = || Error::other("This OpenRaster file is damaged.");
    if find(bytes, "mimetype").as_deref().map(<[u8]>::trim_ascii) != Some(KIND) {
        return Err(broken());
    }
    let stack = String::from_utf8(find(bytes, "stack.xml").ok_or_else(broken)?).map_err(|_| broken())?;
    let (mut size, mut dpi, mut layers, mut at) = (None, 96.0, Vec::new(), None);
    for (tag, value) in tags(&stack) {
        let number = |name: &str| value(name).and_then(|text| text.parse::<f32>().ok());
        if tag == "image" {
            const MOST: f32 = 65_536.0;
            size = number("w").zip(number("h")).filter(|(w, h)| *w >= 1.0 && *h >= 1.0 && *w <= MOST && *h <= MOST).map(|(w, h)| (w as usize, h as usize));
            dpi = number("xres").filter(|dpi| *dpi > 0.0).unwrap_or(96.0);
        }
        if let ("layer", Some((w, h))) = (tag, size) {
            // Only layers of pixels are understood.
            let Some(file) = value("src").and_then(|src| find(bytes, &src)) else { continue };
            let Ok(found) = files::decode(&file) else { continue };
            let (x, y) = (number("x").unwrap_or(0.0) as i32, number("y").unwrap_or(0.0) as i32);
            let mut plane = Plane::new(w, h);
            plane.write(Area::of(found.w, found.h).moved(x, y), &found.px);
            let way = value("composite-op").unwrap_or_default();
            if value("selected").as_deref() == Some("true") {
                at = Some(layers.len());
            }
            layers.push(Layer {
                id: layers.len() as u32 + 1,
                name: value("name").filter(|name| !name.is_empty()).unwrap_or_else(|| "Layer".into()),
                plane,
                visible: value("visibility").as_deref() != Some("hidden"),
                strength: (number("opacity").unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round() as u8,
                how: Blend::ALL.iter().find(|(.., known)| *known == way).map_or(Blend::Normal, |(how, ..)| *how),
            });
        }
    }
    let ((w, h), false) = (size.ok_or_else(broken)?, layers.is_empty()) else { return Err(broken()) };
    let count = layers.len();
    layers.reverse();
    let mut picture = Picture::new(w, h, layers, name);
    if let Some(at) = at {
        picture.state.at = count - 1 - at;
    }
    picture.dpi = dpi;
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_survive_in_a_file() {
        let mut picture = Picture::blank(300, 200, 0xFFFF_FFFF);
        let mut layer = picture.new_layer("Ink & \"paper\" <1>");
        layer.plane.edit(Area::new(100, 50, 140, 90), |x, _, row| row.iter_mut().zip(x..).for_each(|(p, x)| *p = 0x8000_00FF | (x as u32) << 16));
        (layer.how, layer.strength, layer.visible) = (Blend::Glow, 77, false);
        picture.add_layer(layer);
        let empty = picture.new_layer("Empty");
        picture.add_layer(empty);
        picture.state.at = 1;
        let bytes = write(&picture.state, 144.0).unwrap();
        assert_eq!(&bytes[30..54], [b"mimetype".as_slice(), KIND].concat(), "others look for it there");
        let again = read(&bytes, "again").unwrap();
        assert_eq!((again.state.w, again.state.h, again.state.at, again.dpi), (300, 200, 1, 144.0));
        for (a, b) in picture.state.layers.iter().zip(&again.state.layers) {
            assert_eq!((&a.name, a.how, a.strength, a.visible), (&b.name, b.how, b.strength, b.visible));
            assert_eq!(a.plane.read(a.plane.area()), b.plane.read(b.plane.area()), "{}", a.name);
        }
        assert!(read(&bytes[..bytes.len() - 30], "").is_err() && read(b"nothing", "").is_err());
        assert_eq!(check(b"123456789"), 0xCBF4_3926);
    }
}
