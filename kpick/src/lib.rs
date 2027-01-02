//! Shows Files instead of Windows' own window when a program asks where to save something or
//! what to open. It runs inside those programs, so it keeps Windows' version at hand and
//! hands over to it whenever something is missing or unusual, and nothing here may panic.

#![cfg_attr(windows, allow(linker_messages))]

#[cfg(windows)]
mod dialog;
#[cfg(windows)]
mod entrance;
pub mod files;
#[cfg(windows)]
pub mod item;
#[cfg(not(windows))]
mod linux;
pub mod place;
#[cfg(windows)]
mod native;
