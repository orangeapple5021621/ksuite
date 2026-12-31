//! The recordings there are, and what is found out about them while the window is open already.

use crate::record::Meter;
use kit::tape::{with_media, Played, Tape, SECOND};
use kit::Win;
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::FOLDERID_Documents;

/// What Windows can read; its own recorder has made these over the years.
const ENDINGS: [&str; 7] = ["m4a", "mp3", "wav", "wma", "flac", "aac", "3gp"];

/// Where Windows' recorder keeps them too.
pub fn folder() -> PathBuf {
    kit::folder::known(&FOLDERID_Documents).unwrap_or_default().join("Sound Recordings")
}

fn is_sound(path: &Path) -> bool {
    path.extension().and_then(|ending| ending.to_str()).is_some_and(|ending| ENDINGS.contains(&ending.to_lowercase().as_str()))
}

#[derive(Clone, PartialEq, Debug)]
pub struct Taped {
    pub path: PathBuf,
    /// When it was made, as files count.
    pub when: u64,
}

impl Taped {
    pub fn name(&self) -> String {
        self.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// All of them, the newest first.
pub fn all(folder: &Path) -> Vec<Taped> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<Taped> = files.filter(|file| is_sound(&file.path())).filter_map(|file| Some(Taped { path: file.path(), when: file.metadata().ok()?.last_write_time() })).collect();
    all.sort_by_key(|taped| std::cmp::Reverse(taped.when));
    all
}

pub enum Wish {
    Length(PathBuf),
    Wave(PathBuf),
}

pub enum Told {
    Length(PathBuf, i64),
    Wave(PathBuf, Vec<f32>),
}

/// Looks into the files on a thread of its own.
pub struct Shelf {
    asks: Sender<Wish>,
    told: Receiver<Told>,
    /// In tenths of a microsecond; nothing for a file that cannot be read.
    pub lengths: HashMap<PathBuf, i64>,
    /// How loud the last opened one is all along.
    pub wave: Option<(PathBuf, Arc<Vec<f32>>)>,
}

impl Shelf {
    pub fn new(win: Win, news: u32) -> Self {
        let ((asks, asked), (tell, told)) = (channel(), channel());
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let _ = with_media(|| {
                while let Ok(wish) = asked.recv() {
                    let answer = match wish {
                        Wish::Length(path) => Told::Length(path.clone(), Played::open(&path).map_or(0, |played| played.long())),
                        Wish::Wave(path) => Told::Wave(path.clone(), wave(&path).unwrap_or_default()),
                    };
                    if tell.send(answer).is_err() {
                        break;
                    }
                    Win { hwnd: HWND(window as *mut _) }.post(news, 0, 0);
                }
                Ok(())
            });
        });
        Self { asks, told, lengths: HashMap::new(), wave: None }
    }

    /// One that is told everything beforehand, for checks.
    pub fn made(asks: Sender<Wish>, told: Receiver<Told>, lengths: HashMap<PathBuf, i64>, wave: Option<(PathBuf, Arc<Vec<f32>>)>) -> Self {
        Self { asks, told, lengths, wave }
    }

    pub fn ask_length(&self, path: &Path) {
        let _ = self.asks.send(Wish::Length(path.into()));
    }

    pub fn ask_wave(&mut self, path: &Path) {
        if self.wave.as_ref().is_none_or(|(own, _)| own != path) {
            self.wave = None;
            let _ = self.asks.send(Wish::Wave(path.into()));
        }
    }

    pub fn listen(&mut self) {
        for told in self.told.try_iter() {
            match told {
                Told::Length(path, long) => _ = self.lengths.insert(path, long),
                Told::Wave(path, wave) => self.wave = Some((path, Arc::new(wave))),
            }
        }
    }
}

fn wave(path: &Path) -> Result<Vec<f32>> {
    let mut meter = Meter::default();
    Played::open(path)?.between(0, i64::MAX / 100_000, |frames| {
        meter.add(frames);
        Ok(true)
    })?;
    Ok(meter.bars)
}

/// Writes a part of a recording into a file of its own.
pub fn cut(from: &Path, (begin, end): (i64, i64), to: &Path) -> Result<()> {
    with_media(|| {
        let (played, mut tape) = (Played::open(from)?, Tape::create(to)?);
        let end = end.min(begin + played.long().max(SECOND));
        played.between(begin, end, |frames| tape.add(frames).map(|()| true))?;
        tape.finish()
    })
}

/// Fits a wave into a number of bars.
pub fn fitted(wave: &[f32], count: usize) -> Vec<f32> {
    if wave.is_empty() {
        return vec![0.0; count];
    }
    (0..count)
        .map(|i| {
            let from = i * wave.len() / count;
            let to = ((i + 1) * wave.len()).div_ceil(count).max(from + 1);
            wave[from..to.min(wave.len())].iter().fold(0f32, |loudest, bar| loudest.max(*bar))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::sound::{Frame, RATE};

    #[test]
    fn waves_fit_into_any_width() {
        assert_eq!(fitted(&[0.1, 0.9, 0.2, 0.3], 2), [0.9, 0.3]);
        assert_eq!(fitted(&[0.5], 3), [0.5; 3]);
        assert_eq!(fitted(&[], 2), [0.0; 2]);
        assert_eq!(fitted(&[0.1; 1000], 77).len(), 77);
    }

    #[test]
    fn a_part_is_cut_out() {
        let folder = std::env::temp_dir().join(format!("krec shelf {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (whole, part) = (folder.join("Whole.m4a"), folder.join("Part.m4a"));
        with_media(|| {
            let mut tape = Tape::create(&whole)?;
            for loud in [0.05, 0.5, 0.05] {
                let tone: Vec<Frame> = (0..RATE as usize * 2).map(|i| [loud * (i as f32 / 20.0).sin(); 2]).collect();
                tape.add(&tone)?;
            }
            tape.finish()
        })
        .unwrap();
        cut(&whole, (2 * SECOND, 4 * SECOND), &part).unwrap();
        std::fs::write(folder.join("notes.txt"), "no sound").unwrap();
        assert_eq!(all(&folder).len(), 2);
        let (long, wave) = with_media(|| Ok((Played::open(&part)?.long(), wave(&part)?))).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
        assert!((long - 2 * SECOND).abs() < SECOND / 10, "{long}");
        assert!(wave[3..35].iter().all(|bar| *bar > 0.4), "{wave:?}");
    }
}
