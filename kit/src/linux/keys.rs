//! From the keys of a Linux keyboard to those that the programs know, and to letters.

use kbvm::lookup::LookupTable;
use kbvm::xkb::compose::{ComposeTable, FeedResult, State};
use kbvm::xkb::Context;
use kbvm::{syms, GroupIndex, Keycode, Keysym, ModifierMask};
use std::sync::OnceLock;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub struct Keys {
    table: Option<LookupTable>,
    mods: ModifierMask,
    group: GroupIndex,
    /// The keys that wait for another one, such as an accent for its letter.
    waiting: Option<State>,
}

/// What is held down besides the key that does something.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Held {
    shift: bool,
    ctrl: bool,
    alt: bool,
    logo: bool,
}

impl Held {
    pub const NOTHING: Self = Self { shift: false, ctrl: false, alt: false, logo: false };

    pub fn has(self, key: VIRTUAL_KEY) -> bool {
        match key {
            VK_SHIFT => self.shift,
            VK_CONTROL => self.ctrl,
            VK_MENU => self.alt,
            VK_LWIN => self.logo,
            _ => false,
        }
    }
}

/// What a press of a key means.
pub struct Press {
    pub key: VIRTUAL_KEY,
    pub letters: Vec<char>,
    /// What is written on the key, whatever is held besides Shift.
    pub sign: Option<char>,
}

/// What comes of keys that are pressed one after the other, as the language of this computer has it.
fn joined() -> Option<&'static ComposeTable> {
    static TABLE: OnceLock<Option<ComposeTable>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let context = Context::default();
        context.compose_table_builder().build(Vec::new()).or_else(|| {
            let mut usual = context.compose_table_builder();
            usual.locale("en_US.UTF-8");
            usual.build(Vec::new())
        })
    }).as_ref()
}

/// Accents and the like, which write nothing by themselves.
fn waits(sym: Keysym) -> bool {
    (syms::dead_grave.0..=0xFE93).contains(&sym.0) || sym == syms::Multi_key
}

impl Keys {
    pub fn new(table: Option<LookupTable>) -> Self {
        Self { table, mods: ModifierMask::NONE, group: GroupIndex(0), waiting: None }
    }

    pub fn follow(&mut self, mods: u32, group: u32) {
        (self.mods, self.group) = (ModifierMask(mods), GroupIndex(group));
    }

    pub fn held(&self) -> Held {
        let of = |mask: ModifierMask| (self.mods & mask) != ModifierMask::NONE;
        Held { shift: of(ModifierMask::SHIFT), ctrl: of(ModifierMask::CONTROL), alt: of(ModifierMask::ALT), logo: of(ModifierMask::MOD4) }
    }

    /// `code` as X11 counts, which is 8 more than the keyboard says.
    pub fn press(&mut self, code: u32) -> Press {
        let Some(table) = &self.table else { return Press { key: VK_NULL, letters: Vec::new(), sign: None } };
        let code = Keycode::from_x11(code);
        let with = |group, mods| table.lookup(group, mods, code).into_iter().next();
        let (sym, letter) = with(self.group, self.mods).map_or((syms::NoSymbol, None), |found| (found.keysym(), found.char()));
        // Shortcuts go by the letter on the key. A keyboard without Latin ones usually has them as its first layout.
        let plain = |group| with(group, ModifierMask::NONE).map(|found| found.keysym());
        let key = [Some(sym).filter(|sym| sym.is_keypad()), plain(self.group), plain(GroupIndex(0))].into_iter().flatten().map(known).find(|key| *key != VK_NULL);
        let orders = ModifierMask::CONTROL | ModifierMask::ALT | ModifierMask::MOD4;
        let sign = with(self.group, self.mods & !orders).and_then(|found| found.char());
        let key = key.or_else(|| sign.filter(|sign| !sign.is_control()).map(|_| VK_OEM_8)).unwrap_or(VK_NULL);
        let held = self.held();
        let is_order = held.alt || held.logo || held.ctrl;
        if is_order || !waits(sym) && self.waiting.is_none() {
            let alone = held.ctrl && !held.alt;
            return Press { key, letters: letter.filter(|_| !is_order || alone).into_iter().collect(), sign };
        }
        match self.join(sym) {
            Some(letters) => Press { key: VK_NULL, letters, sign: None },
            None => Press { key, letters: letter.into_iter().collect(), sign },
        }
    }

    /// Takes a key that waits for others, or that others have waited for. Returns nothing for those that do not matter to them.
    fn join(&mut self, sym: Keysym) -> Option<Vec<char>> {
        let table = joined()?;
        let waiting = self.waiting.get_or_insert_with(|| table.create_state());
        let (letters, is_over) = match table.feed(waiting, sym)? {
            FeedResult::Pending => (Vec::new(), false),
            FeedResult::Aborted => (Vec::new(), true),
            FeedResult::Composed { string, keysym } => match string {
                Some(text) => (text.chars().collect(), true),
                None => (keysym.and_then(|sym| sym.char()).into_iter().collect(), true),
            },
        };
        if is_over {
            self.waiting = None;
        }
        Some(letters)
    }

    pub fn repeats(&self, code: u32) -> bool {
        self.table.as_ref().is_some_and(|table| table.repeats(Keycode::from_x11(code)))
    }
}

pub const VK_NULL: VIRTUAL_KEY = VIRTUAL_KEY(0);

fn known(sym: Keysym) -> VIRTUAL_KEY {
    if let Some(letter) = sym.char().filter(|c| c.is_ascii_alphanumeric()).filter(|_| !sym.is_keypad()) {
        return VIRTUAL_KEY(letter.to_ascii_uppercase() as u16);
    }
    match sym {
        syms::BackSpace => VK_BACK,
        syms::Tab | syms::ISO_Left_Tab => VK_TAB,
        syms::Return | syms::KP_Enter => VK_RETURN,
        syms::Escape => VK_ESCAPE,
        syms::space | syms::KP_Space => VK_SPACE,
        syms::Prior | syms::KP_Prior => VK_PRIOR,
        syms::Next | syms::KP_Next => VK_NEXT,
        syms::End | syms::KP_End => VK_END,
        syms::Home | syms::KP_Home => VK_HOME,
        syms::Left | syms::KP_Left => VK_LEFT,
        syms::Up | syms::KP_Up => VK_UP,
        syms::Right | syms::KP_Right => VK_RIGHT,
        syms::Down | syms::KP_Down => VK_DOWN,
        syms::Insert | syms::KP_Insert => VK_INSERT,
        syms::Delete | syms::KP_Delete => VK_DELETE,
        syms::Print => VK_SNAPSHOT,
        syms::Pause => VK_PAUSE,
        syms::Menu => VK_APPS,
        syms::Shift_L | syms::Shift_R => VK_SHIFT,
        syms::Control_L | syms::Control_R => VK_CONTROL,
        syms::Alt_L | syms::Alt_R => VK_MENU,
        syms::Super_L => VK_LWIN,
        syms::Super_R => VK_RWIN,
        syms::KP_Multiply => VK_MULTIPLY,
        syms::KP_Add => VK_ADD,
        syms::KP_Subtract => VK_SUBTRACT,
        syms::KP_Decimal | syms::KP_Separator => VK_DECIMAL,
        syms::KP_Divide => VK_DIVIDE,
        syms::plus | syms::equal => VK_OEM_PLUS,
        syms::minus | syms::underscore => VK_OEM_MINUS,
        syms::comma => VK_OEM_COMMA,
        syms::period => VK_OEM_PERIOD,
        syms::semicolon => VK_OEM_1,
        syms::slash => VK_OEM_2,
        syms::grave => VK_OEM_3,
        syms::bracketleft => VK_OEM_4,
        syms::backslash => VK_OEM_5,
        syms::bracketright => VK_OEM_6,
        syms::apostrophe => VK_OEM_7,
        syms::less => VK_OEM_102,
        syms::XF86AudioPlay | syms::XF86AudioPause => VK_MEDIA_PLAY_PAUSE,
        syms::XF86AudioNext => VK_MEDIA_NEXT_TRACK,
        syms::XF86AudioPrev => VK_MEDIA_PREV_TRACK,
        syms::XF86AudioStop => VK_MEDIA_STOP,
        syms::XF86Back => VK_BROWSER_BACK,
        syms::XF86Forward => VK_BROWSER_FORWARD,
        Keysym(number) if (syms::F1.0..=syms::F24.0).contains(&number) => VIRTUAL_KEY(VK_F1.0 + (number - syms::F1.0) as u16),
        Keysym(number) if (syms::KP_0.0..=syms::KP_9.0).contains(&number) => VIRTUAL_KEY(VK_NUMPAD0.0 + (number - syms::KP_0.0) as u16),
        _ => VK_NULL,
    }
}
