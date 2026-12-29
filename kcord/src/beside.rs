//! The person of a conversation, beside it.

use crate::brush::{colour, edge, Brush};
use crate::home;
use crate::markup::{self, Names};
use crate::model::{Channel, Id, Kind, World};
use crate::picture::Want;
use crate::time;
use kit::{rgb, theme, Rect, Style};

pub const WIDE: f32 = 302.0;
const BANNER: f32 = 106.0;
const FACE: f32 = 80.0;
const LINE: f32 = 20.0;
/// Lines of what somebody tells about themselves.
const MOST: usize = 9;

struct Known<'a>(&'a World);

impl Names for Known<'_> {
    fn person(&self, id: Id) -> String {
        self.0.name(id).into()
    }

    fn channel(&self, id: Id) -> String {
        self.0.channel(id).map_or("hidden".into(), |channel| self.0.title(channel))
    }
}

/// Whose conversation this is, if it is with one person.
pub fn whose(channel: &Channel) -> Option<Id> {
    channel.people.first().copied().filter(|_| channel.kind == Kind::Direct)
}

fn many(count: usize, what: &str) -> String {
    format!("{count} mutual {what}{}", if count == 1 { "" } else { "s" })
}

/// Draws the person on a card.
pub fn draw(b: &mut Brush, world: &World, who: Id, card: Rect) {
    let Some(person) = world.people.get(&who) else { return };
    let (profile, mood) = (world.profiles.get(&who).cloned().unwrap_or_default(), world.mood(who));
    let page = theme::pick(rgb(0xFBFBFC), rgb(0x0E0E10));
    b.c.fill(card, 8.0, page);
    b.inside(Rect { h: BANNER, ..card }, |b| {
        // Lower than it is seen, so that only the upper corners are round.
        let area = Rect { h: BANNER + 10.0, ..card };
        b.c.fill(area, 8.0, profile.color.map_or(colour(who).fade(0.55), rgb));
        if !profile.banner.is_empty() {
            let from = home::picture(&format!("/banners/{who}/{}.png?size=480", profile.banner));
            b.picture(&Want { from: from.into(), w: b.real(area.w), h: b.real(area.h), round: b.real(8.0), is_letter: false, is_whole: false }, area.x, area.y, 1.0);
        }
    });
    let (left, wide) = (card.x + 16.0, card.w - 32.0);
    let (x, mut y) = (left + FACE / 2.0, card.y + BANNER);
    b.c.fill(Rect::around(x, y, FACE + 12.0, FACE + 12.0), FACE / 2.0 + 6.0, page);
    b.face(who, person, x, y, FACE, 1.0);
    b.presence(x + 28.0, y + 28.0, 16.0, mood.presence, &[Some(page)], 1.0);

    y += FACE / 2.0 + 25.0;
    b.fit(&person.name, Style::ui(20.0, 700), (left, y), wide, theme::ink());
    y += 23.0;
    b.fit(&person.handle, Style::ui(14.0, 450), (left, y), wide, theme::muted());
    let friends = (profile.friends > 0).then(|| many(profile.friends as usize, "friend"));
    let shared = (!profile.servers.is_empty()).then(|| many(profile.servers.len(), "server"));
    let shared: Vec<String> = friends.into_iter().chain(shared).collect();
    if !shared.is_empty() {
        y += 23.0;
        b.fit(&shared.join("  \u{2022}  "), Style::ui(13.0, 450), (left, y), wide, theme::muted());
    }
    y += 24.0;

    let words = Style::ui(14.0, 400);
    let about = markup::plain(&profile.about, &Known(world));
    let mut parts = vec![("About me", lines(b, &about, words, wide - 24.0)), ("On Discord since", vec![time::full(who.time())])];
    if !mood.doing.is_empty() {
        parts.insert(0, ("Right now", lines(b, &mood.doing, words, wide - 24.0)));
    }
    parts.retain(|(_, lines)| !lines.is_empty());
    let high = parts.iter().map(|(_, lines)| 34.0 + lines.len() as f32 * LINE).sum::<f32>() + 10.0;
    let field = Rect::new(left, y, wide, high.min(card.bottom() - 12.0 - y));
    b.c.fill(field, 8.0, theme::pick(theme::WHITE, rgb(0x161618)));
    b.c.stroke(field, 8.0, 1.0, edge());
    b.inside(field.inset(1.0), |b| {
        let mut y = field.y;
        for (title, lines) in parts {
            b.say(title, Style::ui(12.0, 650), (left + 12.0, y + 19.0), theme::muted());
            y += 31.0;
            for line in lines {
                b.say(&line, words, (left + 12.0, y + LINE / 2.0), theme::ink());
                y += LINE;
            }
            y += 3.0;
        }
    });
    b.c.stroke(card, 8.0, 1.0, edge());
}

fn lines(b: &mut Brush, text: &str, style: Style, wide: f32) -> Vec<String> {
    let mut all = Vec::new();
    for line in text.trim().lines() {
        let starts = b.text.rows(line, style, wide);
        let ends = starts.iter().skip(1).map(|start| *start as usize).chain([line.len()]);
        all.extend(starts.iter().zip(ends).map(|(from, to)| line[*from as usize..to].trim_end().to_string()));
    }
    all.truncate(MOST);
    all
}
