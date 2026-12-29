//! Reads the pictures of Paint.NET with their layers. They hold .NET objects in Microsoft's published format
//! (MS-NRBF), followed by the pixels in compressed pieces.

use crate::blend::Blend;
use crate::picture::{Layer, Picture};
use crate::plane::Plane;
use std::collections::HashMap;

/// Reads numbers and texts one after another; None at the end of the file.
pub struct Reader<'a> {
    pub rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (first, rest) = self.rest.split_at_checked(count)?;
        self.rest = rest;
        Some(first)
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn number(&mut self) -> Option<i32> {
        self.take(4).map(|bytes| i32::from_le_bytes(bytes.try_into().unwrap()))
    }

    pub fn big(&mut self) -> Option<u32> {
        self.take(4).map(|bytes| u32::from_be_bytes(bytes.try_into().unwrap()))
    }

    pub fn short(&mut self) -> Option<u16> {
        self.take(2).map(|bytes| u16::from_be_bytes(bytes.try_into().unwrap()))
    }

    fn text(&mut self) -> Option<String> {
        let mut long = 0;
        for step in 0..5 {
            let byte = self.byte()? as usize;
            long |= (byte & 127) << (7 * step);
            if byte < 128 {
                break;
            }
        }
        self.take(long).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }
}

#[derive(Clone, Debug)]
enum Value {
    None,
    Number(i64),
    Text(String),
    /// Another object, by its number.
    Link(i32),
}

#[derive(Default, Debug)]
struct Object {
    class: String,
    fields: Vec<(String, Value)>,
    list: Vec<Value>,
}

impl Object {
    fn get(&self, name: &str) -> Option<&Value> {
        // Fields of a base class carry its name in front.
        self.fields.iter().find(|(own, _)| own.rsplit('+').next() == Some(name)).map(|(_, value)| value)
    }

    fn number(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }
}

/// What a field holds, as its class says.
#[derive(Clone, Copy)]
enum Type {
    Plain(u8),
    Record,
}

#[derive(Default)]
struct Heap {
    objects: HashMap<i32, Object>,
    order: Vec<i32>,
    shapes: HashMap<i32, (String, Vec<(String, Type)>)>,
    /// How deep records lie in each other.
    deep: u32,
}

impl Heap {
    fn read(input: &mut Reader) -> Option<Self> {
        let mut heap = Self::default();
        const END: u8 = 11;
        while *input.rest.first()? != END {
            heap.record(input)?;
        }
        input.byte()?;
        Some(heap)
    }

    fn plain(input: &mut Reader, kind: u8) -> Option<Value> {
        let whole = |bytes: &[u8]| bytes.iter().rev().fold(0i64, |all, byte| all << 8 | *byte as i64);
        Some(Value::Number(match kind {
            1 | 2 | 10 => input.byte()? as i64,
            3 => {
                let first = input.byte()?;
                input.take(first.leading_ones().saturating_sub(1) as usize)?;
                first as i64
            }
            7 | 14 => whole(input.take(2)?),
            8 => input.number()? as i64,
            15 | 11 => whole(input.take(4)?),
            6 | 9 | 12 | 13 | 16 => whole(input.take(8)?),
            5 | 18 => return input.text().map(Value::Text),
            17 => return Some(Value::None),
            _ => return None,
        }))
    }

    fn types(input: &mut Reader, count: usize) -> Option<Vec<Type>> {
        let kinds = input.take(count)?.to_vec();
        kinds.into_iter().map(|kind| Self::more(input, kind)).collect()
    }

    fn more(input: &mut Reader, kind: u8) -> Option<Type> {
        match kind {
            0 => return input.byte().map(Type::Plain),
            3 => _ = input.text()?,
            4 => _ = (input.text()?, input.number()?),
            7 => _ = input.byte()?,
            _ => {}
        }
        Some(Type::Record)
    }

    fn fill(&mut self, input: &mut Reader, id: i32, shape: i32) -> Option<Value> {
        let (class, types) = self.shapes.get(&shape)?.clone();
        let mut fields = Vec::with_capacity(types.len());
        for (name, kind) in types {
            let value = match kind {
                Type::Plain(kind) => Self::plain(input, kind)?,
                Type::Record => self.record(input)?,
            };
            fields.push((name, value));
        }
        self.keep(id, Object { class, fields, list: Vec::new() })
    }

    fn keep(&mut self, id: i32, object: Object) -> Option<Value> {
        self.objects.insert(id, object);
        self.order.push(id);
        Some(Value::Link(id))
    }

    fn list(&mut self, input: &mut Reader, id: i32, count: usize, kind: Type) -> Option<Value> {
        const MOST: usize = 1 << 20;
        if count > MOST {
            return None;
        }
        let mut list = Vec::new();
        while list.len() < count {
            match (kind, input.rest.first()?) {
                (Type::Plain(kind), _) => list.push(Self::plain(input, kind)?),
                (_, 13) => list.extend(vec![Value::None; input.take(2)?[1] as usize]),
                (_, 14) => {
                    input.byte()?;
                    let empty = input.number()? as usize;
                    list.extend(vec![Value::None; empty.min(count)]);
                }
                _ => list.push(self.record(input)?),
            }
        }
        self.keep(id, Object { list, ..Default::default() })
    }

    fn record(&mut self, input: &mut Reader) -> Option<Value> {
        const DEEPEST: u32 = 200;
        self.deep += 1;
        let value = if self.deep < DEEPEST { self.one(input) } else { None };
        self.deep -= 1;
        value
    }

    fn one(&mut self, input: &mut Reader) -> Option<Value> {
        match input.byte()? {
            0 => _ = input.take(16)?,
            1 => {
                let (id, shape) = (input.number()?, input.number()?);
                return self.fill(input, id, shape);
            }
            kind @ (4 | 5) => {
                let (id, class, count) = (input.number()?, input.text()?, input.number()? as usize);
                let names = (0..count).map(|_| input.text()).collect::<Option<Vec<_>>>()?;
                let types = Self::types(input, count)?;
                if kind == 5 {
                    input.number()?;
                }
                self.shapes.insert(id, (class, names.into_iter().zip(types).collect()));
                return self.fill(input, id, id);
            }
            6 => {
                let (id, text) = (input.number()?, input.text()?);
                self.keep(id, Object { class: text.clone(), ..Default::default() });
                return Some(Value::Text(text));
            }
            7 => {
                let (id, form, rank) = (input.number()?, input.byte()?, input.number()? as usize);
                let mut count = 1usize;
                for _ in 0..rank {
                    count = count.checked_mul(input.number()? as usize)?;
                }
                if form >= 3 {
                    input.take(rank * 4)?;
                }
                let kind = input.byte()?;
                let kind = Self::more(input, kind)?;
                return self.list(input, id, count, kind);
            }
            8 => {
                let kind = input.byte()?;
                return Self::plain(input, kind);
            }
            9 => return input.number().map(Value::Link),
            10 => return Some(Value::None),
            12 => {
                (input.number()?, input.text()?);
                return self.record(input);
            }
            15 => {
                let (id, count, kind) = (input.number()?, input.number()? as usize, input.byte()?);
                return self.list(input, id, count, Type::Plain(kind));
            }
            16 | 17 => {
                let (id, count) = (input.number()?, input.number()? as usize);
                return self.list(input, id, count, Type::Record);
            }
            _ => return None,
        }
        Some(Value::None)
    }

    fn follow(&self, object: &Object, name: &str) -> Option<&Object> {
        match object.get(name)? {
            Value::Link(id) => self.objects.get(id),
            _ => None,
        }
    }

    fn words(&self, object: &Object, name: &str) -> Option<String> {
        match object.get(name)? {
            Value::Text(text) => Some(text.clone()),
            Value::Link(id) => self.objects.get(id).map(|object| object.class.clone()),
            _ => None,
        }
    }
}

fn unzip(bytes: &[u8]) -> Option<Vec<u8>> {
    // A gzip head has ten bytes, and more only if flags say so.
    let mut input = Reader { rest: bytes };
    let head = input.take(10)?;
    let flags = head[3];
    if head[..2] != [0x1F, 0x8B] {
        return None;
    }
    if flags & 4 != 0 {
        let long = input.take(2)?;
        input.take(u16::from_le_bytes([long[0], long[1]]) as usize)?;
    }
    for flag in [8, 16] {
        while flags & flag != 0 && input.byte()? != 0 {}
    }
    if flags & 2 != 0 {
        input.take(2)?;
    }
    miniz_oxide::inflate::decompress_to_vec(input.rest).ok()
}

/// The next block of pixels, which comes in pieces of the same size.
fn block(input: &mut Reader, long: usize) -> Option<Vec<u8>> {
    let is_plain = input.byte()? == 1;
    let size = input.big()? as usize;
    let mut out = vec![0; long];
    for _ in 0..long.div_ceil(size.max(1)) {
        let (at, count) = (input.big()? as usize, input.big()? as usize);
        let bytes = input.take(count)?;
        let bytes = if is_plain { bytes.to_vec() } else { unzip(bytes)? };
        out.get_mut(at * size..)?.iter_mut().zip(bytes).for_each(|(out, byte)| *out = byte);
    }
    Some(out)
}

/// The number that Paint.NET has for a way to blend, or the name of its class in older files.
fn blending(number: Option<i64>, class: &str) -> Blend {
    use Blend::*;
    const ORDER: [Blend; 14] = [Normal, Multiply, Add, Burn, Dodge, Reflect, Glow, Overlay, Difference, Negation, Lighten, Darken, Screen, Xor];
    const NAMES: [&str; 14] = ["Normal", "Multiply", "Additive", "ColorBurn", "ColorDodge", "Reflect", "Glow", "Overlay", "Difference", "Negation", "Lighten", "Darken", "Screen", "Xor"];
    let by_class = NAMES.iter().position(|name| class.contains(&format!("+{name}BlendOp")));
    by_class.or(number.map(|number| number as usize)).and_then(|at| ORDER.get(at)).copied().unwrap_or_default()
}

pub fn read(bytes: &[u8], name: &str) -> Option<Picture> {
    const MOST: i64 = 65_536;
    let mut input = Reader { rest: bytes.strip_prefix(b"PDN3")? };
    let long = input.take(3)?;
    input.take(u32::from_le_bytes([long[0], long[1], long[2], 0]) as usize)?;
    input.take(2)?;
    let heap = Heap::read(&mut input)?;
    let whole = heap.objects.values().find(|object| object.class == "PaintDotNet.Document")?;
    let (w, h) = (whole.number("width")?, whole.number("height")?);
    if !(1..=MOST).contains(&w) || !(1..=MOST).contains(&h) {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    // The pixels follow in the order in which their blocks were written down.
    let mut blocks = HashMap::new();
    for id in &heap.order {
        let object = &heap.objects[id];
        if object.class == "PaintDotNet.MemoryBlock" && object.number("deferred") == Some(1) {
            let long = object.number("length64").or(object.number("length"))?;
            blocks.insert(*id, block(&mut input, usize::try_from(long).ok().filter(|long| *long <= w * h * 5 + 65_536)?)?);
        }
    }
    let list = heap.follow(heap.follow(whole, "layers")?, "_items")?;
    let mut layers = Vec::new();
    for layer in list.list.iter().filter_map(|value| if let Value::Link(id) = value { heap.objects.get(id) } else { None }) {
        let surface = heap.follow(layer, "surface")?;
        let stride = surface.number("stride")? as usize;
        let Some(Value::Link(scan)) = surface.get("scan0") else { return None };
        let bytes = blocks.get(scan)?;
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            px.extend(bytes.get(y * stride..y * stride + w * 4)?.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])));
        }
        // What layers of every kind have, and what only those with pixels have.
        let common = heap.follow(layer, "Layer+properties").or(heap.follow(layer, "properties"));
        let sets: Vec<&Object> = layer.fields.iter().filter(|(name, _)| name.ends_with("properties")).filter_map(|(_, value)| if let Value::Link(id) = value { heap.objects.get(id) } else { None }).chain(common).collect();
        let find = |name: &str| sets.iter().find_map(|set| set.number(name));
        let mode = |set: &&Object| match set.get("blendMode") {
            Some(Value::Link(id)) => heap.objects.get(id).and_then(|mode| mode.number("value__")),
            Some(Value::Number(number)) => Some(*number),
            _ => None,
        };
        let class = sets.iter().find_map(|set| heap.follow(set, "blendOp")).map_or("", |object| object.class.as_str());
        layers.push(Layer {
            id: layers.len() as u32 + 1,
            name: sets.iter().find_map(|set| heap.words(set, "name")).unwrap_or_else(|| format!("Layer {}", layers.len() + 1)),
            plane: Plane::from_pixels(w, h, &px),
            visible: find("visible") != Some(0),
            strength: find("opacity").unwrap_or(255) as u8,
            how: blending(sets.iter().find_map(mode), class),
        });
    }
    (!layers.is_empty()).then(|| Picture::new(w, h, layers, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_files_are_turned_down() {
        assert!(read(b"", "").is_none() && read(b"PDN3", "").is_none());
        assert!(read(&[b"PDN3\x02\0\0ab\0\x01\0\x01\0\0\0".as_slice(), &[0xFF; 40]].concat(), "").is_none());
    }

    /// `PDN=file` shows what is in a real one.
    #[test]
    #[ignore]
    fn reads_a_real_one() {
        let bytes = std::fs::read(std::env::var("PDN").unwrap()).unwrap();
        for cut in [100, 30_000, bytes.len() / 2, bytes.len() - 1] {
            assert!(read(&bytes[..cut], "").is_none());
        }
        let picture = read(&bytes, "real").unwrap();
        println!("{} x {}", picture.state.w, picture.state.h);
        picture.state.layers.iter().for_each(|layer| println!("{} visible {} strength {} {:?} bounds {:?}", layer.name, layer.visible, layer.strength, layer.how, layer.plane.bounds()));
        if let Ok(out) = std::env::var("OUT") {
            let area = picture.whole();
            crate::files::save(std::path::Path::new(&out), &picture.state, area, &Default::default(), 96.0).unwrap();
        }
    }
}
