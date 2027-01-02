//! Small pictures of files. All programs of a desktop share them, so each is made only once.

use super::{ffmpeg, kinds, places, uri};
use crate::canvas::Sprite;
use crate::pictures::{self, Flat};
use crate::squares::fill_square;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folders for them, and how large the pictures in there are at most.
const SIZES: [(&str, u32); 4] = [("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)];

/// How this program gets at the picture that lies in a song, if it can.
static COVERS: OnceLock<fn(&Path) -> Option<Vec<u8>>> = OnceLock::new();

pub fn covers_with(find: fn(&Path) -> Option<Vec<u8>>) {
    let _ = COVERS.set(find);
}

/// Into the middle of a square, with what is clear multiplied in.
pub fn squared(flat: Flat) -> Sprite {
    let side = flat.w.max(flat.h);
    let (left, top) = ((side - flat.w) / 2, (side - flat.h) / 2);
    let mut px = vec![0; side * side];
    for (y, row) in flat.px.chunks_exact(flat.w).enumerate() {
        px[(y + top) * side + left..][..flat.w].iter_mut().zip(row).for_each(|(to, p)| {
            let a = p >> 24;
            *to = [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((p >> shift & 255) * a + 127) / 255);
        });
    }
    Sprite::new(side, px)
}

fn place(folder: &str, link: &str) -> PathBuf {
    places::cache().join("thumbnails").join(folder).join(format!("{}.png", super::md5::of(link.as_bytes())))
}

/// What another program made, or this one before. It has to be of the file as it is now.
fn known(path: &Path, link: &str, time: i64) -> Option<Flat> {
    let bytes = std::fs::read(path).ok()?;
    let about = png::Decoder::new(std::io::Cursor::new(&bytes)).read_info().ok()?;
    let says = |name: &str, wanted: &str| about.info().uncompressed_latin1_text.iter().any(|note| note.keyword == name && note.text == wanted);
    if !says("Thumb::MTime", &time.to_string()) || !says("Thumb::URI", link) {
        return None;
    }
    pictures::read(&bytes)
}

fn keep(path: &Path, link: &str, time: i64, flat: &Flat) -> Option<()> {
    let folder = path.parent()?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder).ok()?;
    let notes = [("Thumb::URI", link.to_string()), ("Thumb::MTime", time.to_string()), ("Software", "K Suite".into())];
    let bytes = pictures::with_notes(flat, &notes)?;
    let beside = folder.join(format!(".{}-{}", std::process::id(), path.file_name()?.to_string_lossy()));
    let written = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&beside).and_then(|mut file| std::io::Write::write_all(&mut file, &bytes));
    if written.and_then(|_| std::fs::rename(&beside, path)).is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    Some(())
}

fn is_line_art(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("svg") || ending.eq_ignore_ascii_case("svgz"))
}

/// A picture as a file, which a film or a song has inside.
fn picture_of(path: &Path, size: u64, most: u32) -> Option<Vec<u8>> {
    /// Larger pictures than this take too long for a small one.
    const LARGE: u64 = 300 << 20;
    match kinds::of(path).split('/').next() {
        Some("video") => ffmpeg::still(path, most),
        Some("audio") => COVERS.get()?(path),
        _ => std::fs::read(path).ok().filter(|_| size <= LARGE),
    }
}

/// Where the picture of a film or a song is kept, for programs that want a file.
pub fn kept(path: &Path, size: i32) -> Option<PathBuf> {
    preview(path, size)?;
    let link = uri::of_path(path);
    let wanted = SIZES.iter().position(|(_, most)| *most as i32 >= size).unwrap_or(SIZES.len() - 1);
    SIZES[wanted..].iter().map(|(folder, _)| place(folder, &link)).find(|path| path.is_file())
}

/// A picture of at least this size, unless the file itself is smaller.
pub fn preview(path: &Path, size: i32) -> Option<Sprite> {
    let about = std::fs::metadata(path).ok().filter(|about| about.is_file())?;
    if is_line_art(path) {
        return super::icon::lines(&std::fs::read(path).ok()?, size.max(1) as usize);
    }
    let (link, time) = (uri::of_path(path), about.mtime());
    let wanted = SIZES.iter().position(|(_, most)| *most as i32 >= size).unwrap_or(SIZES.len() - 1);
    let found = SIZES[wanted..].iter().find_map(|(folder, _)| known(&place(folder, &link), &link, time));
    let flat = found.or_else(|| {
        let (folder, most) = SIZES[wanted];
        let flat = pictures::small(&picture_of(path, about.len(), most)?, most)?;
        // There is no use in keeping one of a small picture, nor one of those that are kept.
        let is_picture = kinds::of(path).starts_with("image/");
        if (flat.w.max(flat.h) as u32 == most || !is_picture) && !path.starts_with(places::cache()) {
            keep(&place(folder, &link), &link, time, &flat);
        }
        Some(flat)
    })?;
    let picture = squared(flat);
    // For one that is drawn a lot smaller, all of its pixels have to count.
    Some(if picture.size as i32 > size * 2 { fill_square(&picture, size as usize) } else { picture })
}
