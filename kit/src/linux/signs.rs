//! Signs of windows that say which file they show, for other programs of the suite to find.

use super::post;
use crate::paper::number_of;
use crate::Win;
use std::cell::RefCell;
use std::path::Path;
use windows::core::PCWSTR;

thread_local! {
    static SHOWN: RefCell<Vec<(Win, String)>> = const { RefCell::new(Vec::new()) };
}

fn sign_of(mark: PCWSTR, path: &Path) -> String {
    format!("{} {:x}", unsafe { mark.text() }, number_of(path))
}

/// Writes on a window which file it shows. `mark` is the program's own word for that.
pub fn shows(win: Win, mark: PCWSTR, path: Option<&Path>) {
    let sign = path.map(|path| sign_of(mark, path));
    SHOWN.with_borrow_mut(|shown| {
        if shown.iter().any(|(own, before)| *own == win && Some(before) == sign.as_ref()) {
            return;
        }
        shown.extract_if(.., |(own, _)| *own == win).for_each(|(_, before)| post::hide(&before));
        if let Some(sign) = sign {
            post::show(&sign);
            shown.push((win, sign));
        }
    });
}

/// The window of this program with that sign.
pub(super) fn window_of(sign: &str) -> Option<Win> {
    SHOWN.with_borrow(|shown| shown.iter().find(|(_, own)| own == sign).map(|(win, _)| *win))
}

/// Brings a window to the front that shows this file already.
pub fn go_to(mark: PCWSTR, path: &Path) -> bool {
    let sign = sign_of(mark, path);
    match window_of(&sign) {
        Some(win) => win.focus(),
        None => return post::give(&sign, ""),
    }
    true
}
