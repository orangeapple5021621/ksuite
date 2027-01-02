//! Draws the sheets after what their standard says, ECMA-388: a page is a tree of shapes, letters and canvases in XML.

use crate::charset;
use crate::sheets::INCH;
use kwrite::pack::Pack;
use resvg::tiny_skia::{Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, MaskType, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke, StrokeDash, Transform};
use roxmltree::{Document, Node};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use svgtypes::{SimplePathSegment, SimplifyingPathParser};
use ttf_parser::{Face, GlyphId, OutlineBuilder};
use windows::core::Result;

const UTF_8: u32 = 65001;
/// Nobody prints larger pictures of a page, only files that want to fill the memory.
const MOST: f32 = 120e6;
/// How deep canvases and patterns may lie in each other.
const DEEPEST: usize = 40;

pub struct Sheets {
    bytes: Vec<u8>,
    pages: Vec<Page>,
    fonts: RefCell<HashMap<String, Option<Rc<Vec<u8>>>>>,
}

/// Where it is in the file, and how large.
struct Page {
    place: String,
    w: f32,
    h: f32,
}

impl Sheets {
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        let pages = pages(&Pack::open(&bytes)?)?;
        (!pages.is_empty()).then(|| Self { bytes, pages, fonts: RefCell::default() })
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// How wide and high a page is, in points of a usual screen.
    pub fn size(&self, at: usize) -> (f32, f32) {
        self.pages.get(at).map_or((1.0, 1.0), |page| (page.w, page.h))
    }

    /// A page as large as `zoom` says, as pixels on white.
    pub fn draw(&self, at: usize, zoom: f32) -> Result<(Vec<u32>, i32, i32)> {
        let page = self.pages.get(at).ok_or("There is no such page")?;
        let (w, h) = ((page.w * zoom).round().max(1.0), (page.h * zoom).round().max(1.0));
        let mut sheet = Some(()).filter(|()| w * h < MOST).and_then(|()| Pixmap::new(w as u32, h as u32)).ok_or("The page is too large")?;
        sheet.fill(Color::WHITE);
        self.within(page, |scene, root| {
            let area = Rect::from_xywh(0.0, 0.0, w, h)?;
            scene.parts(&mut sheet, root, &Set { by: Transform::from_scale(zoom, zoom), area, mask: None });
            Some(())
        });
        let pixels = sheet.pixels().iter().map(|pixel| 0xFF00_0000 | (pixel.red() as u32) << 16 | (pixel.green() as u32) << 8 | pixel.blue() as u32).collect();
        Ok((pixels, w as i32, h as i32))
    }

    /// What is written on a page, and where.
    pub fn words(&self, at: usize) -> Vec<(f32, f32, String)> {
        let found = self.pages.get(at).and_then(|page| {
            self.within(page, |scene, root| {
                let is_shown = |node: &Node| node.ancestors().skip(1).filter(Node::is_element).all(|above| ["Canvas", "FixedPage"].contains(&above.tag_name().name()));
                let letters = root.descendants().filter(|node| node.tag_name().name() == "Glyphs" && is_shown(node));
                let word = |node: Node| {
                    let by = node.ancestors().filter_map(|own| scene.turn(own, "RenderTransform")).fold(Transform::identity(), |inner, outer| inner.post_concat(outer));
                    let mut at = Point::from_xy(number(node, "OriginX")?, number(node, "OriginY")?);
                    by.map_point(&mut at);
                    let words = written(node).to_string();
                    (!words.trim().is_empty()).then_some((at.x, at.y, words))
                };
                Some(letters.filter_map(word).collect())
            })
        });
        found.unwrap_or_default()
    }

    /// Reads a page and everything that it takes its colours from.
    fn within<T>(&self, page: &Page, then: impl FnOnce(&Scene, Node) -> Option<T>) -> Option<T> {
        let pack = Pack::open(&self.bytes)?;
        let text = text_of(&pack, &page.place)?;
        let own = Document::parse(&text).ok()?;
        let places: Vec<String> = own.descendants().filter(|node| node.tag_name().name() == "ResourceDictionary").filter_map(|node| node.attribute("Source")).map(|source| place_of(&page.place, source)).collect();
        let texts: Vec<(String, String)> = places.into_iter().filter_map(|place| Some((place.clone(), text_of(&pack, &place)?))).collect();
        let shelves: Vec<(&str, Document)> = texts.iter().filter_map(|(place, text)| Some((place.as_str(), Document::parse(text).ok()?))).collect();
        let scene = Scene { pack: &pack, page: &page.place, shelves: &shelves, fonts: &self.fonts, pictures: RefCell::default(), window: RefCell::default(), depth: Cell::new(0) };
        then(&scene, own.root_element())
    }
}

/// Every page of every document in the file.
fn pages(pack: &Pack) -> Option<Vec<Page>> {
    const USUAL: (f32, f32) = (816.0, 1056.0);
    let links = text_of(pack, "_rels/.rels")?;
    let links = Document::parse(&links).ok()?;
    let start = links.descendants().find(|link| link.attribute("Type").is_some_and(|kind| kind.ends_with("/fixedrepresentation")))?.attribute("Target")?;
    let sources = |place: &str, name: &str| -> Vec<String> {
        let text = text_of(pack, place).unwrap_or_default();
        let Ok(list) = Document::parse(&text) else { return Vec::new() };
        list.descendants().filter(|node| node.tag_name().name() == name).filter_map(|node| Some(place_of(place, node.attribute("Source")?))).collect()
    };
    let documents = sources(&place_of("", start), "DocumentReference");
    let places = documents.iter().flat_map(|document| sources(document, "PageContent"));
    let page = |place: String| {
        let size = text_of(pack, &place).and_then(|text| size_of(&text)).unwrap_or(USUAL);
        Page { place, w: size.0, h: size.1 }
    };
    Some(places.map(page).collect())
}

/// Only what the page says first is read.
fn size_of(text: &str) -> Option<(f32, f32)> {
    let text = &text[text.find("<FixedPage")?..];
    let head = text[..text.find('>')?].trim_end_matches('/');
    let head = format!("{head}/>");
    let page = Document::parse(&head).ok()?;
    let side = |name| number(page.root_element(), name).filter(|long| (1.0..1e5).contains(long));
    Some((side("Width")?, side("Height")?))
}

fn text_of(pack: &Pack, place: &str) -> Option<String> {
    pack.read(place).map(|bytes| charset::decode(&bytes, None, UTF_8))
}

/// Where something is in the file that is named beside the part at `from`.
fn place_of(from: &str, name: &str) -> String {
    let name = plain(name);
    let whole = match name.strip_prefix('/') {
        Some(whole) => whole.to_string(),
        None => format!("{}/{name}", from.rsplit_once('/').map_or("", |(folder, _)| folder)),
    };
    let mut steps: Vec<&str> = Vec::new();
    for step in whole.split('/') {
        match step {
            "" | "." => {}
            ".." => _ = steps.pop(),
            step => steps.push(step),
        }
    }
    steps.join("/")
}

/// Undoes `%20`.
fn plain(name: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = name.as_bytes();
    while let Some((&first, more)) = rest.split_first() {
        let digits = more.get(..2).and_then(|two| std::str::from_utf8(two).ok()).and_then(|two| u8::from_str_radix(two, 16).ok());
        match digits.filter(|_| first == b'%') {
            Some(byte) => {
                bytes.push(byte);
                rest = &more[2..];
            }
            None => {
                bytes.push(first);
                rest = more;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn number(node: Node, name: &str) -> Option<f32> {
    node.attribute(name)?.trim().parse().ok().filter(|number: &f32| number.is_finite())
}

fn numbers(text: &str) -> Vec<f32> {
    text.split([',', ' ', '\t', '\r', '\n']).filter(|part| !part.is_empty()).map_while(|part| part.parse().ok().filter(|number: &f32| number.is_finite())).collect()
}

fn point(text: &str) -> Option<Point> {
    let [x, y] = numbers(text)[..] else { return None };
    Some(Point::from_xy(x, y))
}

/// The left upper corner, and how wide and high.
fn frame(text: &str) -> Option<[f32; 4]> {
    <[f32; 4]>::try_from(numbers(text)).ok().filter(|[_, _, w, h]| *w > 0.0 && *h > 0.0)
}

/// What letters stand for. A text that begins with a brace has two more before it.
fn written<'a>(node: Node<'a, '_>) -> &'a str {
    let text = node.attribute("UnicodeString").unwrap_or_default();
    text.strip_prefix("{}").unwrap_or(text)
}

/// Colours are written in hexadecimal, in parts of light, or for a printer's own inks.
fn colour(text: &str) -> Option<Color> {
    let text = text.trim();
    if let Some(digits) = text.strip_prefix('#') {
        let value = u32::from_str_radix(digits, 16).ok()?;
        let value = if digits.len() == 6 { value | 0xFF00_0000 } else { value };
        let [alpha, red, green, blue] = value.to_be_bytes();
        return Some(Color::from_rgba8(red, green, blue, alpha));
    }
    let of = |parts: &[f32]| {
        let part = |at: usize| parts.get(at).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        Color::from_rgba(part(1), part(2), part(3), part(0))
    };
    if let Some(parts) = text.strip_prefix("sc#") {
        let light = |part: f32| if part <= 0.003_130_8 { part * 12.92 } else { 1.055 * part.powf(1.0 / 2.4) - 0.055 };
        let parts = numbers(parts);
        let (alpha, parts) = if parts.len() == 3 { (1.0, &parts[..]) } else { (*parts.first()?, &parts[1..]) };
        return of(&[&[alpha], &parts.iter().map(|part| light(*part)).collect::<Vec<_>>()[..]].concat());
    }
    let parts = numbers(text.strip_prefix("ContextColor ")?.trim_start().split_once(' ')?.1);
    match parts[..] {
        [alpha, grey] => of(&[alpha, grey, grey, grey]),
        [alpha, cyan, magenta, yellow, black] => of(&[alpha, (1.0 - cyan) * (1.0 - black), (1.0 - magenta) * (1.0 - black), (1.0 - yellow) * (1.0 - black)]),
        _ => of(&parts),
    }
}

/// Lines as they are written in short: nearly as in SVG, with the rule for what is inside before them.
fn lines(text: &str) -> Option<(Path, FillRule)> {
    let text = text.trim_start();
    let (rule, text) = match text.strip_prefix(['F', 'f']).map(str::trim_start) {
        Some(rest) if rest.starts_with('1') => (FillRule::Winding, &rest[1..]),
        Some(rest) => (FillRule::EvenOdd, rest.strip_prefix('0').unwrap_or(rest)),
        None => (FillRule::EvenOdd, text),
    };
    let mut path = PathBuilder::new();
    for step in SimplifyingPathParser::from(text).map_while(std::result::Result::ok) {
        match step {
            SimplePathSegment::MoveTo { x, y } => path.move_to(x as f32, y as f32),
            SimplePathSegment::LineTo { x, y } => path.line_to(x as f32, y as f32),
            SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => path.cubic_to(x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32),
            SimplePathSegment::Quadratic { x1, y1, x, y } => path.quad_to(x1 as f32, y1 as f32, x as f32, y as f32),
            SimplePathSegment::ClosePath => path.close(),
        }
    }
    Some((path.finish()?, rule))
}

/// The same lines written at length, in short.
fn in_short(shape: Node) -> String {
    let mut text = String::new();
    for figure in shape.children().filter(|node| node.tag_name().name() == "PathFigure") {
        text += &format!("M{} ", figure.attribute("StartPoint").unwrap_or("0,0"));
        for part in figure.children().filter(Node::is_element) {
            let told = |name| part.attribute(name).unwrap_or_default();
            let is = |name| told(name).eq_ignore_ascii_case("true") as u8;
            text += &match part.tag_name().name() {
                "PolyLineSegment" => format!("L{} ", told("Points")),
                "PolyBezierSegment" => format!("C{} ", told("Points")),
                "PolyQuadraticBezierSegment" => format!("Q{} ", told("Points")),
                "ArcSegment" => format!("A{} {} {} {} {} ", told("Size"), told("RotationAngle"), is("IsLargeArc"), told("SweepDirection").eq_ignore_ascii_case("Clockwise") as u8, told("Point")),
                _ => String::new(),
            };
        }
        if figure.attribute("IsClosed").is_some_and(|is| is.eq_ignore_ascii_case("true")) {
            text += "Z ";
        }
    }
    text
}

/// What applies to a part of a page: how it lies on the sheet, and what of it is seen.
#[derive(Clone)]
struct Set {
    by: Transform,
    /// Nothing is seen outside of it. In pixels.
    area: Rect,
    mask: Option<Rc<Mask>>,
}

/// What something is filled with.
enum Ink {
    Plain(Color),
    Shade(Shader<'static>),
    /// Pixels, how they lie, and what is beside them: the same again, or nothing outside of these lines.
    Tile(Pixmap, Transform, SpreadMode, Option<Path>),
}

/// Something that is said in words, or by a part of its own.
#[derive(Clone, Copy)]
enum Told<'a> {
    Words(&'a str),
    Part(Node<'a, 'a>),
}

struct Scene<'a> {
    pack: &'a Pack<'a>,
    page: &'a str,
    /// What the page takes from other parts of the file, by their places.
    shelves: &'a [(&'a str, Document<'a>)],
    fonts: &'a RefCell<HashMap<String, Option<Rc<Vec<u8>>>>>,
    pictures: RefCell<HashMap<String, Option<Rc<(Pixmap, f32)>>>>,
    /// The mask for the last area that something stuck out of.
    window: RefCell<Option<(Rect, Rc<Mask>)>>,
    depth: Cell<usize>,
}

impl<'a> Scene<'a> {
    fn told<'b>(&'b self, node: Node<'b, 'b>, name: &str) -> Option<Told<'b>> {
        let Some(words) = node.attribute(name) else {
            let long = format!("{}.{name}", node.tag_name().name());
            return node.children().find(|part| part.tag_name().name() == long)?.first_element_child().map(Told::Part);
        };
        match words.trim().strip_prefix("{StaticResource").and_then(|rest| rest.strip_suffix('}')) {
            Some(key) => self.kept(node, key.trim()).map(Told::Part),
            None => Some(Told::Words(words)),
        }
    }

    /// Something with a name that is kept for several parts of a page, by the closest one around this.
    fn kept<'b>(&'b self, node: Node<'b, 'b>, key: &str) -> Option<Node<'b, 'b>> {
        let holders = node.ancestors().flat_map(|above| above.children().filter(|part| part.tag_name().name().ends_with(".Resources")));
        let shelves = holders.flat_map(|holder| holder.children()).filter(|part| part.tag_name().name() == "ResourceDictionary");
        shelves.into_iter().find_map(|shelf| {
            let shelf = match shelf.attribute("Source") {
                Some(source) => {
                    let place = place_of(self.page, source);
                    self.shelves.iter().find(|(known, _)| *known == place)?.1.root_element()
                }
                None => shelf,
            };
            let is_it = |part: &Node| part.attributes().any(|own| own.name() == "Key" && own.value() == key);
            shelf.children().find(is_it)
        })
    }

    fn turn(&self, node: Node, name: &str) -> Option<Transform> {
        let words = match self.told(node, name)? {
            Told::Words(words) => words,
            Told::Part(part) => part.attribute("Matrix")?,
        };
        let [a, b, c, d, e, f] = numbers(words)[..] else { return None };
        Some(Transform::from_row(a, b, c, d, e, f))
    }

    fn shape(&self, node: Node, name: &str) -> Option<(Path, FillRule)> {
        match self.told(node, name)? {
            Told::Words(words) => lines(words),
            Told::Part(part) => {
                let (path, rule) = part.attribute("Figures").map_or_else(|| lines(&in_short(part)), lines)?;
                let rule = match part.attribute("FillRule") {
                    Some("NonZero") => FillRule::Winding,
                    Some(_) => FillRule::EvenOdd,
                    None => rule,
                };
                let path = match self.turn(part, "Transform") {
                    Some(by) => path.transform(by)?,
                    None => path,
                };
                Some((path, rule))
            }
        }
    }

    /// Goes one deeper, unless it is too deep already.
    fn deeper(&self, job: impl FnOnce()) {
        if self.depth.get() < DEEPEST {
            self.depth.set(self.depth.get() + 1);
            job();
            self.depth.set(self.depth.get() - 1);
        }
    }

    fn parts(&self, sheet: &mut Pixmap, holder: Node, set: &Set) {
        for node in holder.children().filter(|node| ["Canvas", "Path", "Glyphs"].contains(&node.tag_name().name())) {
            self.deeper(|| _ = self.part(sheet, node, set));
        }
    }

    fn part(&self, sheet: &mut Pixmap, node: Node, set: &Set) -> Option<()> {
        let by = self.turn(node, "RenderTransform").map_or(set.by, |own| set.by.pre_concat(own));
        let mut set = Set { by, ..set.clone() };
        if let Some((path, rule)) = self.shape(node, "Clip") {
            self.cut(sheet, &mut set, &path, rule)?;
        }
        let clear = number(node, "Opacity").unwrap_or(1.0).clamp(0.0, 1.0);
        let veil = self.told(node, "OpacityMask");
        let has_one_ink = node.tag_name().name() == "Glyphs" || node.tag_name().name() == "Path" && !(self.told(node, "Fill").is_some() && self.told(node, "Stroke").is_some());
        if veil.is_none() && (clear == 1.0 || has_one_ink) {
            return self.put(sheet, node, &set, clear);
        }
        // Drawn by itself first, as its parts do not shine through each other.
        let mut layer = Pixmap::new(sheet.width(), sheet.height())?;
        self.put(&mut layer, node, &set, 1.0);
        if let Some(veil) = veil {
            let mut shown = Pixmap::new(sheet.width(), sheet.height())?;
            let whole = PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, sheet.width() as f32, sheet.height() as f32)?).transform(set.by.invert()?)?;
            let open = Set { mask: None, ..set };
            self.fill(&mut shown, &whole, FillRule::Winding, &self.ink(veil, &open)?, 1.0, &open);
            layer.apply_mask(&Mask::from_pixmap(shown.as_ref(), MaskType::Alpha));
        }
        sheet.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint { opacity: clear, ..PixmapPaint::default() }, Transform::identity(), None);
        Some(())
    }

    fn put(&self, sheet: &mut Pixmap, node: Node, set: &Set, clear: f32) -> Option<()> {
        match node.tag_name().name() {
            "Canvas" => self.parts(sheet, node, set),
            "Path" => {
                let (path, rule) = self.shape(node, "Data")?;
                if let Some(ink) = self.told(node, "Fill").and_then(|told| self.ink(told, set)) {
                    self.fill(sheet, &path, rule, &ink, clear, set);
                }
                if let Some(ink) = self.told(node, "Stroke").and_then(|told| self.ink(told, set)) {
                    self.stroke(sheet, &path, &pen(node), &ink, clear, set);
                }
            }
            _ => {
                let ink = self.ink(self.told(node, "Fill")?, set)?;
                let (path, bold) = self.letters(node)?;
                self.fill(sheet, &path, FillRule::Winding, &ink, clear, set);
                if let Some(width) = bold {
                    self.stroke(sheet, &path, &Stroke { width, ..Stroke::default() }, &ink, clear, set);
                }
            }
        }
        Some(())
    }

    /// Nothing is seen outside of these lines any more. `None` if nothing is left.
    fn cut(&self, sheet: &Pixmap, set: &mut Set, path: &Path, rule: FillRule) -> Option<()> {
        let real = path.clone().transform(set.by)?;
        let bounds = real.bounds();
        let area = set.area.intersect(&bounds)?;
        let is_corner = |point: &Point| {
            let is_close = |a: f32, b: f32| (a - b).abs() < 0.05;
            (is_close(point.x, bounds.left()) || is_close(point.x, bounds.right())) && (is_close(point.y, bounds.top()) || is_close(point.y, bounds.bottom()))
        };
        if !(real.len() <= 7 && real.points().len() <= 5 && real.points().iter().all(is_corner)) {
            let mask = match &set.mask {
                Some(mask) => {
                    let mut mask = Mask::clone(mask);
                    mask.intersect_path(&real, rule, true, Transform::identity());
                    mask
                }
                None => {
                    let mut mask = Mask::new(sheet.width(), sheet.height())?;
                    mask.fill_path(&real, rule, true, Transform::identity());
                    mask
                }
            };
            set.mask = Some(Rc::new(mask));
        }
        set.area = area;
        Some(())
    }

    /// The mask for something that lies within `bounds`, as far as it needs one. The outer `None` says that it is not seen.
    fn mask(&self, sheet: &Pixmap, set: &Set, bounds: Rect) -> Option<Option<Rc<Mask>>> {
        set.area.intersect(&bounds)?;
        let area = set.area;
        let sticks_out = bounds.left() < area.left() - 0.05 || bounds.top() < area.top() - 0.05 || bounds.right() > area.right() + 0.05 || bounds.bottom() > area.bottom() + 0.05;
        let is_whole = area.left() <= 0.0 && area.top() <= 0.0 && area.right() >= sheet.width() as f32 && area.bottom() >= sheet.height() as f32;
        if !sticks_out || is_whole {
            return Some(set.mask.clone());
        }
        let edge = PathBuilder::from_rect(area);
        if let Some(mask) = &set.mask {
            let mut mask = Mask::clone(mask);
            mask.intersect_path(&edge, FillRule::Winding, true, Transform::identity());
            return Some(Some(Rc::new(mask)));
        }
        let mut window = self.window.borrow_mut();
        if window.as_ref().is_none_or(|(known, mask)| *known != area || (mask.width(), mask.height()) != (sheet.width(), sheet.height())) {
            let mut mask = Mask::new(sheet.width(), sheet.height())?;
            mask.fill_path(&edge, FillRule::Winding, true, Transform::identity());
            *window = Some((area, Rc::new(mask)));
        }
        Some(window.as_ref().map(|(_, mask)| mask.clone()))
    }

    fn fill(&self, sheet: &mut Pixmap, path: &Path, rule: FillRule, ink: &Ink, clear: f32, set: &Set) -> Option<()> {
        let bounds = path.clone().transform(set.by)?.bounds();
        self.paint(sheet, ink, clear, set, bounds, |sheet, paint, mask| sheet.fill_path(path, paint, rule, set.by, mask))
    }

    fn stroke(&self, sheet: &mut Pixmap, path: &Path, pen: &Stroke, ink: &Ink, clear: f32, set: &Set) -> Option<()> {
        let reach = pen.width * scale_of(set.by) * if pen.line_join == LineJoin::Miter { pen.miter_limit } else { 1.0 } + 1.0;
        let bounds = path.clone().transform(set.by)?.bounds().outset(reach, reach)?;
        self.paint(sheet, ink, clear, set, bounds, |sheet, paint, mask| sheet.stroke_path(path, paint, pen, set.by, mask))
    }

    fn paint(&self, sheet: &mut Pixmap, ink: &Ink, clear: f32, set: &Set, bounds: Rect, job: impl FnOnce(&mut Pixmap, &Paint, Option<&Mask>)) -> Option<()> {
        let mut set = set.clone();
        let shader = match ink {
            Ink::Plain(colour) => {
                let mut colour = *colour;
                colour.apply_opacity(clear);
                Shader::SolidColor(colour)
            }
            Ink::Shade(shade) => {
                let mut shade = shade.clone();
                shade.apply_opacity(clear);
                shade
            }
            Ink::Tile(tile, by, spread, edge) => {
                if let Some(edge) = edge {
                    self.cut(sheet, &mut set, edge, FillRule::Winding)?;
                }
                Pattern::new(tile.as_ref(), *spread, FilterQuality::Bilinear, clear, *by)
            }
        };
        let mask = self.mask(sheet, &set, bounds)?;
        job(sheet, &Paint { shader, ..Paint::default() }, mask.as_deref());
        Some(())
    }

    fn ink(&self, told: Told, set: &Set) -> Option<Ink> {
        let brush = match told {
            Told::Words(words) => return colour(words).map(Ink::Plain),
            Told::Part(brush) => brush,
        };
        let clear = number(brush, "Opacity").unwrap_or(1.0).clamp(0.0, 1.0);
        let by = self.turn(brush, "Transform").unwrap_or_default();
        match brush.tag_name().name() {
            "SolidColorBrush" => {
                let mut colour = colour(brush.attribute("Color")?)?;
                colour.apply_opacity(clear);
                Some(Ink::Plain(colour))
            }
            "LinearGradientBrush" | "RadialGradientBrush" => {
                let steps = self.steps(brush);
                let last = steps.last()?.1;
                let steps = steps.into_iter().map(|(at, colour)| GradientStop::new(at, colour)).collect();
                let mut shade = self.shade(brush, steps, by).unwrap_or(Shader::SolidColor(last));
                shade.apply_opacity(clear);
                Some(Ink::Shade(shade))
            }
            "ImageBrush" | "VisualBrush" => self.tile(brush, by, clear, set),
            _ => None,
        }
    }

    fn steps(&self, brush: Node) -> Vec<(f32, Color)> {
        let steps = brush.descendants().filter(|node| node.tag_name().name() == "GradientStop");
        let mut steps: Vec<(f32, Color)> = steps.filter_map(|step| Some((number(step, "Offset")?.clamp(0.0, 1.0), colour(step.attribute("Color")?)?))).collect();
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        steps
    }

    fn shade(&self, brush: Node, steps: Vec<GradientStop>, by: Transform) -> Option<Shader<'static>> {
        let mode = match brush.attribute("SpreadMethod") {
            Some("Reflect") => SpreadMode::Reflect,
            Some("Repeat") => SpreadMode::Repeat,
            _ => SpreadMode::Pad,
        };
        let told = |name| point(brush.attribute(name)?);
        if brush.tag_name().name() == "LinearGradientBrush" {
            return LinearGradient::new(told("StartPoint")?, told("EndPoint")?, steps, mode, by);
        }
        let (middle, origin) = (told("Center")?, told("GradientOrigin").or_else(|| told("Center"))?);
        let (wide, high) = (number(brush, "RadiusX")?, number(brush, "RadiusY")?);
        // An ellipse is a circle that was pressed.
        let press = high / wide;
        let origin = Point::from_xy(origin.x, middle.y + (origin.y - middle.y) / press);
        let by = by.pre_translate(0.0, middle.y).pre_scale(1.0, press).pre_translate(0.0, -middle.y);
        RadialGradient::new(origin, 0.0, middle, wide, steps, mode, by)
    }

    /// A picture or a drawing as what something is filled with.
    fn tile(&self, brush: Node, by: Transform, clear: f32, set: &Set) -> Option<Ink> {
        let [x, y, w, h] = frame(brush.attribute("Viewport")?)?;
        let box_ = frame(brush.attribute("Viewbox")?)?;
        let real = scale_of(set.by.pre_concat(by));
        let (mut tile, place) = if brush.tag_name().name() == "ImageBrush" {
            self.picture_in(brush.attribute("ImageSource")?, box_, w * real)?
        } else {
            self.drawing_in(brush, box_, (w * real, h * real))?
        };
        if clear < 1.0 {
            tile.pixels_mut().iter_mut().for_each(|pixel| *pixel = fainter(*pixel, clear));
        }
        let place = by.pre_translate(x, y).pre_scale(w / box_[2], h / box_[3]).pre_concat(place);
        let edge = || PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?).transform(by);
        Some(match brush.attribute("TileMode") {
            None | Some("None") => Ink::Tile(tile, place, SpreadMode::Pad, edge()),
            Some("FlipXY") => Ink::Tile(tile, place, SpreadMode::Reflect, None),
            Some(_) => Ink::Tile(tile, place, SpreadMode::Repeat, None),
        })
    }

    /// The part of a picture that is meant, and how its pixels lie in the box. `wide` is how many pixels of the sheet it covers.
    fn picture_in(&self, name: &str, [x, y, w, h]: [f32; 4], wide: f32) -> Option<(Pixmap, Transform)> {
        // With colours of a printer, it says which as well.
        let name = name.trim().trim_start_matches('{').trim_end_matches('}');
        let name = name.strip_prefix("ColorConvertedBitmap").map_or(name, |rest| rest.split_whitespace().next().unwrap_or_default());
        let place = place_of(self.page, name);
        let known = self.pictures.borrow().get(&place).cloned();
        let picture = known.unwrap_or_else(|| {
            let read = self.pack.read(&place).and_then(|bytes| picture(&bytes)).map(Rc::new);
            self.pictures.borrow_mut().insert(place, read.clone());
            read
        })?;
        let (whole, dots) = &*picture;
        // Windows counts in parts of an inch, whatever a picture has for an inch.
        let part = dots / INCH;
        let (left, top) = ((x * part).floor().clamp(0.0, whole.width() as f32 - 1.0), (y * part).floor().clamp(0.0, whole.height() as f32 - 1.0));
        let (right, bottom) = (((x + w) * part - 0.01).ceil().clamp(left + 1.0, whole.width() as f32), ((y + h) * part - 0.01).ceil().clamp(top + 1.0, whole.height() as f32));
        let cut = resvg::tiny_skia::IntRect::from_ltrb(left as i32, top as i32, right as i32, bottom as i32)?;
        let (mut own, mut by) = (whole.as_ref().clone_rect(cut)?, 1.0);
        while own.width() as f32 >= wide * 2.0 && own.width() > 1 && own.height() > 1 {
            own = half(&own)?;
            by *= 2.0;
        }
        Some((own, Transform::from_translate(-x, -y).pre_scale(1.0 / part, 1.0 / part).pre_translate(left, top).pre_scale(by, by)))
    }

    /// A small drawing that is as sharp as it has to be.
    fn drawing_in(&self, brush: Node, [x, y, w, h]: [f32; 4], real: (f32, f32)) -> Option<(Pixmap, Transform)> {
        const LARGEST: f32 = 4096.0;
        let (wide, high) = (real.0.ceil().clamp(1.0, LARGEST), real.1.ceil().clamp(1.0, LARGEST));
        let mut tile = Pixmap::new(wide as u32, high as u32)?;
        let by = Transform::from_scale(wide / w, high / h).pre_translate(-x, -y);
        let Told::Part(drawing) = self.told(brush, "Visual")? else { return None };
        let set = Set { by, area: Rect::from_xywh(0.0, 0.0, wide, high)?, mask: None };
        self.deeper(|| _ = self.part(&mut tile, drawing, &set));
        Some((tile, by.invert()?))
    }

    /// The outlines of a piece of text, and how thick they are drawn where the font has no bold letters.
    fn letters(&self, node: Node) -> Option<(Path, Option<f32>)> {
        let (name, number_in) = node.attribute("FontUri")?.split_once('#').map_or((node.attribute("FontUri")?, 0), |(name, at)| (name, at.parse().unwrap_or(0)));
        let bytes = self.font(&place_of(self.page, name))?;
        let face = Face::parse(&bytes, number_in).ok()?;
        let em = number(node, "FontRenderingEmSize")?;
        let by = em / face.units_per_em() as f32;
        let looks = node.attribute("StyleSimulations").unwrap_or_default();
        let (is_bold, is_slanted) = (looks.contains("Bold"), looks.contains("Italic"));
        let is_back = number(node, "BidiLevel").unwrap_or(0.0) as i32 % 2 == 1;
        let is_lying = node.attribute("IsSideways").is_some_and(|is| is.eq_ignore_ascii_case("true"));
        let (mut x, y) = (number(node, "OriginX")?, number(node, "OriginY")?);
        let mut pen = Outline { path: PathBuilder::new(), by: Transform::identity() };
        for glyph in glyphs(written(node), node.attribute("Indices").unwrap_or_default()) {
            let Some(own) = glyph.number.or_else(|| number_of(&face, glyph.letter?)) else { continue };
            let wide = face.glyph_hor_advance(own).unwrap_or(0) as f32 * by;
            let high = || face.glyph_ver_advance(own).map_or((face.ascender() - face.descender()) as f32, f32::from) * by;
            let usual = if is_lying { high() } else { wide } + if is_bold { em * 0.02 } else { 0.0 };
            let step = glyph.step.map_or(usual, |step| step * em / 100.0);
            let aside = glyph.aside * em / 100.0;
            let left = if is_back { x - step - aside } else { x + aside };
            let down = y - glyph.up * em / 100.0;
            pen.by = if is_lying {
                // Turned to the left about the middle of its upper edge.
                Transform::from_row(0.0, -by, -by, 0.0, left + face.ascender() as f32 * by, down + wide / 2.0)
            } else {
                Transform::from_row(by, 0.0, if is_slanted { by * 0.364 } else { 0.0 }, -by, left, down)
            };
            face.outline_glyph(own, &mut pen);
            x += if is_back { -step } else { step };
        }
        Some((pen.path.finish()?, is_bold.then_some(em * 0.02)))
    }

    fn font(&self, place: &str) -> Option<Rc<Vec<u8>>> {
        self.fonts.borrow_mut().entry(place.into()).or_insert_with(|| {
            let mut bytes = self.pack.read(place)?;
            unlock(&mut bytes, place);
            Some(Rc::new(bytes))
        }).clone()
    }
}

fn scale_of(by: Transform) -> f32 {
    (by.sx * by.sy - by.kx * by.ky).abs().sqrt()
}

/// Fonts may not be taken out easily: their beginning is mixed with the number that they are called by.
fn unlock(bytes: &mut [u8], place: &str) {
    let name = place.rsplit('/').next().unwrap_or_default();
    let Some((name, ending)) = name.rsplit_once('.') else { return };
    let digits: Vec<u8> = name.chars().filter_map(|digit| digit.to_digit(16)).map(|digit| digit as u8).collect();
    if !ending.eq_ignore_ascii_case("odttf") || digits.len() != 32 {
        return;
    }
    let key: Vec<u8> = digits.chunks_exact(2).map(|pair| pair[0] << 4 | pair[1]).collect();
    bytes.iter_mut().take(32).zip(key.iter().rev().cycle()).for_each(|(byte, key)| *byte ^= key);
}

fn pen(node: Node) -> Stroke {
    let width = number(node, "StrokeThickness").unwrap_or(1.0).max(0.0);
    let cap = ["StrokeStartLineCap", "StrokeEndLineCap", "StrokeDashCap"].iter().find_map(|name| node.attribute(*name));
    let mut dashes: Vec<f32> = node.attribute("StrokeDashArray").map(numbers).unwrap_or_default().into_iter().map(|long| long.max(0.0) * width).collect();
    if dashes.len() % 2 == 1 {
        dashes.extend(dashes.clone());
    }
    Stroke {
        width,
        miter_limit: number(node, "StrokeMiterLimit").unwrap_or(10.0).max(1.0),
        line_cap: match cap {
            Some("Round") => LineCap::Round,
            Some("Square" | "Triangle") => LineCap::Square,
            _ => LineCap::Butt,
        },
        line_join: match node.attribute("StrokeLineJoin") {
            Some("Round") => LineJoin::Round,
            Some("Bevel") => LineJoin::Bevel,
            _ => LineJoin::Miter,
        },
        dash: StrokeDash::new(dashes, number(node, "StrokeDashOffset").unwrap_or(0.0) * width),
    }
}

/// A picture, and how many dots it has for an inch.
fn picture(bytes: &[u8]) -> Option<(Pixmap, f32)> {
    let flat = kit::pictures::read(bytes)?;
    let mut map = Pixmap::new(flat.w as u32, flat.h as u32)?;
    for (to, from) in map.pixels_mut().iter_mut().zip(&flat.px) {
        let [alpha, red, green, blue] = from.to_be_bytes();
        *to = resvg::tiny_skia::ColorU8::from_rgba(red, green, blue, alpha).premultiply();
    }
    Some((map, if flat.dpi >= 1.0 { flat.dpi } else { INCH }))
}

/// Half as wide and high, so that nothing is left out where a picture is shown small.
fn half(whole: &Pixmap) -> Option<Pixmap> {
    let (w, h) = (whole.width() / 2, whole.height() / 2);
    let mut small = Pixmap::new(w, h)?;
    let (row, from) = (whole.width() as usize * 4, whole.data());
    for (at, part) in small.data_mut().iter_mut().enumerate() {
        let (x, y) = (at / 4 % w as usize, at / 4 / w as usize);
        let first = y * 2 * row + x * 8 + at % 4;
        *part = ([first, first + 4, first + row, first + row + 4].iter().map(|at| from[*at] as u32).sum::<u32>().div_ceil(4)).min(255) as u8;
    }
    Some(small)
}

fn fainter(pixel: resvg::tiny_skia::PremultipliedColorU8, clear: f32) -> resvg::tiny_skia::PremultipliedColorU8 {
    let part = |value: u8| (value as f32 * clear).round() as u8;
    let alpha = part(pixel.alpha());
    resvg::tiny_skia::PremultipliedColorU8::from_rgba(part(pixel.red()).min(alpha), part(pixel.green()).min(alpha), part(pixel.blue()).min(alpha), alpha).unwrap_or(pixel)
}

fn number_of(face: &Face, letter: char) -> Option<GlyphId> {
    face.glyph_index(letter).or_else(|| {
        // Fonts of signs keep them in a place of their own.
        let tables = face.tables().cmap?.subtables;
        tables.into_iter().find_map(|table| table.glyph_index(letter as u32).or_else(|| table.glyph_index(0xF000 + letter as u32)))
    })
}

/// A drawing of a letter: its number in the font or what it is, and in hundredths of its size how far it is to the next one
/// and how far it is moved.
#[derive(Default, PartialEq, Debug)]
struct Glyph {
    number: Option<GlyphId>,
    letter: Option<char>,
    step: Option<f32>,
    aside: f32,
    up: f32,
}

/// Goes through a text together with what is said about its letters: `(2:1)36,50,0,10;` takes two letters for one drawing.
fn glyphs(text: &str, told: &str) -> Vec<Glyph> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut told = Some(told).filter(|told| !told.is_empty()).into_iter().flat_map(|told| told.split(';'));
    let (mut at, mut more) = (0, 0usize);
    let mut all = Vec::new();
    loop {
        let own = told.next();
        if own.is_none() && at >= units.len() {
            return all;
        }
        let own = own.unwrap_or_default().trim();
        let (cluster, own) = match own.strip_prefix('(').and_then(|rest| rest.split_once(')')) {
            Some((cluster, rest)) => (Some(cluster), rest),
            None => (None, own),
        };
        let left = units.get(at..).unwrap_or_default();
        let letter = char::decode_utf16(left.iter().copied()).next().and_then(std::result::Result::ok);
        if more > 0 {
            more -= 1;
        } else {
            let (codes, drawings) = match cluster {
                Some(cluster) => {
                    let (codes, drawings) = cluster.split_once(':').unwrap_or((cluster, "1"));
                    (codes.parse().unwrap_or(1), drawings.parse().unwrap_or(1))
                }
                None => (letter.map_or(1, char::len_utf16), 1usize),
            };
            at += codes.max(1);
            more = drawings.saturating_sub(1);
        }
        let mut parts = own.split(',').map(str::trim);
        let number = parts.next().and_then(|number| number.parse().ok()).map(GlyphId);
        let mut measure = || parts.next().and_then(|part| part.parse::<f32>().ok()).filter(|part| part.is_finite());
        all.push(Glyph { number, letter, step: measure(), aside: measure().unwrap_or(0.0), up: measure().unwrap_or(0.0) });
    }
}

/// Takes the outlines of letters, which fonts draw upwards.
struct Outline {
    path: PathBuilder,
    by: Transform,
}

impl Outline {
    fn at(&self, x: f32, y: f32) -> Point {
        let mut point = Point::from_xy(x, y);
        self.by.map_point(&mut point);
        point
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let to = self.at(x, y);
        self.path.move_to(to.x, to.y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.at(x, y);
        self.path.line_to(to.x, to.y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (pull, to) = (self.at(x1, y1), self.at(x, y));
        self.path.quad_to(pull.x, pull.y, to.x, to.y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (first, second, to) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(first.x, first.y, second.x, second.y, to.x, to.y);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kwrite::pack::pack;

    /// A file with one page of a hundred by a hundred points.
    fn file(inside: &str, others: &[(&str, &[u8])]) -> Vec<u8> {
        let list = |body: &str| body.as_bytes().to_vec();
        let mut parts = vec![
            ("_rels/.rels".to_string(), list(r#"<Relationships><Relationship Type="http://schemas.microsoft.com/xps/2005/06/fixedrepresentation" Target="/Seq.fdseq"/></Relationships>"#)),
            ("Seq.fdseq".into(), list(r#"<FixedDocumentSequence><DocumentReference Source="Documents/1/Doc.fdoc"/></FixedDocumentSequence>"#)),
            ("Documents/1/Doc.fdoc".into(), list(r#"<FixedDocument><PageContent Source="Pages/1.fpage"/></FixedDocument>"#)),
            ("Documents/1/Pages/1.fpage/[0].last.piece".into(), list(&format!(r#"<FixedPage Width="100" Height="100" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">{inside}</FixedPage>"#))),
        ];
        parts.extend(others.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())));
        pack(&parts)
    }

    /// The colours at some places of that page.
    fn seen<const N: usize>(inside: &str, others: &[(&str, &[u8])], places: [(usize, usize); N]) -> [u32; N] {
        let sheets = Sheets::open(file(inside, others)).unwrap();
        assert_eq!((sheets.count(), sheets.size(0)), (1, (100.0, 100.0)));
        let (pixels, w, h) = sheets.draw(0, 2.0).unwrap();
        assert_eq!((w, h), (200, 200));
        places.map(|(x, y)| pixels[y * 2 * 200 + x * 2] & 0xFF_FFFF)
    }

    #[test]
    fn shapes_lie_where_they_belong() {
        let inside = r##"
            <Path Data="M 10,10 L 30,10 30,30 10,30 Z" Fill="#FF0000"/>
            <Path Data="F1 M 40,10 H 60 V 30 H 40 Z M 45,15 H 55 V 25 H 45 Z" Fill="#8000FF00"/>
            <Path Stroke="#0000FF" StrokeThickness="4" Data="M 10,50 L 90,50"/>
            <Canvas RenderTransform="1,0,0,1,0,40" Clip="M 0,20 L 50,20 50,40 0,40 Z"><Path Fill="#00FF00" Data="M 40,20 H 80 V 40 H 40 Z"/></Canvas>
            <Path Fill="sc#1,0,0,0"><Path.Data><PathGeometry><PathFigure StartPoint="70,10" IsClosed="true"><PolyLineSegment Points="90,10 90,30"/></PathFigure></PathGeometry></Path.Data></Path>"##;
        let colours = seen(inside, &[], [(20, 20), (50, 20), (42, 12), (50, 50), (45, 70), (60, 70), (85, 14), (74, 28), (5, 5)]);
        assert_eq!(colours, [0xFF0000, 0x7FFF7F, 0x7FFF7F, 0x0000FF, 0x00FF00, 0xFFFFFF, 0x000000, 0xFFFFFF, 0xFFFFFF]);
    }

    #[test]
    fn what_shines_through_does_so_as_a_whole() {
        let inside = r##"<Canvas Opacity="0.5"><Path Fill="#FF0000" Data="M 0,0 H 60 V 60 H 0 Z"/><Path Fill="#0000FF" Data="M 30,30 H 90 V 90 H 30 Z"/></Canvas>"##;
        assert_eq!(seen(inside, &[], [(10, 10), (45, 45), (80, 80)]), [0xFF8080, 0x8080FF, 0x8080FF]);
    }

    #[test]
    fn colours_come_from_elsewhere() {
        let shelf = r##"<ResourceDictionary xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"><SolidColorBrush x:Key="a" Color="#00FF00"/></ResourceDictionary>"##;
        let inside = r##"<FixedPage.Resources><ResourceDictionary Source="/Shelf.dict"/></FixedPage.Resources>
            <Canvas><Canvas.Resources><ResourceDictionary><SolidColorBrush x:Key="b" Color="#0000FF"/></ResourceDictionary></Canvas.Resources>
                <Path Fill="{StaticResource a}" Data="M 0,0 H 20 V 20 H 0 Z"/><Path Fill="{StaticResource b}" Data="M 30,0 H 50 V 20 H 30 Z"/></Canvas>
            <Path Data="M 0,50 H 100 V 70 H 0 Z"><Path.Fill><LinearGradientBrush MappingMode="Absolute" StartPoint="0,0" EndPoint="100,0"><LinearGradientBrush.GradientStops><GradientStop Color="#000000" Offset="0"/><GradientStop Color="#FFFFFF" Offset="1"/></LinearGradientBrush.GradientStops></LinearGradientBrush></Path.Fill></Path>"##;
        let [first, second, dark, light] = seen(inside, &[("Shelf.dict", shelf.as_bytes())], [(10, 10), (40, 10), (5, 60), (95, 60)]);
        assert_eq!([first, second], [0x00FF00, 0x0000FF]);
        assert!(dark & 0xFF < 0x20 && light & 0xFF > 0xE0);
    }

    #[test]
    fn pictures_and_drawings_fill_shapes() {
        // Left half red, right half blue, two dots for what Windows counts as one.
        let px: Vec<u32> = (0..64 * 32).map(|at| if at % 64 < 32 { 0xFFFF_0000 } else { 0xFF00_00FF }).collect();
        let picture = kit::pictures::write(kit::pictures::Kind::Png, (64, 32), &px, false, 192.0).unwrap();
        let inside = r##"
            <Path Data="M 0,0 H 50 V 40 H 0 Z"><Path.Fill><ImageBrush ImageSource="/Resources/a%20b.png" Viewbox="0,0,32,16" Viewport="0,0,40,20" ViewboxUnits="Absolute" ViewportUnits="Absolute" TileMode="None"/></Path.Fill></Path>
            <Path Data="M 60,0 H 100 V 20 H 60 Z"><Path.Fill><ImageBrush ImageSource="../../../Resources/a%20b.png" Viewbox="16,0,16,16" Viewport="60,0,10,10" TileMode="Tile"/></Path.Fill></Path>
            <Path Data="M 0,50 H 40 V 90 H 0 Z"><Path.Fill><VisualBrush Viewbox="0,0,10,10" Viewport="0,50,20,20" TileMode="Tile"><VisualBrush.Visual><Path Fill="#00FF00" Data="M 0,0 H 5 V 10 H 0 Z"/></VisualBrush.Visual></VisualBrush></Path.Fill></Path>"##;
        let colours = seen(inside, &[("Resources/a b.png", &picture)], [(10, 10), (30, 10), (45, 10), (10, 30), (65, 15), (95, 5), (5, 60), (15, 60), (25, 80), (35, 80)]);
        assert_eq!(colours, [0xFF0000, 0x0000FF, 0xFFFFFF, 0xFFFFFF, 0x0000FF, 0x0000FF, 0x00FF00, 0xFFFFFF, 0x00FF00, 0xFFFFFF]);
    }

    #[test]
    fn letters_say_which_drawings_they_need() {
        let plain = |letter, number: Option<u16>| Glyph { letter: Some(letter), number: number.map(GlyphId), ..Glyph::default() };
        assert_eq!(glyphs("ab", ""), [plain('a', None), plain('b', None)]);
        assert_eq!(glyphs("ab", "5;"), [plain('a', Some(5)), plain('b', None)]);
        assert_eq!(glyphs("fix", "(2:1)191,50.5;,40,3,-4"), [Glyph { step: Some(50.5), ..plain('f', Some(191)) }, Glyph { step: Some(40.0), aside: 3.0, up: -4.0, ..plain('x', None) }]);
        assert_eq!(glyphs("éa", "(1:2)7;8;9").iter().map(|glyph| glyph.number.map_or(0, |own| own.0)).collect::<Vec<_>>(), [7, 8, 9]);
        assert_eq!(glyphs("", "3;4").len(), 2);
        assert_eq!(glyphs("😀", "").len(), 1);
    }

    #[test]
    fn places_and_colours_are_understood() {
        assert_eq!(place_of("Documents/1/Pages/1.fpage", "../../../Resources/a%20b.png"), "Resources/a b.png");
        assert_eq!(place_of("Documents/1/Pages/1.fpage", "/a/./b"), "a/b");
        assert_eq!(place_of("a", "100%"), "100%");
        let parts = |text: &str| colour(text).map(|colour| colour.to_color_u8()).map(|colour| [colour.red(), colour.green(), colour.blue(), colour.alpha()]);
        assert_eq!(parts("#102030"), Some([16, 32, 48, 255]));
        assert_eq!(parts("#80102030"), Some([16, 32, 48, 128]));
        assert_eq!(parts("sc#1, 1, 0, 0"), Some([255, 0, 0, 255]));
        assert_eq!(parts("ContextColor /p.icc 1, 0, 1, 1, 0"), Some([255, 0, 0, 255]));
        assert_eq!((parts("red"), parts("")), (None, None));
    }

    #[test]
    fn fonts_are_unlocked_by_their_names() {
        let mut bytes: Vec<u8> = (0..40).collect();
        let before = bytes.clone();
        unlock(&mut bytes, "Resources/Fonts/00112233-4455-6677-8899-AABBCCDDEEFF.odttf");
        assert_eq!((bytes[0], bytes[15], bytes[16], bytes[32]), (0xFF, 15, 16 ^ 0xFF, 32));
        unlock(&mut bytes, "00112233-4455-6677-8899-aabbccddeeff.ODTTF");
        assert_eq!(bytes, before);
    }

    #[test]
    fn damaged_pages_do_no_harm() {
        let inside = r##"<Canvas Opacity="0.5" Clip="M 0,0 L 9,9 0,9 Z"><Path Fill="#FF0000" StrokeDashArray="1 2" Stroke="#00FF00" Data="M 0,0 C 1,2 3,4 5,6 A 5,5 0 1 0 60,60 Z"/><Glyphs UnicodeString="ab" Indices="(1:2)3,4;5" FontUri="/a.ttf" FontRenderingEmSize="9" OriginX="1" OriginY="2" Fill="#123456"/></Canvas>"##;
        for cut in 0..inside.len() {
            for other in ["", "\"", "9999999999", "-"] {
                let bent = format!("{}{other}{}", &inside[..cut], &inside[cut + 1..]);
                let sheets = Sheets::open(file(&bent, &[("a.ttf", &[0, 1, 0, 0, 0, 9])])).unwrap();
                let _ = (sheets.draw(0, 0.3), sheets.words(0));
            }
        }
        let deep = format!("{}{}", "<Canvas>".repeat(3000), "</Canvas>".repeat(3000));
        assert!(Sheets::open(file(&deep, &[])).unwrap().draw(0, 1.0).is_ok());
    }
}
