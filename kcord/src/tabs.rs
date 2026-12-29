//! Places that are open side by side, each with its own way back.

use crate::brush::{edge, Brush, Hot};
use crate::model::Id;
use kit::{theme, Rect, Spring, Stretch, Style};

/// Places that can be gone back to in one tab.
const STEPS: usize = 40;
const WIDEST: f32 = 176.0;
/// Where the tabs begin, beside the arrows.
const LEFT: f32 = 74.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Friends,
    Talk(Id),
    /// Something that a plugin made.
    Panel(u32),
}

struct Tab {
    trail: Vec<Place>,
    step: usize,
    /// How much of its width it has.
    wide: Spring,
}

pub struct Tabs {
    all: Vec<Tab>,
    now: usize,
    mark: Stretch,
    is_placed: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Self { all: vec![Tab::new(Vec::new(), 1.0)], now: 0, mark: Stretch::default(), is_placed: false }
    }
}

impl Tab {
    fn new(trail: Vec<Place>, wide: f32) -> Self {
        Self { trail, step: 0, wide: Spring { x: wide, v: 0.0, to: 1.0 } }
    }

    fn place(&self) -> Option<Place> {
        self.trail.get(self.step).copied()
    }
}

impl Tabs {
    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn place(&self) -> Option<Place> {
        self.all[self.now].place()
    }

    /// What every tab shows.
    pub fn places(&self) -> Vec<Option<Place>> {
        self.all.iter().map(Tab::place).collect()
    }

    /// The open tab shows something else now.
    pub fn went(&mut self, to: Place) {
        let tab = &mut self.all[self.now];
        if tab.place() == Some(to) {
            return;
        }
        tab.trail.truncate(tab.step + 1);
        tab.trail.push(to);
        if tab.trail.len() > STEPS {
            tab.trail.remove(0);
        }
        tab.step = tab.trail.len() - 1;
    }

    /// The step to a place that is still there, before this one or after it.
    pub fn next(&self, back: bool, is_there: impl Fn(Place) -> bool) -> Option<usize> {
        let tab = &self.all[self.now];
        let is_there = |step: &usize| is_there(tab.trail[*step]);
        if back { (0..tab.step.min(tab.trail.len())).rev().find(is_there) } else { (tab.step + 1..tab.trail.len()).find(is_there) }
    }

    pub fn walk(&mut self, step: usize) -> Option<Place> {
        self.all[self.now].step = step;
        self.place()
    }

    /// Opens a tab behind the one that is seen.
    pub fn open(&mut self, place: Place, is_shown: bool) {
        self.all.insert(self.now + 1, Tab::new(vec![place], 0.0));
        self.now += is_shown as usize;
    }

    pub fn choose(&mut self, at: usize) -> Option<Place> {
        self.now = at.min(self.all.len() - 1);
        self.place()
    }

    /// The next tab, or the one before, around the end.
    pub fn turn(&mut self, back: bool) -> Option<Place> {
        let count = self.all.len();
        self.choose((self.now + if back { count - 1 } else { 1 }) % count)
    }

    /// Closes a tab. Returns false for the last one, which stays.
    pub fn close(&mut self, at: usize) -> bool {
        if self.all.len() < 2 || at >= self.all.len() {
            return false;
        }
        self.all.remove(at);
        if self.now > at || self.now == self.all.len() {
            self.now -= 1;
        }
        true
    }

    pub fn now(&self) -> usize {
        self.now
    }

    /// Something is gone, and so are the tabs that showed it. Returns true if the open one was among them.
    pub fn forget(&mut self, place: Place) -> bool {
        let was_seen = self.place() == Some(place);
        while let Some(at) = self.all.iter().position(|tab| tab.place() == Some(place)) {
            if !self.close(at) {
                self.all[0] = Tab::new(Vec::new(), 1.0);
            }
        }
        was_seen
    }

    /// Draws the tabs into a bar that is `w` wide and `high`. `names` say what each of them shows.
    pub fn draw(&mut self, b: &mut Brush, names: &[(String, &'static str)], w: f32, high: f32) {
        const BUTTONS: f32 = 112.0;
        let step = ((w - LEFT - BUTTONS - 30.0) / names.len() as f32).min(WIDEST);
        let middle = high / 2.0;
        let mut x = LEFT;
        let mut places = Vec::new();
        for tab in &mut self.all {
            b.moving |= tab.wide.step(b.dt, 0.28, 1.0);
            let wide = step * tab.wide.x.clamp(0.0, 1.0);
            places.push(Rect::new(x, 2.0, wide, high - 4.0));
            x += wide;
        }
        let open = places[self.now];
        match self.is_placed {
            true => self.mark.go(open.x, open.right()),
            false => self.mark.jump(open.x, open.right()),
        }
        self.is_placed = true;
        b.moving |= self.mark.step(b.dt);
        let (low, end) = (self.mark.low.x, self.mark.high.x);
        b.c.fill(Rect::new(low + 1.0, 2.0, end - low - 2.0, high - 4.0), 7.0, theme::press());
        for (i, (place, (name, glyph))) in places.into_iter().zip(names).enumerate() {
            let (is_open, hot, close) = (i == self.now, Hot::Tab(i), Hot::Untab(i));
            let is_over = b.is_over(&hot) || b.is_over(&close);
            if is_over && !is_open {
                b.c.fill(Rect::new(place.x + 1.0, place.y, place.w - 2.0, place.h), 7.0, theme::hover());
            }
            if i > 0 && !is_open && i != self.now + 1 {
                b.c.fill(Rect::new(place.x, middle - 7.0, 1.0, 14.0), 0.0, edge());
            }
            b.hot.push((place, hot));
            if place.w < 40.0 {
                continue;
            }
            let ink = if is_open { theme::ink() } else { theme::muted() };
            let mark = if *glyph == "#" { Style::ui(14.0, 500) } else { Style::icon(11.5) };
            b.middle(glyph, mark, (place.x + 16.0, middle), ink);
            b.fit(name, Style::ui(12.5, if is_open { 600 } else { 500 }), (place.x + 29.0, middle - 0.5), place.w - 29.0 - if is_over { 26.0 } else { 9.0 }, ink);
            if is_over {
                b.knob(Rect::around(place.right() - 14.0, middle, 18.0, 18.0), "\u{E8BB}", 8.0, false, close);
            }
        }
        b.knob(Rect::around(x + 16.0, middle, 24.0, high - 4.0), "\u{E710}", 11.0, false, Hot::NewTab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Place = Place::Talk(Id(1));
    const B: Place = Place::Talk(Id(2));

    #[test]
    fn every_tab_has_its_own_way_back() {
        let mut tabs = Tabs::default();
        tabs.went(Place::Friends);
        tabs.went(A);
        tabs.open(B, true);
        assert_eq!((tabs.place(), tabs.next(true, |_| true)), (Some(B), None));
        tabs.went(Place::Friends);
        assert_eq!(tabs.next(true, |place| place != B), None, "what is gone is left out");
        assert_eq!(tabs.turn(false), Some(A));
        assert_eq!(tabs.next(true, |_| true).and_then(|step| tabs.walk(step)), Some(Place::Friends));
        assert_eq!(tabs.next(false, |_| true).and_then(|step| tabs.walk(step)), Some(A));
    }

    #[test]
    fn closing_leaves_the_nearest_tab_open() {
        let mut tabs = Tabs::default();
        assert!(!tabs.close(0));
        tabs.went(A);
        tabs.open(B, false);
        tabs.open(Place::Friends, true);
        assert_eq!(tabs.places(), [Some(A), Some(Place::Friends), Some(B)]);
        assert!(tabs.close(2) && tabs.place() == Some(Place::Friends));
        assert!(tabs.close(0) && tabs.place() == Some(Place::Friends));
        assert_eq!((tabs.len(), tabs.now()), (1, 0));
    }

    #[test]
    fn tabs_go_with_what_they_show() {
        let mut tabs = Tabs::default();
        tabs.went(A);
        tabs.open(Place::Panel(7), true);
        assert!(tabs.forget(Place::Panel(7)) && tabs.place() == Some(A));
        assert!(!tabs.forget(B));
        assert!(tabs.forget(A) && tabs.place().is_none() && tabs.len() == 1);
    }
}
