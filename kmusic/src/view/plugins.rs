//! The page with the plugins: what each does, and a switch for it.

use super::*;
use kit::theme;

const HIGH: f32 = 54.0;
const LEFT: f32 = 16.0;

impl Window {
    /// Returns where the page ends, and whether something still moves.
    pub(super) fn plugin_list(&mut self, c: &mut Canvas, inner: Rect, seen: Rect, dt: f32) -> (f32, bool) {
        let about = if self.plugins.is_empty() {
            "Small programs from other people that add something to Spotify: lyrics, bookmarks, a bin for songs, and a marketplace with hundreds more. They were made for Spicetify, which is fetched for this. Spotify closes for a moment."
        } else {
            "Other people wrote these. They run inside Spotify and can do there what you can, so only add what you trust."
        };
        let y = self.words(c, about, (inner.x + 2.0, inner.y + 8.0), inner.w - 4.0, theme::muted()) + 6.0;
        if self.plugins.is_empty() {
            let area = Rect::new(inner.x, y, inner.w, 36.0);
            self.button(c, area, if self.busy { "One moment" } else { "Add the plugins" }, true, Hot::AddPlugins);
            return (area.bottom(), false);
        }
        let card = Rect::new(inner.x, y, inner.w, self.plugins.len() as f32 * HIGH);
        c.fill(card, 16.0, theme::card());
        c.stroke(card, 16.0, 1.0, theme::line());
        let mut moving = false;
        for (i, (plugin, knob)) in self.plugins.iter_mut().enumerate() {
            knob.to = plugin.is_on as u8 as f32;
            moving |= knob.step(dt, 0.24, 0.85);
            let row = Rect::new(card.x, card.y + i as f32 * HIGH, card.w, HIGH);
            if row.bottom() < seen.y || row.y > seen.bottom() {
                continue;
            }
            if i > 0 {
                c.fill(Rect::new(row.x + LEFT, row.y, row.w - LEFT, 1.0), 0.0, theme::line().fade(0.7));
            }
            let (middle, wide) = (row.centre().1, row.w - LEFT * 2.0 - 54.0);
            let is_told = !plugin.about.is_empty();
            self.text.draw_fit(c, &plugin.title, PLAIN, (row.x + LEFT, middle - if is_told { 9.0 } else { 0.5 }), wide, theme::ink());
            if is_told {
                self.text.draw_fit(c, &plugin.about, SMALL, (row.x + LEFT, middle + 9.0), wide, theme::muted());
            }
            switch(c, (row.right() - LEFT, middle), knob.x);
            self.hot.push((row, Hot::Plugin(i)));
        }
        let end = self.words(c, "Drop a script here to add one of your own.", (inner.x + 2.0, card.bottom() + 24.0), inner.w - 4.0, theme::muted());
        let area = Rect::new(inner.x, end + 2.0, inner.w, 36.0);
        self.button(c, area, "Open the folder", false, Hot::PluginFolder);
        (area.bottom(), moving)
    }
}

/// A switch that ends at `right`, turned as far as `on` says.
pub(super) fn switch(c: &mut Canvas, (right, middle): (f32, f32), on: f32) {
    let area = Rect::new(right - 38.0, middle - 11.0, 38.0, 22.0);
    c.fill(area, 11.0, theme::shade(40));
    c.fill(area, 11.0, theme::accent().fade(on));
    c.fill(Rect::around(area.x + 11.0 + on * 16.0, middle, 18.0, 18.0), 9.0, theme::WHITE);
}
