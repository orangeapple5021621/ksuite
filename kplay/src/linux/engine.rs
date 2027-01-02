//! What the window gives its orders to.

use crate::tags::Tags;
use kit::awake::Awake;
use kit::{Canvas, Win};
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;
use super::deck::Deck;
use super::remote::Remote;
use windows::core::Result;

pub struct Engine {
    win: Win,
    deck: Option<Arc<Deck>>,
    /// Counts what was opened, so that nothing late is taken for news.
    ticket: isize,
    remote: Remote,
    volume: Cell<f32>,
    /// Where the film is to be seen, in real pixels of the window.
    area: Option<(i32, i32, i32, i32)>,
}

impl Engine {
    pub fn new(win: Win) -> Result<Self> {
        Ok(Self { win, deck: None, ticket: 0, remote: Remote::start(win)?, volume: Cell::new(1.0), area: None })
    }

    fn room(&self) -> (u32, u32) {
        self.area.map_or((0, 0), |(_, _, w, h)| (w.max(0) as u32, h.max(0) as u32))
    }

    pub fn open(&mut self, path: &Path) -> Result<()> {
        self.deck.take().iter().for_each(|deck| deck.end());
        self.ticket += 1;
        let deck = Arc::new(Deck::new(path, self.win, self.ticket, self.remote.bell(), self.volume.get(), self.room()));
        self.deck = Some(deck.clone());
        std::thread::spawn(move || deck.run());
        Ok(())
    }

    /// Lets go of the file.
    pub fn close(&mut self) {
        self.deck.take().iter().for_each(|deck| deck.end());
        self.remote.forget();
        kit::awake::stay("Player", Awake::Nothing);
    }

    /// Whether news are about what is open now.
    pub fn is_about(&self, ticket: isize) -> bool {
        ticket == self.ticket || ticket == 0
    }

    /// What the bar and the media keys work with.
    pub fn introduce(&self, tags: &Tags, _is_film: bool, goes_on: bool) {
        self.remote.introduce(self.deck.clone(), tags.clone(), goes_on);
    }

    pub fn play(&self) {
        self.deck.iter().for_each(Deck::play);
    }

    pub fn pause(&self) {
        self.deck.iter().for_each(Deck::pause);
    }

    pub fn is_playing(&self) -> bool {
        self.deck.as_ref().is_some_and(|deck| deck.is_playing())
    }

    pub fn at(&self) -> Duration {
        self.deck.as_ref().map_or(Duration::ZERO, |deck| {
            let state = deck.state();
            if state.about.length.is_zero() { state.now() } else { state.now().min(state.about.length) }
        })
    }

    /// Nothing for what never ends.
    pub fn length(&self) -> Duration {
        self.deck.as_ref().map_or(Duration::ZERO, |deck| deck.state().about.length)
    }

    pub fn go(&self, at: Duration) {
        let at = at.min(self.length());
        self.deck.iter().for_each(|deck| deck.go(at));
    }

    /// One picture further, or back.
    pub fn step(&self, further: bool) {
        let Some((deck, film)) = self.deck.as_ref().and_then(|deck| Some((deck, deck.state().about.film?))) else { return };
        let number = (self.at().as_secs_f64() * film.rate as f64).round() + if further { 1.0 } else { -1.0 };
        deck.go(Duration::from_secs_f64(number.max(0.0) / film.rate as f64).min(self.length()));
    }

    /// Nothing for music.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.deck.as_ref()?.state().about.film.map(|film| (film.w, film.h))
    }

    /// Ears hear steps that the numbers don't show.
    pub fn set_volume(&self, volume: f32) {
        self.volume.set(volume * volume);
        self.deck.iter().for_each(|deck| deck.change(|state| state.volume = self.volume.get()));
    }

    pub fn set_speed(&self, speed: f32) {
        self.deck.iter().for_each(|deck| deck.set_speed(speed));
    }

    pub fn sounds(&self) -> Vec<String> {
        self.deck.as_ref().map(|deck| deck.state().about.sounds.clone()).unwrap_or_default()
    }

    pub fn sound(&self) -> usize {
        self.deck.as_ref().map_or(0, |deck| deck.state().sound)
    }

    pub fn set_sound(&self, at: usize) {
        self.deck.iter().for_each(|deck| deck.change(|state| state.wanted_sound = Some(at)));
    }

    /// The words that lie in the film itself.
    pub fn words(&self) -> Vec<(u32, String)> {
        self.deck.as_ref().map(|deck| deck.state().about.words.clone()).unwrap_or_default()
    }

    pub fn show_words(&mut self, which: Option<u32>) {
        self.deck.iter().for_each(|deck| deck.show_words(which));
    }

    pub fn said(&self) -> String {
        self.deck.as_ref().map(|deck| deck.state().said.clone()).unwrap_or_default()
    }

    /// Where the film is to be seen, in real pixels of the window, or nowhere.
    pub fn place(&mut self, area: Option<(i32, i32, i32, i32)>) {
        self.area = area;
        self.deck.iter().for_each(|deck| deck.place(self.room()));
    }

    /// Draws what the film shows now into the middle of its place.
    pub fn paint(&self, c: &mut Canvas) {
        let (Some(deck), Some((x, y, w, h))) = (&self.deck, self.area) else { return };
        let picture = deck.picture.lock().unwrap();
        deck.is_seen.store(true, SeqCst);
        if picture.px.is_empty() {
            return;
        }
        let grow = (w as f32 / picture.w as f32).min(h as f32 / picture.h as f32);
        let [wide, high] = [(picture.w, w), (picture.h, h)].map(|(long, room)| ((long as f32 * grow).round() as i32).clamp(1, room));
        let (left, top) = (x + (w - wide) / 2, y + (h - high) / 2);
        for row in 0..high {
            let from = &picture.px[row as usize * picture.h / high as usize * picture.w..][..picture.w];
            let to = &mut c.line(top + row)[left as usize..(left + wide) as usize];
            if to.len() == from.len() {
                to.copy_from_slice(from);
            } else {
                // Only for the moment until there are pictures of this size.
                to.iter_mut().enumerate().for_each(|(i, to)| *to = from[i * picture.w / wide as usize]);
            }
        }
    }
}

impl Deck {
    pub fn play(self: &Arc<Self>) {
        let was_over = self.state().has_ended;
        if was_over {
            self.go(Duration::ZERO);
        }
        self.change(|state| state.plays = true);
        self.tell(crate::news::News::State);
    }

    pub fn pause(self: &Arc<Self>) {
        self.change(|state| state.plays = false);
        self.tell(crate::news::News::State);
    }

    pub fn is_playing(&self) -> bool {
        let state = self.state();
        state.plays && !state.has_ended
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.close();
    }
}
