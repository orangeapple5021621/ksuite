//! What the list remembers from one day to the next: how far somebody has seen it, and what was closed.

use std::collections::HashSet;

#[cfg(windows)]
mod place {
    use kit::registry;

    pub fn text(key: &str) -> Option<String> {
        registry::text(registry::USER, key, "Seen")
    }

    pub fn set_text(key: &str, value: &str) {
        registry::set_text(key, "Seen", value);
    }

    pub fn bytes(key: &str) -> Option<Vec<u8>> {
        registry::bytes(registry::USER, key, "Closed")
    }

    pub fn set_bytes(key: &str, value: &[u8]) {
        registry::set_bytes(key, "Closed", value);
    }

    #[cfg(test)]
    pub fn forget(key: &str) {
        ["Seen", "Closed"].iter().for_each(|name| registry::forget(key, name));
    }
}

/// Programs send everything anew after a start, so nothing has to be kept for longer than this one runs.
#[cfg(not(windows))]
mod place {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};

    static SEEN: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
    static CLOSED: LazyLock<Mutex<HashMap<String, Vec<u8>>>> = LazyLock::new(Mutex::default);

    pub fn text(key: &str) -> Option<String> {
        SEEN.lock().unwrap().get(key).cloned()
    }

    pub fn set_text(key: &str, value: &str) {
        SEEN.lock().unwrap().insert(key.into(), value.into());
    }

    pub fn bytes(key: &str) -> Option<Vec<u8>> {
        CLOSED.lock().unwrap().get(key).cloned()
    }

    pub fn set_bytes(key: &str, value: &[u8]) {
        CLOSED.lock().unwrap().insert(key.into(), value.into());
    }

    #[cfg(test)]
    pub fn forget(key: &str) {
        SEEN.lock().unwrap().remove(key);
        CLOSED.lock().unwrap().remove(key);
    }
}

#[cfg(test)]
pub use place::forget;

pub fn seen(key: &str) -> u64 {
    place::text(key).and_then(|seen| seen.parse().ok()).unwrap_or(0)
}

pub fn set_seen(key: &str, newest: u64) {
    place::set_text(key, &newest.to_string());
}

pub fn closed(key: &str) -> HashSet<i64> {
    place::bytes(key).unwrap_or_default().chunks_exact(8).map(|id| i64::from_le_bytes(id.try_into().unwrap())).collect()
}

pub fn set_closed(key: &str, all: &HashSet<i64>) {
    let bytes: Vec<u8> = all.iter().flat_map(|id| id.to_le_bytes()).collect();
    place::set_bytes(key, &bytes);
}
