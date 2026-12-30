//! A made-up desktop, so that no picture for checking shows a real one.

use kit::{rgb, rgba, Align, Canvas, Rect, Style, Text};
use windows::Win32::Foundation::{POINT, RECT};

const WINDOWS: [Rect; 2] = [Rect::new(520.0, 170.0, 640.0, 420.0), Rect::new(140.0, 110.0, 620.0, 440.0)];

pub fn windows(scale: f32) -> Vec<RECT> {
    let real = |r: &Rect| RECT { left: (r.x * scale) as i32, top: (r.y * scale) as i32, right: (r.right() * scale) as i32, bottom: (r.bottom() * scale) as i32 };
    WINDOWS.iter().map(real).collect()
}

pub fn desk(c: &mut Canvas) {
    let mut text = Text::new();
    let (w, h) = (c.w as f32, c.h as f32);
    for i in 0..(h as i32) {
        let part = i as f32 / h;
        c.fill(Rect::new(0.0, i as f32, w, 1.0), 0.0, rgb(0xF4B183).towards(rgb(0x6A5ACD), part));
    }
    for (i, place) in WINDOWS.iter().rev().enumerate() {
        c.shadow(Rect { y: place.y + 8.0, ..*place }, 8.0, 24.0, rgba(0, 110));
        c.fill(*place, 8.0, rgb(0xFCFCFE));
        c.fill(Rect::new(place.x, place.y + 36.0, place.w, 1.0), 0.0, rgb(0xE3E4E9));
        text.draw(c, ["Shopping list", "Orange cake"][i], Style::ui(13.0, 600), (place.x + 16.0, place.y + 18.0), Align::Left, rgb(0x202126));
        for (line, words) in ["Two oranges and one lemon", "200 grams of flour, 3 eggs", "Bake it for 40 minutes at 180 degrees", "Write to baker@example.com for more", "or call 555 0142 7788"].iter().enumerate() {
            text.draw(c, words, Style::ui(15.0, 400), (place.x + 24.0, place.y + 70.0 + line as f32 * 30.0), Align::Left, rgb(0x33353C));
        }
        c.fill(Rect::new(place.right() - 150.0, place.y + 60.0, 120.0, 120.0), 60.0, rgb(0xFF8A2B));
        c.fill(Rect::new(place.right() - 100.0, place.y + 44.0, 34.0, 18.0), 9.0, rgb(0x5DAA4E));
    }
}

/// A line drawn by hand around the space between two places.
pub fn loop_around(a: POINT, b: POINT) -> Vec<POINT> {
    let (cx, cy, w, h) = ((a.x + b.x) as f32 / 2.0, (a.y + b.y) as f32 / 2.0, (b.x - a.x) as f32 / 2.0, (b.y - a.y) as f32 / 2.0);
    (0..120).map(|i| i as f32 / 120.0 * std::f32::consts::TAU).map(|turn| {
        let far = 1.0 + 0.06 * (turn * 5.0).sin();
        POINT { x: (cx + w * far * turn.cos()) as i32, y: (cy + h * far * turn.sin()) as i32 }
    }).collect()
}
