//! How Tangerine is set when it is new. Everything stays changeable in its settings, and what somebody has
//! changed there is not touched again.

use crate::home_folder;
use crate::text::*;
use cef::*;

enum To {
    Yes,
    No,
    Number(i32),
    Text(&'static str),
}
use To::*;

/// Goes up when something is added below, so that it reaches those who have Tangerine already.
const EDITION: u32 = 2;
const ORANGE: u32 = 0xFFFF_7A1A;

const PROFILE: [(&str, To); 25] = [
    // Cookies of others only serve to follow people from site to site.
    ("profile.cookie_controls_mode", Number(1)),
    ("enable_do_not_track", Yes),
    ("https_first_balanced_mode_enabled", Yes),
    // Calls would otherwise tell the address behind a VPN.
    ("webrtc.ip_handling_policy", Text("default_public_interface_only")),
    // What is typed stays here until it is sent off.
    ("search.suggest_enabled", No),
    ("spellcheck.use_spelling_service", No),
    ("alternate_error_pages.enabled", No),
    ("url_keyed_anonymized_data_collection.enabled", No),
    // Google's list of bad sites needs Google. The shield brings its own.
    ("safebrowsing.enabled", No),
    ("privacy_sandbox.m1.topics_enabled", No),
    ("privacy_sandbox.m1.fledge_enabled", No),
    ("privacy_sandbox.m1.ad_measurement_enabled", No),
    ("signin.allowed", No),
    ("signin.allowed_on_next_startup", No),
    ("translate.enabled", No),
    ("media_router.enable_media_router", No),
    ("compose.proactive_nudge_enabled", No),
    ("side_panel.google_search_side_panel_enabled", No),
    ("policy.lens_region_search_enabled", No),
    ("bookmark_bar.show_apps_shortcut", No),
    // For these three, 1 means off.
    ("browser.gemini_settings", Number(1)),
    ("lens.policy.lens_overlay_settings", Number(1)),
    ("omnibox.ai_mode_settings", Number(1)),
    ("payments.can_make_payment_enabled", No),
    ("ntp.custom_links_visible", No),
];

/// What came with the second edition. Sites learn from these what kind of PC somebody has and when they are away.
const PROFILE_2: [(&str, To); 3] = [
    ("profile.default_content_setting_values.sensors", Number(2)),
    ("profile.default_content_setting_values.idle_detection", Number(2)),
    ("profile.default_content_setting_values.font_access", Number(2)),
];

const PROGRAM: [(&str, To); 4] = [
    ("user_experience_metrics.reporting_enabled", No),
    ("browser.promotions_enabled", No),
    ("browser.default_browser_setting_enabled", No),
    // Tabs that nobody looks at for a long time give their memory back.
    ("performance_tuning.high_efficiency_mode.state", Number(2)),
];

/// Tabs that nobody looked at for two hours give their memory back, instead of after four.
const PROGRAM_2: [(&str, To); 1] = [("performance_tuning.high_efficiency_mode.aggressiveness", Number(2))];

/// Only once, with everything else of a profile that comes from another browser left alone.
pub fn make(profile: &RequestContext) {
    let done = home_folder().join("User Data").join("Tangerine edition");
    put(profile, "newtab_page_location_override", &Text(crate::home::ADDRESS));
    let had: u32 = std::fs::read_to_string(&done).ok().and_then(|edition| edition.trim().parse().ok()).unwrap_or(0);
    if had < 1 {
        PROFILE.iter().for_each(|(name, to)| put(profile, name, to));
        if let Some(program) = preference_manager_get_global() {
            PROGRAM.iter().for_each(|(name, to)| put(&program, name, to));
        }
        profile.set_chrome_color_scheme(ColorVariant::TONAL_SPOT, ORANGE);
    }
    if had < 2 {
        PROFILE_2.iter().for_each(|(name, to)| put(profile, name, to));
        if let Some(program) = preference_manager_get_global() {
            PROGRAM_2.iter().for_each(|(name, to)| put(&program, name, to));
        }
    }
    if had >= EDITION {
        return;
    }
    let _ = std::fs::write(done, EDITION.to_string());
}

fn put(at: &impl ImplPreferenceManager, name: &str, to: &To) {
    let (Some(mut value), key) = (value_create(), string(name)) else { return };
    match to {
        Yes => value.set_bool(1),
        No => value.set_bool(0),
        Number(number) => value.set_int(*number),
        Text(text) => value.set_string(Some(&string(text))),
    };
    // The engine does nothing without a place for its complaints.
    let mut wrong = string(" ");
    let taken = at.set_preference(Some(&key), Some(&mut value), Some(&mut wrong)) == 1;
    if !taken && std::env::var_os("TANGERINE_HOME").is_some() {
        use std::io::Write;
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(home_folder().join("refused.txt")).and_then(|mut file| writeln!(file, "{name}: {wrong} can {} has {}", at.can_set_preference(Some(&key)), at.has_preference(Some(&key))));
    }
}
