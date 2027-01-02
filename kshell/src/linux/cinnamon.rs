//! Cinnamon on Wayland, where no program hears of keys but everybody may have shortcuts of their own.

use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};

const ALL: &str = "org.cinnamon.desktop.keybindings";
const ONE: &str = "org.cinnamon.desktop.keybindings.custom-keybinding:/org/cinnamon/desktop/keybindings/custom-keybindings";
const LIST: &str = "custom-list";

/// The list is read and written as a whole, so one key has to wait for the other.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn settings(words: &[&str]) -> Option<String> {
    let done = Command::new("gsettings").args(words).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    done.status.success().then(|| String::from_utf8_lossy(&done.stdout).trim().to_string())
}

fn place(shortcut: &str) -> String {
    format!("{ONE}/{shortcut}/")
}

/// The words of a list such as `['custom0', '__dummy__']`.
fn words_in(list: &str) -> Vec<String> {
    list.split('\'').skip(1).step_by(2).map(str::to_string).collect()
}

fn in_a_list<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let words: Vec<String> = words.into_iter().map(|word| format!("'{word}'")).collect();
    format!("[{}]", words.join(", "))
}

/// Its own settings number the shortcuts and stumble over any other name.
fn free_in(list: &[String]) -> String {
    (0..).map(|number| format!("custom{number}")).find(|name| !list.contains(name)).unwrap_or_default()
}

fn shortcuts() -> Option<Vec<String>> {
    settings(&["get", ALL, LIST]).map(|list| words_in(&list))
}

fn is_called(shortcut: &str, name: &str) -> bool {
    settings(&["get", &place(shortcut), "name"]).is_some_and(|found| found.trim_matches('\'') == name)
}

/// Has `command` run at any of these keys. Cinnamon looks at a shortcut once it is in the list.
pub fn take(name: &str, keys: &[&str], command: &str) {
    let _turn = turn();
    let Some(mut list) = shortcuts() else { return };
    let old = list.iter().find(|one| is_called(one, name)).cloned();
    let shortcut = old.clone().unwrap_or_else(|| free_in(&list));
    let place = place(&shortcut);
    for (what, value) in [("name", name), ("command", command), ("binding", &in_a_list(keys.iter().copied()))] {
        settings(&["set", &place, what, value]);
    }
    if old.is_none() {
        list.push(shortcut);
        settings(&["set", ALL, LIST, &in_a_list(list.iter().map(String::as_str))]);
    }
}

pub fn give_back(name: &str) {
    let _turn = turn();
    let Some(list) = shortcuts() else { return };
    let (ours, others): (Vec<String>, Vec<String>) = list.into_iter().partition(|one| is_called(one, name));
    if ours.is_empty() {
        return;
    }
    settings(&["set", ALL, LIST, &in_a_list(others.iter().map(String::as_str))]);
    ours.iter().for_each(|one| _ = settings(&["reset-recursively", &place(one)]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_shortcut_gets_the_first_free_number() {
        let list = words_in("['custom0', '__dummy__', 'custom2']");
        assert_eq!(list, ["custom0", "__dummy__", "custom2"]);
        assert_eq!(free_in(&list), "custom1");
        assert_eq!(words_in("@as []"), [""; 0]);
        assert_eq!(free_in(&[]), "custom0");
        assert_eq!(in_a_list(list.iter().map(String::as_str)), "['custom0', '__dummy__', 'custom2']");
        assert_eq!(in_a_list([]), "[]");
    }
}
