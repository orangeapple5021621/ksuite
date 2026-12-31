//! Which speakers and microphone Windows uses, and how loud they and the programs are.

use crate::audio;
use crate::pages::tools::sounds::Shared;
use crate::pages::Page;
use crate::rows::{percent, Group, Row};
use kit::program::{description, path_of};
use kit::registry::{number, set_number, USER};
use windows::core::*;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

const AUDIO: &str = r"Software\Microsoft\Multimedia\Audio";
const CALLS: [&str; 4] = ["Silent", "Much quieter", "A bit quieter", "As loud as before"];

pub fn read() -> Vec<Group> {
    vec![
        Group::new("What you hear", side(eRender, "\u{E7F5}", "Speakers", "Volume")),
        Group::new("What you say", side(eCapture, "\u{E720}", "Microphone", "Microphone volume").into_iter().chain(crate::setup::soundboard()).collect()),
        Group::new("Programs that make sound", programs().unwrap_or_default()),
        Group::new("More", vec![
            Row::pick("\u{E717}", "During a call, other sounds are", CALLS.map(String::from).to_vec(), number(USER, AUDIO, "UserDuckingPreference").unwrap_or(1).min(3) as usize, |i| {
                set_number(AUDIO, "UserDuckingPreference", i as u32);
            }),
            Row::inside("\u{E9E9}", "Everything about each device", Page::Sounds).note("Quality, effects, hearing a microphone, and the sounds of Windows"),
        ]),
    ]
}

/// How loud the speakers are, and whether they are muted.
pub fn at_hand() -> Vec<Row> {
    side(eRender, "\u{E7F5}", "Speakers", "Volume")
}

/// One row for each program, however many sounds it plays at once.
fn programs() -> Result<Vec<Row>> {
    let mut found: Vec<(String, f32)> = Vec::new();
    each_program(|path, volume| {
        if !found.iter().any(|(known, _)| *known == path) {
            found.push((path, unsafe { volume.GetMasterVolume() }.unwrap_or(1.0)));
        }
    })?;
    let mut rows: Vec<Row> = found.into_iter().map(|(path, level)| {
        let name = match path.as_str() {
            "" => "Windows sounds".into(),
            path => description(path).unwrap_or_else(|| std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        };
        let key = path.clone();
        let row = Row::level("\u{E767}", name, level, percent, move |at| {
            let _ = each_program(|path, volume| if path == key {
                let _ = unsafe { volume.SetMasterVolume(at, std::ptr::null()) };
            });
        });
        if path.is_empty() { row } else { row.icon(path) }
    }).collect();
    rows.sort_by_key(|row| row.title.to_lowercase());
    Ok(rows)
}

/// Calls `with` for every sound of a program that is open. Windows' own sounds have no path.
fn each_program(mut with: impl FnMut(String, &ISimpleAudioVolume)) -> Result<()> {
    unsafe {
        let device = audio::enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let sounds = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
        for i in 0..sounds.GetCount()? {
            let sound: IAudioSessionControl2 = sounds.GetSession(i)?.cast()?;
            let path = if sound.IsSystemSoundsSession() == S_OK { String::new() } else { path_of(sound.GetProcessId().unwrap_or(0)) };
            if sound.GetState()? != AudioSessionStateExpired && (sound.IsSystemSoundsSession() == S_OK || !path.is_empty()) {
                with(path, &sound.cast()?);
            }
        }
        Ok(())
    }
}

fn side(flow: EDataFlow, glyph: &'static str, device: &str, volume: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let found = audio::ready(flow).unwrap_or_default();
    let (ids, names): (Vec<String>, Vec<String>) = found.into_iter().unzip();
    let chosen = audio::default_id(flow, eConsole).ok().and_then(|now| ids.iter().position(|id| *id == now));
    if let Some(chosen) = chosen {
        rows.push(Row::pick(glyph, device, names, chosen, move |i| {
            let _ = audio::make_default(&ids[i], &[eConsole, eMultimedia, eCommunications]);
        }));
    }
    if let Ok((level, muted)) = control(flow).and_then(|c| unsafe { Ok((c.GetMasterVolumeLevelScalar()?, c.GetMute()?.as_bool())) }) {
        rows.push(Row::level("\u{E995}", volume, level, percent, move |at| {
            if let Ok(control) = control(flow) {
                let _ = unsafe { control.SetMasterVolumeLevelScalar(at, std::ptr::null()) };
            }
        }));
        rows.push(Row::switch("\u{E74F}", "Muted", muted, move |on| {
            if let Ok(control) = control(flow) {
                let _ = unsafe { control.SetMute(on, std::ptr::null()) };
            }
        }));
    }
    rows
}

fn control(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe { audio::enumerator()?.GetDefaultAudioEndpoint(flow, eConsole)?.Activate(CLSCTX_ALL, None) }
}

/// More to the left or to the right. The louder side stays as it is.
pub fn balance(volume: &IAudioEndpointVolume, own: Shared<IAudioEndpointVolume>) -> Option<Row> {
    let (left, right) = unsafe { (volume.GetChannelCount().ok()? == 2).then_some(())?; (volume.GetChannelVolumeLevelScalar(0).ok()?, volume.GetChannelVolumeLevelScalar(1).ok()?) };
    let shown = |at: f32| match ((at - 0.5) * 200.0).round() as i32 {
        0 => "Even".into(),
        side if side < 0 => format!("{}% left", -side),
        side => format!("{side}% right"),
    };
    Some(Row::level("", "Balance", side_of(left, right), shown, move |at| unsafe {
        let volume = own.get();
        let loudest = volume.GetMasterVolumeLevelScalar().unwrap_or(1.0);
        for (channel, level) in sides(at).into_iter().enumerate() {
            let _ = volume.SetChannelVolumeLevelScalar(channel as u32, level * loudest, std::ptr::null());
        }
    }))
}

/// Where the balance is, from 0 for left to 1 for right.
fn side_of(left: f32, right: f32) -> f32 {
    match left.max(right) {
        0.0 => 0.5,
        loudest => 0.5 + (right - left) / loudest / 2.0,
    }
}

fn sides(at: f32) -> [f32; 2] {
    // The middle is easy to miss with a slider.
    let at = if (at - 0.5).abs() < 0.02 { 0.5 } else { at };
    [(2.0 * (1.0 - at)).min(1.0), (2.0 * at).min(1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_balance_only_takes_from_one_side() {
        assert_eq!((sides(0.5), sides(0.51), sides(0.0), sides(1.0)), ([1.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]));
        assert_eq!((side_of(0.4, 0.4), side_of(0.0, 0.0), side_of(0.8, 0.0)), (0.5, 0.5, 0.0));
        let [left, right] = sides(0.75);
        assert!((side_of(left * 0.6, right * 0.6) - 0.75).abs() < 0.001);
    }
}
