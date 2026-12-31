//! How Word's lists count, in its new files and in its old ones.

use crate::model::{Count, Form, Line, Look, Mark, Side};
use std::collections::HashMap;

/// What stands in front of the lines of a level.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Sign {
    #[default]
    None,
    Dot,
    Count(Count),
}

/// One level of a list.
#[derive(Clone, Default, Debug)]
pub struct Level {
    pub sign: Sign,
    /// Such as `%1.%2.`
    pub text: String,
    pub start: i32,
}

/// How far each outline has counted, on each level.
#[derive(Default)]
pub struct Counts(HashMap<String, [i32; 9]>);

impl Counts {
    /// Counts on in the list `key`, and writes the mark in front of the line. `levels` has all nine.
    pub fn mark(&mut self, key: &str, levels: &[Level], depth: usize, form: &mut Form, line: &mut Line, look: &Look) {
        let (Some(level), true) = (levels.get(depth), levels.len() == 9) else { return };
        let count = match level.sign {
            Sign::None => return,
            Sign::Dot => return form.mark = Mark::Dot,
            Sign::Count(count) => count,
        };
        let counts = self.0.entry(key.into()).or_insert([i32::MIN; 9]);
        for at in 0..depth {
            if counts[at] == i32::MIN {
                counts[at] = levels[at].start;
            }
        }
        counts[depth] = if counts[depth] == i32::MIN { level.start } else { counts[depth].saturating_add(1) };
        counts[depth + 1..].fill(i32::MIN);
        let own = format!("%{}", depth + 1);
        let after = level.text.strip_prefix(&own).and_then(|after| Some((after.chars().next()?, after.chars().count())));
        if let Some((after, 1)) = after {
            return form.mark = Mark::Number(count, counts[depth], after);
        }
        // Such as `1.2.` or `Chapter 3`, which rich text cannot count by itself.
        let mut text = level.text.clone();
        for (at, level) in levels.iter().enumerate().take(depth + 1) {
            let count = if let Sign::Count(count) = level.sign { count } else { Count::Digits };
            text = text.replace(&format!("%{}", at + 1), &count.write(counts[at]));
        }
        if !text.is_empty() {
            line.write(&(text + "\t"), look);
            if form.first < 0 && !form.tabs.iter().any(|(_, at)| *at == form.left) {
                form.tabs.insert(0, (Side::Left, form.left));
            }
        }
    }
}

/// Where a field leads, if it is a link: `HYPERLINK "https://…"`.
pub fn link_of(field: &str) -> Option<String> {
    field.trim().strip_prefix("HYPERLINK")?.split('"').nth(1).map(String::from)
}
