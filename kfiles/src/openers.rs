//! The programs that can open a file, for "Open with".

use crate::shell::data_of;
use kit::popup::{Item, More};
use kit::registry::{self, CLASSES};
use kit::{Sprite, Win};
use std::cell::RefCell;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

/// The numbers of the menu's entries.
const FIRST: u32 = 60;
const MOST: usize = 16;
const PICTURE: i32 = 16;

thread_local!(static FOUND: RefCell<Vec<IAssocHandler>> = const { RefCell::new(Vec::new()) });

/// Turns Windows' entry that asks for a program into a menu of those that fit. Windows' own question comes last, as
/// it is the only way to say what opens such files from now on.
pub fn dress(asks: &mut Item, files: &[PathBuf]) {
    let [file] = files else { return };
    let Some(kind) = file.extension().map(|kind| format!(".{}", kind.to_string_lossy())) else { return };
    let (id, name) = (asks.id, "Something else\u{2026}");
    asks.name = "Open with".into();
    asks.more = More::Later(Box::new(move || {
        let found = fitting(&kind);
        let programs = found.iter().zip(FIRST..).map(|(program, id)| Item { picture: picture(program), ..Item::new(id, called(program)) });
        let items = programs.chain((!found.is_empty()).then(Item::line)).chain([Item::new(id, name).glyph("\u{E712}")]).collect();
        FOUND.set(found);
        items
    }));
}

/// Opens the files with the program behind this entry. Returns false if it is none of these.
pub fn picked(win: Win, id: u32, files: &[PathBuf]) -> bool {
    let program = FOUND.with_borrow(|found| id.checked_sub(FIRST).and_then(|at| found.get(at as usize)).cloned());
    let Some(program) = program else { return false };
    // Windows starts packaged apps through Explorer here, too.
    let app = Some(unsafe { taken(program.GetName()) }).filter(|name| name.contains('!') && kit::sight::is_desktop_ours());
    if let Some((app, file)) = app.zip(files.first()) {
        kit::app::open_with(&app, file);
    } else if let Ok(files) = data_of(win, files) {
        let _ = unsafe { program.Invoke(&files) };
    }
    true
}

/// Those that Windows recommends, and those that say they can. Without any, those that take whatever they get.
fn fitting(kind: &str) -> Vec<IAssocHandler> {
    let mut all = listed(kind, ASSOC_FILTER_RECOMMENDED);
    let (mut able, mut general) = (Vec::new(), Vec::new());
    for program in listed(kind, ASSOC_FILTER_NONE) {
        match supports(&program, kind) {
            Some(true) => able.push(program),
            None => general.push(program),
            _ => {}
        }
    }
    all.extend(able);
    let mut all = if all.is_empty() { general } else { all };
    // Some are known under several classes.
    let mut names = Vec::new();
    all.retain(|program| {
        let name = called(program);
        let is_new = !name.is_empty() && !names.contains(&name);
        names.push(name);
        is_new
    });
    all.truncate(MOST);
    all
}

fn listed(kind: &str, which: ASSOC_FILTER) -> Vec<IAssocHandler> {
    let mut all = Vec::new();
    unsafe {
        let Ok(list) = SHAssocEnumHandlers(&HSTRING::from(kind), which) else { return all };
        let (mut next, mut count) = ([None], 0);
        while list.Next(&mut next, Some(&mut count)).is_ok() {
            let Some(program) = next[0].take() else { break };
            all.push(program);
        }
    }
    all
}

/// Whether a program lists this kind among those it opens, if it has such a list.
fn supports(program: &IAssocHandler, kind: &str) -> Option<bool> {
    let name = unsafe { taken(program.GetName()) };
    let key = format!(r"Applications\{}\SupportedTypes", name.rsplit('\\').next()?);
    registry::has(CLASSES, &key).then(|| registry::string(CLASSES, &key, kind).is_some())
}

unsafe fn taken(text: Result<PWSTR>) -> String {
    let Ok(text) = text else { return String::new() };
    let taken = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0 as *const _));
    taken
}

fn called(program: &IAssocHandler) -> String {
    unsafe { taken(program.GetUIName()) }
}

fn picture(program: &IAssocHandler) -> Option<Sprite> {
    let (mut file, mut number) = (PWSTR::null(), 0);
    let (place, name) = unsafe {
        let place = program.GetIconLocation(&mut file, &mut number).and_then(|_| if file.is_null() { Err(Error::empty()) } else { Ok(file) });
        (taken(place), taken(program.GetName()))
    };
    let own = |path: &str| kit::icon::of_program(path, PICTURE);
    // Apps from the Store give a line that only Windows can read, and are known by their name instead.
    own(&place).or_else(|| own(&name)).or_else(|| kit::icon::load(&format!(r"shell:AppsFolder\{name}"), PICTURE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_opens_with_something() {
        unsafe { windows::Win32::System::Ole::OleInitialize(None).unwrap() };
        let mut asks = Item::new(500, "Open with...");
        dress(&mut asks, &[r"C:\a.txt".into()]);
        let More::Later(find) = std::mem::take(&mut asks.more) else { panic!() };
        let items = find();
        assert!(items.len() > 2 && items.last().unwrap().id == 500 && items[0].id == FIRST && !items[0].name.is_empty(), "{:?}", items.iter().map(|item| &item.name).collect::<Vec<_>>());
        dress(&mut asks, &[r"C:\a.txt".into(), r"C:\b.txt".into()]);
        assert!(matches!(asks.more, More::None));
    }
}
