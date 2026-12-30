//! How the edges of letters are drawn, instead of Windows' "ClearType Text Tuner".

use crate::rows::{percent, Row};
use std::ffi::c_void;
use windows::Win32::UI::WindowsAndMessaging::*;

const EDGES: [&str; 3] = ["Hard", "Smoothed in grey", "Smoothed in colour"];
const ORDERS: [&str; 2] = ["Blue, green, red", "Red, green, blue"];
/// Lower is darker.
const CONTRAST: std::ops::RangeInclusive<u32> = 1000..=2200;

pub fn rows() -> Vec<Row> {
    let is_smooth = read(SPI_GETFONTSMOOTHING) != 0;
    let is_coloured = read(SPI_GETFONTSMOOTHINGTYPE) == FE_FONTSMOOTHINGCLEARTYPE;
    let mut rows = vec![Row::pick("\u{E8D2}", "Edges of letters", EDGES.map(String::from).to_vec(), is_smooth as usize + (is_smooth && is_coloured) as usize, |i| {
        write(SPI_SETFONTSMOOTHING, (i > 0) as u32, 0);
        if i > 0 {
            write(SPI_SETFONTSMOOTHINGTYPE, 0, if i == 2 { FE_FONTSMOOTHINGCLEARTYPE } else { FE_FONTSMOOTHINGSTANDARD });
        }
    }).note("In colour is the sharpest on most screens. Programs that are open follow once they start again")];
    if is_smooth {
        let (least, most) = (*CONTRAST.start(), *CONTRAST.end());
        let at = (most - read(SPI_GETFONTSMOOTHINGCONTRAST).clamp(least, most)) as f32 / (most - least) as f32;
        rows.push(Row::level("\u{E8D3}", "How dark letters are", at, percent, move |at| write(SPI_SETFONTSMOOTHINGCONTRAST, 0, most - (at * (most - least) as f32) as u32)));
    }
    if is_smooth && is_coloured {
        let now = (read(SPI_GETFONTSMOOTHINGORIENTATION) == FE_FONTSMOOTHINGORIENTATIONRGB) as usize;
        rows.push(Row::pick("\u{E790}", "Order of the colours in a dot", ORDERS.map(String::from).to_vec(), now, |i| write(SPI_SETFONTSMOOTHINGORIENTATION, 0, i as u32))
            .note("Try the other one if letters have coloured edges"));
    }
    rows
}

fn read(what: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
    let mut value = 0u32;
    let _ = unsafe { SystemParametersInfoW(what, 0, Some((&raw mut value).cast::<c_void>()), Default::default()) };
    value
}

/// These take their value in the place of a pointer.
fn write(what: SYSTEM_PARAMETERS_INFO_ACTION, number: u32, value: u32) {
    let _ = unsafe { SystemParametersInfoW(what, number, Some(value as usize as *mut c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_pc_says_how_letters_are_drawn() {
        assert!(!super::rows().is_empty());
    }
}
