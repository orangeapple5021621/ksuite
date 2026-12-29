//! How the page looks: in the suite's colours, as the user's own Spotify (made with Spicetify),
//! or as Spotify made it.

use kit::{rgb, theme, Color};
use std::path::{Path, PathBuf};

pub struct Look {
    pub name: &'static str,
    pub css: String,
    pub back: Color,
    pub ink: Color,
}

impl Look {
    pub fn load(wanted: &str) -> Self {
        // The page has no dark look of its own, but Spotify's is black already.
        let wanted = if wanted != "custom" && theme::is_dark() { "original" } else { wanted };
        let own = || spicetify(&PathBuf::from(std::env::var_os("APPDATA")?).join("spicetify"));
        match (wanted, if wanted == "custom" { own() } else { None }) {
            ("original", _) => {
                let css = "#global-nav-bar { padding-right: 124px !important; app-region: drag; } :root { --window-ink: #fff; }".into();
                Self { name: "original", css, back: rgb(0x000000), ink: rgb(0xFFFFFF) }
            }
            (_, Some(look)) => look,
            _ => {
                let accent = theme::accent().rgb;
                let css = format!(":root {{ --accent: #{accent:06x}; }}\n{}", include_str!("page.css"));
                Self { name: "light", css, back: rgb(0xF5F5F7), ink: rgb(0x1D1D1F) }
            }
        }
    }
}

/// Reads the colours, fonts and borders of the theme that Spicetify uses now.
fn spicetify(folder: &Path) -> Option<Look> {
    let settings = std::fs::read_to_string(folder.join("config-xpui.ini")).ok()?;
    let theme = folder.join("Themes").join(entry(&settings, "Setting", "current_theme")?);
    let colors = std::fs::read_to_string(theme.join("color.ini")).ok()?;
    let style = std::fs::read_to_string(theme.join("user.css")).unwrap_or_default();
    Some(dress(&colors, entry(&settings, "Setting", "color_scheme").unwrap_or_default(), &style))
}

fn dress(colors: &str, scheme: &str, style: &str) -> Look {
    let named = section(colors, scheme).or_else(|| section(colors, colors.split_once('[')?.1.split_once(']')?.0)).unwrap_or_default();
    let paints: Vec<(&str, u32)> = entries(named).filter_map(|(name, value)| Some((name, color(value)?))).collect();
    let paint = |name: &str, other: u32| rgb(paints.iter().find(|known| known.0 == name).map_or(other, |known| known.1));
    let style = without_notes(style);
    let settings: Vec<&str> = root(&style).split(';').map(str::trim).filter(|line| line.starts_with("--")).collect();
    let font = settings.iter().find_map(|line| line.strip_prefix("--font-family:")).unwrap_or_default();
    let imports: String = imports(&style).map(|address| format!("@import url(\"{}\");\n", only(address, font))).collect();
    let paints: String = paints.iter().map(|(name, value)| format!("--spice-{name}: #{value:06x}; ")).collect();
    let css = format!("{imports}:root {{ {paints}{}; }}\n{}", settings.join("; "), include_str!("custom.css"));
    Look { name: "custom", css, back: paint("main", 0x000000), ink: paint("text", 0xFFFFFF) }
}

fn section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("[{name}]"))? + name.len() + 2;
    let rest = &text[start..];
    Some(&rest[..rest.find("\n[").unwrap_or(rest.len())])
}

fn entries(section: &str) -> impl Iterator<Item = (&str, &str)> {
    section.lines().filter_map(|line| line.split_once('=')).map(|(name, value)| (name.trim(), value.trim()))
}

fn entry<'a>(text: &'a str, inside: &str, name: &str) -> Option<&'a str> {
    entries(section(text, inside)?).find(|(known, value)| *known == name && !value.is_empty()).map(|(_, value)| value)
}

fn color(value: &str) -> Option<u32> {
    let digits = value.split([';', ' ']).next()?.trim_start_matches('#');
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

fn without_notes(css: &str) -> String {
    let mut parts = css.split("/*");
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |all, part| all + part.split_once("*/").map_or("", |(_, rest)| rest))
}

/// What stands in the first `:root { … }`.
fn root(css: &str) -> &str {
    let inside = css.split_once(":root").and_then(|(_, rest)| rest.split_once('{')).and_then(|(_, rest)| rest.split_once('}'));
    inside.map_or("", |(inside, _)| inside)
}

fn imports<'a>(css: &'a str) -> impl Iterator<Item = &'a str> {
    let address = |rest: &'a str| rest.trim_start_matches(['"', '\'']).split(['"', '\'', ')']).next();
    css.split("@import url(").skip(1).filter_map(address).filter(|address| address.starts_with("https://"))
}

/// A theme may ask Google for every font it offers; only the one in use is worth loading.
fn only(address: &str, font: &str) -> String {
    let first = font.split(',').next().unwrap_or_default().trim().trim_matches(['"', '\'']).replace(' ', "+");
    let (site, asked) = address.split_once('?').unwrap_or((address, ""));
    let family = asked.split('&').find(|part| part.strip_prefix("family=").is_some_and(|name| name.split(':').next() == Some(&first)));
    family.map_or(address.to_string(), |family| format!("{site}?{family}&display=swap"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLORS: &str = "; notes\n[Other]\nmain = 111111\n\n[Mono chrome]\naccent   = FFFFFF\nmain = 0a0B0c ; page\nodd = ${xrdb:color1}\n\n[Last]\nmain = 222222\n";
    const STYLE: &str = r#"/* @import url("https://no.example/a"); */
@import url("https://fonts.googleapis.com/css2?family=DM+Mono:wght@300;400&family=Roboto+Mono:ital,wght@0,100..700;1,100..700&display=swap");
@import url('https://other.example/asciid');
@import url("http://plain.example/x");
:root { --font-family: "Roboto Mono", monospace; /* --font-family: 'No'; */ --border-style: dashed; color: red; }
:root { --later: 1; }"#;

    #[test]
    fn reads_the_theme_spicetify_uses() {
        let look = dress(COLORS, "Mono chrome", STYLE);
        assert_eq!((look.back.rgb, look.ink.rgb), (0x0A0B0C, 0xFFFFFF));
        let expected = "@import url(\"https://fonts.googleapis.com/css2?family=Roboto+Mono:ital,wght@0,100..700;1,100..700&display=swap\");\n\
            @import url(\"https://other.example/asciid\");\n\
            :root { --spice-accent: #ffffff; --spice-main: #0a0b0c; --font-family: \"Roboto Mono\", monospace; --border-style: dashed; }\n";
        assert!(look.css.starts_with(expected), "{}", &look.css[..expected.len().min(look.css.len())]);
        assert_eq!(dress(COLORS, "gone", "").back.rgb, 0x111111, "an unknown scheme gives the first one");
    }

    #[test]
    fn reads_the_settings_and_survives_without_them() {
        let settings = "[Setting]\r\ncurrent_theme          = text\r\ncolor_scheme =\r\n[Preprocesses]\r\ncolor_scheme = wrong\r\n";
        assert_eq!((entry(settings, "Setting", "current_theme"), entry(settings, "Setting", "color_scheme")), (Some("text"), None));
        assert!(spicetify(Path::new("C:\\nowhere")).is_none());
        assert_eq!(dress("", "", "").back.rgb, 0);
    }

    /// `cargo test -p kmusic this_pc -- --ignored --nocapture`
    #[test]
    #[ignore = "describes this PC"]
    fn this_pc() {
        let look = Look::load("custom");
        println!("{} {:06x} {:06x}\n{}", look.name, look.back.rgb, look.ink.rgb, look.css.split("/* The user's").next().unwrap());
    }
}
