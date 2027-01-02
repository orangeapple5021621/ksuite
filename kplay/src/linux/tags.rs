//! What a song or film says about itself, and the picture that lies in a song.

use crate::files;
use crate::tags::Tags;
use kit::songs::{length_of, opened};
use std::path::Path;
use std::time::Duration;
use super::probe::{self, About};
use symphonia::core::formats::{FormatReader, TrackType};
use symphonia::core::meta::{MetadataRevision, StandardTag, StandardVisualKey};

const PATIENCE: Duration = Duration::from_secs(8);

/// Goes through everything that is written in a file besides its sound.
fn each_note(format: &mut dyn FormatReader, mut take: impl FnMut(&MetadataRevision)) {
    let mut notes = format.metadata();
    loop {
        notes.current().into_iter().for_each(&mut take);
        if notes.pop().is_none() {
            return;
        }
    }
}

fn of_song(path: &Path) -> Option<Tags> {
    let mut format = opened(path)?;
    let kind = if files::is_film(path) { TrackType::Video } else { TrackType::Audio };
    let mut tags = Tags { length: format.default_track(kind).and_then(length_of).unwrap_or_default(), ..Tags::default() };
    let mut band = String::new();
    each_note(&mut *format, |notes| {
        let all = notes.media.tags.iter().chain(notes.per_track.iter().flat_map(|track| &track.metadata.tags));
        for tag in all.filter_map(|tag| tag.std.as_ref()) {
            let (place, text) = match tag {
                StandardTag::TrackTitle(text) => (&mut tags.title, text),
                StandardTag::Artist(text) => (&mut tags.artist, text),
                StandardTag::AlbumArtist(text) => (&mut band, text),
                StandardTag::Album(text) => (&mut tags.album, text),
                StandardTag::TrackNumber(number) => {
                    tags.number = *number as u32;
                    continue;
                }
                _ => continue,
            };
            let text = text.trim().replace(['\t', '\n', '\r', '\0'], " ");
            if !text.is_empty() {
                *place = text;
            }
        }
    });
    if tags.artist.is_empty() {
        tags.artist = band;
    }
    Some(tags)
}

fn probed(path: &Path) -> Option<Tags> {
    let about = About::read(&String::from_utf8_lossy(&kit::ffmpeg::said(probe::command(path)?, PATIENCE)?))?;
    Some(Tags { length: about.length, ..about.tags })
}

pub fn read(path: &Path) -> Tags {
    match of_song(path) {
        Some(tags) if !tags.length.is_zero() => tags,
        Some(tags) => Tags { length: probed(path).unwrap_or_default().length, ..tags },
        None => probed(path).unwrap_or_default(),
    }
}

pub fn cover(song: &Path) -> Option<Vec<u8>> {
    let mut best: Option<(bool, Vec<u8>)> = None;
    if let Some(mut format) = opened(song) {
        each_note(&mut *format, |notes| {
            for picture in notes.media.visuals.iter().chain(notes.per_track.iter().flat_map(|track| &track.metadata.visuals)) {
                let is_front = picture.usage == Some(StandardVisualKey::FrontCover);
                if best.as_ref().is_none_or(|(was_front, _)| is_front && !was_front) {
                    best = Some((is_front, picture.data.to_vec()));
                }
            }
        });
        return best.map(|(_, picture)| picture);
    }
    let mut command = kit::ffmpeg::command("ffmpeg")?;
    command.args(["-nostdin", "-i"]).arg(song).args(["-map", "0:v:0", "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "pipe:1"]);
    kit::ffmpeg::said(command, PATIENCE)
}
