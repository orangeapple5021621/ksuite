//! New versions for a Kcord without the rest of the suite, as on Windows 10. Elsewhere the bar looks for them.

use crate::post::{Post, Told};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

const OFTEN: Duration = Duration::from_secs(6 * 60 * 60);
const SOON: Duration = Duration::from_secs(60);

/// What sees to it, if nobody else does.
fn setup() -> Option<PathBuf> {
    kit::sibling("ksetup.exe").filter(|_| kit::sibling("kshell.exe").is_none()).map(Into::into)
}

fn ask(setup: &Path, when: &str) {
    let _ = Command::new(setup).args(["--renew", when]).creation_flags(CREATE_NO_WINDOW.0).spawn();
}

/// Looks for a new version now and every few hours, and tells the window once when one is there.
pub fn keep_up(post: Post) {
    let Some(setup) = setup() else { return };
    std::thread::spawn(move || {
        let (mut asked, mut told) = (None::<Instant>, String::new());
        loop {
            if asked.is_none_or(|at| at.elapsed() > OFTEN) {
                asked = Some(Instant::now());
                ask(&setup, "later");
            }
            std::thread::sleep(SOON);
            let status = std::fs::read_to_string(kit::settings::folder().join(r"update\status.txt")).unwrap_or_default();
            if let Some(version) = ready(&status).filter(|version| *version != told) {
                told = version.into();
                post.tell(Told::Fresh(told.clone()));
            }
        }
    });
}

/// The version that has arrived and waits for a quiet moment.
fn ready(status: &str) -> Option<&str> {
    status.trim().split_once('|').filter(|(state, _)| ["waits", "open"].contains(state)).map(|(_, version)| version)
}

/// Has it right away. Kcord ends for a moment and comes back.
pub fn now() {
    setup().iter().for_each(|setup| ask(setup, "now"));
}

#[cfg(test)]
mod tests {
    use super::ready;

    #[test]
    fn only_a_version_that_is_there_is_told() {
        assert_eq!(["waits|1.9.2", "open|1.10.0\n", "loading|1.9.2|0.5", "newest", ""].map(ready), [Some("1.9.2"), Some("1.10.0"), None, None, None]);
    }
}
