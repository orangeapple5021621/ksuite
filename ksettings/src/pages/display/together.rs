//! What several screens show together, which Windows itself asks with Windows+P.

use super::Trial;
use crate::rows::Row;
use std::collections::HashSet;
use windows::Win32::Devices::Display::*;

const WAYS: [(&str, DISPLAYCONFIG_TOPOLOGY_ID); 4] = [
    ("One large desktop", DISPLAYCONFIG_TOPOLOGY_EXTEND),
    ("The same picture", DISPLAYCONFIG_TOPOLOGY_CLONE),
    ("Only the first one is on", DISPLAYCONFIG_TOPOLOGY_INTERNAL),
    ("Only the second one is on", DISPLAYCONFIG_TOPOLOGY_EXTERNAL),
];

/// Nothing if there is only one screen.
pub fn row() -> Option<Row> {
    let now = now()?;
    if connected() < 2 {
        return None;
    }
    let chosen = WAYS.iter().position(|(_, way)| *way == now).unwrap_or(0);
    Some(Row::pick("\u{EBC6}", "Your screens show", WAYS.map(|(name, _)| name.to_string()).to_vec(), chosen, move |i| {
        if i != chosen && show(WAYS[i].1) {
            super::wait_for_yes(Trial::Together(now));
        }
    }))
}

/// Windows writes this down by itself, so going back means choosing the old way again.
pub fn show(way: DISPLAYCONFIG_TOPOLOGY_ID) -> bool {
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | SET_DISPLAY_CONFIG_FLAGS(way.0 as u32)) == 0 }
}

fn paths(which: QUERY_DISPLAY_CONFIG_FLAGS, way: Option<*mut DISPLAYCONFIG_TOPOLOGY_ID>) -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let (mut path_count, mut mode_count) = (0, 0);
    unsafe {
        GetDisplayConfigBufferSizes(which, &mut path_count, &mut mode_count).ok().ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        QueryDisplayConfig(which, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), way).ok().ok()?;
        paths.truncate(path_count as usize);
        Some(paths)
    }
}

fn now() -> Option<DISPLAYCONFIG_TOPOLOGY_ID> {
    let mut way = DISPLAYCONFIG_TOPOLOGY_ID::default();
    paths(QDC_DATABASE_CURRENT, Some(&mut way))?;
    Some(way)
}

/// How many screens hang on this PC, whether they show something or not.
fn connected() -> usize {
    let all = paths(QDC_ALL_PATHS, None).unwrap_or_default();
    let there = all.iter().filter(|path| path.targetInfo.targetAvailable.as_bool());
    there.map(|path| (path.targetInfo.adapterId.LowPart, path.targetInfo.adapterId.HighPart, path.targetInfo.id)).collect::<HashSet<_>>().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc_has_a_screen() {
        assert!(connected() >= 1 && now().is_some());
    }
}
