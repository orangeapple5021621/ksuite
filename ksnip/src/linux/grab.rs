//! Looks at the screens, and at where the windows are.

use crate::grab::{both, is_empty, moved, together, Desk, Screen, Shot};
use kit::grab::Seen;
use kit::Rect;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};

fn seen() -> Result<Vec<Desk>> {
    let desk = |Seen { area, scale, picture }: Seen| {
        let shot = Shot { w: picture.w as i32, h: picture.h as i32, px: picture.px };
        let screens = vec![Screen { area: RECT { left: 0, top: 0, right: shot.w, bottom: shot.h }, scale }];
        Desk { x: area.x as i32, y: area.y as i32, shot, screens }
    };
    Ok(kit::grab::screens()?.into_iter().map(desk).collect())
}

/// What one window can lie over: all screens with X11, and a single one on newer desktops.
pub fn desks() -> Result<Vec<Desk>> {
    let all = seen()?;
    Ok(if std::env::var_os("WAYLAND_DISPLAY").is_some() { all } else { vec![joined(all)] })
}

/// All screens as one picture, black where there is none.
fn joined(mut all: Vec<Desk>) -> Desk {
    let place = |desk: &Desk| RECT { left: desk.x, top: desk.y, right: desk.x + desk.shot.w, bottom: desk.y + desk.shot.h };
    all.sort_by_key(|desk| (desk.x, desk.y));
    // Screens with different scales count in measures of their own, and then seem to lie over each other.
    for i in 1..all.len() {
        if all[..i].iter().any(|before| !is_empty(both(place(before), place(&all[i])))) {
            all[i].x = all[..i].iter().map(|before| place(before).right).max().unwrap_or(0);
        }
    }
    let whole = all.iter().fold(RECT::default(), |whole, desk| together(whole, place(desk)));
    let (w, h) = (whole.right - whole.left, whole.bottom - whole.top);
    let mut shot = Shot { w, h, px: vec![0xFF00_0000; (w * h) as usize] };
    for desk in &all {
        let (x, y) = (desk.x - whole.left, desk.y - whole.top);
        for row in 0..desk.shot.h {
            shot.px[((y + row) * w + x) as usize..][..desk.shot.w as usize].copy_from_slice(desk.shot.row(row));
        }
    }
    let screens = all.iter().map(|desk| Screen { area: moved(place(desk), -whole.left, -whole.top), scale: desk.screens[0].scale }).collect();
    Desk { x: whole.left, y: whole.top, shot, screens }
}

pub fn whole() -> Option<Desk> {
    seen().ok().map(joined)
}

/// The window in front, or its whole screen if there is none.
pub fn picture_of(_: HWND) -> Shot {
    let all = seen().unwrap_or_default();
    let front = windows().first().and_then(|(_, area)| all.iter().map(|desk| desk.shot.cut(desk.inside(*area))).max_by_key(|shot| shot.w * shot.h)).filter(|shot| shot.w > 0);
    front.or(all.into_iter().next().map(|desk| desk.shot)).unwrap_or(Shot { w: 0, h: 0, px: Vec::new() })
}

pub fn untouchable() -> Option<Shot> {
    None
}

/// The windows that can be seen, from the front to the back, with where they are on the screen.
pub fn windows() -> Vec<(HWND, RECT)> {
    let real = |area: Rect| RECT { left: area.x.round() as i32, top: area.y.round() as i32, right: area.right().round() as i32, bottom: area.bottom().round() as i32 };
    kit::grab::windows().into_iter().map(|area| (HWND::default(), real(area))).collect()
}

/// No desktop tells how round its corners are.
pub fn corners(_: HWND) -> f32 {
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(x: i32, w: i32, h: i32, colour: u32) -> Desk {
        Desk { x, y: 0, shot: Shot { w, h, px: vec![colour; (w * h) as usize] }, screens: vec![Screen { area: RECT::default(), scale: 1.0 }] }
    }

    #[test]
    fn screens_become_one_picture() {
        let one = joined(vec![desk(2, 1, 1, 2), desk(0, 2, 2, 1)]);
        assert_eq!((one.shot.w, one.shot.h, &*one.shot.px), (3, 2, &[1, 1, 2, 1, 1, 0xFF00_0000][..]));
        assert_eq!(one.screens[1].area, RECT { left: 2, top: 0, right: 3, bottom: 1 });
        let apart = joined(vec![desk(0, 2, 1, 1), desk(1, 2, 1, 2)]);
        assert_eq!(apart.shot.px, [1, 1, 2, 2]);
    }
}
