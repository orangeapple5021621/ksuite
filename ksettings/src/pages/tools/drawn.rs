//! Characters of one's own that every program can show, instead of the "Private Character Editor".

use super::{complain, List};
use crate::glyph::{font, Drawing, SIDE};
use crate::picker;
use crate::rows::{Group, Row};
use kit::own::{characters, file_name, folder, Character, FIRST, LAST};
use kit::registry::{forget, set_text, text, USER};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Globalization::GetACP;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

const PEN: &str = "\u{E70F}";
/// The value that says which font Windows asks for letters that no other has.
const LINK: &str = "SystemDefaultEUDCFont";
/// Lines that help to draw. They are too light to become part of a character.
const HELP: u8 = 222;
/// How much of its square a picture from elsewhere leaves free on each side.
const MARGIN: usize = 14;

static LIST: List = List::new();

windows::core::link!("gdi32.dll" "system" fn EnableEUDC(on: BOOL) -> BOOL);

pub fn read() -> Vec<Group> {
    let all = characters();
    if is_stale(&all) && !link(&all) {
        complain("The font with your characters could not be written");
    }
    let new = vec![
        Row::button(PEN, "Draw one", "Draw", || match blank() {
            Some(picture) => draw(&picture),
            None => complain("The picture could not be made"),
        }).note("Opens Paint. The upper grey line is as high as a large letter, letters stand on the lower one. Save when you are done"),
        Row::button("\u{E91B}", "Make one from a picture", "Choose\u{2026}", || if let Some(file) = picker::ask(picker::PICTURES) {
            if take(Path::new(&file)).is_err() {
                complain("Nothing in this picture is dark enough to become a character");
            }
        }).note("A logo or a signature. What is dark becomes the character"),
    ];
    let rows = all.iter().zip(1..).flat_map(|(one, number)| rows(one, number)).collect();
    vec![Group::new("Something new", new), Group::new("Yours", rows)]
}

fn rows(one: &Character, number: usize) -> Vec<Row> {
    let name = if one.name.is_empty() { format!("Character {number}") } else { one.name.clone() };
    let mut rows = LIST.entry(&one.letter.to_string(), PEN, name, "Copy it, or press Win+. and find it among the symbols", || {
        let (letter, picture) = (one.letter, one.picture.clone());
        let (old, gone) = (picture.clone(), picture.clone());
        vec![
            Row::button("", "Put it into a text", "Copy", move || kit::input::copy(&letter.to_string())),
            Row::field("", "Its name", one.name.clone(), "Such as signature", move |name| {
                let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(40).collect();
                let _ = std::fs::rename(&old, folder().join(file_name(letter, name.trim())));
            }),
            Row::button("", "Change the drawing", "Draw", move || draw(&picture)),
            Row::value("", "Its number", format!("U+{:04X}", letter as u32)),
            Row::careful("", "Remove it", "Remove", move || {
                let _ = std::fs::remove_file(&gone);
                LIST.open("");
            }).note("Texts that have it show an empty box instead"),
        ]
    });
    rows[0].icon = Some(one.picture.to_string_lossy().into_owned());
    rows
}

fn draw(picture: &Path) {
    if let Some(paint) = kit::sibling("kpaint.exe") {
        let _ = std::process::Command::new(paint).arg(picture).spawn();
    }
}

fn free() -> Option<char> {
    let taken: Vec<char> = characters().iter().map(|one| one.letter).collect();
    (FIRST..=LAST).filter_map(char::from_u32).find(|letter| !taken.contains(letter))
}

/// An empty square with lines where letters stand and end.
fn blank() -> Option<PathBuf> {
    let mut light = vec![255u8; SIDE * SIDE];
    for y in [SIDE / 10, SIDE * 8 / 10] {
        light[y * SIDE..(y + 1) * SIDE].fill(HELP);
    }
    put(&light)
}

fn put(light: &[u8]) -> Option<PathBuf> {
    std::fs::create_dir_all(folder()).ok()?;
    let file = folder().join(file_name(free()?, ""));
    write(light, &file).ok()?;
    Some(file)
}

/// Cuts what is dark out of a picture and puts it into the middle of a square.
fn take(file: &Path) -> Result<()> {
    let (dark, w, h) = darkness(file)?;
    let is_dark = |x: usize, y: usize| dark[y * w + x] >= 0.5;
    let columns: Vec<usize> = (0..w).filter(|x| (0..h).any(|y| is_dark(*x, y))).collect();
    let lines: Vec<usize> = (0..h).filter(|y| (0..w).any(|x| is_dark(x, *y))).collect();
    let (Some((left, right)), Some((top, bottom))) = (columns.first().zip(columns.last()), lines.first().zip(lines.last())) else { return Err(E_FAIL.into()) };
    let room = (SIDE - MARGIN * 2) as f32;
    let scale = room / (right - left + 1).max(bottom - top + 1) as f32;
    let begin = |from: usize, to: usize| (SIDE as f32 - (to - from + 1) as f32 * scale) / 2.0;
    let (x0, y0) = (begin(*left, *right), begin(*top, *bottom));
    // Which points of the picture make one of the square, and how much each counts.
    let reach = (1.0 / scale).max(1.0);
    let shares = |start: f32, from: usize| -> Vec<Vec<(i64, f32)>> {
        (0..SIDE).map(|at| {
            let middle = (at as f32 + 0.5 - start) / scale + from as f32 - 0.5;
            let near = (middle - reach).ceil() as i64..=(middle + reach).floor() as i64;
            let all: Vec<(i64, f32)> = near.map(|point| (point, 1.0 - (point as f32 - middle).abs() / reach)).collect();
            let sum: f32 = all.iter().map(|(_, share)| share).sum();
            all.into_iter().map(|(point, share)| (point, share / sum)).collect()
        }).collect()
    };
    let (across, down) = (shares(x0, *left), shares(y0, *top));
    let seen = |x: i64, y: i64| if (0..w as i64).contains(&x) && (0..h as i64).contains(&y) { dark[y as usize * w + x as usize] } else { 0.0 };
    let light: Vec<u8> = (0..SIDE * SIDE).map(|i| {
        let dark: f32 = down[i / SIDE].iter().map(|(y, much)| across[i % SIDE].iter().map(|(x, share)| seen(*x, *y) * share).sum::<f32>() * much).sum();
        255 - (dark * 255.0).round() as u8
    }).collect();
    put(&light).map(|_| ()).ok_or_else(|| E_FAIL.into())
}

/// How dark each point of a picture is on white paper. If it is see-through, what can be seen counts as dark.
fn darkness(file: &Path) -> Result<(Vec<f32>, usize, usize)> {
    unsafe {
        let maker: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = maker.CreateDecoderFromFilename(&HSTRING::from(file.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let picture = maker.CreateFormatConverter()?;
        picture.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        picture.GetSize(&mut w, &mut h)?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        picture.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        let is_clear = pixels.chunks_exact(4).filter(|pixel| pixel[3] < 128).count() * 20 > pixels.len() / 4;
        let dark = pixels.chunks_exact(4).map(|pixel| {
            let seen = pixel[3] as f32 / 255.0;
            let light = (pixel[0] as f32 * 0.114 + pixel[1] as f32 * 0.587 + pixel[2] as f32 * 0.299) / 255.0;
            if is_clear { seen } else { (1.0 - light) * seen }
        }).collect();
        Ok((dark, w as usize, h as usize))
    }
}

fn write(light: &[u8], to: &Path) -> Result<()> {
    unsafe {
        let maker: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let side = SIDE as u32;
        let picture = maker.CreateBitmapFromMemory(side, side, &GUID_WICPixelFormat8bppGray, side, light)?;
        let stream = maker.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(to.as_os_str()), GENERIC_WRITE.0)?;
        let file = maker.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        file.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut page = None;
        file.CreateNewFrame(&mut page, std::ptr::null_mut())?;
        let page = page.ok_or(E_FAIL)?;
        page.Initialize(None)?;
        page.WriteSource(&picture, std::ptr::null())?;
        page.Commit()?;
        file.Commit()
    }
}

/// A drawing in the size that all have, whatever was made of it in Paint.
fn drawing(file: &Path) -> Result<Drawing> {
    let (dark, w, h) = darkness(file)?;
    if (w, h) == (SIDE, SIDE) {
        return Ok(Drawing(dark));
    }
    Ok(Drawing((0..SIDE * SIDE).map(|i| dark[(i / SIDE * h / SIDE) * w + i % SIDE * w / SIDE]).collect()))
}

/// Where Windows looks for the font, which depends on the language of older programs.
fn key() -> String {
    format!(r"EUDC\{}", unsafe { GetACP() })
}

fn linked() -> Option<PathBuf> {
    text(USER, &key(), LINK).map(PathBuf::from).filter(|font| font.starts_with(folder()))
}

/// Whether the font was made before the last change to a drawing.
fn is_stale(all: &[Character]) -> bool {
    let changed = |file: &Path| std::fs::metadata(file).and_then(|about| about.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    match linked() {
        Some(font) => all.is_empty() || all.iter().map(|one| changed(&one.picture)).any(|when| when > changed(&font)) || count_of(&font) != all.len(),
        None => !all.is_empty(),
    }
}

/// The font is called after how many letters are in it, so one that was removed is noticed as well.
fn count_of(font: &Path) -> usize {
    font.file_stem().and_then(|name| name.to_str()?.rsplit(' ').next()?.parse().ok()).unwrap_or(0)
}

/// Makes the font and has Windows ask it. While it is in use nobody can write to it, so each has a new name.
fn link(all: &[Character]) -> bool {
    let old = linked();
    let is_even = old.as_ref().is_some_and(|font| font.to_string_lossy().contains("even"));
    let file = folder().join(format!("{} {}.tte", if is_even { "odd" } else { "even" }, all.len()));
    let letters: Vec<(char, Drawing)> = all.iter().filter_map(|one| Some((one.letter, drawing(&one.picture).ok()?))).collect();
    unsafe {
        let _ = EnableEUDC(BOOL(0));
        let done = if letters.is_empty() {
            forget(&key(), LINK);
            true
        } else {
            let written = std::fs::write(&file, font(&letters)).is_ok();
            if written {
                set_text(&key(), LINK, &file.to_string_lossy());
            }
            written
        };
        let _ = EnableEUDC(BOOL(1));
        if let Some(old) = old.filter(|old| done && *old != file) {
            let _ = std::fs::remove_file(old);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_says_how_many_are_in_it() {
        assert_eq!((count_of(Path::new(r"C:\x\even 12.tte")), count_of(Path::new("x.tte"))), (12, 0));
    }

    /// Makes a character of its own out of a picture, and takes it away again.
    #[test]
    #[ignore]
    fn a_picture_becomes_a_character() {
        crate::worker::prepare();
        let before = characters().len();
        let file = std::env::temp_dir().join("k circle.png");
        let light: Vec<u8> = (0..SIDE * SIDE).map(|i| if ((i % SIDE) as f32 - 60.0).hypot((i / SIDE) as f32 - 60.0) < 40.0 { 0 } else { 255 }).collect();
        write(&light, &file).unwrap();
        take(&file).unwrap();
        let all = characters();
        let new = &all.iter().find(|one| one.picture.metadata().unwrap().modified().unwrap().elapsed().unwrap().as_secs() < 5).unwrap().picture;
        let made = drawing(new).unwrap().0;
        let dark = made.iter().filter(|dark| **dark > 0.5).count() as f32;
        // The circle, 79 points wide, now fills the square but for its margin.
        let radius = (SIDE - MARGIN * 2) as f32 / 2.0 * 80.0 / 79.0;
        assert!((dark / (std::f32::consts::PI * radius * radius) - 1.0).abs() < 0.01, "{dark}");
        assert!(is_stale(&all) && link(&all) && !is_stale(&all) && linked().unwrap().is_file());
        std::fs::remove_file(new).unwrap();
        assert!(is_stale(&characters()) && link(&characters()));
        assert_eq!((characters().len(), linked().is_some()), (before, before > 0));
    }
}
