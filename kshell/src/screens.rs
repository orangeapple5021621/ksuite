//! What several screens show, as chosen with Win+P.

use windows::Win32::Devices::Display::*;

pub const WAYS: [(&str, &str, &str); 4] = [
    ("This screen only", "first", "\u{E7F8}"),
    ("The same on both", "same", "\u{E8C8}"),
    ("Side by side", "both", "\u{E89A}"),
    ("Second screen only", "second", "\u{E7F4}"),
];
const TOPOLOGIES: [(DISPLAYCONFIG_TOPOLOGY_ID, SET_DISPLAY_CONFIG_FLAGS); 4] = [
    (DISPLAYCONFIG_TOPOLOGY_INTERNAL, SDC_TOPOLOGY_INTERNAL),
    (DISPLAYCONFIG_TOPOLOGY_CLONE, SDC_TOPOLOGY_CLONE),
    (DISPLAYCONFIG_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTEND),
    (DISPLAYCONFIG_TOPOLOGY_EXTERNAL, SDC_TOPOLOGY_EXTERNAL),
];

/// The place in `WAYS` of how it is now.
pub fn now() -> Option<usize> {
    let (mut paths, mut modes, mut way) = (0, 0, DISPLAYCONFIG_TOPOLOGY_ID(0));
    unsafe {
        GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut paths, &mut modes).ok().ok()?;
        let (mut path, mut mode) = (vec![Default::default(); paths as usize], vec![Default::default(); modes as usize]);
        QueryDisplayConfig(QDC_DATABASE_CURRENT, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), Some(&mut way)).ok().ok()?;
    }
    TOPOLOGIES.iter().position(|(id, _)| *id == way)
}

/// `--screens WAY`. Windows refuses what the connected screens cannot do, and nothing changes then.
pub fn show(way: &str) {
    if let Some(i) = WAYS.iter().position(|(_, name, _)| *name == way) {
        set(i, SDC_APPLY);
    }
}

fn set(way: usize, how: SET_DISPLAY_CONFIG_FLAGS) -> bool {
    unsafe { SetDisplayConfig(None, None, how | TOPOLOGIES[way].1) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_now_could_be_chosen() {
        if let Some(way) = now() {
            assert!(set(way, SDC_VALIDATE), "{}", WAYS[way].0);
        }
    }
}
