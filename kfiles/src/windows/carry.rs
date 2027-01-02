//! Drags of files that only come once they are let go of.

use crate::native::shell::data_of;
use kit::Win;
use std::cell::{Cell, OnceCell};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::SHDoDragDrop;

/// Lets the user drag files that are not in this folder yet. `come` brings them there.
pub fn drag_later(win: Win, folder: &Path, picks: Vec<(String, bool)>, come: impl Fn() -> bool + 'static) {
    // Windows only takes files that are there.
    for (name, is_folder) in &picks {
        let path = folder.join(name);
        let _ = if *is_folder { std::fs::create_dir(path) } else { std::fs::write(path, "") };
    }
    let paths: Vec<PathBuf> = picks.iter().map(|(name, _)| folder.join(name)).collect();
    if let Ok(files) = data_of(win, &paths) {
        let source: IDropSource = Source { come: Box::new(come), may_land: Cell::new(false), is_ready: OnceCell::new() }.into();
        let _ = kit::window::modal(|| unsafe { SHDoDragDrop(Some(win.hwnd), &files, &source, DROPEFFECT_COPY | DROPEFFECT_MOVE) });
    }
}

#[implement(IDropSource)]
struct Source {
    come: Box<dyn Fn() -> bool>,
    may_land: Cell<bool>,
    is_ready: OnceCell<bool>,
}

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if keys.0 & (MK_LBUTTON | MK_RBUTTON).0 != 0 {
            return S_OK;
        }
        let is_ready = self.may_land.get() && *self.is_ready.get_or_init(&self.come);
        if is_ready { DRAGDROP_S_DROP } else { DRAGDROP_S_CANCEL }
    }

    fn GiveFeedback(&self, effect: DROPEFFECT) -> HRESULT {
        self.may_land.set(effect != DROPEFFECT_NONE);
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}
