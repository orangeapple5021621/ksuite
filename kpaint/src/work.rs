//! Everything that is in the menus, and the files.

use crate::area::Area;
use crate::native::clip;
use crate::editor::{self, Tool};
use crate::effect::{self, Effect, Group};
use crate::files::{self, Choices, KINDS, READABLE};
use crate::mask::Mask;
use crate::panel::{Asked, Form, Panel, SIZES};
use crate::picture::{Picture, State};
use crate::sizes::{flip, resize, straighten, Flip, Way};
use crate::view::{Ask, Paint, Tab};
use kit::popup::{Item, Mark};
use kit::Win;
use kpick::files::Wish;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    New,
    Open,
    Save,
    SaveAs,
    SaveAll,
    Print,
    CloseTab,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    CopyMerged,
    Paste,
    PasteLayer,
    PasteNew,
    Erase,
    Fill,
    All,
    Nothing,
    Invert,
    Grow,
    Shrink,
    Feather,
    Crop,
    Resize,
    Canvas,
    Trim,
    Across,
    Down,
    Right,
    Left,
    Half,
    Straighten,
    Flatten,
    AddLayer,
    Import,
    Double,
    Remove,
    Merge,
    Up,
    Lower,
    LayerAcross,
    LayerDown,
    Rename,
    Repeat,
    In,
    Out,
    Fit,
    Full,
    Grid,
    Ruler,
}

/// What each is called, its sign and its keys.
const WORK: [(Do, &str, &str, &str); 52] = [
    (Do::New, "New…", "\u{E7C3}", "Ctrl+N"),
    (Do::Open, "Open…", "\u{E8E5}", "Ctrl+O"),
    (Do::Save, "Save", "\u{E74E}", "Ctrl+S"),
    (Do::SaveAs, "Save as…", "\u{E792}", "Ctrl+Shift+S"),
    (Do::SaveAll, "Save all", "\u{EA35}", "Ctrl+Alt+S"),
    (Do::Print, "Print…", "\u{E749}", "Ctrl+P"),
    (Do::CloseTab, "Close picture", "\u{E8BB}", "Ctrl+W"),
    (Do::Quit, "Quit", "", ""),
    (Do::Undo, "Undo", "\u{E7A7}", "Ctrl+Z"),
    (Do::Redo, "Redo", "\u{E7A6}", "Ctrl+Y"),
    (Do::Cut, "Cut", "\u{E8C6}", "Ctrl+X"),
    (Do::Copy, "Copy", "\u{E8C8}", "Ctrl+C"),
    (Do::CopyMerged, "Copy all layers", "", "Ctrl+Shift+C"),
    (Do::Paste, "Paste", "\u{E77F}", "Ctrl+V"),
    (Do::PasteLayer, "Paste as a new layer", "", "Ctrl+Shift+V"),
    (Do::PasteNew, "Paste as a new picture", "", "Ctrl+Alt+V"),
    (Do::Erase, "Erase selection", "\u{E75C}", "Delete"),
    (Do::Fill, "Fill selection", "\u{E771}", "Backspace"),
    (Do::All, "Select all", "\u{E8B3}", "Ctrl+A"),
    (Do::Nothing, "Select nothing", "", "Ctrl+D"),
    (Do::Invert, "Invert selection", "", "Ctrl+I"),
    (Do::Grow, "Grow selection…", "", ""),
    (Do::Shrink, "Shrink selection…", "", ""),
    (Do::Feather, "Soften selection…", "", ""),
    (Do::Crop, "Crop to selection", "\u{E7A8}", "Ctrl+Shift+X"),
    (Do::Resize, "Resize…", "\u{E744}", "Ctrl+R"),
    (Do::Canvas, "Canvas size…", "\u{E799}", "Ctrl+Shift+R"),
    (Do::Trim, "Trim plain edges", "", ""),
    (Do::Across, "Flip left and right", "", ""),
    (Do::Down, "Flip up and down", "", ""),
    (Do::Right, "Turn right", "\u{E7AD}", "Ctrl+H"),
    (Do::Left, "Turn left", "", "Ctrl+G"),
    (Do::Half, "Turn half way round", "", "Ctrl+J"),
    (Do::Straighten, "Straighten…", "\u{E89E}", ""),
    (Do::Flatten, "Flatten", "\u{F0AE}", "Ctrl+Shift+F"),
    (Do::AddLayer, "New layer", "\u{E710}", "Ctrl+Shift+N"),
    (Do::Import, "Layer from a file…", "\u{E8E5}", ""),
    (Do::Double, "Duplicate layer", "\u{E8C8}", "Ctrl+Shift+D"),
    (Do::Remove, "Delete layer", "\u{E74D}", "Ctrl+Shift+Delete"),
    (Do::Merge, "Merge with the one below", "\u{F0AE}", "Ctrl+M"),
    (Do::Up, "Move up", "\u{E74A}", ""),
    (Do::Lower, "Move down", "\u{E74B}", ""),
    (Do::LayerAcross, "Flip left and right", "", ""),
    (Do::LayerDown, "Flip up and down", "", ""),
    (Do::Rename, "Rename", "\u{E8AC}", "F2"),
    (Do::Repeat, "Repeat", "\u{E72C}", "Ctrl+F"),
    (Do::In, "Zoom in", "\u{E8A3}", "Ctrl++"),
    (Do::Out, "Zoom out", "\u{E71F}", "Ctrl+-"),
    (Do::Fit, "Fit the window", "\u{E9A6}", "Ctrl+B"),
    (Do::Full, "Full size", "", "Ctrl+0"),
    (Do::Grid, "Lines between pixels", "", ""),
    (Do::Ruler, "Rulers", "", ""),
];

pub const MENUS: [&str; 7] = ["File", "Edit", "Image", "Layers", "Adjust", "Effects", "View"];
const EFFECTS: u32 = 1000;
const RECENT: u32 = 2000;

fn item(work: Do) -> Item {
    let (at, (_, name, glyph, keys)) = WORK.iter().enumerate().find(|(_, (own, ..))| *own == work).unwrap_or((0, &WORK[0]));
    let item = Item::new(at as u32 + 1, *name).keys(*keys);
    if glyph.is_empty() { item } else { item.glyph(glyph) }
}

fn effect_item(own: &'static Effect) -> Item {
    let at = effect::all().position(|one| std::ptr::eq(one, own)).unwrap_or(0);
    let name = if own.knobs.is_empty() { own.name.to_string() } else { format!("{}…", own.name) };
    Item::new(EFFECTS + at as u32, name).glyph(own.glyph)
}

pub fn why(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Windows does not allow it.".into(),
        std::io::ErrorKind::NotFound => "It does not exist.".into(),
        std::io::ErrorKind::StorageFull => "The disk is full.".into(),
        _ => error.to_string(),
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Where pictures wait that were not saved when Windows was shut down.
fn waiting() -> PathBuf {
    kit::settings::folder().join("paint")
}

impl Paint {
    pub fn menu_items(&self, which: u8) -> Vec<Item> {
        use Do::*;
        let picture = &self.tabs[self.at].editor.picture;
        let state = &picture.state;
        let is_chosen = state.chosen.is_some();
        let has_draft = self.tabs[self.at].editor.has_draft();
        let list = |all: &[Option<Do>]| -> Vec<Item> {
            let one = |work: &Option<Do>| {
                let Some(work) = *work else { return Item::line() };
                let off = match work {
                    Undo => picture.step() == 0 && !has_draft,
                    Redo => picture.step() + 1 >= picture.steps().count(),
                    Nothing | Invert | Grow | Shrink | Feather | Crop | Erase | Fill => !is_chosen,
                    Flatten => state.layers.len() < 2,
                    Remove => state.layers.len() < 2,
                    Merge | Lower => state.at == 0,
                    Up => state.at + 1 == state.layers.len(),
                    Paste | PasteLayer | PasteNew => !clip::has_picture(),
                    Repeat => self.last_effect.is_none(),
                    _ => false,
                };
                let item = item(work).off(off);
                match work {
                    Grid => item.mark(Mark::Tick, self.taste.grid),
                    Ruler => item.mark(Mark::Tick, self.taste.ruler),
                    _ => item,
                }
            };
            all.iter().map(one).collect()
        };
        match which {
            0 => {
                let mut items = list(&[Some(New), Some(Open)]);
                let recent = self.taste.recent.iter().enumerate().map(|(i, path)| Item::new(RECENT + i as u32, name_of(path)));
                items.push(Item::new(0, "Open again").glyph("\u{E81C}").off(self.taste.recent.is_empty()).with(recent.collect()));
                items.extend(list(&[None, Some(Save), Some(SaveAs), Some(SaveAll), None, Some(Print), None, Some(CloseTab), Some(Quit)]));
                items
            }
            1 => list(&[Some(Undo), Some(Redo), None, Some(Cut), Some(Copy), Some(CopyMerged), Some(Paste), Some(PasteLayer), Some(PasteNew), None, Some(Erase), Some(Fill), None, Some(All), Some(Nothing), Some(Invert), Some(Grow), Some(Shrink), Some(Feather)]),
            2 => list(&[Some(Crop), Some(Resize), Some(Canvas), Some(Trim), None, Some(Right), Some(Left), Some(Half), Some(Across), Some(Down), Some(Straighten), None, Some(Flatten)]),
            3 => list(&[Some(AddLayer), Some(Double), Some(Import), Some(Remove), None, Some(Merge), Some(Up), Some(Lower), None, Some(LayerAcross), Some(LayerDown), Some(Rename)]),
            4 => effect::all().filter(|one| one.group == Group::Adjust).map(effect_item).collect(),
            5 => {
                let again = self.last_effect.map_or("Repeat".into(), |last| format!("Repeat {}", last.name));
                let mut items = list(&[Some(Repeat), None]);
                items[0].name = again;
                items.extend(Group::EFFECTS.iter().map(|(group, name, glyph)| {
                    Item::new(0, *name).glyph(glyph).with(effect::all().filter(|one| one.group == *group).map(effect_item).collect())
                }));
                items
            }
            _ => list(&[Some(In), Some(Out), Some(Fit), Some(Full), None, Some(Grid), Some(Ruler)]),
        }
    }

    pub fn picked(&mut self, win: Win, id: u32) {
        if let Some(path) = id.checked_sub(RECENT).and_then(|at| self.taste.recent.get(at as usize).cloned()) {
            self.open(win, &path);
        } else if let Some(effect) = id.checked_sub(EFFECTS).and_then(|at| effect::all().nth(at as usize)) {
            self.start_effect(win, effect);
        } else if let Some((work, ..)) = id.checked_sub(1).and_then(|at| WORK.get(at as usize)) {
            self.work(win, *work);
        }
    }

    pub fn work_named(&mut self, win: Win, name: &str) {
        if let Some((work, ..)) = WORK.iter().find(|(_, own, ..)| own.trim_end_matches('…') == name) {
            self.work(win, *work);
        }
    }

    pub fn work(&mut self, win: Win, work: Do) {
        use Do::*;
        self.commit();
        let leaves = !matches!(work, In | Out | Fit | Full | Grid | Ruler);
        if leaves {
            self.leave_panel();
        }
        if leaves && !matches!(work, Undo | Copy | Cut | Paste | New | Open | Quit) {
            self.tabs[self.at].editor.finish();
        }
        let whole = self.tabs[self.at].editor.picture.whole();
        let front = self.taste.options.front;
        match work {
            New => self.ask_new(),
            Open => self.choose_files(win),
            Save => _ = self.save(win, false),
            SaveAs => _ = self.save(win, true),
            SaveAll => self.save_all(win),
            Print => self.print(),
            CloseTab => self.close_tab(win, self.at),
            Quit => self.quit(win),
            Undo => {
                let editor = &mut self.tabs[self.at].editor;
                if editor.has_draft() { editor.cancel() } else { _ = editor.picture.undo() }
            }
            Redo => _ = self.tabs[self.at].editor.picture.redo(),
            Cut => {
                if self.copy(win, false) {
                    self.erase("Cut", "\u{E8C6}");
                }
            }
            Copy => _ = self.copy(win, false),
            CopyMerged => _ = self.copy(win, true),
            Paste => self.paste(win, false),
            PasteLayer => self.paste(win, true),
            PasteNew => self.paste_new(win),
            Erase => self.erase("Erase", "\u{E75C}"),
            Fill => {
                let state = &mut self.tabs[self.at].editor.picture.state;
                editor::paint(state, &Mask::full(whole), front, self.taste.options.how);
                self.did_draw("Fill", "\u{E771}");
            }
            All => self.choose("Select all", |_, _| Some(Mask::full(whole))),
            Nothing => self.choose("Select nothing", |_, _| None),
            Invert => self.choose("Invert selection", |old, whole| Some(old.map_or(Mask::full(whole), |old| old.inverted(whole)))),
            Grow => self.ask_number(Form::Grow, 5.0),
            Shrink => self.ask_number(Form::Shrink, 5.0),
            Feather => self.ask_number(Form::Feather, 5.0),
            Crop => self.crop(),
            Resize | Canvas => {
                let form = if work == Resize { Form::Resize } else { Form::Canvas };
                let part = if work == Resize { [0, 0] } else { [1, 0] };
                self.ask(Asked { n: [whole.w() as f32, whole.h() as f32], part, keep: true, ..Asked::new(form) });
            }
            Straighten => self.ask(Asked { keep: true, ..Asked::new(Form::Straighten) }),
            Trim => self.trim(),
            Across => self.turn("Flip left and right", Flip::Across),
            Down => self.turn("Flip up and down", Flip::Down),
            Right => self.turn("Turn right", Flip::Right),
            Left => self.turn("Turn left", Flip::Left),
            Half => self.turn("Turn half way round", Flip::Half),
            Flatten => {
                let picture = &mut self.tabs[self.at].editor.picture;
                picture.flatten();
                picture.did("Flatten", "\u{F0AE}");
            }
            AddLayer => {
                let picture = &mut self.tabs[self.at].editor.picture;
                let layer = picture.new_layer(&picture.free_name("Layer"));
                picture.add_layer(layer);
                picture.did("New layer", "\u{E710}");
            }
            Import => self.import(win),
            Double => {
                let picture = &mut self.tabs[self.at].editor.picture;
                picture.double_layer();
                picture.did("Duplicate layer", "\u{E8C8}");
            }
            Remove => {
                let picture = &mut self.tabs[self.at].editor.picture;
                if picture.remove_layer(picture.state.at) {
                    picture.did("Delete layer", "\u{E74D}");
                }
            }
            Merge => {
                let picture = &mut self.tabs[self.at].editor.picture;
                if picture.merge_down() {
                    picture.did("Merge down", "\u{F0AE}");
                }
            }
            Up | Lower => {
                let picture = &mut self.tabs[self.at].editor.picture;
                let at = picture.state.at;
                let to = if work == Up { at + 1 } else { at.wrapping_sub(1) };
                if to < picture.state.layers.len() {
                    picture.move_layer(at, to);
                    picture.did("Move layer", if work == Up { "\u{E74A}" } else { "\u{E74B}" });
                }
            }
            LayerAcross | LayerDown => {
                let picture = &mut self.tabs[self.at].editor.picture;
                let area = picture.state.reach();
                let px = picture.state.layer().plane.read(area);
                let way = if work == LayerAcross { Flip::Across } else { Flip::Down };
                picture.state.put(area, &flip(&px, (area.w(), area.h()), way));
                self.did_draw("Flip layer", "\u{E7AD}");
            }
            Rename => {
                let state = &self.tabs[self.at].editor.picture.state;
                let (at, name) = (state.at, state.layer().name.clone());
                self.write_in(crate::ui::Hot::Name(at), &name);
            }
            Repeat => {
                if let Some(effect) = self.last_effect {
                    self.start_effect(win, effect);
                    self.apply_effect(win);
                }
            }
            In | Out => self.zoom_step(if work == In { 1 } else { -1 }, None),
            Fit => self.fit(),
            Full => self.zoom_to(1.0, None),
            Grid => self.taste.grid = !self.taste.grid,
            Ruler => self.taste.ruler = !self.taste.ruler,
        }
        win.redraw();
    }

    fn did_draw(&mut self, name: &str, glyph: &'static str) {
        let picture = &mut self.tabs[self.at].editor.picture;
        let area = picture.state.reach();
        picture.touch(area);
        picture.did(name, glyph);
    }

    fn erase(&mut self, name: &str, glyph: &'static str) {
        let editor = &mut self.tabs[self.at].editor;
        editor.finish();
        let area = editor.picture.state.reach();
        editor.picture.state.put(area, &vec![0; area.w() * area.h()]);
        self.did_draw(name, glyph);
    }

    pub fn choose(&mut self, name: &str, new: impl FnOnce(Option<&Mask>, Area) -> Option<Mask>) {
        let picture = &mut self.tabs[self.at].editor.picture;
        let old = picture.state.chosen.clone();
        picture.choose(new(old.as_deref(), picture.whole()));
        if picture.state.chosen != old {
            picture.did(name, "\u{E8B3}");
        }
    }

    // ---- the whole picture ----

    /// Does something that gives the picture another size, and shows all of it.
    fn reform(&mut self, name: &str, glyph: &'static str, change: impl FnOnce(&mut State)) {
        let tab = &mut self.tabs[self.at];
        let old = (tab.editor.picture.state.w, tab.editor.picture.state.h);
        change(&mut tab.editor.picture.state);
        tab.editor.picture.touch_all();
        tab.editor.picture.did(name, glyph);
        if old != (tab.editor.picture.state.w, tab.editor.picture.state.h) {
            self.fit();
        }
    }

    fn turn(&mut self, name: &str, way: Flip) {
        self.reform(name, "\u{E7AD}", |state| {
            let (whole, size) = (state.whole(), (state.w, state.h));
            state.reshape(way.size(size), |plane| flip(&plane.read(whole), size, way));
        });
    }

    fn crop(&mut self) {
        let Some(mask) = self.tabs[self.at].editor.picture.state.chosen.clone() else { return };
        self.reform("Crop", "\u{E7A8}", |state| {
            // What is not chosen within the rectangle becomes transparent.
            if mask.a.iter().any(|a| *a < 255) {
                let around = mask.inverted(state.whole());
                for layer in state.layers.iter_mut().filter(|layer| !layer.plane.is_empty()) {
                    layer.plane.edit(mask.area, |x, y, row| {
                        row.iter_mut().zip(x..).for_each(|(p, x)| *p = crate::blend::mix(*p, 0, around.at(x, y) as u32));
                    });
                }
            }
            state.cut(mask.area, 0);
        });
    }

    /// Cuts off edges that have only one colour.
    fn trim(&mut self) {
        let state = &self.tabs[self.at].editor.picture.state;
        let (w, whole) = (state.w, state.whole());
        let px = state.merged(whole);
        let same = |a: u32, b: u32| a == b || a >> 24 == 0 && b >> 24 == 0;
        let plain = px[0];
        let rows: Vec<usize> = px.chunks(w).enumerate().filter(|(_, row)| row.iter().any(|p| !same(*p, plain))).map(|(y, _)| y).collect();
        let (Some(top), Some(end)) = (rows.first(), rows.last()) else { return };
        let (mut left, mut right) = (w, 0);
        for row in px[top * w..(end + 1) * w].chunks(w) {
            left = left.min(row.iter().position(|p| !same(*p, plain)).unwrap_or(w));
            right = right.max(row.iter().rposition(|p| !same(*p, plain)).unwrap_or(0));
        }
        let area = Area::new(left as i32, *top as i32, right as i32 + 1, *end as i32 + 1);
        if area != whole {
            self.reform("Trim", "\u{E7A8}", |state| state.cut(area, 0));
        }
    }

    // ---- questions with numbers ----

    fn ask(&mut self, asked: Asked) {
        self.panel_scroll = 0.0;
        let first = matches!(asked.form, Form::New | Form::Resize | Form::Canvas).then_some(asked.n[0]);
        self.panel = Some(Panel::Form(asked));
        if let Some(n) = first {
            self.write_in(crate::ui::Hot::Field(0), &crate::ui::shown(n, 1, ""));
        }
    }

    /// Shows the picture as straight as the settings make it now.
    pub fn show_straight(&mut self) {
        let Some(Panel::Form(Asked { form: Form::Straighten, n: [degrees, _], keep, .. })) = self.panel else { return };
        let picture = &mut self.tabs[self.at].editor.picture;
        picture.go(picture.step());
        if degrees != 0.0 {
            let (whole, size) = (picture.whole(), (picture.state.w, picture.state.h));
            picture.state.reshape(size, |plane| straighten(&plane.read(whole), size, degrees, keep));
        }
    }

    fn ask_number(&mut self, form: Form, start: f32) {
        self.ask(Asked { n: [start, 0.0], ..Asked::new(form) });
    }

    fn ask_new(&mut self) {
        let state = &self.tabs[self.at].editor.picture.state;
        // A picture that was copied is probably wanted there.
        let (w, h) = clip::size().unwrap_or((state.w, state.h));
        self.ask(Asked { n: [w as f32, h as f32], ..Asked::new(Form::New) });
    }

    pub fn form_done(&mut self, win: Win) {
        self.commit();
        let (w, h) = self.asked_size();
        let Some(Panel::Form(asked)) = self.panel.take() else { return };
        let after = self.after.take();
        let colour = [0xFFFF_FFFF, 0, self.taste.options.back][asked.part[0].min(2) as usize];
        match asked.form {
            Form::New => self.add_tab(Picture::blank(w, h, colour)),
            Form::Resize => {
                let way = Way::ALL[asked.part[1] as usize].0;
                self.reform("Resize", "\u{E744}", |state| {
                    let (whole, old) = (state.whole(), (state.w, state.h));
                    if old != (w, h) {
                        state.reshape((w, h), |plane| resize(&plane.read(whole), old, (w, h), way));
                    }
                });
            }
            Form::Canvas => self.reform("Canvas size", "\u{E799}", |state| {
                let one = |old: usize, new: usize, part: u8| (old as i32 - new as i32) * part as i32 / 2;
                let (x, y) = (one(state.w, w, asked.anchor % 3), one(state.h, h, asked.anchor / 3));
                state.cut(Area::new(x, y, x + w as i32, y + h as i32), colour);
            }),
            Form::Straighten => {
                if asked.n[0] != 0.0 {
                    self.tabs[self.at].editor.picture.did("Straighten", "\u{E89E}");
                }
            }
            Form::Grow => self.choose("Grow selection", |old, whole| Some(old?.grown(asked.n[0] as i32, whole))),
            Form::Shrink => self.choose("Shrink selection", |old, whole| Some(old?.grown(-asked.n[0] as i32, whole))),
            Form::Feather => self.choose("Soften selection", |old, whole| Some(old?.feathered(asked.n[0], whole))),
            Form::Save => {
                self.tabs[self.at].choices = asked.choices;
                let done = self.write(&asked.path, &asked.choices);
                if done && after == Some(Ask::Close) {
                    self.close_tab(win, self.at);
                } else if done && after == Some(Ask::Quit) {
                    self.quit(win);
                }
            }
        }
        win.redraw();
    }

    // ---- the clipboard ----

    fn copy(&mut self, win: Win, merged: bool) -> bool {
        let editor = &mut self.tabs[self.at].editor;
        if let Some(text) = editor.marked_text() {
            kit::input::copy(&text);
            return false;
        }
        editor.finish();
        let state = &editor.picture.state;
        let area = state.reach();
        let mut px = if merged { state.merged(area) } else { state.layer().plane.read(area) };
        if let Some(mask) = &state.chosen {
            px.iter_mut().zip(&mask.a).for_each(|(p, a)| *p = *p & 0xFF_FFFF | crate::blend::part((*p >> 24) * *a as u32) << 24);
        }
        let done = clip::copy(win.hwnd, area.w(), area.h(), &px);
        if !done {
            self.problem = Some("Nothing was copied, because another program is using the clipboard.".into());
        }
        done
    }

    pub fn paste(&mut self, win: Win, as_layer: bool) {
        let tab = &mut self.tabs[self.at];
        if tab.editor.is_writing() {
            if let Some(text) = kit::input::paste() {
                tab.editor.write(&self.taste.options, &text);
            }
            return;
        }
        let Some(found) = clip::paste(win.hwnd) else { return };
        let state = &tab.editor.picture.state;
        if found.w > state.w || found.h > state.h {
            if tab.editor.picture.is_untouched() {
                return self.paste_found(found);
            }
            self.pasting = Some((found, as_layer));
            return self.ask_first(Ask::Larger);
        }
        self.place(found, as_layer);
    }

    /// Puts it in the middle of what is seen, so that it can be moved.
    pub fn place(&mut self, found: files::Found, as_layer: bool) {
        let seen = self.seen();
        let tab = &mut self.tabs[self.at];
        tab.editor.finish();
        let picture = &mut tab.editor.picture;
        if as_layer {
            let layer = picture.new_layer(&picture.free_name("Layer"));
            picture.add_layer(layer);
        }
        let whole = picture.whole();
        let around = picture.state.chosen.as_ref().map_or(seen, |mask| mask.area);
        let one = |from: i32, to: i32, long: usize, most: usize| ((from + to - long as i32) / 2).clamp(0.min(most as i32 - long as i32), 0.max(most as i32 - long as i32));
        let (x, y) = (one(around.x0, around.x1, found.w, whole.w()), one(around.y0, around.y1, found.h, whole.h()));
        picture.choose(None);
        tab.editor.paste(&mut self.taste.options, Area::new(x, y, x + found.w as i32, y + found.h as i32), found.px, "Paste");
    }

    fn paste_new(&mut self, win: Win) {
        if let Some(found) = clip::paste(win.hwnd) {
            self.paste_found(found);
        }
    }

    fn paste_found(&mut self, found: files::Found) {
        let mut picture = Picture::from_pixels(found.w, found.h, &found.px, "Untitled");
        picture.dpi = found.dpi;
        picture.is_new();
        self.add_tab(picture);
    }

    /// The part of the picture that is seen now.
    fn seen(&self) -> Area {
        let (tab, area) = (&self.tabs[self.at], self.stage_area);
        let (a, b) = (tab.aim.to_picture((0.0, 0.0)), tab.aim.counted().to_picture((area.w, area.h)));
        Area::new(a.0 as i32, a.1 as i32, b.0 as i32, b.1 as i32).and(tab.editor.picture.whole())
    }

    // ---- files ----

    pub fn add_tab(&mut self, picture: Picture) {
        self.leave_panel();
        // The empty picture from the start makes room.
        let tab = &self.tabs[self.at];
        if tab.editor.picture.is_untouched() && !tab.editor.has_draft() {
            self.tabs.remove(self.at);
        } else {
            self.at += 1;
        }
        self.next_tab += 1;
        self.at = self.at.min(self.tabs.len());
        self.tabs.insert(self.at, Tab::new(self.next_tab, picture));
        self.fit_now();
    }

    pub fn go_to(&mut self, at: usize) {
        if at != self.at && at < self.tabs.len() {
            self.commit();
            self.leave_panel();
            self.tabs[self.at].editor.finish();
            self.at = at;
        }
    }

    pub fn open(&mut self, win: Win, path: &Path) {
        let path = std::path::absolute(path).unwrap_or(path.into());
        let known = |tab: &Tab| tab.editor.picture.path.as_ref().is_some_and(|own| own.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy()));
        if let Some(at) = self.tabs.iter().position(known) {
            return self.go_to(at);
        }
        match files::open(&path) {
            Ok(picture) => {
                self.add_tab(picture);
                self.taste.used(&path);
            }
            Err(error) => self.problem = Some(format!("{} cannot be opened. {}", name_of(&path), why(&error))),
        }
        win.redraw();
    }

    fn choose_files(&mut self, win: Win) {
        let near = self.near();
        let wish = Wish { mode: "many", title: "Open", near: near.as_deref(), name: "", types: &[("Pictures", READABLE), ("Every file", "*.*")], kind: 0 };
        kit::window::modal(|| wish.ask(win.hwnd)).iter().for_each(|path| self.open(win, path));
    }

    /// The folder where the next file is probably wanted.
    fn near(&self) -> Option<PathBuf> {
        self.tabs[self.at].editor.picture.path.clone().or_else(|| self.taste.recent.first().cloned())
    }

    fn import(&mut self, win: Win) {
        let near = self.near();
        let wish = Wish { mode: "many", title: "Layer from a file", near: near.as_deref(), name: "", types: &[("Pictures", READABLE), ("Every file", "*.*")], kind: 0 };
        let paths = kit::window::modal(|| wish.ask(win.hwnd));
        for path in &paths {
            match files::open(path) {
                Ok(other) => {
                    let px = other.state.merged(other.whole());
                    self.place(files::Found { w: other.state.w, h: other.state.h, px, dpi: other.dpi }, true);
                    let state = &mut self.tabs[self.at].editor.picture.state;
                    state.layers[state.at].name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                }
                Err(error) => self.problem = Some(format!("{} cannot be opened. {}", name_of(path), why(&error))),
            }
        }
    }

    /// Returns whether it is saved now; not if something has to be asked first.
    pub fn save(&mut self, win: Win, elsewhere: bool) -> bool {
        self.tabs[self.at].editor.finish();
        let picture = &self.tabs[self.at].editor.picture;
        let own = picture.path.clone().filter(|path| !elsewhere && files::can_write(path));
        let is_new_place = own.is_none();
        let many = picture.state.layers.len() > 1;
        let path = own.or_else(|| {
            let stem = Path::new(&picture.name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let old = picture.path.as_deref().filter(|path| files::can_write(path)).map(files::kind);
            let ending = old.unwrap_or(if many { "ora" } else { "png" }.into());
            let kind = KINDS.iter().position(|(_, ends)| ends.split(';').any(|end| end.trim_start_matches("*.") == ending)).unwrap_or(0);
            let (near, name) = (self.near(), format!("{stem}.{ending}"));
            let wish = Wish { mode: "save", title: "Save as", near: near.as_deref(), name: &name, types: &KINDS, kind };
            let mut path = kit::window::modal(|| wish.ask(win.hwnd)).pop()?;
            if !files::can_write(&path) {
                path.as_mut_os_string().push(".png");
            }
            Some(path)
        });
        let Some(path) = path else {
            self.after = None;
            return false;
        };
        let tab = &self.tabs[self.at];
        if many && !files::keeps_layers(&path) && (is_new_place || !tab.may_flatten) {
            self.saving = Some(path);
            self.ask_first(Ask::Layers);
            return false;
        }
        self.save_to(&path, is_new_place)
    }

    /// Asks for the quality first where there is a choice.
    pub fn save_to(&mut self, path: &Path, asks: bool) -> bool {
        let choices = self.tabs[self.at].choices;
        if asks && matches!(files::kind(path).as_str(), "jpg" | "jpeg" | "jfif" | "gif") {
            self.ask(Asked { choices, path: path.into(), ..Asked::new(Form::Save) });
            self.weigh();
            return false;
        }
        self.write(path, &choices)
    }

    fn write(&mut self, path: &Path, choices: &Choices) -> bool {
        let picture = &mut self.tabs[self.at].editor.picture;
        let written = files::save(path, &picture.state, picture.whole(), choices, picture.dpi);
        if let Err(error) = written {
            self.problem = Some(format!("{} was not saved. {}", name_of(path), why(&error)));
            return false;
        }
        (picture.name, picture.path) = (name_of(path), Some(path.into()));
        picture.was_saved();
        self.taste.used(path);
        true
    }

    fn save_all(&mut self, win: Win) {
        let start = self.at;
        for at in 0..self.tabs.len() {
            if !self.tabs[at].editor.picture.is_saved() {
                self.go_to(at);
                if !self.save(win, false) {
                    return;
                }
            }
        }
        self.go_to(start);
    }

    pub fn close_tab(&mut self, win: Win, at: usize) {
        self.go_to(at);
        self.tabs[at].editor.finish();
        if !self.tabs[at].editor.picture.is_saved() {
            return self.ask_first(Ask::Close);
        }
        self.leave_panel();
        self.drop_tab(win, at);
    }

    pub fn drop_tab(&mut self, _: Win, at: usize) {
        let old = self.tabs.remove(at);
        if self.tabs.is_empty() {
            let (w, h) = (old.editor.picture.state.w, old.editor.picture.state.h);
            self.next_tab += 1;
            self.tabs.push(Tab::new(self.next_tab, Picture::blank(w, h, 0xFFFF_FFFF)));
            self.fit_now();
        }
        self.at = self.at.min(self.tabs.len() - 1);
        // The memory of a large picture goes back to Windows.
        drop(old);
        kit::window::trim_memory();
    }

    pub fn quit(&mut self, win: Win) {
        self.commit();
        self.leave_panel();
        self.tabs[self.at].editor.finish();
        if let Some(at) = self.tabs.iter().position(|tab| !tab.editor.picture.is_saved()) {
            self.go_to(at);
            return self.ask_first(Ask::Quit);
        }
        self.taste.save();
        win.hide();
        kit::window::quit();
    }

    /// Windows' own window for printing takes it from there.
    fn print(&mut self) {
        let picture = &self.tabs[self.at].editor.picture;
        let folder = std::env::temp_dir().join("K Suite print");
        let path = folder.join(format!("{}.png", Path::new(&picture.name).file_stem().unwrap_or_default().to_string_lossy()));
        let solid = Choices { solid: true, ..Default::default() };
        let written = std::fs::create_dir_all(&folder).and_then(|_| files::save(&path, &picture.state, picture.whole(), &solid, picture.dpi));
        match written {
            Ok(()) => {
                let started = kit::sibling("kprint.exe").is_some_and(|program| kit::begin(std::process::Command::new(program).args(["--once", "--name", &picture.name]).arg(&path)).is_ok());
                if !started {
                    self.problem = Some("The part of K Suite that prints is missing".into());
                }
            }
            Err(error) => self.problem = Some(format!("It was not printed. {}", why(&error))),
        }
    }

    /// Windows is shutting down: what is not saved is there again at the next start.
    pub fn keep(&mut self) {
        self.leave_panel();
        self.taste.save();
        for (at, tab) in self.tabs.iter_mut().enumerate() {
            tab.editor.finish();
            let picture = &tab.editor.picture;
            if !picture.is_saved() && std::fs::create_dir_all(waiting()).is_ok() {
                let stem = Path::new(&picture.name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let _ = files::save(&waiting().join(format!("{at} {stem}.ora")), &picture.state, picture.whole(), &Choices::default(), picture.dpi);
            }
        }
    }

    pub fn fetch_kept(&mut self) {
        let Ok(list) = std::fs::read_dir(waiting()) else { return };
        let mut paths: Vec<PathBuf> = list.flatten().map(|entry| entry.path()).filter(|path| files::kind(path) == "ora").collect();
        paths.sort();
        for path in paths {
            if let Ok(mut picture) = files::open(&path) {
                let name = name_of(&path);
                (picture.name, picture.path) = (name.split_once(' ').map_or(name.as_str(), |(_, name)| name).trim_end_matches(".ora").into(), None);
                picture.is_new();
                self.add_tab(picture);
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    // ---- keys ----

    /// The work that a key with Ctrl means.
    pub fn shortcut(key: u16, shift: bool, alt: bool) -> Option<Do> {
        const PLUS: u16 = 0xBB;
        const MINUS: u16 = 0xBD;
        const DELETE: u16 = 0x2E;
        let letter = char::from_u32(key as u32)?;
        Some(match (letter, shift, alt) {
            (_, false, false) if key == PLUS || key == 0x6B => Do::In,
            (_, true, false) if key == PLUS => Do::In,
            (_, _, false) if key == MINUS || key == 0x6D => Do::Out,
            (_, true, false) if key == DELETE => Do::Remove,
            ('N', false, false) => Do::New,
            ('O', false, false) => Do::Open,
            ('S', false, false) => Do::Save,
            ('S', true, false) => Do::SaveAs,
            ('S', false, true) => Do::SaveAll,
            ('P', false, false) => Do::Print,
            ('W', false, false) => Do::CloseTab,
            ('Z', false, false) => Do::Undo,
            ('Y', false, false) | ('Z', true, false) => Do::Redo,
            ('X', false, false) => Do::Cut,
            ('C', false, false) => Do::Copy,
            ('C', true, false) => Do::CopyMerged,
            ('V', false, false) => Do::Paste,
            ('V', true, false) => Do::PasteLayer,
            ('V', false, true) => Do::PasteNew,
            ('A', false, false) => Do::All,
            ('D', false, false) => Do::Nothing,
            ('I', false, false) => Do::Invert,
            ('X', true, false) => Do::Crop,
            ('R', false, false) => Do::Resize,
            ('R', true, false) => Do::Canvas,
            ('H', false, false) => Do::Right,
            ('G', false, false) => Do::Left,
            ('J', false, false) => Do::Half,
            ('F', true, false) => Do::Flatten,
            ('N', true, false) => Do::AddLayer,
            ('D', true, false) => Do::Double,
            ('M', false, false) => Do::Merge,
            ('F', false, false) => Do::Repeat,
            ('B', false, false) | ('9', false, false) => Do::Fit,
            ('0', false, false) | ('A', true, false) => Do::Full,
            _ => return None,
        })
    }

    /// Goes to the next tool with this key.
    pub fn tool_key(&mut self, letter: char) -> bool {
        let own: Vec<Tool> = Tool::ALL.iter().filter(|(_, _, key)| *key == letter).map(|(tool, ..)| *tool).collect();
        let Some(first) = own.first() else { return false };
        let at = own.iter().position(|tool| *tool == self.taste.options.tool);
        self.take_tool(at.map_or(*first, |at| own[(at + 1) % own.len()]));
        true
    }
}

impl Asked {
    pub fn new(form: Form) -> Self {
        Self { form, n: [0.0; 2], part: [0; 2], keep: false, anchor: 4, choices: Choices::default(), path: PathBuf::new(), bytes: None }
    }

    pub fn ready_size(&mut self, at: usize) {
        if let Some((_, w, h)) = SIZES.get(at) {
            self.n = [*w as f32, *h as f32];
        }
    }
}
