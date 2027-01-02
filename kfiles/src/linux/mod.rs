//! What Files does where there is no Windows, and how.

pub mod asker;
pub mod bin;
pub mod carry;
pub mod drives;
pub mod engine;
pub mod helper;
pub mod library;
pub mod listing;
pub mod looks;
pub mod names;
pub mod openers;
pub mod phone;
pub mod record;
pub mod service;
pub mod shell;
pub mod watch;

use kit::settings::Settings;

/// Who it is that allows and forbids.
pub const SYSTEM: &str = "Linux";
/// "A.txt" and "a.txt" are two files.
pub const IGNORES_CASE: bool = false;

pub fn start() -> Settings {
    kit::window::init();
    Settings::load()
}

/// Ends the program without waiting for anything.
pub fn give_up() {
    std::process::exit(1);
}

/// Does what is only asked for here. Returns false if it is none of that.
pub fn takes(arguments: &[&str]) -> bool {
    match arguments {
        [engine::SWITCH] => engine::serve(),
        [service::SWITCH] => service::run(),
        [shell::ABOUT, files @ ..] => {
            start();
            shell::show_about(&files.iter().map(|file| std::path::absolute(file).unwrap_or(file.into())).collect::<Vec<_>>());
        }
        _ => return false,
    }
    true
}
