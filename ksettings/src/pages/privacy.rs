//! What apps may use, and what Windows may tell or show.

use kit::registry::{number, set_number, set_text, text, USER};
use crate::rows::{Group, Row};
use super::Page;

const ACCESS: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const ADVERTISING: &str = r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo";
const PRIVACY: &str = r"Software\Microsoft\Windows\CurrentVersion\Privacy";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
/// Tips, suggestions in Settings and "welcome" pages after an update.
const SUGGESTIONS: [&str; 6] = [
    "SoftLandingEnabled", "SubscribedContent-338389Enabled", "SubscribedContent-338393Enabled",
    "SubscribedContent-353694Enabled", "SubscribedContent-353696Enabled", "SubscribedContent-310093Enabled",
];

pub fn read() -> Vec<Group> {
    let lean = Row::inside("\u{EC4A}", "Keep Windows lean", Page::Lean).note("Reports, ads, AI and background extras, each with its own switch");
    let suggests = SUGGESTIONS.iter().any(|name| number(USER, CONTENT, name) == Some(1));
    vec![
        Group::new("What apps may use", vec![
            access("\u{E722}", "Camera", "webcam"),
            access("\u{E720}", "Microphone access", "microphone").note("Off also silences you in calls and games"),
            access("\u{E707}", "Location", "location"),
            access("\u{E77B}", "Your name and picture", "userAccountInformation"),
            access("\u{E716}", "Contacts", "contacts"),
            access("\u{E787}", "Calendar", "appointments"),
            access("\u{E715}", "Email", "email"),
            access("\u{E8BD}", "Messages", "chat"),
            access("\u{E717}", "Calls and their history", "phoneCallHistory"),
            access("\u{E9D9}", "What other apps are doing", "appDiagnostics"),
        ]),
        Group::new("What Windows may do", vec![
            lean,
            Row::switch("\u{E789}", "Advertising ID", number(USER, ADVERTISING, "Enabled") == Some(1), |on| {
                set_number(ADVERTISING, "Enabled", on as u32);
            }).note("Lets apps recognise you for ads"),
            Row::switch("\u{E8D7}", "Personal offers from your data", number(USER, PRIVACY, "TailoredExperiencesWithDiagnosticDataEnabled") == Some(1), |on| {
                set_number(PRIVACY, "TailoredExperiencesWithDiagnosticDataEnabled", on as u32);
            }),
            Row::switch("\u{EA80}", "Tips and suggestions", suggests, |on| {
                SUGGESTIONS.iter().for_each(|name| set_number(CONTENT, name, on as u32));
            }),
        ]),
        Group::new("More", vec![
            Row::inside("\u{EA18}", "Virus protection", Page::Protection),
        ]),
    ]
}

/// Apps and desktop programs are switched together, as nobody tells them apart.
fn access(glyph: &'static str, title: &str, name: &'static str) -> Row {
    let keys = move || [format!(r"{ACCESS}\{name}"), format!(r"{ACCESS}\{name}\NonPackaged")];
    let allowed = keys().iter().all(|key| text(USER, key, "Value").as_deref() != Some("Deny"));
    Row::switch(glyph, title, allowed, move |on| {
        keys().iter().for_each(|key| set_text(key, "Value", if on { "Allow" } else { "Deny" }));
    })
}
