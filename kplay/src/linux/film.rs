//! The pictures of a film, each at its time, and the words that lie in it.

use crate::words;
use std::io::Read;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use super::deck::{Deck, Turn, When};
use super::probe::Film;

/// The picture that is to be seen now.
#[derive(Default)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

fn command(deck: &Deck, turn: &Turn, film: Film) -> Option<Command> {
    // Just before its time, or the picture that was asked for may be left out.
    let from = turn.from.saturating_sub(Duration::from_secs_f32(0.25 / film.rate));
    let mut command = kit::ffmpeg::command("ffmpeg")?;
    command.arg("-nostdin").args(kit::ffmpeg::start(from)).arg("-i").arg(&deck.path).args(["-map", "0:V:0", "-vf"]);
    command.arg(format!("fps={}:start_time=0,scale={}:{}:flags=bilinear,setsar=1", film.rate, turn.size.0, turn.size.1));
    command.args(["-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1"]);
    Some(command)
}

fn bytes_of(pixels: &mut [u32]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast(), std::mem::size_of_val(pixels)) }
}

/// Shows them until the deck is closed.
pub fn show(deck: Arc<Deck>, film: Film) {
    let mut next = Picture::default();
    let mut last = None;
    while let Some(turn) = deck.next_turn(last.as_ref()) {
        let (w, h) = (turn.size.0 as usize, turn.size.1 as usize);
        let mut tool = command(&deck, &turn, film).and_then(|command| deck.start(command));
        let mut count = 0;
        loop {
            next.px.resize(w * h, 0);
            (next.w, next.h) = (w, h);
            let is_there = tool.as_mut().is_some_and(|tool| tool.read_exact(bytes_of(&mut next.px)).is_ok());
            if !is_there {
                deck.film_is_over(&turn);
                break;
            }
            match deck.when(&turn, count, film.rate) {
                When::Now => deck.show(&mut next, &turn),
                When::TooLate => {}
                When::Never => break,
            }
            count += 1;
        }
        last = Some(turn);
    }
}

/// Takes the words out of the film. They come little by little, as the whole file has to be read for them.
pub fn read_words(deck: Arc<Deck>, which: u32) {
    const EACH: Duration = Duration::from_millis(500);
    let Some(mut command) = kit::ffmpeg::command("ffmpeg") else { return };
    command.args(["-nostdin", "-i"]).arg(&deck.path).args(["-map", &format!("0:s:{which}"), "-c:s", "srt", "-f", "srt", "pipe:1"]);
    let Some(mut tool) = deck.start(command) else { return };
    let (mut text, mut room, mut last) = (Vec::new(), [0; 1 << 14], Instant::now());
    while let Ok(count @ 1..) = tool.read(&mut room) {
        text.extend_from_slice(&room[..count]);
        if last.elapsed() > EACH {
            last = Instant::now();
            if !deck.take_words(which, words::parse(&String::from_utf8_lossy(&text))) {
                return;
            }
        }
    }
    deck.take_words(which, words::parse(&String::from_utf8_lossy(&text)));
}
