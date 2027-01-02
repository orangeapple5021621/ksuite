//! Which speakers and microphone are in use, and how loud they and the programs are.

use super::{beyond, heed};
use crate::rows::{percent, Group, Row};
use kit::mixer::{Loud, Mixer, Playing, Side};
use windows::core::Result;

pub fn read() -> Vec<Group> {
    let Ok(mut mixer) = Mixer::open() else {
        return vec![Group::new("", vec![Row::value("\u{E74F}", "No sound server runs here", "").note("Programs play through PipeWire or PulseAudio, and neither of them answers")])];
    };
    let more = ["pavucontrol-qt", "pavucontrol", "systemsettings kcm_pulseaudio", "cinnamon-settings sound", "gnome-control-center sound", "mate-volume-control"];
    vec![
        Group::new("What you hear", side(&mut mixer, Side::Speakers, "\u{E767}", ["Speakers", "Volume", "Muted"])),
        Group::new("What you say", side(&mut mixer, Side::Microphones, "\u{E720}", ["Microphone", "Microphone volume", "Microphone off"])),
        Group::new("Programs that make sound", programs(&mut mixer).unwrap_or_default()),
        Group::new("More", beyond("\u{E9E9}", "Everything about each device", &more).into_iter().collect()),
    ]
}

fn side(mixer: &mut Mixer, side: Side, glyph: &'static str, [device, volume, muted]: [&str; 3]) -> Vec<Row> {
    let all = mixer.devices(side).unwrap_or_default();
    let Some(chosen) = all.iter().position(|one| one.in_use) else { return Vec::new() };
    let loud = all[chosen].loud.clone();
    let (ids, names): (Vec<String>, Vec<String>) = all.into_iter().map(|one| (one.id, one.name)).unzip();
    let set = move |how: &dyn Fn(Loud) -> Loud| {
        heed(Mixer::open().and_then(|mut mixer| {
            let now = mixer.loud(side)?;
            mixer.set_loud(side, &how(now))
        }));
    };
    vec![
        Row::pick(glyph, device, names, chosen, move |i| _ = heed(Mixer::open().and_then(|mut mixer| mixer.choose(side, &ids[i])))),
        Row::level("\u{E995}", volume, loud.level(), percent, move |at| set(&|now| now.at(at))),
        Row::switch("\u{E74F}", muted, loud.is_muted, move |on| set(&|now| now.muted(on))),
    ]
}

/// One row for each program, however many sounds it plays at once.
fn programs(mixer: &mut Mixer) -> Result<Vec<Row>> {
    let mut found: Vec<Vec<Playing>> = Vec::new();
    for one in mixer.playing()? {
        match found.iter_mut().find(|all| all[0].name == one.name) {
            Some(all) => all.push(one),
            None => found.push(vec![one]),
        }
    }
    found.sort_by_key(|all| all[0].name.to_lowercase());
    Ok(found.into_iter().map(|all| {
        let (name, level, program) = (all[0].name.clone(), all[0].loud.level(), all[0].program.clone());
        let app = kit::apps::of_program(&program);
        let row = Row::level("\u{E767}", app.as_ref().map_or(name, |app| app.name.clone()), level, percent, move |at| {
            heed(Mixer::open().and_then(|mut mixer| all.iter().try_for_each(|one| mixer.set_playing(one, &one.loud.at(at)))));
        });
        match app {
            Some(app) => row.icon(app.picture()),
            None => row,
        }
    }).collect())
}
