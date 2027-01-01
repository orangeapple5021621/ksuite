//! Everything that is started without anybody asking for it.

use super::*;
use crate::pages::tools::List;
use std::path::{Path, PathBuf};

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for hook in hear(&["hooks"]).into_iter().filter(|hook| hook.len() == 7 && LIST.fits(&hook[1..].join(" "))) {
        let rows = one(&hook);
        match groups.iter_mut().find(|group| group.title == hook[1]) {
            Some(group) => group.rows.extend(rows),
            None => groups.push(Group::new(hook[1].clone(), rows)),
        }
    }
    groups.insert(0, Group::new("", vec![LIST.search("A name, a folder or who signed it")]));
    groups
}

/// Whoever could put something into these folders could also change this page.
fn is_ours(program: &Path) -> bool {
    let own = std::env::current_exe().ok().and_then(|own| own.parent().map(PathBuf::from));
    let shared = std::env::var_os("ProgramFiles").map(|programs| Path::new(&programs).join("K Suite"));
    [own, shared].into_iter().flatten().any(|folder| program.parent().is_some_and(|parent| parent.as_os_str().eq_ignore_ascii_case(folder)))
}

fn one(hook: &[String]) -> Vec<Row> {
    let is_ours = is_ours(Path::new(&hook[5]));
    let signer = match (hook[5].is_empty(), hook[6].is_empty()) {
        (true, _) => "The file is not there",
        (_, true) if is_ours => "K Suite",
        (_, true) => "Nobody signed it",
        _ => &hook[6],
    };
    let title = hook[2].rsplit('\\').next().unwrap_or(&hook[2]).to_string();
    LIST.entry(&hook[4], if hook[6].is_empty() && !is_ours { "\u{E7BA}" } else { "\u{E823}" }, title, signer, || {
        let (place, target) = (hook[4].clone(), hook[5].clone());
        let mut rows = vec![Row::value("", hook[3].clone(), ""), Row::value("", place.clone(), "")];
        if !target.is_empty() {
            rows.push(Row::button("", "What is inside it", "Look", move || inside::choose(&target)));
        }
        // Some of them are what the PC starts with.
        if hook[1] != "Runs as a driver" {
            rows.push(Row::careful("", "Do not let it start by itself", "Take out", move || tell_as_admin(&["unhook", &place])).note("Services and tasks are only switched off, everything else is removed"));
        }
        rows
    })
}
