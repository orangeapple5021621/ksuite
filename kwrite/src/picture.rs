//! Pictures in documents: rich text takes PNG and JPEG as they are, everything else is turned into PNG.

use crate::model::{kind_of, Kind, Picture, INCH};
use crate::native::picture::look_at;
use std::path::Path;

pub fn is_picture(file: &Path) -> bool {
    const KINDS: [&str; 14] = ["png", "jpg", "jpeg", "jfif", "gif", "bmp", "dib", "webp", "tif", "tiff", "heic", "avif", "ico", "jxr"];
    file.extension().is_some_and(|ending| KINDS.iter().any(|kind| ending.eq_ignore_ascii_case(kind)))
}

/// A picture that can stand in a document, as large as it is `drawn`, or as large as it says itself.
pub fn ready(bytes: Vec<u8>, drawn: Option<(i32, i32)>) -> Option<Picture> {
    let drawn = drawn.filter(|(w, h)| *w > 0 && *h > 0);
    let kind = kind_of(&bytes);
    if let Some(kind @ (Kind::Emf | Kind::Wmf)) = kind {
        let (w, h) = drawn.unwrap_or((3 * INCH, 2 * INCH));
        return Some(Picture { kind, bytes, w, h });
    }
    if let (Some(kind), Some((w, h))) = (kind, drawn) {
        return Some(Picture { kind, bytes, w, h });
    }
    let (turned, own) = look_at(&bytes, kind.is_none())?;
    let (w, h) = drawn.unwrap_or(fitting(own));
    Some(Picture { kind: kind.unwrap_or(Kind::Png), bytes: turned.unwrap_or(bytes), w, h })
}

/// The same shape in what rich text can hold.
fn fitting((w, h): (i32, i32)) -> (i32, i32) {
    const MOST: i32 = 31000;
    let by = (MOST as f32 / w.max(h).max(1) as f32).min(1.0);
    ((w as f32 * by).round().max(15.0) as i32, (h as f32 * by).round().max(15.0) as i32)
}

/// Makes it no wider than the text.
pub fn within(picture: Picture, most: i32) -> Picture {
    if picture.w <= most {
        return picture;
    }
    let h = (picture.h as i64 * most as i64 / picture.w as i64).max(1) as i32;
    Picture { w: most, h, ..picture }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A real picture, an inch wide.
    pub fn small() -> Picture {
        #[cfg(windows)]
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        ready(bitmap(), Some((INCH, INCH / 2))).unwrap()
    }

    /// Two by two points in 24 bits.
    fn bitmap() -> Vec<u8> {
        let mut bytes = b"BM".to_vec();
        bytes.extend(70u32.to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(54u32.to_le_bytes());
        bytes.extend([40u32, 2, 2].map(u32::to_le_bytes).concat());
        bytes.extend([1, 0, 24, 0]);
        bytes.extend([0u32, 16, 3780, 3780, 0, 0].map(u32::to_le_bytes).concat());
        bytes.extend([255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0]);
        bytes
    }

    #[test]
    fn other_kinds_become_png() {
        #[cfg(windows)]
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let picture = ready(bitmap(), None).unwrap();
        assert_eq!((picture.kind, picture.w, picture.h), (Kind::Png, 30, 30));
        assert_eq!(kind_of(&picture.bytes), Some(Kind::Png));
        let again = ready(picture.bytes.clone(), Some((1440, 720))).unwrap();
        assert_eq!((again.w, again.h, &again.bytes), (1440, 720, &picture.bytes));
        assert!(ready(b"no picture".to_vec(), None).is_none());
        assert_eq!(within(again, 720).h, 360);
        assert_eq!((fitting((115200, 32400)), fitting((300, 200))), ((31000, 8719), (300, 200)));
    }
}
