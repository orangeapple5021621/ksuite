//! The sheet that is written on: Windows' own editor for rich text (`msftedit.dll`) without its menus and scroll bar.

use crate::model::{Document, Sheet, Side, INCH};
use crate::page::{Change, Now, Set, CHANGED, HEIGHT, KEY, LINK, MENU, OVER_LINK, SELECTED, WHEEL};
use crate::rtf;
use kit::window::Pointer;
use kit::{Canvas, Event, Win};
use std::cell::Cell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::StructuredStorage::{CreateILockBytesOnHGlobal, IStorage, StgCreateDocfileOnILockBytes};
use windows::Win32::System::Com::{IDataObject, STGM_CREATE, STGM_READWRITE, STGM_SHARE_EXCLUSIVE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::System::Ole::{IOleInPlaceFrame, IOleInPlaceUIWindow, IOleObject, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, OLEINPLACEFRAMEINFO};
use windows::Win32::System::SystemServices::{MODIFIERKEYS_FLAGS, RECO_FLAGS};
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HOST: PCWSTR = w!("ksuite page");
const NO_LIMIT: isize = 0x7FFF_FFFE;
/// Emoji are drawn as they are meant.
const IN_THEIR_COLOURS: u32 = 8;
/// How text is looked for.
const DOWN: u32 = 1;
const EXACT: u32 = 4;

#[derive(Clone, Copy)]
pub struct Page {
    host: HWND,
    pub edit: HWND,
}

/// Windows' editor leaves out how large the paper is.
fn with_sheet(rich: Vec<u8>, sheet: &Sheet) -> Vec<u8> {
    const BEFORE: &[u8] = b"\\viewkind";
    let Some(at) = rich.windows(BEFORE.len()).position(|bytes| bytes == BEFORE) else { return rich };
    let Sheet { w, h, left, right, top, bottom } = sheet;
    let lies = if w > h { "\\landscape" } else { "" };
    let told = format!("\\paperw{w}\\paperh{h}\\margl{left}\\margr{right}\\margt{top}\\margb{bottom}{lies}");
    [&rich[..at], told.as_bytes(), &rich[at..]].concat()
}

thread_local! {
    static USUAL: Cell<WNDPROC> = const { Cell::new(None) };
    static TALL: Cell<i32> = const { Cell::new(0) };
    /// Nothing can be written: links are followed at once, and the keys that move through a text move the paper.
    static IS_READ: Cell<bool> = const { Cell::new(false) };
    /// What the lines are measured with, which the editor needs as long as it lives.
    static RULER: Cell<Option<HDC>> = const { Cell::new(None) };
}

fn swapped(colour: u32) -> u32 {
    (colour & 255) << 16 | colour & 0xFF00 | colour >> 16 & 255
}

impl Page {
    pub fn new(owner: HWND) -> Result<Self> {
        unsafe {
            LoadLibraryW(w!("msftedit.dll"))?;
            let program = GetModuleHandleW(None)?.into();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_host), hInstance: program, lpszClassName: HOST, style: CS_DBLCLKS, hCursor: LoadCursorW(None, IDC_IBEAM)?, hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0), ..Default::default() });
            let host = CreateWindowExW(Default::default(), HOST, None, WS_CHILD | WS_CLIPCHILDREN, 0, 0, 10, 10, Some(owner), None, Some(program), None)?;
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32);
            let edit = CreateWindowExW(Default::default(), w!("RICHEDIT50W"), None, style, 0, 0, 10, 10, Some(host), None, Some(program), None)?;
            let page = Self { host, edit };
            #[allow(clippy::fn_to_numeric_cast)]
            let before = SetWindowLongPtrW(edit, GWLP_WNDPROC, on_edit as *const () as isize);
            USUAL.set(std::mem::transmute::<isize, WNDPROC>(before));
            let guard: IRichEditOleCallback = Guard.into();
            page.ask(EM_SETOLECALLBACK, 0, guard.as_raw() as isize);
            page.ask(EM_SETTEXTMODE, (TM_RICHTEXT.0 | TM_MULTILEVELUNDO.0 | TM_MULTICODEPAGE.0) as usize, 0);
            page.ask(EM_EXLIMITTEXT, 0, NO_LIMIT);
            page.ask(EM_AUTOURLDETECT, AURL_ENABLEURL as usize, 0);
            page.ask(EM_SETLANGOPTIONS, 0, page.ask(EM_GETLANGOPTIONS, 0, 0) | IMF_SPELLCHECKING as isize);
            // Without the first, lines that fill both sides do not.
            let letters = TO_ADVANCEDTYPOGRAPHY | IN_THEIR_COLOURS;
            page.ask(EM_SETTYPOGRAPHYOPTIONS, letters as usize, letters as isize);
            page.ask(EM_SETEVENTMASK, 0, (ENM_CHANGE | ENM_SELCHANGE | ENM_LINK | ENM_REQUESTRESIZE) as isize);
            Ok(page)
        }
    }

    /// Whether it is only for reading.
    pub fn is_for_reading(self, on: bool) {
        IS_READ.set(on);
        self.ask(EM_SETREADONLY, on as usize, 0);
        if on {
            self.ask(EM_SETEDITSTYLE, SES_NOFOCUSLINKNOTIFY as usize, SES_NOFOCUSLINKNOTIFY as isize);
        }
    }

    fn ask(self, message: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.edit, message, Some(WPARAM(w)), Some(LPARAM(l))).0 }
    }

    pub fn show(self) {
        let _ = unsafe { ShowWindow(self.host, SW_SHOWNA) };
    }

    pub fn focus(self) {
        let _ = unsafe { SetFocus(Some(self.edit)) };
    }

    /// The keys go to the window around.
    pub fn leave(self, win: Win) {
        let _ = unsafe { SetFocus(Some(win.hwnd)) };
    }

    /// The editor is a window, and hears everything itself.
    pub fn hear(self, _: Win, event: Event) -> Option<Event> {
        Some(event)
    }

    pub fn pointer(self) -> Option<Pointer> {
        None
    }

    pub fn draw(self, _: &mut Canvas) {}

    /// Puts the paper into the window around, and the text on the paper, each as x, y, width and height in real pixels.
    pub fn place(self, paper: [i32; 4], text: [i32; 4]) {
        for (window, [x, y, w, h]) in [(self.host, paper), (self.edit, text)] {
            let _ = unsafe { SetWindowPos(window, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }

    pub fn zoom(self, by: f32) {
        self.ask(EM_SETZOOM, (by * 1000.0).round() as usize, 1000);
    }

    /// How much larger than on paper Windows' editor shows everything by itself.
    pub fn own_scale(self) -> f32 {
        unsafe { GetDpiForWindow(self.edit) as f32 / 96.0 }
    }

    /// Breaks the lines where they break on paper, whatever the zoom.
    pub fn wrap(self, sheet: &Sheet) {
        unsafe {
            let screen = CreateICW(w!("DISPLAY"), None, None, None);
            self.ask(EM_SETTARGETDEVICE, screen.0 as usize, (sheet.w - sheet.left - sheet.right).max(INCH) as isize);
            RULER.replace(Some(screen)).map(|old| DeleteDC(old));
        }
    }

    /// How high all of it is, in real pixels.
    pub fn tall(self) -> i32 {
        TALL.get()
    }

    // What is in it.

    pub fn load(self, document: &Document) {
        self.take(&rtf::write(document), SF_RTF as usize);
        self.fresh();
    }

    /// Rich text of another program.
    pub fn load_rtf(self, bytes: &[u8]) {
        self.take(bytes, SF_RTF as usize);
        self.fresh();
    }

    fn fresh(self) {
        self.ask(EM_EMPTYUNDOBUFFER, 0, 0);
        self.ask(EM_SETMODIFY, 0, 0);
        self.select(0, 0);
    }

    fn take(self, bytes: &[u8], how: usize) {
        let mut left = bytes;
        let mut stream = EDITSTREAM { dwCookie: (&raw mut left) as usize, dwError: 0, pfnCallback: Some(give) };
        self.ask(EM_STREAMIN, how, (&raw mut stream) as isize);
    }

    pub fn rtf(self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut stream = EDITSTREAM { dwCookie: (&raw mut out) as usize, dwError: 0, pfnCallback: Some(collect) };
        self.ask(EM_STREAMOUT, SF_RTF as usize, (&raw mut stream) as isize);
        out
    }

    /// Everything as rich text that also says how large the paper is.
    pub fn rich(self, sheet: &Sheet) -> Vec<u8> {
        with_sheet(self.rtf(), sheet)
    }

    pub fn document(self, sheet: Sheet) -> Document {
        Document { sheet, ..rtf::read(&self.rtf()) }
    }

    /// How many letters there are.
    pub fn length(self) -> i32 {
        let how = GETTEXTLENGTHEX { flags: GTL_NUMCHARS | GTL_PRECISE, codepage: 1200 };
        self.ask(EM_GETTEXTLENGTHEX, (&raw const how) as usize, 0).max(0) as i32
    }

    pub fn text(self) -> String {
        let length = self.length() as usize;
        let mut units = vec![0u16; length + 1];
        let how = GETTEXTEX { cb: (units.len() * 2) as u32, flags: GT_DEFAULT, codepage: 1200, ..Default::default() };
        let got = self.ask(EM_GETTEXTEX, (&raw const how) as usize, units.as_mut_ptr() as isize).max(0) as usize;
        String::from_utf16_lossy(&units[..got.min(length)]).replace('\r', "\n")
    }

    pub fn is_changed(self) -> bool {
        self.ask(EM_GETMODIFY, 0, 0) != 0
    }

    pub fn saved(self) {
        self.ask(EM_SETMODIFY, 0, 0);
    }

    /// Puts something where the caret is, in place of what is chosen.
    pub fn insert(self, document: &Document) {
        self.take(&rtf::part(document), (SF_RTF | SFF_SELECTION | SFF_PLAINRTF) as usize);
    }

    /// Goes into the first cell of a table that was just put in where the caret was.
    pub fn enter_table(self, start: i32) {
        // Behind the two letters that begin a row.
        self.select(start + 2, start + 2);
    }

    pub fn write(self, text: &str) {
        let text = HSTRING::from(text);
        self.ask(EM_REPLACESEL, 1, text.as_ptr() as isize);
    }

    // What is chosen.

    pub fn selection(self) -> (i32, i32) {
        let mut range = CHARRANGE::default();
        self.ask(EM_EXGETSEL, 0, (&raw mut range) as isize);
        (range.cpMin, range.cpMax)
    }

    /// To the end with -1.
    pub fn select(self, from: i32, to: i32) {
        let range = CHARRANGE { cpMin: from, cpMax: to };
        self.ask(EM_EXSETSEL, 0, (&raw const range) as isize);
    }

    pub fn chosen(self) -> String {
        let (from, to) = self.selection();
        let mut units = vec![0u16; (to - from).max(0) as usize + 1];
        let got = self.ask(EM_GETSELTEXT, 0, units.as_mut_ptr() as isize).max(0) as usize;
        String::from_utf16_lossy(&units[..got.min(units.len() - 1)]).replace('\r', "\n")
    }

    /// Goes to the next place with this text, or the one before, and begins anew at the end.
    pub fn find(self, text: &str, is_back: bool, is_exact: bool) -> bool {
        if text.is_empty() {
            return false;
        }
        let text = HSTRING::from(text);
        let (from, to) = self.selection();
        let flags = if is_back { 0 } else { DOWN } | if is_exact { EXACT } else { 0 };
        let tries = if is_back { [(from, 0), (i32::MAX, 0)] } else { [(to, -1), (0, -1)] };
        for (at, end) in tries {
            let mut wish = FINDTEXTEXW { chrg: CHARRANGE { cpMin: at, cpMax: end }, lpstrText: PCWSTR(text.as_ptr()), chrgText: CHARRANGE::default() };
            if self.ask(EM_FINDTEXTEXW, flags as usize, (&raw mut wish) as isize) >= 0 {
                self.select(wish.chrgText.cpMin, wish.chrgText.cpMax);
                return true;
            }
        }
        false
    }

    /// Replaces every place with this text. Returns how many there were.
    pub fn replace_all(self, text: &str, with: &str, is_exact: bool) -> usize {
        let (needle, new) = (HSTRING::from(text), HSTRING::from(with));
        let (before, mut at, mut count) = (self.selection(), 0, 0);
        self.quietly(|| {
            while !text.is_empty() {
                let mut wish = FINDTEXTEXW { chrg: CHARRANGE { cpMin: at, cpMax: -1 }, lpstrText: PCWSTR(needle.as_ptr()), chrgText: CHARRANGE::default() };
                if self.ask(EM_FINDTEXTEXW, (DOWN | if is_exact { EXACT } else { 0 }) as usize, (&raw mut wish) as isize) < 0 {
                    break;
                }
                self.select(wish.chrgText.cpMin, wish.chrgText.cpMax);
                self.ask(EM_REPLACESEL, 1, new.as_ptr() as isize);
                at = wish.chrgText.cpMin + new.len() as i32;
                count += 1;
            }
            self.select(before.0, before.0);
        });
        count
    }

    /// Does several things without showing each.
    fn quietly(self, job: impl FnOnce()) {
        self.ask(WM_SETREDRAW, 0, 0);
        job();
        self.ask(WM_SETREDRAW, 1, 0);
        let _ = unsafe { InvalidateRect(Some(self.edit), None, true) };
    }

    pub fn undo(self, is_again: bool) {
        self.ask(if is_again { EM_REDO } else { EM_UNDO }, 0, 0);
    }

    pub fn can_undo(self) -> (bool, bool) {
        (self.ask(EM_CANUNDO, 0, 0) != 0, self.ask(EM_CANREDO, 0, 0) != 0)
    }

    pub fn send(self, message: u32) {
        self.ask(message, 0, 0);
    }

    /// Where a link leads whose words stand between these two.
    pub fn link(self, from: i32, to: i32) -> Option<String> {
        let mut found: Option<IRichEditOle> = None;
        self.ask(EM_GETOLEINTERFACE, 0, (&raw mut found) as isize);
        let link = unsafe {
            let range = found?.cast::<ITextDocument2>().ok()?.Range2(from, to).ok()?;
            range.GetURL().or_else(|_| range.GetText())
        };
        let link = link.ok()?.to_string();
        Some(link.trim_matches(|letter: char| letter == '"' || letter.is_whitespace()).to_string()).filter(|link| !link.is_empty())
    }

    /// How far down a letter is, in real pixels.
    pub fn height_of(self, letter: i32) -> i32 {
        let mut at = POINTL::default();
        self.ask(EM_POSFROMCHAR, (&raw mut at) as usize, letter as isize);
        at.y + self.scrolled()
    }

    /// Where the caret is on the screen.
    pub fn caret(self) -> POINT {
        let mut at = POINTL::default();
        self.ask(EM_POSFROMCHAR, (&raw mut at) as usize, self.selection().1 as isize);
        let mut at = POINT { x: at.x, y: at.y };
        let _ = unsafe { ClientToScreen(self.edit, &mut at) };
        at
    }

    /// Chooses the word at a place on the screen, unless that is in what is chosen already. Returns the word.
    pub fn point_at(self, x: i32, y: i32) -> Option<String> {
        let mut at = POINT { x, y };
        let _ = unsafe { ScreenToClient(self.edit, &mut at) };
        let place = POINTL { x: at.x, y: at.y };
        let letter = self.ask(EM_CHARFROMPOS, 0, (&raw const place) as isize) as i32;
        let (from, to) = self.selection();
        if from == to || letter < from || letter > to {
            self.select(letter, letter);
        }
        const LONGEST: i32 = 60;
        let is_part = |unit: &u16| char::from_u32(*unit as u32).is_some_and(|letter| letter.is_alphabetic() || "'\u{2019}-".contains(letter));
        let first = (letter - LONGEST).max(0);
        let (before, after) = (self.between(first, letter), self.between(letter, letter + LONGEST));
        let start = letter - before.iter().rev().take_while(|unit| is_part(unit)).count() as i32;
        let end = letter + after.iter().take_while(|unit| is_part(unit)).count() as i32;
        if start == end {
            return None;
        }
        let (from, to) = self.selection();
        if from == to {
            self.select(start, end);
        }
        Some(String::from_utf16_lossy(&self.between(start, end)))
    }

    fn between(self, from: i32, to: i32) -> Vec<u16> {
        let mut units = vec![0u16; (to - from).max(0) as usize + 1];
        let mut range = TEXTRANGEW { chrg: CHARRANGE { cpMin: from, cpMax: to }, lpstrText: PWSTR(units.as_mut_ptr()) };
        let got = self.ask(EM_GETTEXTRANGE, 0, (&raw mut range) as isize).max(0) as usize;
        units.truncate(got);
        units
    }

    // How it looks.

    pub fn now(self) -> Now {
        let mut look = CHARFORMAT2W::default();
        look.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
        self.ask(EM_GETCHARFORMAT, SCF_SELECTION as usize, (&raw mut look) as isize);
        let mut form = PARAFORMAT2::default();
        form.Base.cbSize = size_of::<PARAFORMAT2>() as u32;
        self.ask(EM_GETPARAFORMAT, 0, (&raw mut form) as isize);
        let (base, set) = (look.Base, form.Base);
        let is_same = |mask: CFM_MASK| base.dwMask.0 & mask.0 != 0;
        let is_on = |mask: CFM_MASK, effect: CFE_EFFECTS| is_same(mask) && base.dwEffects.0 & effect.0 != 0;
        let name = base.szFaceName;
        let length = name.iter().position(|unit| *unit == 0).unwrap_or(name.len());
        let has_side = set.dwMask.0 & PFM_ALIGNMENT.0 != 0;
        let numbering = if set.dwMask.0 & PFM_NUMBERING.0 != 0 { set.wNumbering.0 } else { 0 };
        let back = look.crBackColor;
        Now {
            font: is_same(CFM_FACE).then(|| String::from_utf16_lossy(&name[..length])),
            size: is_same(CFM_SIZE).then_some(base.yHeight as f32 / 20.0),
            bold: is_on(CFM_BOLD, CFE_BOLD),
            italic: is_on(CFM_ITALIC, CFE_ITALIC),
            under: is_on(CFM_UNDERLINE, CFE_UNDERLINE),
            through: is_on(CFM_STRIKEOUT, CFE_STRIKEOUT),
            ink: (is_same(CFM_COLOR) && base.dwEffects.0 & CFE_AUTOCOLOR.0 == 0).then_some(swapped(base.crTextColor.0)),
            back: (is_same(CFM_BACKCOLOR) && base.dwEffects.0 & CFE_AUTOBACKCOLOR.0 == 0).then_some(swapped(back.0)),
            side: has_side.then_some(match set.wAlignment {
                PFA_CENTER => Side::Centre,
                PFA_RIGHT => Side::Right,
                PFA_JUSTIFY => Side::Both,
                _ => Side::Left,
            }),
            is_dotted: numbering == PFN_BULLET.0,
            is_numbered: numbering > PFN_BULLET.0,
            gap: (set.dwMask.0 & PFM_LINESPACING.0 != 0).then_some(match form.bLineSpacingRule {
                1 => 1.5,
                2 => 2.0,
                5 => form.dyLineSpacing as f32 / 20.0,
                _ => 1.0,
            }),
        }
    }

    pub fn change(self, change: Change) {
        let mut look = CHARFORMAT2W::default();
        look.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
        let base = &mut look.Base;
        let mut switch = |mask: CFM_MASK, effect: CFE_EFFECTS, is_on: bool| {
            base.dwMask = mask;
            base.dwEffects = if is_on { effect } else { CFE_EFFECTS(0) };
        };
        match change {
            Change::Bold(is_on) => switch(CFM_BOLD, CFE_BOLD, is_on),
            Change::Italic(is_on) => switch(CFM_ITALIC, CFE_ITALIC, is_on),
            Change::Under(is_on) => switch(CFM_UNDERLINE, CFE_UNDERLINE, is_on),
            Change::Through(is_on) => switch(CFM_STRIKEOUT, CFE_STRIKEOUT, is_on),
            Change::Ink(ink) => {
                switch(CFM_COLOR, CFE_AUTOCOLOR, ink.is_none());
                base.crTextColor = COLORREF(swapped(ink.unwrap_or(0)));
            }
            Change::Back(back) => {
                switch(CFM_BACKCOLOR, CFE_AUTOBACKCOLOR, back.is_none());
                look.crBackColor = COLORREF(swapped(back.unwrap_or(0)));
            }
            Change::Size(points) => {
                base.dwMask = CFM_SIZE;
                base.yHeight = (points.clamp(1.0, 1638.0) * 20.0) as i32;
            }
            Change::Font(name) => {
                base.dwMask = CFM_FACE | CFM_CHARSET;
                base.bCharSet = DEFAULT_CHARSET;
                name.encode_utf16().take(31).zip(&mut base.szFaceName).for_each(|(unit, to)| *to = unit);
            }
        }
        self.ask(EM_SETCHARFORMAT, SCF_SELECTION as usize, (&raw const look) as isize);
    }

    pub fn set(self, set: Set) {
        const STEP: i32 = INCH / 4;
        let mut form = PARAFORMAT2::default();
        form.Base.cbSize = size_of::<PARAFORMAT2>() as u32;
        let base = &mut form.Base;
        match set {
            Set::Side(side) => {
                base.dwMask = PFM_ALIGNMENT;
                base.wAlignment = match side {
                    Side::Left => PFA_LEFT,
                    Side::Centre => PFA_CENTER,
                    Side::Right => PFA_RIGHT,
                    Side::Both => PFA_JUSTIFY,
                };
            }
            Set::Dots(is_on) | Set::Numbers(is_on) => {
                base.dwMask = PFM_NUMBERING | PFM_NUMBERINGSTYLE | PFM_NUMBERINGSTART | PFM_NUMBERINGTAB | PFM_STARTINDENT | PFM_OFFSET;
                if is_on {
                    base.wNumbering = if matches!(set, Set::Dots(_)) { PFN_BULLET } else { PFN_ARABIC };
                    form.wNumberingStart = 1;
                    // With a full stop.
                    form.wNumberingStyle = PFNS_PERIOD;
                    form.wNumberingTab = STEP as u16;
                    (base.dxStartIndent, base.dxOffset) = (STEP, STEP);
                }
            }
            Set::Indent(is_more) => {
                base.dwMask = PFM_OFFSETINDENT;
                base.dxStartIndent = if is_more { 2 * STEP } else { -2 * STEP };
            }
            Set::Gap(by) => {
                base.dwMask = PFM_LINESPACING;
                form.bLineSpacingRule = 5;
                form.dyLineSpacing = (by * 20.0).round() as i32;
            }
        }
        self.ask(EM_SETPARAFORMAT, 0, (&raw const form) as isize);
    }

    // Where it is.

    pub fn scrolled(self) -> i32 {
        let mut at = POINT::default();
        self.ask(EM_GETSCROLLPOS, 0, (&raw mut at) as isize);
        at.y
    }

    pub fn scroll(self, y: i32) {
        let at = POINT { x: 0, y: y.max(0) };
        self.ask(EM_SETSCROLLPOS, 0, (&raw const at) as isize);
    }

    // On paper.

    /// Puts the page that begins at the letter `from` on `to`, or only measures it. Returns where the next one begins.
    pub fn print(self, to: HDC, ruler: HDC, sheet: &Sheet, from: i32, draws: bool) -> i32 {
        let whole = RECT { left: 0, top: 0, right: sheet.w, bottom: sheet.h };
        let area = RECT { left: sheet.left, top: sheet.top, right: sheet.w - sheet.right, bottom: sheet.h - sheet.bottom };
        let mut range = FORMATRANGE { hdc: to, hdcTarget: ruler, rc: area, rcPage: whole, chrg: CHARRANGE { cpMin: from, cpMax: -1 } };
        self.ask(EM_FORMATRANGE, draws as usize, (&raw mut range) as isize) as i32
    }

    /// The letters with which its pages begin.
    pub fn pages(self, sheet: &Sheet) -> Vec<i32> {
        const MOST: usize = 5000;
        let end = self.length();
        let screen = unsafe { GetDC(None) };
        let mut begins = vec![0];
        while begins.len() < MOST {
            let last = begins[begins.len() - 1];
            let next = self.print(screen, screen, sheet, last, false);
            if next <= last || next >= end {
                break;
            }
            begins.push(next);
        }
        self.printed();
        unsafe { ReleaseDC(None, screen) };
        begins
    }

    /// Lets go of what was remembered for printing.
    pub fn printed(self) {
        self.ask(EM_FORMATRANGE, 0, 0);
    }
}

unsafe extern "system" fn give(left: usize, to: *mut u8, wanted: i32, given: *mut i32) -> u32 {
    let left = &mut *(left as *mut &[u8]);
    let count = left.len().min(wanted.max(0) as usize);
    std::ptr::copy_nonoverlapping(left.as_ptr(), to, count);
    *left = &left[count..];
    *given = count as i32;
    0
}

unsafe extern "system" fn collect(out: usize, from: *mut u8, count: i32, taken: *mut i32) -> u32 {
    let out = &mut *(out as *mut Vec<u8>);
    out.extend_from_slice(std::slice::from_raw_parts(from, count.max(0) as usize));
    *taken = count;
    0
}

/// Hands on what the text has to say.
unsafe extern "system" fn on_host(host: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let tell = |what: u32, w: usize, l: isize| _ = PostMessageW(GetParent(host).ok(), what, WPARAM(w), LPARAM(l));
    match message {
        WM_COMMAND if (w.0 >> 16) as u32 == EN_CHANGE => tell(CHANGED, 0, 0),
        WM_NOTIFY => match (*(l.0 as *const NMHDR)).code {
            EN_SELCHANGE => tell(SELECTED, 0, 0),
            EN_REQUESTRESIZE => {
                let area = (*(l.0 as *const REQRESIZE)).rc;
                if TALL.replace(area.bottom - area.top) != area.bottom - area.top {
                    tell(HEIGHT, 0, 0);
                }
            }
            EN_LINK => {
                let link = &*(l.0 as *const ENLINK);
                let is_meant = if IS_READ.get() { is_nothing_chosen(link.nmhdr.hwndFrom) } else { GetKeyState(VK_CONTROL.0 as i32) < 0 };
                match link.msg {
                    WM_LBUTTONUP if is_meant => tell(LINK, link.chrg.cpMin as usize, link.chrg.cpMax as isize),
                    WM_MOUSEMOVE if IS_READ.get() => tell(OVER_LINK, link.chrg.cpMin as usize, link.chrg.cpMax as isize),
                    _ => {}
                }
            }
            _ => {}
        },
        WM_SETFOCUS => {
            if let Ok(edit) = GetWindow(host, GW_CHILD) {
                let _ = SetFocus(Some(edit));
            }
        }
        // A click beside the text goes to the letter next to it.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP => {
            let Ok(edit) = GetWindow(host, GW_CHILD) else { return LRESULT(0) };
            let mut at = [POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 }];
            MapWindowPoints(Some(host), Some(edit), &mut at);
            let place = (at[0].x & 0xFFFF | at[0].y << 16) as isize;
            let _ = SetFocus(Some(edit));
            SendMessageW(edit, message, Some(w), Some(LPARAM(place)));
        }
        _ => return DefWindowProcW(host, message, w, l),
    }
    LRESULT(0)
}

/// Whoever drags over a link wants its words.
unsafe fn is_nothing_chosen(edit: HWND) -> bool {
    let mut range = CHARRANGE::default();
    SendMessageW(edit, EM_EXGETSEL, None, Some(LPARAM((&raw mut range) as isize)));
    range.cpMin == range.cpMax
}

/// Keys that mean something to the window: with Ctrl, and alone.
const WITH_CTRL: [VIRTUAL_KEY; 17] = [VK_S, VK_O, VK_N, VK_P, VK_F, VK_H, VK_W, VK_B, VK_I, VK_U, VK_K, VK_V, VK_0, VK_OEM_PLUS, VK_OEM_MINUS, VK_ADD, VK_SUBTRACT];
const ALONE: [VIRTUAL_KEY; 2] = [VK_F3, VK_ESCAPE];
/// Those that move the paper where nothing is written.
const MOVES: [VIRTUAL_KEY; 8] = [VK_UP, VK_DOWN, VK_PRIOR, VK_NEXT, VK_HOME, VK_END, VK_SPACE, VK_BACK];

unsafe extern "system" fn on_edit(edit: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let owner = GetParent(edit).and_then(|host| GetParent(host)).ok();
    let is_down = |key: VIRTUAL_KEY| GetKeyState(key.0 as i32) < 0;
    match message {
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(w.0 as u16);
            let is_ctrl = is_down(VK_CONTROL) && !is_down(VK_MENU);
            let moves = IS_READ.get() && MOVES.contains(&key) && !is_down(VK_SHIFT);
            if (is_ctrl && WITH_CTRL.contains(&key)) || ALONE.contains(&key) || moves {
                let _ = PostMessageW(owner, KEY, w, l);
                return LRESULT(0);
            }
        }
        // Back and forward, as in a browser.
        WM_SYSKEYDOWN if IS_READ.get() && [VK_LEFT, VK_RIGHT].contains(&VIRTUAL_KEY(w.0 as u16)) => {
            let _ = PostMessageW(owner, KEY, w, l);
            return LRESULT(0);
        }
        WM_CHAR if IS_READ.get() => return LRESULT(0),
        // Ctrl+I would also write a tab, and Ctrl+H take a letter away.
        WM_CHAR if w.0 < 32 && is_down(VK_CONTROL) && !matches!(w.0, 10 | 13) => return LRESULT(0),
        WM_CHAR if w.0 == 27 => return LRESULT(0),
        WM_MOUSEWHEEL => {
            let _ = PostMessageW(owner, WHEEL, WPARAM(((w.0 >> 16) as i16 as isize) as usize), LPARAM((w.0 & 0xFFFF) as isize));
            return LRESULT(0);
        }
        // The editor would ask for a menu of its own, and say nothing about the click.
        WM_RBUTTONDOWN => {
            let _ = SetFocus(Some(edit));
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let mut at = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let _ = ClientToScreen(edit, &mut at);
            let _ = PostMessageW(owner, MENU, WPARAM(0), LPARAM((at.x & 0xFFFF | at.y << 16) as isize));
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            let _ = PostMessageW(owner, MENU, WPARAM(0), LPARAM(-1));
            return LRESULT(0);
        }
        _ => {}
    }
    let result = CallWindowProcW(USUAL.get(), edit, message, w, l);
    // Nothing is written here, and the editor brings its caret back at every turn.
    if IS_READ.get() && message != WM_NCDESTROY {
        let _ = HideCaret(Some(edit));
    }
    result
}

/// Lets words and pictures in, and no programs: a document could bring one along that starts by itself.
#[implement(IRichEditOleCallback)]
struct Guard;

/// Pictures that are only looked at. The second is the editor's own kind, which no program stands behind.
const STILL: [GUID; 5] = [GUID::zeroed(), GUID::from_u128(0x53FF24D9_6414_418F_8E8D_DDD1BA692DB5), GUID::from_u128(0x00000315_0000_0000_C000_000000000046), GUID::from_u128(0x00000316_0000_0000_C000_000000000046), GUID::from_u128(0x00000319_0000_0000_C000_000000000046)];

impl IRichEditOleCallback_Impl for Guard_Impl {
    fn GetNewStorage(&self) -> Result<IStorage> {
        unsafe {
            let bytes = CreateILockBytesOnHGlobal(None, true)?;
            StgCreateDocfileOnILockBytes(&bytes, STGM_SHARE_EXCLUSIVE | STGM_CREATE | STGM_READWRITE, 0)
        }
    }

    fn GetInPlaceContext(&self, _: OutRef<IOleInPlaceFrame>, _: OutRef<IOleInPlaceUIWindow>, _: *mut OLEINPLACEFRAMEINFO) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn ShowContainerUI(&self, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryInsertObject(&self, kind: *mut GUID, _: Ref<IStorage>, _: i32) -> Result<()> {
        let is_still = kind.is_null() || STILL.contains(unsafe { &*kind });
        if is_still { Ok(()) } else { Err(E_ACCESSDENIED.into()) }
    }

    fn DeleteObject(&self, _: Ref<IOleObject>) -> Result<()> {
        Ok(())
    }

    fn QueryAcceptData(&self, data: Ref<IDataObject>, format: *mut u16, _: RECO_FLAGS, is_done: BOOL, _: HGLOBAL) -> Result<()> {
        let Some(data) = data.as_ref() else { return Err(E_FAIL.into()) };
        if crate::clip::has(data, CF_HDROP.0) {
            // What the editor does not take, Windows hands to the window around as WM_DROPFILES.
            return if is_done.as_bool() { Err(Error::from_hresult(S_FALSE)) } else { Ok(()) };
        }
        let known = [crate::clip::rich(), CF_TEXT_WIDE];
        let has = |kind: u16| crate::clip::has(data, kind);
        let wanted = unsafe { *format };
        if wanted != 0 {
            return if known.contains(&wanted) { Ok(()) } else { Err(E_FAIL.into()) };
        }
        match known.into_iter().find(|kind| has(*kind)) {
            Some(kind) => unsafe { *format = kind },
            None => return Err(E_FAIL.into()),
        }
        Ok(())
    }

    fn ContextSensitiveHelp(&self, _: BOOL) -> Result<()> {
        Ok(())
    }

    fn GetClipboardData(&self, _: *mut CHARRANGE, _: u32, _: OutRef<IDataObject>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetDragDropEffect(&self, _: BOOL, _: MODIFIERKEYS_FLAGS, _: *mut DROPEFFECT) -> Result<()> {
        Ok(())
    }

    fn GetContextMenu(&self, _: RICH_EDIT_GET_CONTEXT_MENU_SEL_TYPE, _: Ref<IOleObject>, _: *mut CHARRANGE, _: *mut HMENU) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

const CF_TEXT_WIDE: u16 = CF_UNICODETEXT.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use std::sync::{Mutex, MutexGuard};

    /// Windows' editor shares things between its windows that two threads may not touch at once.
    static ONE: Mutex<()> = Mutex::new(());

    struct Alone {
        page: Page,
        _turn: MutexGuard<'static, ()>,
    }

    impl std::ops::Deref for Alone {
        type Target = Page;

        fn deref(&self) -> &Page {
            &self.page
        }
    }

    /// A page in a window that nobody sees.
    fn page() -> Alone {
        let turn = ONE.lock().unwrap_or_else(|held| held.into_inner());
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
            let owner = CreateWindowExW(Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 700, 500, None, None, None, None).unwrap();
            let page = Page::new(owner).unwrap();
            page.place([0, 0, 640, 400], [0, 0, 640, 400]);
            Alone { page, _turn: turn }
        }
    }

    /// The same document with as many lines as wanted.
    fn long(count: usize) -> Document {
        let line = |at: usize| Block::Line(Line { pieces: vec![Piece::Text(format!("Line {at} of a long text"), Look::default())], ..Line::default() });
        Document { blocks: (1..=count).map(line).collect(), ..Document::default() }
    }

    #[test]
    fn long_texts_can_be_scrolled_to_the_end() {
        let page = page();
        page.load(&long(9000));
        let height = page.tall();
        assert!((160_000..165_000).contains(&height), "{height}");
        for y in [1000, 70_000, height - 400] {
            page.scroll(y);
            assert_eq!(page.scrolled(), y);
        }
        assert_eq!(page.pages(&Sheet::default()).len(), 177);
    }

    #[test]
    fn windows_editor_keeps_everything() {
        let page = page();
        let mut document = crate::rtf::tests::everything();
        // Letters that a font lacks are given another one.
        for block in &mut document.blocks {
            if let Block::Line(line) = block {
                line.pieces.retain(|piece| !matches!(piece, Piece::Text(text, _) if text.contains('\u{4F60}')));
                line.pieces.iter_mut().for_each(|piece| {
                    if let Piece::Picture(picture) = piece {
                        *picture = crate::picture::tests::small();
                    }
                });
            }
        }
        page.load(&document);
        assert!(!page.is_changed());
        let back = page.document(document.sheet);
        for (one, other) in document.blocks.iter().zip(&back.blocks) {
            match (one, other) {
                (Block::Line(one), Block::Line(other)) => {
                    assert_eq!(one.form, other.form);
                    assert_eq!(one.text().trim(), other.text().trim());
                }
                _ => assert_eq!(one, other),
            }
        }
        assert_eq!(document.blocks.len(), back.blocks.len());
        let pictures: Vec<_> = back.blocks.iter().filter_map(|block| if let Block::Line(line) = block { line.pieces.iter().find_map(|piece| if let Piece::Picture(picture) = piece { Some((picture.kind, picture.w, picture.h)) } else { None }) } else { None }).collect();
        assert_eq!(pictures, [(Kind::Png, 1440, 720)]);
        assert_eq!(page.pages(&document.sheet).len(), 2, "one that is wanted");
    }

    #[test]
    fn what_is_chosen_can_be_changed() {
        let page = page();
        page.load(&long(3));
        page.select(0, 4);
        [Change::Bold(true), Change::Size(20.0), Change::Font("Georgia"), Change::Ink(Some(0x102030)), Change::Back(Some(0xFFFF00))].into_iter().for_each(|change| page.change(change));
        let now = page.now();
        assert_eq!((now.font.as_deref(), now.size, now.bold, now.ink, now.back), (Some("Georgia"), Some(20.0), true, Some(0x102030), Some(0xFFFF00)));
        page.select(0, 8);
        let now = page.now();
        assert_eq!((now.font, now.size, now.bold, now.ink), (None, None, false, None), "not the same everywhere");
        page.select(0, -1);
        [Set::Numbers(true), Set::Side(Side::Both), Set::Gap(1.5)].into_iter().for_each(|set| page.set(set));
        let now = page.now();
        assert_eq!((now.is_numbered, now.is_dotted, now.side, now.gap), (true, false, Some(Side::Both), Some(1.5)));
        let marks: Vec<_> = page.document(Sheet::default()).blocks.iter().map(|block| if let Block::Line(line) = block { (line.form.mark.clone(), line.form.left, line.form.first) } else { panic!() }).collect();
        assert_eq!(marks[0], (Mark::Number(Count::Digits, 1, '.'), 360 * 2, -360));
        page.set(Set::Numbers(false));
        assert_eq!(page.now().is_numbered, false);
        assert!(page.is_changed() && page.can_undo().0);
    }

    #[test]
    fn text_is_found_and_replaced() {
        let page = page();
        page.load(&long(20));
        assert!(page.find("line 2", false, false));
        let first = page.selection();
        assert!(page.find("line 2", false, false) && page.selection().0 > first.0, "line 20");
        assert!(page.find("line 2", false, false));
        assert_eq!(page.selection(), first, "from the start again");
        assert!(!page.find("line 2", false, true) && !page.find("nothing like it", true, false));
        assert_eq!(page.replace_all("long", "very long", true), 20);
        assert!(page.text().starts_with("Line 1 of a very long text\nLine 2 of"));
    }

    #[test]
    fn links_say_where_they_lead() {
        let page = page();
        let look = Look { link: Some("https://example.com/a".into()), ..Look::default() };
        page.load(&Document { blocks: vec![Block::Line(Line { pieces: vec![Piece::Text("here".into(), look)], ..Line::default() })], ..Document::default() });
        let text = page.text();
        let at = text.rfind("here").unwrap() as i32;
        assert_eq!(page.link(at, at + 4).as_deref(), Some("https://example.com/a"));
    }

    #[test]
    fn programs_in_documents_stay_out() {
        let page = page();
        page.load_rtf(br"{\rtf1 before {\object\objemb{\*\objclass Package}{\*\objdata 0105000002000000080000005061636b616765000000000000000000000000}{\result shown}} after}");
        let rtf = String::from_utf8_lossy(&page.rtf()).into_owned();
        assert!(!rtf.contains("objdata") && !rtf.contains("objclass"), "{rtf}");
        assert!(page.text().contains("before") && page.text().contains("after"));
    }

    #[test]
    fn what_is_put_into_a_line_does_not_end_it() {
        let page = page();
        page.load(&long(2));
        page.select(4, 4);
        page.insert(&Document { blocks: vec![Block::Line(Line { pieces: vec![Piece::Text(" new".into(), Look::default())], ..Line::default() })], ..Document::default() });
        assert!(page.text().starts_with("Line new 1 of"), "{}", page.text());
    }

    #[test]
    fn rows_are_as_far_apart_as_before() {
        let page = page();
        for gap in [240, 259, 276, 360, 480] {
            let form = Form { gap: Some(Gap::Times(gap)), ..Form::default() };
            page.load(&Document { blocks: vec![Block::Line(Line { form: form.clone(), pieces: vec![Piece::Text("a".into(), Look::default())], bare: None })], ..Document::default() });
            let back = page.document(Sheet::default());
            assert!(matches!(&back.blocks[0], Block::Line(line) if line.form.gap.unwrap_or(Gap::Times(240)) == Gap::Times(gap)), "{gap}: {:?}", back.blocks);
        }
    }

    #[test]
    fn sheets_are_drawn_for_the_printer() {
        let folder = std::env::temp_dir().join(format!("kwrite sheets {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let page = page();
        page.load(&long(120));
        let count = crate::print::draw(*page, &Sheet::default(), &folder).unwrap();
        assert!((2..=4).contains(&count), "{count}");
        let sizes: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|entry| entry.metadata().unwrap().len()).collect();
        assert!(sizes.len() == count && sizes.iter().all(|size| *size > 2000), "{sizes:?}");
        println!("{}", folder.display());
        if std::env::var_os("KEEP").is_none() {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn words_are_found_where_the_mouse_is() {
        let page = page();
        page.load(&Document { blocks: vec![Block::Line(Line { pieces: vec![Piece::Text("Some lettre here".into(), Look::default())], ..Line::default() })], ..Document::default() });
        let mut at = POINTL::default();
        page.ask(EM_POSFROMCHAR, (&raw mut at) as usize, 7);
        let mut at = POINT { x: at.x + 1, y: at.y + 5 };
        let _ = unsafe { ClientToScreen(page.edit, &mut at) };
        assert_eq!(page.point_at(at.x, at.y).as_deref(), Some("lettre"));
        assert_eq!(page.chosen(), "lettre");
    }

    #[test]
    fn rich_text_says_how_large_its_paper_is() {
        let rich = with_sheet(br"{\rtf1\ansi{\fonttbl}\viewkind4\uc1 x}".to_vec(), &Sheet { w: 16838, h: 11906, ..Sheet::default() });
        let sheet = crate::rtf::read(&rich).sheet;
        assert_eq!((sheet.w, sheet.h, sheet.left), (16838, 11906, INCH));
        assert_eq!(with_sheet(b"none".to_vec(), &Sheet::default()), b"none");
    }
}
