//! What every part of the window draws with.

use crate::home;
use crate::markup::Goal;
use crate::friends::Which;
use crate::model::{Id, Person, Presence};
use crate::picture::{Pictures, Want};
use crate::scene::Scene;
use kit::{rgb, theme, Align, Canvas, Color, Rect, Style, Text};

/// Everything that can be clicked.
#[derive(Clone, PartialEq, Debug)]
pub enum Hot {
    Minimise,
    Maximise,
    Close,
    /// To the place before this one, and back again.
    Back,
    Forth,
    Chats,
    Friends,
    /// Which of the people that are close to this account are listed.
    Which(Which),
    /// Asks to be friends with somebody, or goes into a server.
    AddFriend,
    JoinServer,
    /// Says yes or no to a request.
    Accept(Id),
    Refuse(Id),
    /// Somebody in a list.
    Person(Id),
    /// What is pinned in the open channel.
    Pins,
    /// One of the words that could be meant.
    Hint(usize),
    /// The conversation with somebody.
    Meet(Id),
    Folder(u64),
    /// Goes into the call of a channel.
    Call(Id),
    HangUp,
    /// Doesn't take a call.
    Decline(Id),
    Mute,
    Deaf,
    /// Somebody in a call.
    Guest(Id),
    /// Who can listen to a call.
    Secret,
    Tab(usize),
    /// Closes a tab.
    Untab(usize),
    NewTab,
    /// Something on a panel.
    Piece(u32),
    Look(usize),
    CloseSheet,
    /// To the page that led to this one.
    Above,
    /// Something that only keeps clicks away from what lies below.
    Nothing,
    /// Shows or hides the person beside the conversation.
    Beside,
    Server(Id),
    Channel(Id),
    Find,
    Me,
    /// A message, by its place in the conversation.
    Row(usize),
    React(usize),
    Answer(usize),
    More(usize),
    Mark(usize, usize),
    Goal(Goal),
    Uncover(usize),
    /// A picture or a file of a message.
    File(usize, usize),
    Again(usize),
    Newest,
    Write,
    Add,
    Smile,
    Send,
    /// Takes a file out again before it is sent.
    Drop(usize),
    /// Answers or changes nothing after all.
    Leave,
    Emoji(usize),
    Found(usize),
    Behind,
    Door,
    /// Discord's own page for signing in.
    Page,
    /// Discord's whole app in the window, and the menu beside it.
    App,
    AppMenu,
    /// What the program has to say.
    Word,
}

pub struct Brush<'a> {
    pub c: &'a mut Canvas,
    pub text: &'a mut Text,
    pub pictures: &'a mut Pictures,
    pub scene: &'a Scene,
    pub hot: &'a mut Vec<(Rect, Hot)>,
    pub over: Option<Hot>,
    /// What is held down, and how far it gives.
    pub held: (Option<Hot>, f32),
    pub dt: f32,
    /// Something is not where it belongs yet.
    pub moving: bool,
}

const COLOURS: [u32; 8] = [0xFF8A3D, 0xF25F5C, 0x4C9BE8, 0x3DB48A, 0x9B7BE0, 0xE27BB1, 0x5C7CFA, 0xC79A3A];

pub fn colour(id: Id) -> Color {
    rgb(COLOURS[(id.0 >> 22) as usize % COLOURS.len()])
}

/// The thin lines between the parts of the window.
pub fn edge() -> Color {
    theme::pick(rgb(0xE3E3E5), theme::raised())
}

/// One or two letters for a name.
pub fn letters(name: &str) -> String {
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter_map(|word| word.chars().next());
    let (first, last) = (words.next(), words.next_back());
    first.into_iter().chain(last).flat_map(char::to_uppercase).collect()
}

impl Brush<'_> {
    pub fn is_over(&self, hot: &Hot) -> bool {
        self.over.as_ref() == Some(hot)
    }

    /// How large something is drawn: it gives way under the finger.
    pub fn give(&self, hot: &Hot) -> f32 {
        if self.held.0.as_ref() == Some(hot) { 1.0 - 0.14 * self.held.1 } else { 1.0 }
    }

    /// Covers `area` with what lies behind everything.
    pub fn ground(&mut self, area: Rect, opacity: f32) {
        let h = self.c.h as f32;
        self.scene.cover(self.c, area, h, opacity);
    }

    /// Draws only inside `area`; what sticks out can't be clicked either.
    pub fn inside(&mut self, area: Rect, draw: impl FnOnce(&mut Brush)) {
        let (from, mut moving) = (self.hot.len(), self.moving);
        let (text, pictures, scene, hot, over, held, dt) = (&mut *self.text, &mut *self.pictures, self.scene, &mut *self.hot, self.over.clone(), self.held.clone(), self.dt);
        self.c.clipped(area, |c| {
            let mut inner = Brush { c, text, pictures, scene, hot, over, held, dt, moving };
            draw(&mut inner);
            moving = inner.moving;
        });
        self.moving = moving;
        for (spot, _) in &mut self.hot[from..] {
            let (top, bottom) = (spot.y.max(area.y), spot.bottom().min(area.bottom()));
            (spot.y, spot.h) = (top, (bottom - top).max(0.0));
        }
    }

    pub fn say(&mut self, text: &str, style: Style, at: (f32, f32), color: Color) -> f32 {
        self.text.draw(self.c, text, style, at, Align::Left, color)
    }

    pub fn middle(&mut self, text: &str, style: Style, at: (f32, f32), color: Color) {
        self.text.draw(self.c, text, style, at, Align::Centre, color);
    }

    pub fn fit(&mut self, text: &str, style: Style, at: (f32, f32), width: f32, color: Color) -> f32 {
        self.text.draw_fit(self.c, text, style, at, width, color)
    }

    /// A glyph that can be clicked.
    pub fn button(&mut self, x: f32, y: f32, glyph: &str, size: f32, hot: Hot) {
        self.knob(Rect::around(x, y, 30.0, 30.0), glyph, size, false, hot);
    }

    /// The same at any size. One that is on is darker.
    pub fn knob(&mut self, area: Rect, glyph: &str, size: f32, is_on: bool, hot: Hot) {
        let (is_over, give, (x, y)) = (self.is_over(&hot), self.give(&hot), area.centre());
        if is_over {
            self.c.fill(Rect::around(x, y, area.w * give, area.h * give), 8.0, theme::hover());
        }
        self.middle(glyph, Style::icon(size * give), (x, y), if is_over || is_on { theme::ink() } else { theme::muted() });
        self.hot.push((area, hot));
    }

    /// How somebody is there, cut out of the edge of their face. `behind` are the colours below it.
    pub fn presence(&mut self, x: f32, y: f32, size: f32, presence: Presence, behind: &[Option<Color>], opacity: f32) {
        let dot = |b: &mut Self, x: f32, y: f32, size: f32, color: Color| b.c.fill(Rect::around(x, y, size, size), size / 2.0, color.fade(opacity));
        let hole = |b: &mut Self, x: f32, y: f32, size: f32| behind.iter().flatten().for_each(|color| dot(b, x, y, size, *color));
        hole(self, x, y, size * 1.6);
        dot(self, x, y, size, match presence {
            Presence::Online => rgb(0x3BA55C),
            Presence::Idle => rgb(0xF0A732),
            Presence::Busy => theme::danger(),
            Presence::Offline => rgb(0x8E8E95),
        });
        match presence {
            Presence::Online => {}
            Presence::Idle => hole(self, x - size * 0.2, y - size * 0.2, size * 0.7),
            Presence::Busy => self.c.fill(Rect::around(x, y, size * 0.6, size * 0.22), size * 0.11, theme::sheet().fade(opacity)),
            Presence::Offline => hole(self, x, y, size * 0.5),
        }
    }

    /// Lays a picture down as soon as it is there. Returns how much of it can be seen.
    pub fn picture(&mut self, want: &Want, x: f32, y: f32, opacity: f32) -> f32 {
        if self.pictures.get(want).is_none() {
            return 0.0;
        }
        let there = self.pictures.there(want, self.dt);
        self.moving |= there < 1.0;
        if let Some(picture) = self.pictures.get(want) {
            let scale = self.c.scale;
            self.c.pixels_over(&picture.px, picture.w, (x * scale).round() as i32, (y * scale).round() as i32, there * opacity);
        }
        there
    }

    /// The same, at another size than its own.
    fn grown(&mut self, want: &Want, area: Rect, opacity: f32) {
        let there = if self.pictures.get(want).is_some() { self.pictures.there(want, self.dt) } else { return };
        self.moving |= there < 1.0;
        if let Some(picture) = self.pictures.get(want) {
            self.c.stretched(&picture.px, picture.w, area, there * opacity);
        }
    }

    /// A few people without a server.
    pub fn crowd(&mut self, id: Id, name: &str, picture: &str, x: f32, y: f32, size: f32, opacity: f32) {
        let address = (!picture.is_empty()).then(|| home::picture(&format!("/channel-icons/{id}/{picture}.png?size=80")));
        self.portrait(address, name, id, Rect::around(x, y, size, size), size / 2.0, opacity);
    }

    fn portrait(&mut self, address: Option<String>, name: &str, id: Id, area: Rect, round: f32, opacity: f32) {
        let want = address.map(|from| Want { from: from.into(), w: self.real(area.w), h: self.real(area.h), round: self.real(round), is_letter: false, is_whole: false });
        // The letters stay below until the picture covers them.
        if !want.as_ref().is_some_and(|want| self.pictures.get(want).is_some() && self.pictures.there(want, 0.0) >= 1.0) {
            let back = colour(id).fade(if want.is_some() { 0.25 } else { 1.0 } * opacity);
            self.c.fill(area, round, back);
            if want.is_none() {
                self.middle(&letters(name), Style::ui(area.h * 0.38, 650), (area.centre().0, area.centre().1 - 0.5), theme::WHITE.fade(opacity));
            }
        }
        if let Some(want) = want {
            self.picture(&want, area.x, area.y, opacity);
        }
    }

    pub fn real(&self, long: f32) -> u16 {
        (long * self.c.scale).round() as u16
    }

    /// Somebody's picture, `size` across around `x`, `y`.
    pub fn face(&mut self, id: Id, person: &Person, x: f32, y: f32, size: f32, opacity: f32) {
        let address = (!person.picture.is_empty()).then(|| home::picture(&format!("/avatars/{id}/{}.png?size={}", person.picture, if size > 64.0 { 160 } else { 80 })));
        self.portrait(address, &person.name, id, Rect::around(x, y, size, size), size / 2.0, opacity);
    }

    /// The mark of a server, `grow` times as large as `area`.
    pub fn emblem(&mut self, id: Id, name: &str, picture: &str, area: Rect, round: f32, grow: f32) {
        let address = (!picture.is_empty()).then(|| home::picture(&format!("/icons/{id}/{picture}.png?size=96")));
        if (grow - 1.0).abs() < 0.004 {
            return self.portrait(address, name, id, area, round, 1.0);
        }
        let large = Rect::around(area.centre().0, area.centre().1, area.w * grow, area.h * grow);
        match address {
            Some(from) => {
                let own = Want { from: from.into(), w: self.real(area.w), h: self.real(area.h), round: self.real(round), is_letter: false, is_whole: false };
                // Drawn from more pixels than usual, so that it stays sharp.
                let more = Want { w: self.real(area.w * 1.25), h: self.real(area.h * 1.25), round: self.real(round * 1.25), ..own.clone() };
                let is_ready = grow > 1.0 && self.pictures.get(&more).is_some() && self.pictures.there(&more, self.dt) >= 1.0;
                self.grown(if is_ready { &more } else { &own }, large, 1.0);
            }
            None => {
                self.c.fill(large, round * grow, colour(id));
                // Whole steps, since every size of a letter is drawn once and kept.
                let size = (area.h * 0.38 * grow * 2.0).round() / 2.0;
                self.middle(&letters(name), Style::ui(size, 650), (large.centre().0, large.centre().1 - 0.5), theme::WHITE);
            }
        }
    }

    /// A small colour picture that isn't at its own size while it moves.
    pub fn letter(&mut self, want: &Want, area: Rect, grow: f32) {
        if (grow - 1.0).abs() < 0.01 {
            self.picture(want, area.x, area.y, 1.0);
        } else {
            self.grown(want, Rect::around(area.centre().0, area.centre().1, area.w * grow, area.h * grow), 1.0);
        }
    }

    /// How often somebody was called, as a small red number.
    pub fn count(&mut self, count: u32, right: f32, y: f32) {
        let text = if count > 99 { "99+".into() } else { count.to_string() };
        let style = Style::ui(11.0, 650);
        let w = (self.text.width(&text, style) + 10.0).max(18.0);
        self.c.fill(Rect::around(right - w / 2.0, y, w, 18.0), 9.0, theme::danger());
        self.middle(&text, style, (right - w / 2.0, y - 0.5), theme::WHITE);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_become_letters() {
        let all: Vec<String> = ["Ann", "ann lee miller", "\u{e4}rger", "...", "the-club"].iter().map(|name| super::letters(name)).collect();
        assert_eq!(all, ["A", "AM", "\u{c4}", "", "TC"]);
    }
}
