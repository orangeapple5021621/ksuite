//! Everything between the hand and the picture that takes time, and what can be done about it.

use super::reflex::{self, State};
use crate::admin;
use crate::pages::{display, power, Page};
use crate::rows::{Group, Row};
use kit::registry::{forget, number, set_number, MACHINE, USER};
use windows::core::GUID;
use windows::Win32::System::SystemServices::GUID_PROCESSOR_SETTINGS_SUBGROUP;

const MOUSE: &str = r"Control Panel\Mouse";
/// Thousandths of a second between two reports of the mouse for programs in the background.
const SHARED: &str = "RawMouseThrottleDuration";
const USUAL: u32 = 8;
const LONGEST: u32 = 20;
const INTEGRITY: &str = r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
/// The first Windows whose background programs hear less of the mouse, and the first that asks for one timer for all.
const THROTTLES: u32 = 22621;
const HAS_TIMERS: u32 = 22000;

/// A setting of the power plan: its group, itself, and the value that never waits.
struct Saving {
    glyph: &'static str,
    title: &'static str,
    note: &'static str,
    group: GUID,
    setting: GUID,
    awake: u32,
}

const SAVINGS: [Saving; 3] = [
    Saving {
        glyph: "\u{E88E}",
        title: "USB never sleeps",
        note: "Mouse, keyboard and headset need not be woken first",
        group: GUID::from_u128(0x2a737441_1930_4402_8d77_b2bebba308a3),
        setting: GUID::from_u128(0x48e6b7a6_50f5_4782_a5d4_53bb8f07e226),
        awake: 0,
    },
    Saving {
        glyph: "\u{E950}",
        title: "Graphics card and drives never sleep",
        note: "Their connection to the processor (PCI Express) stays at full power",
        group: GUID::from_u128(0x501a4d13_42af_4429_9fd1_a8218c268e20),
        setting: GUID::from_u128(0xee12f906_d277_404b_b6da_e5fa1a576df5),
        awake: 0,
    },
    Saving {
        glyph: "\u{E950}",
        title: "Every core stays awake",
        note: "None has to be woken when a game needs it. Uses more power",
        group: GUID_PROCESSOR_SETTINGS_SUBGROUP,
        setting: GUID::from_u128(0x0cc5b647_c1df_4637_891a_dec35c318583),
        awake: 100,
    },
];

pub fn read() -> Vec<Group> {
    let state = reflex::state();
    let build = super::oldparts::build();
    vec![
        Group::new("What counts the most", most(state)),
        Group::new("Pictures", vec![
            Row::lead("\u{E737}", "Fast picture in a window", Page::Gaming, "Fast picture in a window"),
            Row::lead("\u{E950}", "Graphics card plans its own work", Page::Gaming, "Graphics card plans its own work"),
            Row::lead("\u{E916}", "Changing refresh rate in a window", Page::Gaming, "Changing refresh rate in a window"),
            Row::value("\u{E7FC}", "In the game itself", "").note("Turn on NVIDIA Reflex or AMD Anti-Lag, and V-Sync off. That does more than anything on this page"),
        ]),
        Group::new("Mouse and keyboard", hands(build)),
        Group::new("Processor", processor(state, build)),
        Group::new("More", vec![Row::inside("\u{E839}", "Network speed", Page::Speed).note("Delay on the way to the game's server")]),
    ]
}

fn most(state: State) -> Vec<Row> {
    let mut rows: Vec<Row> = display::rates().into_iter().map(|(name, now, most)| {
        // Rates such as 59 and 60 are the same one.
        if most > now + 2 {
            Row::lead("\u{E7BA}", name, Page::Display, "Refresh rate").note(format!("Shows {now} pictures a second, but can do {most}. A new one comes {:.1} ms sooner then", 1000.0 / now as f32 - 1000.0 / most as f32))
        } else {
            Row::value("\u{E7F4}", name, format!("{now} Hz")).note(format!("As fast as it can. A new picture every {:.1} ms", 1000.0 / now.max(1) as f32))
        }
    }).collect();
    rows.push(match state {
        State { busy: Some(what), .. } => Row::value("\u{E962}", "Measuring", "").note(what),
        State { mouse, .. } => {
            let note = match mouse {
                None => "Click, then move it in quick circles for 4 seconds".into(),
                Some(0) => "It did not move".into(),
                Some(rate @ ..1000) => format!("Reports {rate} times a second, every {} ms. Set it to 1000 in the program of its maker", 1000 / rate),
                Some(rate @ 1000) => format!("Reports {rate} times a second. More than that is hard to feel and costs processor time"),
                Some(rate) => format!("Reports {rate} times a second. If a game stutters when you move it, try 1000"),
            };
            Row::button("\u{E962}", "How often the mouse reports", if mouse.is_some() { "Again" } else { "Measure" }, reflex::measure_mouse).note(note)
        }
    });
    rows
}

fn hands(build: u32) -> Vec<Row> {
    let mut rows = vec![Row::lead("\u{E8B0}", "Pointer acceleration", Page::Mouse, "Pointer acceleration").note("Off is best for aiming")];
    if build >= THROTTLES {
        let is_calm = number(USER, MOUSE, SHARED).unwrap_or(USUAL) > USUAL;
        rows.push(Row::switch("\u{E962}", "Fewer mouse reports for programs behind the game", is_calm, |on| {
            if on { set_number(MOUSE, SHARED, LONGEST) } else { forget(MOUSE, SHARED) }
        }).note("50 instead of 125 a second for Discord, overlays and others. For mice with more than 1000. Counts after signing in again"));
    }
    rows.extend(saving(&SAVINGS[0]));
    rows
}

fn processor(state: State, build: u32) -> Vec<Row> {
    let mut rows: Vec<Row> = SAVINGS[1..].iter().filter_map(saving).collect();
    if build >= HAS_TIMERS {
        rows.push(Row::switch("\u{E823}", "One exact timer for every program", admin::number("one timer") == Some(1), |on| admin::set_number("one timer", on as u32))
            .note(format!("As before Windows 11. Only helps games whose own limit of pictures stutters. It runs every {:.1} ms now. Counts after a restart", timer())));
    }
    if state.busy.is_none() {
        let note = match state.pauses {
            None => "Keeps one core busy for 5 seconds and notices whatever interrupts it".into(),
            Some(pauses) => pauses_in_words(pauses),
        };
        rows.push(Row::button("\u{E9D9}", "Look for hiccups", if state.pauses.is_some() { "Again" } else { "Look" }, reflex::measure_pauses).note(note));
    }
    let is_guarded = number(MACHINE, INTEGRITY, "Enabled") == Some(1);
    rows.push(Row::value("\u{EA18}", "Memory integrity", if is_guarded { "On" } else { "Off" }).note(if is_guarded {
        "Keeps harmful drivers out, and costs about one picture in twenty. Some games against cheaters need it"
    } else {
        "Nothing to gain here. On, it would keep harmful drivers out"
    }));
    rows
}

fn pauses_in_words(reflex::Pauses { longest, many }: reflex::Pauses) -> String {
    let longest = longest as f32 / 1000.0;
    match longest {
        ..0.5 => format!("The longest took {longest:.2} ms. All is well"),
        0.5..2.0 => format!("The longest took {longest:.1} ms, {many} in 5 seconds. Nobody feels that"),
        _ => format!("The longest took {longest:.1} ms, {many} in 5 seconds. Look for newer drivers of the network and graphics card if it stays like this"),
    }
}

fn saving(saving: &'static Saving) -> Option<Row> {
    let now = power::value(saving.group, saving.setting)?;
    let row = Row::switch(saving.glyph, saving.title, now == saving.awake, |on| {
        let value = if on { Some(saving.awake) } else { power::usual(saving.group, saving.setting) };
        if let Some(value) = value {
            power::set_value(saving.group, saving.setting, value);
        }
    });
    let costs = if power::battery().is_some() { ". Empties the battery faster" } else { "" };
    Some(row.note(format!("{}{costs}", saving.note)))
}

/// How often Windows looks at its clock right now, in thousandths of a second.
fn timer() -> f32 {
    windows::core::link!("ntdll.dll" "system" fn NtQueryTimerResolution(slowest: *mut u32, fastest: *mut u32, now: *mut u32) -> i32);
    let (mut slowest, mut fastest, mut now) = (0, 0, 0);
    unsafe { NtQueryTimerResolution(&mut slowest, &mut fastest, &mut now) };
    now as f32 / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use reflex::Pauses;

    #[test]
    fn pauses_are_judged_by_the_longest() {
        let word = |longest| pauses_in_words(Pauses { longest, many: 3 });
        assert!(word(120).ends_with("All is well") && word(900).contains("0.9 ms, 3 in 5") && word(6400).contains("newer drivers"));
    }

    #[test]
    fn the_timer_is_between_its_limits() {
        assert!((0.4..=15.7).contains(&timer()), "{}", timer());
    }
}
