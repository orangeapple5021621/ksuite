//! The suite's colours, for the light and the dark look.

use crate::canvas::{rgb, rgba, Color};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};

static DARK: AtomicBool = AtomicBool::new(false);
static LOOK: AtomicPtr<Look> = AtomicPtr::new(null_mut());

/// A look that one program has for itself, instead of the suite's.
pub struct Look {
    pub is_dark: bool,
    /// Without them only light and dark are different.
    pub colours: Option<Colours>,
}

pub struct Colours {
    pub sheet: Color,
    pub side: Color,
    pub raised: Color,
    pub muted: Color,
    pub faint: Color,
    pub accent: Color,
}

/// Changes how this program looks. Nothing goes back to how the suite looks.
pub fn wear(look: Option<&'static Look>) {
    LOOK.store(look.map_or(null_mut(), |look| (look as *const Look).cast_mut()), Relaxed);
    crate::window::darken_menus(is_dark());
}

/// Draws something in another look, such as what lies on a film.
pub fn wearing<T>(look: &'static Look, draw: impl FnOnce() -> T) -> T {
    let before = LOOK.swap((look as *const Look).cast_mut(), Relaxed);
    let result = draw();
    LOOK.store(before, Relaxed);
    result
}

fn worn() -> Option<&'static Look> {
    // Only these two put something there, and that stays as long as the program.
    unsafe { LOOK.load(Relaxed).as_ref() }
}

fn own(colour: impl Fn(&Colours) -> Color) -> Option<Color> {
    worn()?.colours.as_ref().map(colour)
}

/// White in both looks: text on the highlight colour, and the knobs of switches and sliders.
pub const WHITE: Color = rgb(0xFFFFFF);

pub fn is_dark() -> bool {
    worn().map_or_else(|| DARK.load(Relaxed), |look| look.is_dark)
}

/// The highlight colour.
pub fn accent() -> Color {
    own(|own| own.accent).unwrap_or_else(crate::settings::accent)
}

/// Windows' own menus follow as well.
pub(crate) fn set_dark(on: bool) {
    if DARK.swap(on, Relaxed) != on {
        crate::window::darken_menus(is_dark());
    }
}

pub fn pick(light: Color, dark: Color) -> Color {
    if is_dark() { dark } else { light }
}

/// Behind the cards of a window.
pub fn page() -> Color {
    own(|own| own.sheet).unwrap_or_else(|| pick(rgb(0xF5F5F7), rgb(0x000000)))
}

pub fn card() -> Color {
    own(|own| own.side).unwrap_or_else(|| pick(WHITE, rgb(0x161618)))
}

/// A window that is one large surface instead of cards.
pub fn sheet() -> Color {
    own(|own| own.sheet).unwrap_or_else(|| pick(WHITE, rgb(0x000000)))
}

/// A sidebar or a field on a sheet.
pub fn side() -> Color {
    own(|own| own.side).unwrap_or_else(|| pick(rgb(0xF5F5F7), rgb(0x121214)))
}

/// What lies on top of a card: small buttons, lists that open, questions.
pub fn raised() -> Color {
    own(|own| own.raised).unwrap_or_else(|| pick(WHITE, rgb(0x2A2A2D)))
}

/// The Start menu and everything else that floats over other programs.
pub fn panel() -> Color {
    pick(rgb(0xF7F7F9), rgb(0x0E0E10))
}

/// Darkens a light surface, or lightens a dark one, which takes more to be seen as well.
pub fn shade(strength: u8) -> Color {
    pick(rgba(0x000000, strength), rgba(0xFFFFFF, (strength as f32 * 1.7) as u8))
}

/// What lies under a card. It is black in both looks, since light around a card would make it glow.
pub fn shadow(strength: u8) -> Color {
    pick(rgba(0x000000, strength), rgba(0x000000, strength.saturating_mul(2)))
}

/// The highlight colour as a see-through layer, for what is chosen or playing.
pub fn tint(strength: f32) -> Color {
    accent().fade(if is_dark() { strength * 1.7 } else { strength })
}

pub fn line() -> Color {
    pick(rgba(0x000000, 18), rgba(0xFFFFFF, 26))
}

pub fn hover() -> Color {
    pick(rgba(0x000000, 11), rgba(0xFFFFFF, 28))
}

pub fn press() -> Color {
    pick(rgba(0x000000, 22), rgba(0xFFFFFF, 44))
}

pub fn ink() -> Color {
    pick(rgb(0x1D1D1F), rgb(0xF5F5F7))
}

pub fn muted() -> Color {
    own(|own| own.muted).unwrap_or_else(|| pick(rgb(0x7A7A80), rgb(0x98989F)))
}

pub fn faint() -> Color {
    own(|own| own.faint).unwrap_or_else(|| pick(rgb(0xB4B4BA), rgb(0x5E5E64)))
}

pub fn danger() -> Color {
    pick(rgb(0xE5392F), rgb(0xFF453A))
}
