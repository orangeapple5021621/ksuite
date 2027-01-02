//! How the window looks.

use super::*;
use crate::about::Card;
use kit::{theme, Align, Color, Icon};

pub const HEADER: f32 = 56.0;
const EDGE: f32 = 24.0;
pub const FIELD_LEFT: f32 = 38.0;
const ROW: f32 = 60.0;
const CARD: f32 = 66.0;
const GAP: f32 = 8.0;
const LINE: f32 = 20.0;
const TITLE: Style = Style::ui(15.0, 600);
const PLAIN: Style = Style::ui(13.5, 450);
const SMALL: Style = Style::ui(12.5, 450);
const PUSH: Style = Style::ui(13.0, 600);

/// A line in one of the lists.
struct Line<'a> {
    name: &'a str,
    about: String,
    icon: &'a str,
    /// Where a click leads.
    to: Option<Hot>,
    job: Option<usize>,
    /// What the button beside it says and does.
    push: Option<(&'static str, Hot, bool)>,
    is_chosen: bool,
}

impl View {
    pub(super) fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [&self.over, &self.held].into_iter().flatten() {
            self.glow.entry(hot.clone()).or_default();
        }
        let over = self.over.clone();
        let mut moving = self.scroll.step(dt, self.most) | self.icons.collect();
        self.glow.iter_mut().for_each(|(hot, glow)| {
            glow.to = (over.as_ref() == Some(hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        });
        self.glow.retain(|hot, glow| glow.x > 0.001 || over.as_ref() == Some(hot));
        if self.jobs.iter().any(|job| job.state.is_endless()) {
            self.turn = (self.turn + dt * 0.9).fract();
            moving = true;
        }
        c.clear(theme::page());
        self.hot.clear();
        let below = Rect::new(0.0, HEADER, w, h - HEADER);
        let mut end = 0.0;
        c.clipped(below, |c| end = self.draw_page(c, Rect::new(EDGE, HEADER + 4.0 - self.scroll.x(), w - 2.0 * EDGE, h)));
        self.most = (end + self.scroll.x() + 20.0 - h).max(0.0);
        // Nothing under the head can be clicked through it.
        self.hot.retain(|(area, _)| area.bottom() > HEADER);
        self.hot.iter_mut().filter(|(area, _)| area.y < HEADER).for_each(|(area, _)| (area.h, area.y) = (area.bottom() - HEADER, HEADER));
        self.draw_head(c, w);
        moving || self.icons.is_waiting() || self.scroll.is_past(self.most)
    }

    fn draw_head(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Maximise, if self.maximised { "\u{E923}" } else { "\u{E922}" }), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            let area = Rect::around(w - 26.0 - i as f32 * 34.0, y, 32.0, 32.0);
            self.hover(c, area, 9.0, hot);
            self.text.draw(c, glyph, Style::icon(10.5), area.centre(), Align::Centre, theme::ink());
        }
        let mut left = EDGE;
        if !self.before.is_empty() {
            let area = Rect::around(EDGE + 10.0, y, 32.0, 32.0);
            self.hover(c, area, 9.0, Hot::Back);
            self.text.draw(c, "\u{E72B}", Style::icon(13.0), area.centre(), Align::Centre, theme::ink());
            left += 34.0;
        }
        let count = self.newer().0.len();
        let names = ["Discover".to_string(), if count > 0 { format!("Updates  {count}") } else { "Updates".into() }, "Installed".into()];
        let mut right = w - 124.0;
        for (at, name) in names.iter().enumerate().rev() {
            let wide = self.text.width(name, PUSH) + 26.0;
            let area = Rect::new(right - wide, y - 16.0, wide, 32.0);
            let is_here = self.page == [Page::Front, Page::Newer, Page::There][at];
            if is_here {
                c.fill(area, 16.0, theme::tint(0.2));
            }
            self.hover(c, area, 16.0, Hot::Tab(at));
            self.text.draw(c, name, PUSH, area.centre(), Align::Centre, if is_here { theme::ink() } else { theme::muted() });
            right -= wide + 2.0;
        }
        let field = Rect::new(left, y - 18.0, right - left - 10.0, 36.0);
        c.fill(field, 18.0, theme::card());
        self.hot.push((field, Hot::Field));
        self.text.draw(c, "\u{E721}", Style::icon(13.0), (field.x + 20.0, y), Align::Centre, theme::muted());
        let inner = Rect { x: field.x + FIELD_LEFT, w: field.w - FIELD_LEFT - 34.0, ..field };
        if self.field.is_empty() {
            self.text.draw_fit(c, "Search all programs", STRONG, (inner.x + 2.0, y), inner.w, theme::faint());
        }
        c.clipped(inner, |c| self.field.draw(c, &mut self.text, STRONG, inner, theme::ink()));
        if !self.field.is_empty() {
            let clear = Rect::around(field.right() - 19.0, y, 24.0, 24.0);
            self.hover(c, clear, 12.0, Hot::Clear);
            self.text.draw(c, "\u{E8BB}", Style::icon(9.0), clear.centre(), Align::Centre, theme::muted());
        }
    }

    /// Draws what the page holds. Returns where it ends.
    fn draw_page(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        match &self.list {
            List::Coming => return self.draw_note(c, area, "Getting the list of programs\u{2026}", None),
            List::Missing(problem) => {
                let problem = problem.clone();
                return self.draw_note(c, area, &problem, Some(("Try again", Hot::Again)));
            }
            List::Here(_) => {}
        }
        match self.page.clone() {
            Page::Front => self.draw_front(c, area),
            Page::Found => self.draw_found(c, area),
            Page::Newer => self.draw_newer(c, area),
            Page::There => self.draw_there(c, area),
            Page::One(id) => self.draw_one(c, area, &id),
        }
    }

    fn draw_note(&mut self, c: &mut Canvas, area: Rect, words: &str, push: Option<(&'static str, Hot)>) -> f32 {
        let (x, mut y) = (area.x + area.w / 2.0, HEADER + (c.h as f32 - HEADER) / 2.0 - 30.0);
        for line in self.text.in_lines(words, TITLE, area.w.min(520.0), 4) {
            self.text.draw(c, &line, TITLE, (x, y), Align::Centre, theme::muted());
            y += 24.0;
        }
        if let Some((name, hot)) = push {
            let wide = self.text.width(name, PUSH) + 36.0;
            self.draw_push(c, Rect::new(x - wide / 2.0, y + 10.0, wide, 34.0), name, hot, true);
        }
        area.y
    }

    fn draw_front(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        let columns = (area.w / 280.0).floor().clamp(1.0, 4.0) as usize;
        let wide = (area.w - GAP * (columns - 1) as f32) / columns as f32;
        let mut y = area.y;
        let front = std::mem::take(&mut self.front);
        for group in front.iter().filter(|group| !group.cards.is_empty()) {
            self.text.draw(c, group.name, TITLE, (area.x + 2.0, y + 18.0), Align::Left, theme::ink());
            y += 38.0;
            for (at, card) in group.cards.iter().enumerate() {
                let place = Rect::new(area.x + (at % columns) as f32 * (wide + GAP), y + (at / columns) as f32 * (CARD + GAP), wide, CARD);
                if place.bottom() > 0.0 && place.y < c.h as f32 {
                    self.draw_card(c, place, card);
                }
            }
            y += group.cards.len().div_ceil(columns) as f32 * (CARD + GAP) + 10.0;
        }
        self.front = front;
        y
    }

    fn draw_card(&mut self, c: &mut Canvas, card: Rect, one: &Card) {
        let id = one.id.as_str();
        c.fill(card, 14.0, theme::card());
        self.hover(c, card, 14.0, Hot::Entry(id.into()));
        let y = card.centre().1;
        let mut right = card.right() - 14.0;
        let there = self.there_of(id).is_some() || self.is_unrecognised(id);
        match self.job_of(id).filter(|at| !self.jobs[*at].state.is_over()) {
            Some(at) => right = self.draw_progress(c, right, y, at),
            None if there => {
                self.text.draw(c, "\u{E73E}", Style::icon(14.0), (right - 8.0, y), Align::Centre, theme::accent());
                right -= 24.0;
            }
            None if !self.is_known => {}
            None => {
                let push = Rect::new(right - 52.0, y - 15.0, 52.0, 30.0);
                self.draw_push(c, push, "Get", Hot::Get(id.into()), false);
                right = push.x - 10.0;
            }
        }
        let mut x = card.x + 16.0;
        if !one.icon.is_empty() {
            self.draw_icon(c, Rect::around(x + 15.0, y, 32.0, 32.0), &one.icon);
            x += 44.0;
        }
        let wide = right - x - 4.0;
        self.text.draw_fit(c, spoken(&one.name), STRONG, (x, y - 10.0), wide, theme::ink());
        let problem = self.job_of(id).and_then(|at| if let State::Failed(problem) = &self.jobs[at].state { Some(problem.clone()) } else { None });
        let (words, ink) = problem.as_deref().map_or((one.words, theme::muted()), |problem| (problem, theme::danger()));
        self.text.draw_fit(c, words, SMALL, (x, y + 11.0), wide, ink);
    }

    fn draw_found(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        let found = std::mem::take(&mut self.found);
        let site = self.product.as_ref().map(|product| ("Open its page", Hot::Site(store::site(&product.id))));
        let end = if found.is_empty() {
            let words = match &self.product {
                Some(product) if product.is_coming => format!("Asking {} what this is\u{2026}", store::NAME),
                Some(Product { name: Some(name), .. }) => format!("{name} is only in {}, which also has a page for the browser.", store::NAME),
                Some(_) => format!("{} does not say what this is.", store::NAME),
                None => store::NOTHING.into(),
            };
            self.draw_note(c, area, &words, site)
        } else {
            let mut y = area.y;
            if let (Some((_, site)), Some(name)) = (site, self.product.as_ref().and_then(|product| product.name.clone())) {
                let line = Line { name: &name, about: format!("The link was for this. Its page in {} opens in the browser", store::NAME), icon: "", to: Some(site.clone()), job: None, push: Some(("Open its page", site, true)), is_chosen: self.at == 0 };
                self.draw_line(c, Rect::new(area.x, y, area.w, ROW), line);
                y += ROW;
            }
            for (at, one) in found.iter().enumerate() {
                if self.is_seen(c, y) {
                    let there = self.there_of(&one.id).cloned();
                    let place = there.as_ref().and_then(|there| self.there.iter().position(|own| own == there));
                    let (state, push) = match &there {
                        Some(there) if there.newer.is_some() => (format!("Installed, {}", there.change()), place.filter(|_| there.stays().is_none()).map(|at| ("Update", Hot::Renew(at), true))),
                        Some(there) => (format!("Installed, {}", there.version), None),
                        None if self.is_unrecognised(&one.id) => (format!("Installed, {}", one.version), None),
                        None => (one.version.clone(), Some(("Get", Hot::Get(one.id.clone()), false)).filter(|_| self.is_known)),
                    };
                    let icon = there.map_or_else(|| one.icon().into(), |there| there.icon);
                    let words = one.words();
                    let about = [words.as_str(), &state, one.origin()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  \u{B7}  ");
                    let line = Line { name: spoken(&one.name), about, icon: &icon, to: Some(Hot::Entry(one.id.clone())), job: self.job_of(&one.id), push, is_chosen: at + self.lead() == self.at };
                    self.draw_line(c, Rect::new(area.x, y, area.w, ROW), line);
                }
                y += ROW;
            }
            y
        };
        self.found = found;
        end
    }

    /// Moves the list so far that the chosen line can be seen.
    pub(super) fn follow(&mut self) {
        let (from, to) = (self.at as f32 * ROW, (self.at + 1) as f32 * ROW);
        let tall = self.most_seen();
        let goal = self.scroll.goal();
        if from < goal {
            self.scroll.go(from);
        } else if to > goal + tall {
            self.scroll.go(to - tall);
        }
    }

    fn most_seen(&self) -> f32 {
        let all = (self.found.len() + self.lead()) as f32 * ROW + HEADER + 24.0;
        (all - self.most - HEADER - 20.0).max(ROW)
    }

    fn is_seen(&self, c: &Canvas, y: f32) -> bool {
        y + ROW > HEADER && y < c.h as f32
    }

    fn draw_newer(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        let (newer, kept) = self.newer();
        if self.is_looking {
            return self.draw_note(c, area, "Looking for newer versions\u{2026}", None);
        }
        let stale = self.stale.clone();
        if newer.is_empty() && kept.is_empty() {
            return self.draw_note(c, area, stale.as_deref().unwrap_or("Everything that the list knows is up to date"), Some(("Look again", Hot::Again)));
        }
        let mut y = area.y;
        if let Some(stale) = &stale {
            self.text.draw(c, stale, SMALL, (area.x + 2.0, y + 14.0), Align::Left, theme::muted());
            y += 24.0;
        }
        let words = match newer.len() {
            0 => "Everything else is up to date".to_string(),
            1 => "There is one update".into(),
            count => format!("There are {count} updates"),
        };
        self.text.draw(c, &words, TITLE, (area.x + 2.0, y + 22.0), Align::Left, theme::ink());
        let mut right = area.right();
        if newer.len() > 1 {
            let wide = self.text.width("Update all", PUSH) + 34.0;
            self.draw_push(c, Rect::new(right - wide, y + 6.0, wide, 32.0), "Update all", Hot::RenewAll, true);
            right -= wide + 8.0;
        }
        let wide = self.text.width("Look again", PUSH) + 34.0;
        self.draw_push(c, Rect::new(right - wide, y + 6.0, wide, 32.0), "Look again", Hot::Again, false);
        y += 50.0;
        for at in newer {
            y = self.draw_newer_line(c, area, y, at, None);
        }
        if !kept.is_empty() {
            y += 14.0;
            self.text.draw(c, "Stay as they are", TITLE, (area.x + 2.0, y + 18.0), Align::Left, theme::ink());
            y += 38.0;
            for at in kept {
                let why = self.there[at].stays().unwrap_or("Because you said so");
                y = self.draw_newer_line(c, area, y, at, Some(why));
            }
        }
        y
    }

    fn draw_newer_line(&mut self, c: &mut Canvas, area: Rect, y: f32, at: usize, why: Option<&'static str>) -> f32 {
        if self.is_seen(c, y) {
            let there = self.there[at].clone();
            let versions = there.change();
            let about = why.map_or(versions.clone(), |why| format!("{versions}  \u{B7}  {why}"));
            let push = why.is_none().then_some(("Update", Hot::Renew(at), false));
            let line = Line { name: &there.name, about, icon: &there.icon, to: there.id.clone().map(Hot::Entry), job: self.job_on(&there), push, is_chosen: false };
            self.draw_line(c, Rect::new(area.x, y, area.w, ROW), line);
        }
        y + ROW
    }

    fn draw_there(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        if !self.is_known {
            return self.draw_note(c, area, "Looking what is there\u{2026}", None);
        }
        let there = std::mem::take(&mut self.there);
        let mut y = area.y;
        for (at, one) in there.iter().enumerate().filter(|(_, one)| one.is_program()) {
            if self.is_seen(c, y) {
                let about = [one.maker.as_str(), &one.version].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  \u{B7}  ");
                let line = Line { name: &one.name, about, icon: &one.icon, to: one.id.as_ref().map(|_| Hot::There(at)), job: self.job_on(one), push: Some(("Remove", Hot::Remove(at), false)), is_chosen: false };
                self.draw_line(c, Rect::new(area.x, y, area.w, ROW), line);
            }
            y += ROW;
        }
        self.there = there;
        y
    }

    fn draw_line(&mut self, c: &mut Canvas, area: Rect, line: Line) {
        let body = Rect { h: area.h - 4.0, ..area };
        let y = body.centre().1;
        if line.is_chosen {
            c.fill(body, 12.0, theme::card());
        }
        if let Some(hot) = line.to {
            self.hover(c, body, 12.0, hot);
        }
        self.draw_icon(c, Rect::around(body.x + 28.0, y, 32.0, 32.0), line.icon);
        let mut right = body.right() - 12.0;
        let job = line.job.map(|at| (at, self.jobs[at].clone()));
        let mut about = (line.about, theme::muted());
        match job {
            Some((at, job)) if !job.state.is_over() => {
                about.0 = said(&job.state).unwrap_or(about.0);
                right = self.draw_progress(c, right, y, at);
            }
            job => {
                if let Some((_, job)) = job {
                    if let State::Failed(_) | State::Done(true) = job.state {
                        about = (said(&job.state).unwrap_or_default(), if job.state == State::Done(true) { theme::muted() } else { theme::danger() });
                    }
                }
                if let Some((name, hot, is_main)) = line.push {
                    let wide = self.text.width(name, PUSH) + 30.0;
                    let push = Rect::new(right - wide, y - 15.0, wide, 30.0);
                    self.draw_push(c, push, name, hot, is_main);
                    right = push.x;
                }
            }
        }
        let (x, wide) = (body.x + 58.0, right - body.x - 74.0);
        self.text.draw_fit(c, line.name, STRONG, (x, y - 10.0), wide, theme::ink());
        self.text.draw_fit(c, &about.0, SMALL, (x, y + 11.0), wide, about.1);
    }

    fn draw_icon(&mut self, c: &mut Canvas, area: Rect, path: &str) {
        let usual = native::picture_of_programs();
        let is_missing = !path.is_empty() && matches!(self.icons.get(path), Icon::Missing);
        if let Icon::Ready(icon) = self.icons.get(if path.is_empty() || is_missing { &usual } else { path }) {
            c.sprite(icon, area, 1.0);
        }
    }

    /// A ring that fills, and what stops it. Returns where it begins.
    fn draw_progress(&mut self, c: &mut Canvas, right: f32, y: f32, at: usize) -> f32 {
        let job = self.jobs[at].clone();
        let ring = Rect::around(right - 17.0, y, 34.0, 34.0);
        let (x, _) = ring.centre();
        let share = match job.state {
            State::Loading(there, Some(size)) if size > 0 => Some(there as f32 / size as f32),
            State::Waiting => Some(0.0),
            _ => None,
        };
        c.ring(x, y, 12.0, 2.5, 1.0, theme::shade(40));
        match share {
            Some(share) if share > 0.0 => c.ring(x, y, 12.0, 2.5, share.min(1.0), theme::accent()),
            Some(_) => {}
            None => {
                let place = std::f32::consts::TAU * self.turn;
                for i in 0..10 {
                    let place = place + i as f32 * 0.16;
                    c.fill(Rect::around(x + 12.0 * place.cos(), y + 12.0 * place.sin(), 2.5, 2.5), 1.25, theme::accent().fade((i + 1) as f32 / 10.0));
                }
            }
        }
        if job.may_stop() {
            self.hover(c, ring, 17.0, Hot::Stop(at));
            c.fill(Rect::around(x, y, 7.0, 7.0), 1.5, theme::muted());
        }
        ring.x - 8.0
    }

    fn draw_push(&mut self, c: &mut Canvas, area: Rect, name: &str, hot: Hot, is_main: bool) {
        c.fill(area, area.h / 2.0, if is_main { theme::accent() } else { theme::shade(24) });
        self.hover(c, area, area.h / 2.0, hot);
        self.text.draw(c, name, PUSH, area.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
    }

    fn draw_one(&mut self, c: &mut Canvas, area: Rect, id: &str) -> f32 {
        let Some(entry) = self.all().and_then(|all| all.named(id).cloned()) else {
            let words = if id.starts_with('/') { "Reading the file\u{2026}" } else { "The list does not have this program" };
            return self.draw_note(c, area, words, None);
        };
        let place = self.there_of(id).cloned().and_then(|there| self.there.iter().position(|own| *own == there));
        let there = place.map(|at| self.there[at].clone());
        let about = self.about.get(id).cloned();
        let offer = about.as_ref().and_then(|about| about.as_ref().ok());
        let icon = Rect::new(area.x, area.y + 12.0, 56.0, 56.0);
        self.draw_icon(c, icon, there.as_ref().map_or(entry.icon(), |there| &there.icon));

        let mut right = area.right();
        let y = icon.centre().1;
        let job = self.job_of(id).map(|at| (at, self.jobs[at].clone()));
        let mut note = None;
        match &job {
            Some((at, job)) if !job.state.is_over() => {
                note = said(&job.state).map(|words| (words, theme::muted()));
                right = self.draw_progress(c, right, y, *at);
            }
            _ => {
                let mut pushes: Vec<(&str, Hot, bool)> = Vec::new();
                let is_unrecognised = self.is_unrecognised(id);
                let link = job.as_ref().and_then(|(_, job)| job.link.clone()).filter(|_| there.is_some() || is_unrecognised).or_else(|| there.as_ref()?.link());
                match (&there, place) {
                    (Some(there), Some(at)) => {
                        if there.newer.is_some() && there.stays().is_none() {
                            pushes.push(("Update", Hot::Renew(at), true));
                        }
                        if let Some(link) = link {
                            pushes.push(("Open", Hot::Open(link), pushes.is_empty()));
                        }
                        if there.may_go() {
                            pushes.push(("Remove", Hot::Remove(at), false));
                        }
                    }
                    _ if is_unrecognised => pushes.extend(link.map(|link| ("Open", Hot::Open(link), true))),
                    _ if self.is_known && offer.is_none_or(|about| about.from.is_ok()) => pushes.push((if offer.is_some_and(|about| self.replaces(id, &about.offer.name)) { "Update" } else { "Get" }, Hot::Get(id.into()), true)),
                    _ => {}
                }
                for (name, hot, is_main) in pushes {
                    let wide = self.text.width(name, PUSH) + 40.0;
                    let push = Rect::new(right - wide, y - 17.0, wide, 34.0);
                    self.draw_push(c, push, name, hot, is_main);
                    right = push.x - 8.0;
                }
                if let Some((_, job)) = &job {
                    let is_bad = matches!(job.state, State::Failed(_));
                    let words = said(&job.state).or_else(|| is_unrecognised.then(|| "It is installed now".into()));
                    note = words.map(|words| (words, if is_bad { theme::danger() } else { theme::muted() }));
                }
            }
        }
        let (x, wide) = (icon.right() + 16.0, right - icon.right() - 28.0);
        self.text.draw_fit(c, spoken(&entry.name), Style::ui(21.0, 650), (x, y - 12.0), wide, theme::ink());
        let maker = offer.map_or(entry.id.clone(), |about| about.offer.maker.clone());
        self.text.draw_fit(c, &maker, PLAIN, (x, y + 14.0), wide, theme::muted());
        let mut y = icon.bottom() + 16.0;

        if let Some((words, ink)) = note {
            y = self.draw_words(c, (area.x, y), area.w, &words, 5, ink) + 10.0;
        }
        let about = match about {
            None => {
                self.text.draw(c, "Looking it up\u{2026}", PLAIN, (area.x, y + 10.0), Align::Left, theme::faint());
                return y + 30.0;
            }
            Some(Err(problem)) => {
                y = self.draw_words(c, (area.x, y), area.w, &problem, 4, theme::danger()) + 12.0;
                let wide = self.text.width("Look again", PUSH) + 34.0;
                self.draw_push(c, Rect::new(area.x, y, wide, 32.0), "Look again", Hot::Again, false);
                return y + 40.0;
            }
            Some(Ok(about)) => about,
        };
        if let Err(problem) = about.from.as_ref().map_err(String::clone) {
            y = self.draw_words(c, (area.x, y), area.w, &problem, 3, theme::danger()) + 10.0;
        }
        y = self.draw_words(c, (area.x, y), area.w.min(760.0), &about.offer.about, 24, theme::ink()) + 16.0;
        self.draw_facts(c, Rect { y, ..area }, &about, there.as_ref())
    }

    /// What there is to know about a program, each with what a click on it opens.
    fn draw_facts(&mut self, c: &mut Canvas, area: Rect, about: &About, there: Option<&There>) -> f32 {
        let offer = &about.offer;
        let web = |address: &str| (address.starts_with("https://") || address.starts_with("http://")).then(|| Hot::Site(address.into()));
        let mut facts: Vec<(&str, String, Option<Hot>)> = vec![("Version", offer.version.clone(), web(&offer.news))];
        facts.retain(|(_, version, _)| !version.is_empty());
        if let Some(there) = there {
            facts.push(("On this PC", there.version.clone(), None));
        }
        if !offer.site.is_empty() {
            facts.push(("Website", host(&offer.site), web(&offer.site)));
        }
        if !offer.licence.is_empty() {
            facts.push(("Licence", offer.licence.clone(), web(&offer.licence_site)));
        }
        for (name, words) in &offer.agreements {
            let name = if name.is_empty() { "What you agree to by installing it" } else { name };
            facts.push(("Agreement", web(words).map_or_else(|| format!("{name}: {words}"), |_| name.into()), web(words)));
        }
        if let Ok(source) = &about.from {
            facts.push(("Comes from", source.site.clone(), None));
            facts.extend((!source.needs.is_empty()).then(|| ("Also brings", source.needs.join(", "), None)));
            facts.extend((!source.commands.is_empty()).then(|| ("In a terminal", source.commands.join(", "), None)));
        }
        if !offer.hint.is_empty() {
            facts.push(("Good to know", offer.hint.clone(), None));
        }
        if let Some(place) = there.and_then(There::place) {
            facts.push(("Kept in", place.into(), None));
        }
        const NAMES: f32 = 130.0;
        let wide = area.w - NAMES - 60.0;
        let rows: Vec<(&str, Vec<String>, Option<Hot>)> = facts.into_iter().map(|(name, words, hot)| (name, self.text.in_lines(&words, PLAIN, wide, 4), hot)).collect();
        let keeps = there.is_some_and(There::may_stay);
        let tall = |lines: usize| lines.max(1) as f32 * LINE + 20.0;
        let card = Rect { h: rows.iter().map(|(_, lines, _)| tall(lines.len())).sum::<f32>() + 8.0 + if keeps { 44.0 } else { 0.0 }, ..area };
        c.fill(card, 16.0, theme::card());
        let mut y = card.y + 4.0;
        for (name, lines, hot) in rows {
            let row = Rect::new(card.x + 4.0, y, card.w - 8.0, tall(lines.len()));
            if let Some(hot) = hot {
                self.hover(c, row, 12.0, hot);
                self.text.draw(c, "\u{E8A7}", Style::icon(12.0), (row.right() - 20.0, row.centre().1), Align::Centre, theme::muted());
            }
            self.text.draw(c, name, PLAIN, (row.x + 14.0, y + 10.0 + LINE / 2.0), Align::Left, theme::muted());
            for (i, line) in lines.iter().enumerate() {
                self.text.draw(c, line, PLAIN, (row.x + NAMES, y + 10.0 + (i as f32 + 0.5) * LINE), Align::Left, theme::ink());
            }
            y = row.bottom();
        }
        if keeps {
            let row = Rect::new(card.x + 4.0, y, card.w - 8.0, 44.0);
            let is_on = self.kept.iter().any(|own| own.eq_ignore_ascii_case(&offer.id));
            self.hover(c, row, 12.0, Hot::Keep(offer.id.clone()));
            self.text.draw(c, "Keep this version", PLAIN, (row.x + 14.0, row.centre().1), Align::Left, theme::ink());
            let track = Rect::around(row.right() - 32.0, row.centre().1, 38.0, 22.0);
            c.fill(track, 11.0, if is_on { theme::accent() } else { theme::shade(60) });
            let knob = if is_on { track.right() - 11.0 } else { track.x + 11.0 };
            c.fill(Rect::around(knob, track.centre().1, 16.0, 16.0), 8.0, theme::WHITE);
        }
        card.bottom()
    }

    /// Writes at most so many lines. Returns where they end.
    fn draw_words(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, words: &str, most: usize, ink: Color) -> f32 {
        let mut left = most;
        for part in words.lines().map(str::trim).filter(|part| !part.is_empty()) {
            for line in self.text.in_lines(part, PLAIN, wide, left) {
                self.text.draw(c, &line, PLAIN, (x, y + LINE / 2.0), Align::Left, ink);
                (y, left) = (y + LINE, left.saturating_sub(1));
            }
            if left == 0 {
                break;
            }
            y += 4.0;
        }
        y
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held.as_ref() == Some(&hot) && self.over.as_ref() == Some(&hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }
}

/// The catalogue writes the language behind some names, although every PC gets its own.
fn spoken(name: &str) -> &str {
    name.strip_suffix(" (en-US)").unwrap_or(name)
}

fn said(state: &State) -> Option<String> {
    Some(match state {
        State::Waiting => "Waiting for its turn".into(),
        State::Asking => if cfg!(windows) { "Looking it up\u{2026}" } else { "Asking whether it may\u{2026}" }.into(),
        State::Loading(there, Some(size)) => format!("Getting it: {} of {}", kit::amount(*there), kit::amount(*size)),
        State::Loading(0, None) => "Getting it\u{2026}".into(),
        State::Loading(there, None) => format!("Getting it: {}", kit::amount(*there)),
        State::Installing => "Installing\u{2026}".into(),
        #[cfg(windows)]
        State::Shows => "Its own installer is open and asks the rest".into(),
        State::Removing => "Removing\u{2026}".into(),
        State::Done(true) => if cfg!(windows) { "Done. Start Windows anew before you use it." } else { "Done. Start the PC anew to use what is new." }.into(),
        State::Failed(reason) => reason.clone(),
        State::Done(false) | State::Stopped => return None,
    })
}

/// How it looks with a catalogue that is there already, for checks.
pub fn picture(index: &std::path::Path, page: &str, words: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = View::new(match page {
        "newer" => Wish::Page(Page::Newer),
        "there" => Wish::Page(Page::There),
        "one" => Wish::Page(Page::One(words.into())),
        "link" => store::read(words),
        _ => Wish::Page(Page::Front),
    });
    if let Some(all) = Catalogue::open(index) {
        (view.there, view.front, view.is_known) = (there::all(&all), known::groups(&all), true);
        view.list = List::Here(Arc::new(all));
    }
    if page == "found" {
        view.write(words);
    }
    if let Some(Product { id, .. }) = view.product.take() {
        let name = store::name(&id);
        name.iter().for_each(|name| view.write(name));
        view.product = Some(Product { id, name, is_coming: false });
    }
    if let Some(about) = catalogue::example() {
        view.about.insert(words.into(), Ok(about));
        let mut job = Job::new(What::Get, "7zip.7zip", "", None);
        job.state = State::Loading(31 << 20, Some(92 << 20));
        view.jobs.push(job);
    }
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    for _ in 0..60 {
        view.draw(&mut canvas, 0.1);
        std::thread::sleep(std::time::Duration::from_millis(30));
        if !view.icons.is_waiting() {
            break;
        }
    }
    view.draw(&mut canvas, 1.0);
    canvas
}
