//! What the suite stands on where there is no Windows.

pub mod act;
#[cfg(feature = "icons")]
pub mod apps;
pub mod awake;
pub mod bin;
pub mod bus;
pub(crate) mod clicks;
pub mod cpu;
#[cfg(feature = "icons")]
pub mod defaults;
#[cfg(feature = "icons")]
pub mod ffmpeg;
#[cfg(feature = "fetch")]
pub mod fetch;
pub mod folder;
pub mod fonts;
mod glass;
#[cfg(feature = "tape")]
mod flac;
#[cfg(feature = "pictures")]
pub mod glyphs;
#[cfg(feature = "pictures")]
pub mod sheets;
pub mod gpu;
#[cfg(feature = "pictures")]
pub mod grab;
pub mod hours;
pub mod hypr;
#[cfg(feature = "icons")]
pub mod icon;
pub mod ini;
pub mod keep;
mod keeper;
mod keys;
pub mod kinds;
pub(crate) mod letters;
#[cfg(feature = "icons")]
pub mod looks;
#[cfg(feature = "icons")]
mod md5;
#[cfg(feature = "sound")]
pub mod mixer;
pub mod mounts;
#[cfg(feature = "newer")]
pub mod newer;
pub mod notices;
pub mod old;
pub mod pages;
#[cfg(feature = "pictures")]
pub mod outlines;
#[cfg(feature = "pictures")]
pub mod pictures;
pub mod places;
mod pointers;
mod post;
#[cfg(feature = "icons")]
pub mod program;
#[cfg(feature = "sound")]
mod pulse;
mod rim;
mod screen;
pub mod sight;
pub mod signs;
#[cfg(feature = "icons")]
pub mod small;
#[cfg(feature = "tape")]
pub mod songs;
#[cfg(feature = "sound")]
pub mod sound;
#[cfg(feature = "icons")]
pub mod startup;
pub mod tap;
#[cfg(feature = "tape")]
pub mod tape;
pub mod tasks;
pub mod turns;
pub mod uri;
mod wayland;
pub mod window;
mod x11;
