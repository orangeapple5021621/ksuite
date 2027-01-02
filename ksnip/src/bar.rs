//! The small bar at the top of the screen with what can be done.

use crate::choose::Mode;
use crate::native::FILMS;
use crate::wishes::Wishes;
use kit::{rgb, rgba, theme, Align, Canvas, Color, Rect, Spring, Stretch, Style, Text};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    Mode(Mode),
    Sound,
    Microphone,
    Delay,
    Folder,
    Close,
}

use Press::{Close, Delay, Folder, Microphone, Sound};

const TOP: f32 = 16.0;
const HIGH: f32 = 44.0;
const WIDE: f32 = 40.0;
const EDGE: f32 = 5.0;
const GAP: f32 = 9.0;
/// Room for the shadow, and below the bar for what a button is called.
const SHADE: f32 = 26.0;
const NAME: f32 = 34.0;

#[derive(Default)]
pub struct Bar {
    seen: Spring,
    wide: Spring,
    marker: Stretch,
    over: Option<usize>,
    named: Spring,
    /// The button whose name is still fading.
    last: usize,
}

/// What stands in the bar. Nothing is a gap.
fn items(mode: Mode) -> Vec<Option<Press>> {
    let mut all: Vec<_> = [Mode::Area, Mode::Free, Mode::Screen].map(|mode| Some(Press::Mode(mode))).into();
    all.push(None);
    all.extend([Mode::Text, Mode::Colour, Mode::Film].into_iter().filter(|mode| FILMS || *mode != Mode::Film).map(|mode| Some(Press::Mode(mode))));
    if mode == Mode::Film {
        all.extend([Some(Sound), Some(Microphone)]);
    }
    all.extend([None, Some(Delay), Some(Folder), Some(Close)]);
    all
}

fn starts(items: &[Option<Press>]) -> (Vec<f32>, f32) {
    let mut x = EDGE;
    let all = items.iter().map(|item| {
        let here = x;
        x += if item.is_some() { WIDE } else { GAP };
        here
    });
    (all.collect(), x + EDGE)
}

pub fn next_delay(now: u32) -> u32 {
    [3, 5, 10].into_iter().find(|next| *next > now).unwrap_or(0)
}

pub fn key(key: VIRTUAL_KEY, mode: Mode) -> Option<Press> {
    Some(match key {
        VK_A => Press::Mode(Mode::Area),
        VK_F => Press::Mode(Mode::Free),
        VK_S => Press::Mode(Mode::Screen),
        VK_T => Press::Mode(Mode::Text),
        VK_C => Press::Mode(Mode::Colour),
        VK_V if FILMS => Press::Mode(Mode::Film),
        VK_D => Delay,
        VK_O => Folder,
        VK_N if mode == Mode::Film => Sound,
        VK_M if mode == Mode::Film => Microphone,
        _ => return None,
    })
}

fn sign(press: Press, wishes: &Wishes) -> (&'static str, String) {
    let (glyph, name) = match press {
        Press::Mode(Mode::Area) => ("\u{F407}", "Area or window  A"),
        Press::Mode(Mode::Free) => ("\u{F408}", "Free shape  F"),
        Press::Mode(Mode::Screen) => ("\u{E7F4}", "Whole screen  S"),
        Press::Mode(Mode::Text) => ("\u{E8D2}", "Copy text  T"),
        Press::Mode(Mode::Colour) => ("\u{EF3C}", "Pick a colour  C"),
        Press::Mode(Mode::Film) => ("\u{E714}", "Film  V"),
        Sound if wishes.sound => ("\u{E767}", "Sound is on  N"),
        Sound => ("\u{E74F}", "Sound is off  N"),
        Microphone if wishes.microphone => ("\u{E720}", "Microphone is on  M"),
        Microphone => ("\u{F781}", "Microphone is off  M"),
        Delay if wishes.delay > 0 => ("\u{E916}", waits(wishes.delay)),
        Delay => ("\u{E916}", "Wait first  D"),
        Folder => ("\u{E8B7}", "All pictures  O"),
        Close => ("\u{E711}", "Close  Esc"),
    };
    (glyph, name.into())
}

fn waits(seconds: u32) -> &'static str {
    match seconds {
        3 => "Waits 3 seconds  D",
        5 => "Waits 5 seconds  D",
        10 => "Waits 10 seconds  D",
        _ => "Waits first  D",
    }
}

impl Bar {
    pub fn show(&mut self, on: bool) {
        self.seen.to = on as u32 as f32;
        if !on {
            self.point(None);
        }
    }

    pub fn point(&mut self, over: Option<usize>) {
        self.over = over;
        self.named.to = over.is_some() as u32 as f32;
        self.last = over.unwrap_or(self.last);
    }

    /// Where it is on a screen of this width.
    pub fn place(&self, mode: Mode, screen: f32) -> Rect {
        let wide = starts(&items(mode)).1;
        Rect::new(((screen - wide) / 2.0).round(), TOP, wide, HIGH)
    }

    /// The button at this place.
    pub fn at(&self, mode: Mode, screen: f32, x: f32, y: f32) -> Option<usize> {
        let (place, items) = (self.place(mode, screen), items(mode));
        if self.seen.to == 0.0 || !place.has(x, y) {
            return None;
        }
        let starts = starts(&items).0;
        (0..items.len()).find(|i| items[*i].is_some() && (starts[*i]..starts[*i] + WIDE).contains(&(x - place.x)))
    }

    pub fn press(&self, at: usize, mode: Mode) -> Option<Press> {
        items(mode).get(at).copied().flatten()
    }

    pub fn step(&mut self, dt: f32, mode: Mode) -> bool {
        let items = items(mode);
        let (starts, wide) = starts(&items);
        let chosen = items.iter().position(|item| *item == Some(Press::Mode(mode))).unwrap_or(0);
        if self.wide.to == 0.0 {
            self.wide.jump(wide);
            self.marker.jump(starts[chosen], starts[chosen] + WIDE);
        }
        self.wide.to = wide;
        self.marker.go(starts[chosen], starts[chosen] + WIDE);
        self.seen.step(dt, 0.24, 0.9) | self.wide.step(dt, 0.24, 0.9) | self.marker.step(dt) | self.named.step(dt, 0.16, 1.0)
    }

    /// All that it may paint, and a number that changes with how it looks.
    pub fn touched(&self, mode: Mode, screen: f32, wishes: &Wishes) -> (Rect, u64) {
        if self.seen.x < 0.004 && self.seen.to == 0.0 {
            return (Rect::default(), 0);
        }
        let wide = self.wide.x.max(self.wide.to) + SHADE * 2.0 + 60.0;
        let all = Rect::new((screen - wide) / 2.0, 0.0, wide, TOP + HIGH + SHADE + NAME);
        let parts = [self.seen.x, self.wide.x, self.marker.low.x, self.marker.high.x, self.named.x];
        let mut look = parts.iter().fold(self.over.map_or(0, |over| over as u64 + 1), |sum, part| sum.wrapping_mul(1_000_003) ^ part.to_bits() as u64);
        for fact in [mode as u32, wishes.delay, wishes.sound as u32, wishes.microphone as u32, self.last as u32] {
            look = look.wrapping_mul(1_000_003) ^ fact as u64;
        }
        (all, look)
    }

    pub fn draw(&mut self, c: &mut Canvas, text: &mut Text, corner: (f32, f32), screen: f32, mode: Mode, wishes: &Wishes) {
        let seen = self.seen.x.clamp(0.0, 1.0);
        if seen <= 0.0 {
            return;
        }
        let wide = self.wide.x;
        let pill = Rect::new(corner.0 + (screen - wide) / 2.0, corner.1 + TOP - 18.0 * (1.0 - self.seen.x), wide, HIGH);
        c.shadow(Rect { y: pill.y + 5.0, ..pill }, 14.0, 16.0, rgba(0x000000, 90).fade(seen));
        c.fill(pill, 14.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(pill, 14.0, 1.0, theme::shade(22).fade(seen));
        let items = items(mode);
        let (starts, _) = starts(&items);
        c.clipped(pill, |c| {
            let slot = |low: f32, high: f32| Rect::new(pill.x + low + 2.0, pill.y + 6.0, high - low - 4.0, HIGH - 12.0);
            c.fill(slot(self.marker.low.x, self.marker.high.x), 9.0, theme::accent().fade(seen));
            for (i, item) in items.iter().enumerate() {
                let x = starts[i];
                let Some(press) = *item else {
                    c.fill(Rect::new(pill.x + x + GAP / 2.0 - 0.5, pill.y + 13.0, 1.0, HIGH - 26.0), 0.0, theme::shade(34).fade(seen));
                    continue;
                };
                let is_chosen = press == Press::Mode(mode);
                if self.over == Some(i) && !is_chosen {
                    c.fill(slot(x, x + WIDE), 9.0, theme::hover().fade(seen));
                }
                let at = (pill.x + x + WIDE / 2.0, pill.y + HIGH / 2.0);
                let ink: Color = match press {
                    _ if is_chosen => theme::WHITE,
                    Sound if !wishes.sound => theme::faint(),
                    Microphone if !wishes.microphone => theme::faint(),
                    Delay if wishes.delay > 0 => theme::accent(),
                    _ => theme::ink(),
                };
                if press == Delay && wishes.delay > 0 {
                    text.draw(c, &format!("{} s", wishes.delay), Style::ui(13.0, 700), (at.0, at.1 - 0.5), Align::Centre, ink.fade(seen));
                } else {
                    text.draw(c, sign(press, wishes).0, Style::icon(17.0), at, Align::Centre, ink.fade(seen));
                }
            }
        });
        let named = seen * self.named.x.clamp(0.0, 1.0);
        if let Some(press) = items.get(self.last).copied().flatten().filter(|_| named > 0.01) {
            let name = sign(press, wishes).1;
            let (words, key) = name.split_once("  ").unwrap_or((&name, ""));
            let (long, short) = (text.width(words, Style::ui(12.0, 500)), text.width(key, Style::ui(12.0, 500)));
            let wide = long + short + 28.0;
            let x = (pill.x + starts[self.last] + WIDE / 2.0 - wide / 2.0).round();
            let sign = Rect::new(x, pill.bottom() + 8.0, wide, 25.0);
            c.fill(sign, 7.0, rgba(0x16171A, 224).fade(named));
            let y = sign.centre().1 - 0.5;
            text.draw(c, words, Style::ui(12.0, 500), (sign.x + 10.0, y), Align::Left, theme::WHITE.fade(named));
            text.draw(c, key, Style::ui(12.0, 500), (sign.right() - 10.0, y), Align::Right, theme::WHITE.fade(named * 0.6));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_is_found_where_it_is_drawn() {
        let mut bar = Bar::default();
        bar.show(true);
        for mode in [Mode::Area, Mode::Film] {
            let place = bar.place(mode, 1920.0);
            let found: Vec<_> = (0..place.w as i32).filter_map(|x| bar.at(mode, 1920.0, place.x + x as f32, TOP + 20.0)).collect();
            let mut pressed: Vec<_> = found.iter().filter_map(|at| bar.press(*at, mode)).collect();
            pressed.dedup();
            assert_eq!(pressed, items(mode).into_iter().flatten().collect::<Vec<_>>());
        }
        assert_eq!(bar.at(Mode::Area, 1920.0, 10.0, 20.0), None);
        bar.show(false);
        assert_eq!(bar.at(Mode::Area, 1920.0, 960.0, 30.0), None);
    }

    #[test]
    fn waiting_goes_round() {
        assert_eq!([0, 3, 5, 10, 60].map(next_delay), [3, 5, 10, 0, 0]);
        assert_eq!((key(VK_M, Mode::Area), key(VK_M, Mode::Film)), (None, Some(Microphone)));
    }
}
