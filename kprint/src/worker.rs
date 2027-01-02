//! Everything that waits for a printer happens on this thread, so the window stays quick. A printer in the network
//! can take seconds to answer.

use crate::native::{self, Desk};
use crate::printer::{Abilities, Choices};
use crate::work::Work;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

pub enum Ask {
    /// How a page looks, not larger than this, in the pixels of the screen.
    Show { choices: Choices, page: usize, room: (i32, i32) },
    Print { choices: Choices, file: Option<PathBuf> },
}

pub enum Told {
    /// The printers of this PC. Nothing if the service for them is off.
    Printers(Option<Vec<String>>),
    /// What the chosen printer can do, and how the work lies on its paper.
    Ready { can: Abilities, sideways: bool, count: usize },
    Page { page: usize, w: i32, h: i32, px: Vec<u32> },
    Printing(usize, usize),
    Done,
    Failed(String),
}

pub struct Job {
    pub files: Vec<PathBuf>,
    pub title: String,
    pub font: String,
}

/// Drawn this much larger, and then made smaller, letters keep their shape.
pub const FINER: i32 = 3;

/// `bell` is rung after each word that was sent.
pub fn start(job: Job, bell: impl Fn() + Send + 'static) -> (Sender<Ask>, Receiver<Told>) {
    let ((ask, asked), (tell, told)) = (channel(), channel());
    std::thread::spawn(move || {
        native::with_com();
        let say = |word| {
            let _ = tell.send(word);
            bell();
        };
        let work = match Work::open(&job.files, &job.font) {
            Ok(work) => work,
            Err(problem) => return say(Told::Failed(problem.to_string())),
        };
        say(Told::Printers(native::all()));
        let mut desk = Desk::new(work, job.title);
        let mut waiting = VecDeque::new();
        while let Ok(next) = asked.recv() {
            waiting.push_back(next);
            waiting.extend(asked.try_iter());
            while let Some(next) = waiting.pop_front() {
                // Only the last look counts.
                if matches!((&next, waiting.front()), (Ask::Show { .. }, Some(Ask::Show { .. }))) {
                    continue;
                }
                desk.answer(next, &say);
                waiting.extend(asked.try_iter());
            }
        }
    });
    (ask, told)
}

/// Makes a picture smaller that was drawn `FINER` times as large, `w` and `h` being what it becomes.
pub fn smaller(large: &[u32], w: usize, h: usize, is_grey: bool) -> Vec<u32> {
    const F: usize = FINER as usize;
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            for row in 0..F {
                let start = (y * F + row) * w * F + x * F;
                for p in &large[start..start + F] {
                    (sum[0], sum[1], sum[2]) = (sum[0] + (p >> 16 & 255), sum[1] + (p >> 8 & 255), sum[2] + (p & 255));
                }
            }
            let [r, g, b] = sum.map(|sum| sum / (F * F) as u32);
            let grey = r * 77 + g * 150 + b * 29 >> 8;
            px.push(0xFF00_0000 | if is_grey { grey * 0x01_0101 } else { r << 16 | g << 8 | b });
        }
    }
    px
}
