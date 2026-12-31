//! Turns a look into what Spotify's page reads: a style sheet, and a short list for the script.

use crate::look::{is_picture, Look, FILMS};
use crate::weave::OURS;
use kit::{rgb, theme};
use serde_json::json;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Result;
use std::path::{Path, PathBuf};

/// Of a folder with pictures, no more than these take turns.
const MOST: usize = 100;

#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: u32,
    pub page: u32,
    pub card: u32,
    pub ink: u32,
    pub quiet: u32,
}

fn mix(from: u32, to: u32, part: f32) -> u32 {
    rgb(from).towards(rgb(to), part).rgb
}

/// The colours that run into each other behind everything.
pub fn two_colours(look: &Look) -> [u32; 2] {
    let accent = palette(look).accent;
    [("first colour", accent), ("second colour", mix(accent, 0x5050FF, 0.6))].map(|(name, usual)| look.colour(name).unwrap_or(usual))
}

/// How light a colour seems, from 0 to 1.
pub fn light(colour: u32) -> f32 {
    let [r, g, b] = [16, 8, 0].map(|shift| (colour >> shift & 255) as f32 / 255.0);
    0.299 * r + 0.587 * g + 0.114 * b
}

pub fn palette(look: &Look) -> Palette {
    if look.is_original() {
        return Palette { accent: 0x1ED760, page: 0x000000, card: 0x121212, ink: 0xFFFFFF, quiet: 0xB3B3B3 };
    }
    let usual = if look.is_dark() { [0x0E0E10, 0x18181B, 0xF5F5F7, 0xA1A1A8] } else { [0xF5F5F7, 0xFFFFFF, 0x1D1D1F, 0x6E6E76] };
    let own = |name: &str, usual: u32| look.colour(name).unwrap_or(usual);
    Palette { accent: own("accent", theme::accent().rgb), page: own("page", usual[0]), card: own("panels", usual[1]), ink: own("letters", usual[2]), quiet: own("quiet letters", usual[3]) }
}

/// The style sheet.
pub fn css(look: &Look) -> String {
    let mut out = String::new();
    let mut say = |line: std::fmt::Arguments| _ = writeln!(out, "{line}");
    let part = |name: &str| look.number(name) / 100.0;
    if !look.is_original() {
        let p = palette(look);
        // What a panel is made of tells more than the name of the look: its colours may be anybody's own.
        let is_dark = light(p.card) < 0.5;
        let on_accent = if light(p.accent) > 0.72 { 0x000000 } else { 0xFFFFFF };
        let accent = if look.is("accent from the cover") { format!("var(--k-cover, #{:06x})", p.accent) } else { format!("#{:06x}", p.accent) };
        say(format_args!(":root {{ --k-accent: {accent}; --k-on-accent: #{on_accent:06x}; --k-ground: #{:06x}; --k-panel: #{:06x}; --k-page: var(--k-ground); --k-card: var(--k-panel); --k-lift: #{:06x}; --k-press: #{:06x}; --k-ink: #{:06x}; --k-quiet: #{:06x}; --k-line: #{:06x}; --k-under: #{:06x}; --k-shade: {}; }}",
            p.page, p.card, mix(p.card, p.ink, 0.05), mix(p.card, p.ink, 0.11), p.ink, p.quiet, mix(p.card, p.ink, 0.10), p.card, if is_dark { 1.0 } else { 0.35 }));
        say(format_args!("html {{ color-scheme: {} !important; }}", if is_dark { "dark" } else { "light" }));
        out.push_str(include_str!("inside/colours.css"));
        out.push_str(include_str!("inside/suite.css"));
    }
    out.push_str(include_str!("inside/plugins.css"));
    out.push_str(include_str!("inside/brush.css"));
    let mut say = |line: std::fmt::Arguments| _ = writeln!(out, "{line}");
    let p = palette(look);
    for (names, colour) in [("text selected-row", p.ink), ("subtext misc", p.quiet), ("main player", p.card), ("main-elevated highlight card", mix(p.card, p.ink, 0.05)), ("highlight-elevated tab-active button-disabled", mix(p.card, p.ink, 0.11)), ("sidebar", p.page), ("shadow", 0), ("button button-active notification", p.accent)] {
        let [r, g, b] = [16, 8, 0].map(|shift| colour >> shift & 255);
        names.split(' ').for_each(|name| say(format_args!(":root {{ --spice-rgb-{name}: {r},{g},{b}; }}")));
    }
    let behind = look.get("behind");
    say(format_args!(":root {{ --k-round: {}px; --k-gap: {}px; --k-solid: {}%; --k-frost: {}px; --k-blur: {}px; --k-bright: {}; --k-full: {}; --k-lyrics: {}; }}",
        look.number("rounding"), look.number("gap"), if behind == "nothing" { 100.0 } else { look.number("solid") }, look.number("frosted"), look.number("blur"), part("brightness"), part("colourfulness"), part("lyrics")));
    out.push_str(include_str!("inside/shape.css"));

    let mut say = |line: &str| {
        out.push_str(line);
        out.push('\n');
    };
    if behind != "nothing" {
        say(include_str!("inside/behind.css"));
    }
    if behind == "two colours" {
        let [first, second] = two_colours(look);
        say(&format!("#ksuite-back {{ background: linear-gradient({}deg, #{first:06x}, #{second:06x}); }}", look.number("direction")));
    }
    let fit = match look.get("fit") {
        "whole" => "contain",
        "stretch" => "fill",
        _ => "cover",
    };
    say(&format!("#ksuite-back > * {{ object-fit: {fit}; }}"));
    let font = match look.get("font") {
        "" if !look.is_original() => "Segoe UI Variable Text",
        font => font,
    };
    if !font.is_empty() {
        say(&format!(":root, body, body * {{ --encore-body-font-stack: \"{font}\", \"Segoe UI\", sans-serif !important; --encore-title-font-stack: \"{font}\", \"Segoe UI\", sans-serif !important; --encore-variable-font-stack: \"{font}\", \"Segoe UI\", sans-serif !important; }}\nbody, body :is(button, input) {{ font-family: \"{font}\", \"Segoe UI\", sans-serif; }}"));
    }
    if look.number("size") != 100.0 {
        say(&format!("body {{ zoom: {}; }}", part("size")));
    }
    if look.is("thick") {
        say("body, body * { font-weight: 600 !important; }");
    }
    say(match look.get("edges") {
        "none" => "",
        "strong" => ":root { --k-edge: 2px solid color-mix(in srgb, var(--k-ink, #fff) 26%, transparent); }",
        "dashed" => ":root { --k-edge: 1px dashed color-mix(in srgb, var(--k-ink, #fff) 40%, transparent); }",
        _ => ":root { --k-edge: 1px solid color-mix(in srgb, var(--k-ink, #fff) 9%, transparent); }",
    });
    if look.get("player") == "floating" {
        say(include_str!("inside/floating.css"));
    }
    say(match look.get("covers") {
        "square" => ":root { --k-cover-round: 0px; }",
        "round" => ":root { --k-cover-round: 50%; }",
        _ => ":root { --k-cover-round: min(var(--k-round), 14px); }",
    });
    match look.get("motion") {
        "none" => say("*, ::before, ::after { transition-duration: 0s !important; animation-duration: 0s !important; }"),
        "calm" => {}
        _ => say(include_str!("inside/springy.css")),
    }
    if look.is("turning cover") {
        say(include_str!("inside/turning.css"));
    }
    if look.is("soft lyrics") {
        say(include_str!("inside/lyrics.css"));
    }
    if look.is("hide offers") {
        say(include_str!("inside/offers.css"));
    }
    if look.is("hide friends") {
        say("[data-testid=\"friend-activity\"], [data-testid=\"buddy-feed\"], #global-nav-bar button[aria-label*=\"friend\" i] { display: none !important; }");
    }
    if look.is("hide legal links") {
        say("[data-testid=\"left-sidebar-legal-links\"], [data-testid=\"left-sidebar-footer\"], [data-testid=\"footer-div\"], .main-view-container__mh-footer-container { display: none !important; }");
    }
    if look.is("hide podcasts") {
        say("#main-view section:has(a[href^=\"/show/\"], a[href^=\"/episode/\"]):not(:has(a[href^=\"/playlist/\"], a[href^=\"/album/\"], a[href^=\"/artist/\"])), #main-view a[href*=\"podcasts\"], #main-view a[href*=\"audiobooks\"] { display: none !important; }");
    }
    if look.is("hide song films") {
        say("#Desktop_PanelContainer_Id [data-testid*=\"canvas\" i] video { display: none !important; }");
    }
    if let Ok(own) = std::fs::read_to_string(look.get("own styles")) {
        say(&own);
    }
    out
}

/// The pictures that a look wants: one, or all of a folder.
pub fn pictures(look: &Look) -> Vec<PathBuf> {
    let chosen = PathBuf::from(look.get("picture"));
    if look.get("behind") != "my own" || look.get("picture").is_empty() {
        return Vec::new();
    }
    if !chosen.is_dir() {
        return if chosen.is_file() && is_picture(&chosen) { vec![chosen] } else { Vec::new() };
    }
    let mut all: Vec<PathBuf> = std::fs::read_dir(chosen).into_iter().flatten().flatten().map(|file| file.path()).filter(|file| file.is_file() && is_picture(file)).collect();
    all.sort();
    all.truncate(MOST);
    all
}

/// Writes everything into Spotify's folder. Open pages notice by themselves.
pub fn put(look: &Look, ours: &Path) -> Result<()> {
    debug_assert!(ours.ends_with(OURS));
    std::fs::create_dir_all(ours)?;
    let mut back = Vec::new();
    for file in pictures(look) {
        let mut sum = DefaultHasher::new();
        let about = file.metadata()?;
        (&file, about.len(), about.modified().ok()).hash(&mut sum);
        let kind = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let name = format!("back-{:016x}.{kind}", sum.finish());
        let place = ours.join(&name);
        // Another name for the same file takes no room. Across drives only a copy is possible.
        if !place.exists() && std::fs::hard_link(&file, &place).is_err() {
            std::fs::copy(&file, &place)?;
        }
        back.push((name, FILMS.contains(&kind.as_str())));
    }
    for old in std::fs::read_dir(ours)?.flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.starts_with("back-") && !back.iter().any(|(known, _)| *known == name) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let css = css(look);
    std::fs::write(ours.join("look.css"), &css)?;
    let mut list = json!({
        "behind": look.get("behind"),
        "back": back.iter().map(|(name, is_film)| json!({ "name": name, "film": is_film })).collect::<Vec<_>>(),
        "every": look.number("next picture"),
        "tile": look.get("fit") == "tile",
        "speed": look.number("speed") / 100.0,
        "drift": look.is("drift"),
        "rest": look.is("rest in the background"),
        "cover": look.is("accent from the cover"),
        "turns": look.is("turning cover"),
        "dark": look.is_dark(),
        "door": kit::door::Door::made().map(|door| door.address()),
    });
    let mut sum = DefaultHasher::new();
    (css, list.to_string()).hash(&mut sum);
    list["mark"] = format!("{:016x}", sum.finish()).into();
    std::fs::write(ours.join("look.new"), list.to_string())?;
    std::fs::rename(ours.join("look.new"), ours.join("look.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::READY;

    #[test]
    fn every_look_makes_whole_styles() {
        for (name, changes) in READY {
            let css = css(&Look::of(changes));
            assert_eq!(css.matches('{').count(), css.matches('}').count(), "{name}");
            assert_eq!(css.contains("--k-ground:"), name != "Spotify");
        }
        let glass = css(&Look::of(READY[2].1));
        assert!(glass.contains("--k-solid: 35%") && glass.contains("var(--k-cover, #") && css(&Look::of(&[("solid", "20")])).contains("--k-solid: 100%"), "without a background there is nothing to see through to");
    }

    #[test]
    fn pictures_are_put_in_place_and_cleared_away() {
        let base = std::env::temp_dir().join(format!("kmusic pictures {}", std::process::id()));
        let (own, ours) = (base.join("own"), base.join(OURS));
        std::fs::create_dir_all(&own).unwrap();
        for name in ["b.MP4", "a.gif", "text.txt"] {
            std::fs::write(own.join(name), name).unwrap();
        }
        let look = |picture: &Path| Look::of(&[("behind", "my own"), ("picture", &picture.to_string_lossy())]);
        let backs = || std::fs::read_dir(&ours).unwrap().flatten().filter(|file| file.file_name().to_string_lossy().starts_with("back-")).count();
        put(&look(&own), &ours).unwrap();
        let list = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(ours.join("look.json")).unwrap()).unwrap();
        let first = list();
        assert_eq!((backs(), &first["back"][0]["film"], &first["back"][1]["film"]), (2, &json!(false), &json!(true)));
        put(&look(&own), &ours).unwrap();
        assert_eq!(list()["mark"], first["mark"]);
        put(&look(&own.join("a.gif")), &ours).unwrap();
        assert!(backs() == 1 && list()["mark"] != first["mark"]);
        put(&Look::default(), &ours).unwrap();
        assert!(backs() == 0 && own.join("a.gif").exists(), "the user's own file stays");
        std::fs::remove_dir_all(base).unwrap();
    }
}
