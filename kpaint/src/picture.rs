//! A picture: its layers, what is chosen in it, and everything that can be undone.

use crate::area::Area;
use crate::blend::{compose, dry, mix, part, Blend, Sheet};
use crate::mask::{Edge, Mask};
use crate::path::Turn;
use crate::plane::Plane;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Layer {
    /// Stays the same as long as the layer exists.
    pub id: u32,
    pub name: String,
    pub plane: Plane,
    pub visible: bool,
    pub strength: u8,
    pub how: Blend,
}

/// All that undoing brings back. A copy shares its pixels with the original.
#[derive(Clone)]
pub struct State {
    pub w: usize,
    pub h: usize,
    pub layers: Vec<Layer>,
    pub at: usize,
    pub chosen: Option<Arc<Mask>>,
}

struct Step {
    name: String,
    glyph: &'static str,
    state: State,
    bytes: usize,
}

pub struct Picture {
    pub state: State,
    steps: Vec<Step>,
    step: usize,
    /// The step that is in the file, if it can still be reached.
    saved: Option<usize>,
    ids: u32,
    pub path: Option<PathBuf>,
    pub name: String,
    /// Dots per inch, as the file says.
    pub dpi: f32,
    /// Everything together, multiplied with its alpha.
    flat: Vec<u32>,
    stale: Area,
    edges: Option<Arc<Vec<Edge>>>,
}

/// How much memory old steps may take.
const MOST_BYTES: usize = 1200 << 20;
const MOST_STEPS: usize = 300;

impl State {
    pub fn whole(&self) -> Area {
        Area::of(self.w, self.h)
    }

    pub fn layer(&self) -> &Layer {
        &self.layers[self.at]
    }

    pub fn plane(&mut self) -> &mut Plane {
        &mut self.layers[self.at].plane
    }

    /// The part that tools and effects may change.
    pub fn reach(&self) -> Area {
        self.chosen.as_ref().map_or(self.whole(), |mask| mask.area)
    }

    fn sheets(&self) -> Vec<Sheet<'_>> {
        self.layers.iter().filter(|layer| layer.visible).map(|layer| Sheet { plane: &layer.plane, how: layer.how, strength: layer.strength }).collect()
    }

    /// All visible layers in `area`, as plain colours.
    pub fn merged(&self, area: Area) -> Vec<u32> {
        let inside = area.and(self.whole());
        let mut whole = vec![0; self.w * self.h];
        compose(&self.sheets(), inside, &mut whole, self.w);
        let flat = Plane::from_pixels(self.w, self.h, &whole);
        let mut px = flat.read(area);
        crate::area::rows(&mut px, area.w(), |_, row| row.iter_mut().for_each(|p| *p = dry(*p)));
        px
    }

    /// Puts new pixels into the current layer, as far as they are chosen.
    pub fn put(&mut self, area: Area, px: &[u32]) {
        let (wide, chosen) = (area.w(), self.chosen.clone());
        self.plane().edit(area, |x, y, row| {
            let start = (y - area.y0) as usize * wide + (x - area.x0) as usize;
            let new = &px[start..start + row.len()];
            match &chosen {
                None => row.copy_from_slice(new),
                Some(mask) => {
                    if let Some((from, much)) = mask.row(x, y, row.len()) {
                        row[from..].iter_mut().zip(&new[from..]).zip(much).for_each(|((old, new), a)| *old = mix(*old, *new, *a as u32));
                    }
                }
            }
        });
        self.plane().tidy(area);
    }

    /// Every layer through `each`, which gets the pixels and gives them back in the new size.
    pub fn reshape(&mut self, (w, h): (usize, usize), each: impl Fn(&Plane) -> Vec<u32>) {
        for layer in &mut self.layers {
            layer.plane = if layer.plane.is_empty() { Plane::new(w, h) } else { Plane::from_pixels(w, h, &each(&layer.plane)) };
        }
        (self.w, self.h, self.chosen) = (w, h, None);
    }

    /// Cuts or adds at the edges: `area` becomes the whole picture. The lowest layer is filled with `back`.
    pub fn cut(&mut self, area: Area, back: u32) {
        let old = self.whole();
        self.reshape((area.w(), area.h()), |plane| plane.read(area));
        if back >> 24 != 0 && !old.and(area).eq(&area) {
            let new = old.moved(-area.x0, -area.y0);
            if let Some(lowest) = self.layers.first_mut().filter(|layer| layer.plane.at(new.x0.max(0), new.y0.max(0)) >> 24 != 0) {
                lowest.plane.edit(Area::of(area.w(), area.h()), |x, y, row| {
                    row.iter_mut().zip(x..).filter(|(_, x)| !new.has(*x, y)).for_each(|(p, _)| *p = back);
                });
            }
        }
    }
}

impl Picture {
    pub fn new(w: usize, h: usize, layers: Vec<Layer>, name: &str) -> Self {
        let state = State { w, h, at: layers.len() - 1, layers, chosen: None };
        let ids = state.layers.iter().map(|layer| layer.id).max().unwrap_or(0);
        let first = Step { name: "Open".into(), glyph: "\u{E8E5}", state: state.clone(), bytes: 0 };
        Self { steps: vec![first], step: 0, saved: Some(0), ids, path: None, name: name.into(), dpi: 96.0, flat: vec![0; w * h], stale: state.whole(), edges: None, state }
    }

    pub fn blank(w: usize, h: usize, colour: u32) -> Self {
        let plane = if colour >> 24 == 0 { Plane::new(w, h) } else { Plane::filled(w, h, colour) };
        let mut new = Self::new(w, h, vec![Layer { id: 1, name: "Background".into(), plane, visible: true, strength: 255, how: Blend::Normal }], "Untitled");
        (new.steps[0].name, new.steps[0].glyph) = ("New picture".into(), "\u{E7C3}");
        new
    }

    pub fn from_pixels(w: usize, h: usize, px: &[u32], name: &str) -> Self {
        Self::new(w, h, vec![Layer { id: 1, name: "Background".into(), plane: Plane::from_pixels(w, h, px), visible: true, strength: 255, how: Blend::Normal }], name)
    }

    pub fn whole(&self) -> Area {
        self.state.whole()
    }

    pub fn new_layer(&mut self, name: &str) -> Layer {
        self.ids += 1;
        Layer { id: self.ids, name: name.into(), plane: Plane::new(self.state.w, self.state.h), visible: true, strength: 255, how: Blend::Normal }
    }

    /// A name that no layer has yet.
    pub fn free_name(&self, start: &str) -> String {
        (1..).map(|i| format!("{start} {i}")).find(|name| self.state.layers.iter().all(|layer| layer.name != *name)).unwrap_or_default()
    }

    // ---- how it looks ----

    /// This part has to be composed again.
    pub fn touch(&mut self, area: Area) {
        self.stale = self.stale.with(area.and(self.whole()));
    }

    pub fn touch_all(&mut self) {
        self.stale = self.whole();
        self.edges = None;
    }

    /// Everything together, and what of it is new since the last time.
    pub fn flat(&mut self) -> (&[u32], Area) {
        let count = self.state.w * self.state.h;
        if self.flat.len() != count {
            self.flat = vec![0; count];
            self.stale = self.whole();
        }
        let stale = std::mem::take(&mut self.stale);
        compose(&self.state.sheets(), stale, &mut self.flat, self.state.w);
        (&self.flat, stale)
    }

    pub fn colour_at(&self, x: i32, y: i32) -> u32 {
        if self.whole().has(x, y) { dry(self.flat[y as usize * self.state.w + x as usize]) } else { 0 }
    }

    pub fn edges(&mut self) -> Option<Arc<Vec<Edge>>> {
        if self.edges.is_none() {
            self.edges = self.state.chosen.as_ref().map(|mask| mask.edges());
        }
        self.edges.clone()
    }

    pub fn choose(&mut self, mask: Option<Mask>) {
        self.state.chosen = mask.filter(|mask| !mask.is_empty()).map(Arc::new);
        self.edges = None;
    }

    // ---- steps ----

    /// Keeps what was done since the last step, so that it can be undone.
    pub fn did(&mut self, name: &str, glyph: &'static str) {
        self.steps.truncate(self.step + 1);
        self.saved = self.saved.filter(|saved| *saved <= self.step);
        let before = &self.steps[self.step].state;
        let bytes = self.state.layers.iter().map(|layer| {
            let old = before.layers.iter().find(|old| old.id == layer.id);
            old.map_or_else(|| layer.plane.changed(&Plane::new(layer.plane.w, layer.plane.h)), |old| layer.plane.changed(&old.plane)).1
        });
        let mask = self.state.chosen.as_ref().map_or(0, |mask| mask.a.len());
        let bytes = bytes.sum::<usize>() + mask;
        self.steps.push(Step { name: name.into(), glyph, state: self.state.clone(), bytes });
        self.step += 1;
        while self.steps.len() > 2 && (self.steps.len() > MOST_STEPS || self.steps.iter().map(|step| step.bytes).sum::<usize>() > MOST_BYTES) {
            self.steps.remove(0);
            self.step -= 1;
            self.saved = self.saved.and_then(|saved| saved.checked_sub(1));
        }
    }

    pub fn steps(&self) -> impl Iterator<Item = (&str, &'static str)> {
        self.steps.iter().map(|step| (step.name.as_str(), step.glyph))
    }

    pub fn step(&self) -> usize {
        self.step
    }

    /// How it was when the last step was done, for tools that change their mind while they draw.
    pub fn before(&self) -> &State {
        &self.steps[self.step].state
    }

    pub fn go(&mut self, step: usize) {
        self.step = step.min(self.steps.len() - 1);
        self.state = self.steps[self.step].state.clone();
        self.touch_all();
    }

    pub fn undo(&mut self) -> bool {
        let can = self.step > 0;
        if can {
            self.go(self.step - 1);
        }
        can
    }

    pub fn redo(&mut self) -> bool {
        let can = self.step + 1 < self.steps.len();
        if can {
            self.go(self.step + 1);
        }
        can
    }

    pub fn is_saved(&self) -> bool {
        self.saved == Some(self.step)
    }

    pub fn was_saved(&mut self) {
        self.saved = Some(self.step);
    }

    /// Only for what was never opened from a file.
    pub fn is_untouched(&self) -> bool {
        self.steps.len() == 1 && self.path.is_none()
    }

    pub fn is_new(&mut self) {
        self.saved = None;
    }

    // ---- layers ----

    pub fn add_layer(&mut self, layer: Layer) {
        self.state.at += 1;
        self.state.layers.insert(self.state.at, layer);
        self.touch_all();
    }

    pub fn double_layer(&mut self) {
        self.ids += 1;
        let old = self.state.layer();
        let name = format!("{} copy", old.name.trim_end_matches(" copy"));
        let copy = Layer { id: self.ids, name, ..old.clone() };
        self.add_layer(copy);
    }

    pub fn remove_layer(&mut self, at: usize) -> bool {
        if self.state.layers.len() < 2 {
            return false;
        }
        self.state.layers.remove(at);
        if self.state.at > at || self.state.at == self.state.layers.len() {
            self.state.at -= 1;
        }
        self.touch_all();
        true
    }

    pub fn move_layer(&mut self, from: usize, to: usize) {
        let layer = self.state.layers.remove(from);
        self.state.layers.insert(to, layer);
        self.state.at = to;
        self.touch_all();
    }

    /// The current layer becomes part of the one below.
    pub fn merge_down(&mut self) -> bool {
        let Some(below) = self.state.at.checked_sub(1) else { return false };
        let (w, h) = (self.state.w, self.state.h);
        let mut px = vec![0; w * h];
        let (lower, upper) = (&self.state.layers[below], self.state.layer());
        let shown = |layer: &Layer| if layer.visible { layer.strength } else { 0 };
        // Its own strength stays with the lower layer.
        let sheets = [Sheet { plane: &lower.plane, how: Blend::Normal, strength: 255 }, Sheet { plane: &upper.plane, how: upper.how, strength: shown(upper) }];
        compose(&sheets, self.whole(), &mut px, w);
        crate::area::rows(&mut px, w, |_, row| row.iter_mut().for_each(|p| *p = dry(*p)));
        self.state.layers[below].plane = Plane::from_pixels(w, h, &px);
        self.state.layers.remove(self.state.at);
        self.state.at = below;
        self.touch_all();
        true
    }

    pub fn flatten(&mut self) {
        let px = self.state.merged(self.whole());
        let mut layer = self.state.layers[0].clone();
        (layer.plane, layer.visible, layer.strength, layer.how) = (Plane::from_pixels(self.state.w, self.state.h, &px), true, 255, Blend::Normal);
        (self.state.layers, self.state.at) = (vec![layer], 0);
        self.touch_all();
    }
}

/// Pixels that were lifted out of a layer, or pasted, and can be moved, turned and sized.
#[derive(Clone)]
pub struct Loose {
    pub area: Area,
    pub px: Arc<Vec<u32>>,
}

impl Loose {
    /// Takes what is chosen out of a plane.
    pub fn lift(plane: &mut Plane, mask: &Mask) -> Self {
        let area = mask.area;
        let mut px = plane.read(area);
        crate::area::rows(&mut px, area.w(), |y, row| {
            let y = area.y0 + y as i32;
            row.iter_mut().zip(mask.row(area.x0, y, area.w()).map_or(&[][..], |(_, a)| a)).for_each(|(p, a)| *p = *p & 0xFF_FFFF | part((*p >> 24) * *a as u32) << 24);
        });
        plane.edit(area, |x, y, row| {
            if let Some((from, a)) = mask.row(x, y, row.len()) {
                row[from..].iter_mut().zip(a).for_each(|(p, a)| *p = *p & 0xFF_FFFF | part((*p >> 24) * (255 - *a as u32)) << 24);
            }
        });
        Self { area, px: px.into() }
    }

    fn at(&self, x: i32, y: i32) -> u32 {
        if self.area.has(x, y) { self.px[(y - self.area.y0) as usize * self.area.w() + (x - self.area.x0) as usize] } else { 0 }
    }

    pub fn corners(&self, turn: &Turn) -> [(f32, f32); 4] {
        let Area { x0, y0, x1, y1 } = self.area;
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| turn.apply((x as f32, y as f32)))
    }

    /// Lays them over a plane, and returns where.
    pub fn drop(&self, plane: &mut Plane, turn: &Turn, smooth: bool) -> Area {
        let area = Area::around(self.corners(turn), 1.0).and(plane.area());
        let Some(back) = turn.back() else { return Area::default() };
        let is_shift = (turn.a, turn.b, turn.c, turn.d) == (1.0, 0.0, 0.0, 1.0) && turn.e.fract() == 0.0 && turn.f.fract() == 0.0;
        // When it gets smaller, every new pixel is made of several old ones.
        let shrink = ((back.a * back.a + back.b * back.b).sqrt().max((back.c * back.c + back.d * back.d).sqrt())).clamp(1.0, 8.0);
        let fine = if smooth && shrink > 1.2 { shrink.ceil() as i32 } else { 1 };
        plane.edit(area, |x, y, row| {
            for (p, x) in row.iter_mut().zip(x..) {
                let new = if is_shift {
                    self.at(x - turn.e as i32, y - turn.f as i32)
                } else if !smooth {
                    let (sx, sy) = back.apply((x as f32 + 0.5, y as f32 + 0.5));
                    self.at(sx.floor() as i32, sy.floor() as i32)
                } else {
                    let mut sum = [0u32; 4];
                    for step in 0..fine * fine {
                        let (dx, dy) = ((step % fine) as f32 + 0.5, (step / fine) as f32 + 0.5);
                        let from = back.apply((x as f32 + dx / fine as f32, y as f32 + dy / fine as f32));
                        let part = crate::blend::split(crate::sizes::between(|x, y| self.at(x, y), from.0 - 0.5, from.1 - 0.5));
                        sum.iter_mut().zip(part).for_each(|(sum, part)| *sum += part);
                    }
                    let count = (fine * fine) as u32;
                    dry(crate::blend::join(sum.map(|sum| (sum + count / 2) / count)))
                };
                if new >> 24 != 0 {
                    *p = crate::blend::lay(*p, new);
                }
            }
        });
        area
    }
}

/// A selection, turned the same way.
pub fn turned(mask: &Mask, turn: &Turn, whole: Area) -> Mask {
    let Area { x0, y0, x1, y1 } = mask.area;
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| turn.apply((x as f32, y as f32)));
    let area = Area::around(corners, 1.0).and(whole);
    let Some(back) = turn.back() else { return Mask::default() };
    Mask::from(area, |x, y| {
        let (sx, sy) = back.apply((x as f32 + 0.5, y as f32 + 0.5));
        let (sx, sy) = (sx - 0.5, sy - 0.5);
        let (fx, fy) = (sx - sx.floor(), sy - sy.floor());
        let (ix, iy) = (sx.floor() as i32, sy.floor() as i32);
        let at = |x, y| mask.at(x, y) as f32;
        let (top, low) = (at(ix, iy) * (1.0 - fx) + at(ix + 1, iy) * fx, at(ix, iy + 1) * (1.0 - fx) + at(ix + 1, iy + 1) * fx);
        (top * (1.0 - fy) + low * fy + 0.5) as u8
    })
    .trimmed()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;

    #[test]
    fn steps_go_back_and_forth() {
        let mut picture = Picture::blank(300, 200, 0xFFFF_FFFF);
        for i in 0..5 {
            picture.state.plane().edit(Area::new(i * 10, 0, i * 10 + 10, 10), |_, _, row| row.fill(RED));
            picture.did("Paint", "");
        }
        assert_eq!((picture.step(), picture.is_saved()), (5, false));
        assert!(picture.undo() && picture.undo());
        assert_eq!((picture.state.layer().plane.at(25, 5), picture.state.layer().plane.at(35, 5)), (RED, 0xFFFF_FFFF));
        assert!(picture.redo());
        assert_eq!(picture.state.layer().plane.at(35, 5), RED);
        picture.did("Other", "");
        assert!(!picture.redo());
        picture.go(0);
        assert!(picture.is_saved() && !picture.undo());
        let sum: usize = picture.steps.iter().map(|step| step.bytes).sum();
        assert_eq!(sum, 4 * 128 * 128 * 4, "every step only keeps the tile that it changed");
    }

    #[test]
    fn layers_are_merged_as_they_look() {
        let mut picture = Picture::blank(100, 100, 0xFFFF_FFFF);
        let mut layer = picture.new_layer("Layer 2");
        layer.plane.edit(Area::new(0, 0, 50, 100), |_, _, row| row.fill(0xFF80_8080));
        (layer.how, layer.strength) = (Blend::Multiply, 128);
        picture.add_layer(layer);
        let seen = picture.flat().0[10];
        assert!(picture.merge_down());
        assert_eq!((picture.state.layers.len(), picture.flat().0[10], picture.flat().0[60]), (1, seen, 0xFFFF_FFFF));
        assert!(!picture.merge_down() && !picture.remove_layer(0));
        picture.double_layer();
        picture.state.layers[1].visible = false;
        picture.flatten();
        assert_eq!((picture.state.layers.len(), picture.flat().0[10]), (1, seen));
    }

    #[test]
    fn what_is_lifted_can_be_put_elsewhere() {
        let mut plane = Plane::filled(200, 200, RED);
        let mask = Mask::full(Area::new(10, 10, 30, 30));
        let loose = Loose::lift(&mut plane, &mask);
        assert_eq!((plane.at(15, 15) >> 24, plane.at(35, 15)), (0, RED));
        let mut other = Plane::new(200, 200);
        loose.drop(&mut other, &Turn::shift(100.0, 50.0), true);
        assert_eq!((other.at(110, 60), other.at(129, 79), other.at(130, 80), other.at(15, 15)), (RED, RED, 0, 0));
        let mut double = Plane::new(200, 200);
        let turn = Turn::about((10.0, 10.0), (2.0, 2.0), 0.0);
        loose.drop(&mut double, &turn, false);
        assert_eq!(double.bounds(), Area::new(10, 10, 50, 50));
        assert_eq!(turned(&mask, &turn, Area::of(200, 200)).at(48, 48), 255);
        let half = Turn::about((10.0, 10.0), (0.25, 0.25), 0.0);
        let mut small = Plane::new(200, 200);
        loose.drop(&mut small, &half, true);
        assert_eq!((small.at(12, 12), small.at(16, 12) >> 24), (RED, 0));
    }

    #[test]
    fn the_canvas_can_be_cut_and_grown() {
        let mut picture = Picture::blank(100, 80, 0xFFFF_FFFF);
        picture.state.cut(Area::new(-10, -10, 120, 100), RED);
        assert_eq!((picture.state.w, picture.state.h), (130, 110));
        let plane = &picture.state.layer().plane;
        assert_eq!((plane.at(5, 5), plane.at(10, 10), plane.at(109, 89), plane.at(110, 89)), (RED, 0xFFFF_FFFF, 0xFFFF_FFFF, RED));
        picture.state.cut(Area::new(20, 20, 30, 25), 0);
        assert_eq!((picture.state.w, picture.state.h, picture.state.layer().plane.at(0, 0)), (10, 5, 0xFFFF_FFFF));
        assert_eq!(picture.flat().0.len(), 50);
    }
}
