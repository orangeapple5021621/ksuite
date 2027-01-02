//! Files of names and values in parts, as most of Linux writes its settings and descriptions.

use std::collections::HashMap;

/// The values by part and name. The first one of a name counts.
pub fn parts(text: &str) -> HashMap<&str, HashMap<&str, &str>> {
    let mut all: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut now = "";
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with('#')) {
        if let Some(name) = line.strip_prefix('[').and_then(|name| name.strip_suffix(']')) {
            now = name;
        } else if let Some((name, value)) = line.split_once('=') {
            all.entry(now).or_default().entry(name.trim()).or_insert(value.trim());
        }
    }
    all
}

/// The same text with a value of one part changed, or taken out.
pub fn with(text: &str, part: &str, name: &str, value: Option<&str>) -> String {
    let (head, new) = (format!("[{part}]"), value.map(|value| format!("{name}={value}")));
    let (mut out, mut is_inside, mut is_done) = (Vec::<String>::new(), false, new.is_none());
    for line in text.lines() {
        let plain = line.trim();
        if plain.starts_with('[') {
            if is_inside && !is_done {
                let end = out.iter().rposition(|line| !line.trim().is_empty()).map_or(out.len(), |at| at + 1);
                out.insert(end, new.clone().unwrap_or_default());
                is_done = true;
            }
            is_inside = plain == head;
        } else if is_inside && plain.split_once('=').is_some_and(|(own, _)| own.trim() == name) {
            if !is_done {
                out.extend(new.clone());
                is_done = true;
            }
            continue;
        }
        out.push(line.into());
    }
    if !is_done {
        if !is_inside {
            out.push(head);
        }
        out.extend(new);
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_found_and_changed() {
        let text = "# note\n[A]\nx=1\ny = 2\n\n[B]\nx=3\n";
        assert_eq!((parts(text)["A"]["y"], parts(text)["B"]["x"]), ("2", "3"));
        assert_eq!(with(text, "A", "x", Some("5")), "# note\n[A]\nx=5\ny = 2\n\n[B]\nx=3\n");
        assert_eq!(with(text, "A", "z", Some("5")), "# note\n[A]\nx=1\ny = 2\nz=5\n\n[B]\nx=3\n");
        assert_eq!((with(text, "B", "x", None), with("", "C", "n", Some("1"))), ("# note\n[A]\nx=1\ny = 2\n\n[B]\n".into(), "[C]\nn=1\n".into()));
    }
}
