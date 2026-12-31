//! Other PCs that were worked on from this one, in the list that Windows' own program keeps too.

use crate::registry::{forget as drop_value, set_text, string, values, USER};
use windows::core::HSTRING;
use windows::Win32::System::Registry::RegDeleteTreeW;

const CLIENT: &str = r"Software\Microsoft\Terminal Server Client";
const MOST: usize = 10;

/// A name, or an address with or without a port. Nothing that a program could take for something else.
pub fn is_address(pc: &str) -> bool {
    pc.len() <= 255 && pc.starts_with(|c: char| c.is_alphanumeric() || c == '[') && pc.chars().all(|c| c.is_alphanumeric() || ".-_:[]%".contains(c))
}

/// The PCs that were used last, the newest first.
pub fn before() -> Vec<String> {
    (0..MOST).filter_map(|i| string(USER, &format!(r"{CLIENT}\Default"), &format!("MRU{i}"))).filter(|pc| is_address(pc)).collect()
}

/// Who signed in there last.
pub fn user(pc: &str) -> String {
    string(USER, &format!(r"{CLIENT}\Servers\{pc}"), "UsernameHint").unwrap_or_default()
}

pub fn remember(pc: &str, user: &str) {
    let others = before().into_iter().filter(|known| !known.eq_ignore_ascii_case(pc));
    write(&std::iter::once(pc.to_string()).chain(others).take(MOST).collect::<Vec<_>>());
    if !user.is_empty() {
        set_text(&format!(r"{CLIENT}\Servers\{pc}"), "UsernameHint", user);
    }
}

pub fn forget(pc: &str) {
    write(&before().into_iter().filter(|known| known != pc).collect::<Vec<_>>());
    let _ = unsafe { RegDeleteTreeW(USER, &HSTRING::from(format!(r"{CLIENT}\Servers\{pc}"))) };
}

fn write(pcs: &[String]) {
    let place = format!(r"{CLIENT}\Default");
    values(USER, &place).iter().filter(|name| name.starts_with("MRU")).for_each(|name| drop_value(&place, name));
    pcs.iter().enumerate().for_each(|(i, pc)| set_text(&place, &format!("MRU{i}"), pc));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_and_addresses_count() {
        assert!(["office-pc", "192.168.0.10", "office.example:3390", "[fe80::1%4]:3389"].into_iter().all(is_address));
        assert!(["", "/shadow:1", "-x", "a b", "a\"b", "pc /admin"].iter().all(|pc| !is_address(pc)));
    }
}
