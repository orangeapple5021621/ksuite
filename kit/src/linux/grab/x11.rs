//! Any display with X11, where every program may look at everything.

use super::{flat, Flat, XRGB};
use crate::canvas::Rect;
use windows::core::Result;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};

pub fn take(area: Rect) -> Result<Flat> {
    let (conn, number) = x11rb::connect(None)?;
    let root = conn.setup().roots[number].root;
    let (w, h) = (area.w as usize, area.h as usize);
    let image = conn.get_image(ImageFormat::Z_PIXMAP, root, area.x as i16, area.y as i16, w as u16, h as u16, u32::MAX)?.reply()?;
    flat(&image.data, w, h, image.data.len() / h.max(1), XRGB[0])
}
