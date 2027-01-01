//! Files that were put away. They cannot start from there.

use super::*;
use crate::pages::tools::List;

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let mut rows: Vec<Row> = hear(&["kept"]).into_iter().filter(|kept| kept.len() == 6 && kept[0] == "kept").flat_map(one).collect();
    if rows.is_empty() {
        rows.push(Row::value("\u{E8B7}", "Nothing was put away", ""));
    }
    vec![Group::new("", rows)]
}

fn one(kept: Vec<String>) -> Vec<Row> {
    LIST.entry(&kept[1], "\u{E8B7}", name(&kept[4]).to_string(), when(&kept[2]), || {
        let (back, gone) = (kept[1].clone(), kept[1].clone());
        vec![
            Row::value("", kept[5].clone(), format!("{} KB", kept[3].parse::<u64>().unwrap_or(0).div_ceil(1024))),
            Row::value("", kept[4].clone(), ""),
            Row::careful("", "It is fine", "Bring back", move || tell_as_admin(&["back", &back])).note("Goes back to its place and is left alone from now on"),
            Row::careful("", "Delete it for good", "Delete", move || tell_as_admin(&["drop", &gone])),
        ]
    })
}
