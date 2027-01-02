//! Keeps the PC from falling asleep while something goes on, and the screen from going dark over a film.

use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};

#[derive(Clone, Copy, PartialEq)]
pub enum Awake {
    Nothing,
    Pc,
    Screen,
}

/// Counts for the thread that asks, until it asks for something else. Linux is told who it is as well.
pub fn stay(_who: &'static str, what: Awake) {
    let wish = match what {
        Awake::Nothing => ES_CONTINUOUS,
        Awake::Pc => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
        Awake::Screen => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
    };
    unsafe { SetThreadExecutionState(wish) };
}
