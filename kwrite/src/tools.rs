//! The row of tools: how the letters look and how their lines are set.

use crate::model::Side;
use crate::view::{Write, HEADER, TOOLS};
use kit::{rgb, theme, Align, Canvas, Color, Rect, Sprite, Style};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hot {
    Menu,
    Undo,
    Redo,
    Minimise,
    Maximise,
    Close,
    Font,
    Size,
    Bold,
    Italic,
    Under,
    Through,
    Ink,
    Marker,
    Side(Side),
    Dots,
    Numbers,
    Out,
    In,
    Gap,
    Picture,
    Zoom,
    What,
    With,
    Exact,
    Previous,
    Next,
    Leave,
    One,
    All,
    Bar,
}

pub const INKS: [(&str, u32); 12] = [
    ("Black", 0x000000),
    ("Grey", 0x7F7F7F),
    ("Dark red", 0x9C1C1C),
    ("Red", 0xE03131),
    ("Orange", 0xE8730C),
    ("Yellow", 0xE0A800),
    ("Green", 0x2B8A3E),
    ("Teal", 0x0C8599),
    ("Blue", 0x1C6FD0),
    ("Dark blue", 0x1B3A6B),
    ("Purple", 0x7B3FB5),
    ("Pink", 0xD6336C),
];
pub const MARKERS: [(&str, u32); 7] = [("Yellow", 0xFFF176), ("Green", 0xB9F6A5), ("Blue", 0xA7DBFF), ("Pink", 0xFFB8D9), ("Orange", 0xFFD199), ("Purple", 0xDCC6FF), ("Grey", 0xDDDDDD)];

const PLAIN: Style = Style::ui(13.0, 400);
const DIGIT: Style = Style::ui(7.5, 700);

/// What a tool does, for whoever rests the mouse on it.
pub fn about(hot: Hot) -> Option<&'static str> {
    Some(match hot {
        Hot::Undo => "Undo   Ctrl+Z",
        Hot::Redo => "Do it again   Ctrl+Y",
        Hot::Font => "Font",
        Hot::Size => "Size of the letters",
        Hot::Bold => "Bold   Ctrl+B",
        Hot::Italic => "Italic   Ctrl+I",
        Hot::Under => "Underlined   Ctrl+U",
        Hot::Through => "Crossed out",
        Hot::Ink => "Colour of the letters",
        Hot::Marker => "Marker",
        Hot::Side(Side::Left) => "To the left   Ctrl+L",
        Hot::Side(Side::Centre) => "In the middle   Ctrl+E",
        Hot::Side(Side::Right) => "To the right   Ctrl+R",
        Hot::Side(Side::Both) => "From side to side   Ctrl+J",
        Hot::Dots => "List",
        Hot::Numbers => "List with numbers",
        Hot::Out => "Further out",
        Hot::In => "Further in",
        Hot::Gap => "Space between the rows",
        Hot::Picture => "Picture",
        Hot::Zoom => "How large everything is shown   Ctrl+0, Ctrl++, Ctrl+-",
        _ => return None,
    })
}

/// Without a dot where there is nothing behind it.
pub fn number(number: f32) -> String {
    format!("{}", (number * 100.0).round() / 100.0)
}

/// A round spot of a colour, for a menu.
pub fn spot(colour: u32) -> Sprite {
    const SIZE: i32 = 64;
    let mut canvas = Canvas::exact(SIZE, SIZE);
    canvas.fill(Rect::new(6.0, 6.0, 52.0, 52.0), 26.0, rgb(colour));
    canvas.stroke(Rect::new(6.0, 6.0, 52.0, 52.0), 26.0, 3.0, theme::shade(40));
    Sprite::new(SIZE as usize, canvas.pixels().to_vec())
}

/// How wide the field with the font is, how far apart tools are, and how far groups of them. Everything stays there in
/// narrow windows, only closer together.
fn spacing(w: f32) -> (f32, f32, f32) {
    const TOOLS: f32 = 16.0;
    const GROUPS: f32 = 5.0;
    // The edges, and the field with the size.
    const REST: f32 = 92.0;
    let name = |step: f32, gap: f32| w - REST - TOOLS * step - GROUPS * gap;
    let (step, gap) = if name(31.0, 13.0) >= 130.0 { (31.0, 13.0) } else { (28.0, 7.0) };
    (name(step, gap).min(170.0), step, gap)
}

impl Write {
    pub fn draw_tools(&mut self, c: &mut Canvas, w: f32) {
        let (name, step, gap) = spacing(w);
        let y = HEADER + TOOLS / 2.0 - 3.0;
        let (font, size) = (self.now.font.clone().unwrap_or_default(), self.now.size.map(number).unwrap_or_default());
        self.choice(c, Rect::new(14.0, y - 15.0, name, 30.0), &font, Hot::Font);
        self.choice(c, Rect::new(20.0 + name, y - 15.0, 58.0, 30.0), &size, Hot::Size);
        let mut x = 20.0 + name + 58.0 + gap + step / 2.0;
        let now = self.now.clone();
        let groups: [&[(Hot, bool)]; 5] = [
            &[(Hot::Bold, now.bold), (Hot::Italic, now.italic), (Hot::Under, now.under), (Hot::Through, now.through)],
            &[(Hot::Ink, false), (Hot::Marker, false)],
            &[Side::Left, Side::Centre, Side::Right, Side::Both].map(|side| (Hot::Side(side), now.side == Some(side))),
            &[(Hot::Dots, now.is_dotted), (Hot::Numbers, now.is_numbered), (Hot::Out, false), (Hot::In, false), (Hot::Gap, false)],
            &[(Hot::Picture, false)],
        ];
        for group in groups {
            for (hot, is_on) in group {
                self.tool(c, (x, y), *hot, *is_on);
                x += step;
            }
            x += gap;
        }
    }

    /// A field that opens a list.
    fn choice(&mut self, c: &mut Canvas, area: Rect, text: &str, hot: Hot) {
        c.fill(area, 9.0, if self.over == Some(hot) { theme::press() } else { theme::hover() });
        let y = area.centre().1;
        self.text.draw_fit(c, text, PLAIN, (area.x + 11.0, y - 0.5), area.w - 34.0, theme::ink());
        self.text.draw(c, "\u{E70D}", Style::icon(8.5), (area.right() - 13.0, y), Align::Centre, theme::muted());
        self.hot.push((area, hot));
    }

    fn tool(&mut self, c: &mut Canvas, (x, y): (f32, f32), hot: Hot, is_on: bool) {
        let area = Rect::around(x, y, 29.0, 30.0);
        if is_on || self.over == Some(hot) {
            c.fill(area, 8.0, if is_on { theme::tint(0.18) } else { theme::hover() });
        }
        let ink = if is_on { theme::accent() } else { theme::ink() };
        let glyph = match hot {
            Hot::Bold => "\u{E8DD}",
            Hot::Italic => "\u{E8DB}",
            Hot::Under => "\u{E8DC}",
            Hot::Through => "\u{EDE0}",
            Hot::Ink => "\u{E8D3}",
            Hot::Marker => "\u{E7E6}",
            Hot::Picture => "\u{E8B9}",
            _ => "",
        };
        match hot {
            Hot::Ink | Hot::Marker => {
                self.text.draw(c, glyph, Style::icon(13.0), (x, y - 2.5), Align::Centre, ink);
                let colour = if hot == Hot::Ink { self.now.ink.map_or(theme::ink(), rgb) } else { self.now.back.map_or(theme::shade(60), rgb) };
                c.fill(Rect::around(x, y + 8.0, 15.0, 3.0), 1.5, colour);
            }
            _ if !glyph.is_empty() => _ = self.text.draw(c, glyph, Style::icon(14.0), (x, y), Align::Centre, ink),
            _ => self.rows(c, (x, y), hot, ink),
        }
        self.hot.push((area, hot));
    }

    /// Small pictures of rows of text, which show what a tool does to them.
    fn rows(&mut self, c: &mut Canvas, (x, y): (f32, f32), hot: Hot, ink: Color) {
        const WIDE: f32 = 15.0;
        const APART: f32 = 4.0;
        let left = x - WIDE / 2.0;
        let mut row = |at: i32, from: f32, long: f32| c.fill(Rect::new(left + from, y + (at as f32 - 1.5) * APART - 0.75, long, 1.5), 0.75, ink);
        match hot {
            Hot::Side(side) => {
                for (at, long) in [15.0, 9.0, 15.0, 9.0].into_iter().enumerate() {
                    let from = match side {
                        Side::Left => 0.0,
                        Side::Centre => (WIDE - long) / 2.0,
                        Side::Right => WIDE - long,
                        Side::Both => 0.0,
                    };
                    row(at as i32, from, if side == Side::Both { WIDE } else { long });
                }
            }
            Hot::Out | Hot::In => {
                [(0, 0.0, WIDE), (1, 7.0, 8.0), (2, 7.0, 8.0), (3, 0.0, WIDE)].into_iter().for_each(|(at, from, long)| row(at, from, long));
                let glyph = if hot == Hot::In { "\u{E76C}" } else { "\u{E76B}" };
                self.text.draw(c, glyph, Style::icon(6.5), (left + 2.5, y), Align::Centre, ink);
            }
            Hot::Gap => {
                [(0, 7.0, 8.0), (3, 7.0, 8.0)].into_iter().for_each(|(at, from, long)| row(at, from, long));
                c.fill(Rect::new(left + 7.0, y - 0.75, 8.0, 1.5), 0.75, ink);
                for (glyph, up) in [("\u{E70E}", -3.8), ("\u{E70D}", 3.8)] {
                    self.text.draw(c, glyph, Style::icon(6.5), (left + 2.0, y + up), Align::Centre, ink);
                }
            }
            _ => {
                for at in 0..3 {
                    let y = y + (at - 1) as f32 * 5.5;
                    c.fill(Rect::new(left + 6.0, y - 0.75, WIDE - 6.0, 1.5), 0.75, ink);
                    if hot == Hot::Dots {
                        c.fill(Rect::around(left + 1.5, y, 3.0, 3.0), 1.5, ink);
                    } else {
                        self.text.draw(c, ["1", "2", "3"][at as usize], DIGIT, (left + 1.5, y - 0.25), Align::Centre, ink);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_fits_into_the_window() {
        for w in 660..1200 {
            let mut write = Write::new(crate::view::Taste::parse("900 700 1"));
            let mut canvas = Canvas::exact(1200, 200);
            write.draw_tools(&mut canvas, w as f32);
            let (first, last) = (write.hot[0].0, write.hot.last().unwrap().0);
            assert!(first.w > 80.0 && last.right() <= w as f32 - 8.0, "{w}: {} {}", first.w, last.right());
        }
    }
}
