//! Talking to the PC and having it read aloud, instead of the Control Panel's "Speech Recognition".

use super::complain;
use crate::pages::Page;
use crate::rows::{Group, Row};
use kit::registry::{forget, number, set_number, set_text, string, subkeys, MACHINE, USER};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Media::Speech::{ISpObjectToken, ISpVoice, SpObjectToken, SpVoice, SPF_DEFAULT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const VOICES: &str = r"SOFTWARE\Microsoft\Speech\Voices\Tokens";
const OWN: &str = r"Software\Microsoft\Speech\Voices";
const CHOSEN: &str = "DefaultTokenId";
const PACE: &str = "DefaultTTSRate";
const ONLINE: &str = r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTS: &str = "Speech Recognition";
/// Windows counts from slow to fast like this.
const RANGE: f32 = 10.0;

pub fn read() -> Vec<Group> {
    vec![Group::new("It reads to you", reading()), Group::new("You talk to it", talking())]
}

fn voices() -> Vec<(String, String)> {
    subkeys(MACHINE, VOICES).into_iter().map(|id| {
        let name = string(MACHINE, &format!(r"{VOICES}\{id}"), "").unwrap_or_else(|| id.clone());
        (format!(r"HKEY_LOCAL_MACHINE\{VOICES}\{id}"), name)
    }).collect()
}

fn reading() -> Vec<Row> {
    let voices = voices();
    if voices.is_empty() {
        return vec![Row::value("\u{E767}", "There is no voice on this PC", "").note("Voices come with a language, under Time & language")];
    }
    let now = string(USER, OWN, CHOSEN).unwrap_or_default();
    let chosen = voices.iter().position(|(id, _)| id.eq_ignore_ascii_case(&now)).unwrap_or(0);
    let (ids, names): (Vec<String>, Vec<String>) = voices.into_iter().unzip();
    let used = ids[chosen].clone();
    let pace = number(USER, OWN, PACE).map_or(0, |pace| pace as i32).clamp(-10, 10);
    vec![
        Row::pick("\u{E77B}", "Voice", names, chosen, move |i| set_text(OWN, CHOSEN, &ids[i])),
        Row::level("\u{EC4A}", "How fast it speaks", (pace as f32 + RANGE) / (RANGE * 2.0), shown, |at| set_number(OWN, PACE, pace_at(at) as u32)),
        Row::button("\u{E768}", "How it sounds", "Play", move || if speak(&used, pace).is_err() {
            complain("There is no sound, or the voice is damaged");
        }),
        Row::lead("\u{E776}", "Read the whole screen aloud", Page::Access, "Narrator"),
    ]
}

fn pace_at(at: f32) -> i32 {
    (at * RANGE * 2.0 - RANGE).round() as i32
}

fn shown(at: f32) -> String {
    match pace_at(at) {
        0 => "Usual".into(),
        pace => format!("{pace:+}"),
    }
}

fn speak(id: &str, pace: i32) -> Result<()> {
    unsafe {
        let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        let token: ISpObjectToken = CoCreateInstance(&SpObjectToken, None, CLSCTX_ALL)?;
        token.SetId(PCWSTR::null(), &HSTRING::from(id), false)?;
        voice.SetVoice(&token)?;
        voice.SetRate(pace)?;
        voice.Speak(w!("This is how I read to you."), SPF_DEFAULT.0 as u32, None)
    }
}

fn windows(path: &str) -> Option<String> {
    let file = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join(path);
    file.exists().then(|| file.to_string_lossy().into_owned())
}

fn talking() -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(shell) = kit::sibling("kshell.exe") {
        rows.push(Row::program("\u{E720}", "Write with your voice", shell, "--dictate").note("Also with Win + H. It writes what you say where the text goes on, and works on this PC alone"));
    }
    if let Some(access) = windows(r"System32\VoiceAccess.exe") {
        rows.push(Row::program("\u{E720}", "Use the PC with your voice", access, "").note("Voice access: open, click and write by talking. It hears you without the internet"));
    }
    if let Some(older) = windows(r"Speech\Common\sapisvr.exe") {
        let line = format!("\"{older}\" -SpeechUX -Startup");
        rows.push(Row::program("\u{E720}", "The older speech recognition", older, "-SpeechUX").note("For languages that voice access does not know. Windows shows what to say"));
        rows.push(Row::switch("\u{E768}", "Start the older one with Windows", string(USER, RUN, STARTS).is_some(), move |on| {
            if on { set_text(RUN, STARTS, &line) } else { forget(RUN, STARTS) }
        }));
    }
    rows.push(Row::switch("\u{E774}", "Send what you say to Microsoft", number(USER, ONLINE, "HasAccepted") == Some(1), |on| set_number(ONLINE, "HasAccepted", on as u32))
        .note("Some apps ask for it. Writing by voice, voice access and the older one work without"));
    rows.push(Row::lead("\u{E720}", "Which microphone hears you", Page::Sound, "Microphone"));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_is_the_usual_pace() {
        assert_eq!((pace_at(0.0), pace_at(0.5), pace_at(1.0)), (-10, 0, 10));
        assert_eq!((shown(0.5), shown(0.75), shown(0.25)), ("Usual".into(), "+5".into(), "-5".into()));
    }

    #[test]
    fn every_voice_has_a_name() {
        assert!(voices().iter().all(|(id, name)| id.contains("Tokens") && !name.is_empty()));
    }
}
