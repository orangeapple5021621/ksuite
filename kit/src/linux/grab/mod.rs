//! What can be seen on the screens, as pictures, and where the windows are on them. Each desktop has its own way.

mod kwin;
mod places;
mod portal;
mod wlr;
mod x11;

use super::pictures::{Flat, USUAL_DPI};
use crate::canvas::Rect;
use crate::window::{monitor_under, monitors, name_of, place_on};
use windows::core::Result;

pub use places::windows;
pub use portal::{asked, asked_colour};

pub struct Seen {
    /// Where the screen is, in real pixels.
    pub area: Rect,
    pub scale: f32,
    pub picture: Flat,
}

/// Every screen as it is now, without the pointer. Only the thread with the windows may ask.
pub fn screens() -> Result<Vec<Seen>> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return monitors().into_iter().map(|screen| Ok(Seen { area: screen.area, scale: screen.scale, picture: x11::take(screen.area)? })).collect();
    }
    let all = wlr::take().or_else(|_| kwin::take(&names()))?;
    let seen = |(name, picture): (String, Flat)| {
        let screen = monitor_under(place_on(&name)?);
        Some(Seen { area: screen.area, scale: screen.scale, picture })
    };
    Ok(all.into_iter().filter_map(seen).collect())
}

/// What the display calls its screens.
fn names() -> Vec<String> {
    monitors().iter().filter_map(|screen| name_of(screen.area)).collect()
}

/// The ways in which displays store pixels, each as four letters in a number.
const XRGB: [u32; 2] = [0, 1];
const XBGR: [u32; 2] = [u32::from_le_bytes(*b"XB24"), u32::from_le_bytes(*b"AB24")];
const XRGB_FINE: [u32; 2] = [u32::from_le_bytes(*b"XR30"), u32::from_le_bytes(*b"AR30")];
const XBGR_FINE: [u32; 2] = [u32::from_le_bytes(*b"XB30"), u32::from_le_bytes(*b"AB30")];

/// Lines of pixels with something between them, in one of those ways.
fn flat(bytes: &[u8], w: usize, h: usize, stride: usize, kind: u32) -> Result<Flat> {
    if w == 0 || h == 0 || stride < w * 4 || bytes.len() < stride * (h - 1) + w * 4 {
        return Err("the display gave half a picture".into());
    }
    let swapped = |p: u32| p & 0xFF00 | p >> 16 & 0xFF | (p & 0xFF) << 16;
    let coarse = |p: u32| (p >> 22 & 0xFF) << 16 | (p >> 12 & 0xFF) << 8 | p >> 2 & 0xFF;
    let into: fn(u32) -> u32 = match kind {
        kind if XRGB.contains(&kind) => |p| p,
        kind if XBGR.contains(&kind) => swapped,
        kind if XRGB_FINE.contains(&kind) => coarse,
        kind if XBGR_FINE.contains(&kind) => |p| (p >> 2 & 0xFF) << 16 | (p >> 12 & 0xFF) << 8 | p >> 22 & 0xFF,
        _ => return Err("the display stores its picture in an unknown way".into()),
    };
    let px = bytes.chunks(stride).take(h).flat_map(|line| line[..w * 4].chunks_exact(4)).map(|p| into(u32::from_le_bytes(p.try_into().unwrap())) | 0xFF00_0000).collect();
    Ok(Flat { w, h, px, dpi: USUAL_DPI })
}

/// Undoes that a screen on its side gets its picture turned to the left, by so many quarters.
fn upright(picture: Flat, quarters: u32) -> Flat {
    (0..quarters % 4).fold(picture, |from, _| {
        let (w, h) = (from.h, from.w);
        let px = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| from.px[(from.h - 1 - x) * from.w + y]).collect();
        Flat { w, h, px, dpi: from.dpi }
    })
}

/// From the measures of a display with Wayland to those of the suite.
fn real(x: f32, y: f32, w: f32, h: f32) -> Option<Rect> {
    let (middle_x, middle_y) = (x + w / 2.0, y + h / 2.0);
    let screen = monitors().into_iter().find(|screen| screen.area.has(middle_x * screen.scale, middle_y * screen.scale))?;
    Some(Rect::new(x * screen.scale, y * screen.scale, w * screen.scale, h * screen.scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::pictures;

    #[test]
    fn pixels_are_understood_in_every_way() {
        let line = [0x0011_2233u32.to_le_bytes(), [9; 4]].concat();
        let two = [line.clone(), line].concat();
        assert_eq!(flat(&two, 1, 2, 8, XRGB[0]).unwrap().px, [0xFF11_2233; 2]);
        assert_eq!(flat(&two, 1, 2, 8, XBGR[0]).unwrap().px, [0xFF33_2211; 2]);
        let fine = (0x3FFu32 << 20 | 0x200 << 10 | 0x004).to_le_bytes();
        assert_eq!(flat(&fine, 1, 1, 4, XRGB_FINE[0]).unwrap().px, [0xFFFF_8001]);
        assert_eq!(flat(&fine, 1, 1, 4, XBGR_FINE[1]).unwrap().px, [0xFF01_80FF]);
        assert!(flat(&two, 1, 3, 8, XRGB[0]).is_err() && flat(&two, 1, 1, 8, 77).is_err());
    }

    #[test]
    fn a_screen_on_its_side_is_put_upright() {
        // Two wide and one high, turned to the left: what was right is on top.
        let turned = || Flat { w: 1, h: 2, px: vec![2, 1], dpi: 96.0 };
        let one = upright(turned(), 1);
        assert_eq!((one.w, one.h, one.px), (2, 1, vec![1, 2]));
        assert_eq!((upright(turned(), 2).px, upright(turned(), 4).px, upright(turned(), 3).px), (vec![1, 2], vec![2, 1], vec![2, 1]));
    }

    /// `KSUITE_SEEN=FILE.png` keeps the first.
    #[test]
    #[ignore = "looks at the real screens"]
    fn the_screens_can_be_seen() {
        crate::window::init();
        let start = std::time::Instant::now();
        let all = screens().unwrap();
        println!("{} screens in {:?}", all.len(), start.elapsed());
        for one in &all {
            let colours: std::collections::HashSet<u32> = one.picture.px.iter().copied().collect();
            println!("{:?}: {} x {}, {} colours", one.area, one.picture.w, one.picture.h, colours.len());
            assert!(colours.len() > 20 && (one.picture.w as f32, one.picture.h as f32) == (one.area.w, one.area.h));
        }
        windows().iter().for_each(|place| println!("{place:?}"));
        if let Some(path) = std::env::var_os("KSUITE_SEEN") {
            let one = &all[0].picture;
            std::fs::write(path, pictures::write(pictures::Kind::Png, (one.w, one.h), &one.px, false, one.dpi).unwrap()).unwrap();
        }
    }
}
