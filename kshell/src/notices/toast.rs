//! Reads what an app wrote for a notification: https://learn.microsoft.com/windows/apps/design/shell/tiles-and-notifications/toast-schema

use crate::host::slate::Line;
use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Tells the app, with the words that it wrote down for this.
    App(String),
    Open(String),
    /// Tells a program that said it with its icon in the background.
    Program(Line),
    /// Just closes the card.
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    None,
    /// One of the sounds of Windows, by its name in the registry.
    Named(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub title: String,
    pub text: String,
    /// The small print, such as the website that a browser speaks for.
    pub source: String,
    pub logo: Option<PathBuf>,
    pub round_logo: bool,
    pub picture: Option<PathBuf>,
    /// How far something is, from 0 to 1, and what is said about it.
    pub progress: Option<(Option<f32>, String)>,
    pub click: Act,
    pub buttons: Vec<(String, Act)>,
    pub sound: Sound,
    /// Stays for 25 seconds, or until somebody does something about it.
    pub is_long: bool,
    pub waits: bool,
}

const USUAL_SOUND: &str = "Notification.Default";
/// More than this no card shows.
const MOST_TEXT: usize = 600;

impl Toast {
    pub fn empty() -> Self {
        Self {
            title: String::new(),
            text: String::new(),
            source: String::new(),
            logo: None,
            round_logo: false,
            picture: None,
            progress: None,
            click: Act::Close,
            buttons: Vec::new(),
            sound: Sound::None,
            is_long: false,
            waits: false,
        }
    }

    /// `data` holds values that the app may change later, and `place` finds the pictures.
    pub fn read(xml: &str, data: &HashMap<String, String>, place: impl Fn(&str) -> Option<PathBuf>) -> Option<Self> {
        let document = Document::parse(xml.trim_start_matches('\u{FEFF}').trim_end_matches('\0')).ok()?;
        let toast = document.root_element();
        let all = |name: &'static str| toast.descendants().filter(move |node| node.has_tag_name(name));
        let fill = |text: &str| filled(text, data);
        let words = |node: &Node| fill(node.text().unwrap_or_default()).trim().replace("\r\n", "\n");

        let visible = all("binding").next()?;
        let is_source = |node: &Node| node.attribute("placement") == Some("attribution");
        let texts: Vec<Node> = visible.descendants().filter(|node| node.has_tag_name("text")).collect();
        let mut lines = texts.iter().filter(|node| !is_source(node)).map(words).filter(|line| !line.is_empty());
        let title = lines.next().unwrap_or_default();
        let text = lines.collect::<Vec<_>>().join("\n").chars().take(MOST_TEXT).collect();

        let mut pictures = (None, None, false);
        for image in visible.descendants().filter(|node| node.has_tag_name("image")) {
            let Some(path) = image.attribute("src").and_then(|source| place(&fill(source))) else { continue };
            // The old templates have a single picture, which stands where the logo stands now.
            let is_old = visible.attribute("template").is_some_and(|name| name.starts_with("ToastImage"));
            if is_old || image.attribute("placement") == Some("appLogoOverride") {
                pictures.0 = Some(path);
                pictures.2 = image.attribute("hint-crop") == Some("circle");
            } else {
                pictures.1.get_or_insert(path);
            }
        }
        let progress = all("progress").next().map(|bar| {
            let part = |name| bar.attribute(name).map(fill).unwrap_or_default();
            let value = part("value").parse::<f32>().ok().map(|value| value.clamp(0.0, 1.0));
            let told = [part("title"), part("valueStringOverride"), part("status")];
            (value, told.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("  \u{B7}  "))
        });

        let act = |node: &Node, words: &str| {
            let words = fill(node.attribute(words).unwrap_or_default());
            match node.attribute("activationType") {
                Some("protocol") => Act::Open(words),
                Some("system") => Act::Close,
                _ => Act::App(words),
            }
        };
        // Buttons that go with something to type or choose make no sense without it.
        let is_plain = |node: &Node| node.attribute("hint-inputId").is_none() && node.attribute("placement") != Some("contextMenu");
        let mut buttons: Vec<(String, Act)> = all("action").filter(is_plain).map(|node| (fill(node.attribute("content").unwrap_or_default()), act(&node, "arguments"))).collect();
        buttons.retain(|(label, _)| !label.trim().is_empty());
        buttons.truncate(3);

        let audio = all("audio").next();
        let sound = match audio.and_then(|audio| audio.attribute("src")) {
            _ if audio.is_some_and(|audio| audio.attribute("silent") == Some("true")) => Sound::None,
            Some(source) => Sound::Named(source.strip_prefix("ms-winsoundevent:").unwrap_or(USUAL_SOUND).into()),
            None => Sound::Named(USUAL_SOUND.into()),
        };
        Some(Self {
            title,
            text,
            source: texts.iter().find(|node| is_source(node)).map(words).unwrap_or_default(),
            logo: pictures.0,
            round_logo: pictures.2,
            picture: pictures.1,
            progress,
            click: act(&toast, "launch"),
            buttons,
            sound,
            is_long: toast.attribute("duration") == Some("long"),
            waits: matches!(toast.attribute("scenario"), Some("reminder" | "alarm" | "incomingCall")),
        })
    }
}

/// Puts the values where the app left `{names}` for them.
fn filled(text: &str, data: &HashMap<String, String>) -> String {
    let mut text = text.to_string();
    if text.contains('{') {
        data.iter().for_each(|(name, value)| text = text.replace(&format!("{{{name}}}"), value));
    }
    text
}

/// The file behind the address of a picture. `app` is the app's id and `home` where a packaged app is installed.
/// Nothing is fetched from the internet or from other PCs: that would tell them when a notification was seen.
pub fn picture(address: &str, app: &str, home: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    let lower = address.to_ascii_lowercase();
    let inside = |from: &str, folder: PathBuf| {
        let rest = plain(address.get(from.len()..)?);
        (!rest.contains("..")).then(|| folder.join(rest.trim_start_matches('\\')))
    };
    let path = if lower.starts_with("ms-appx:///") {
        inside("ms-appx:///", home()?)?
    } else if lower.starts_with("ms-appdata:///") {
        let family = app.split('!').next()?;
        let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages").join(family);
        let (kind, _) = lower["ms-appdata:///".len()..].split_once('/')?;
        let state = [("local", "LocalState"), ("roaming", "RoamingState"), ("temp", "TempState")].iter().find(|(name, _)| *name == kind)?.1;
        inside(&format!("ms-appdata:///{kind}/"), folder.join(state))?
    } else if lower.starts_with("file:///") {
        PathBuf::from(plain(&address["file:///".len()..]))
    } else if lower.contains("://") {
        return None;
    } else {
        PathBuf::from(address)
    };
    let is_local = path.to_string_lossy().as_bytes().get(1) == Some(&b':');
    if is_local && !path.is_file() { scaled(&path) } else { Some(path).filter(|_| is_local) }
}

/// An address as a path: without `%20` and with the slashes of Windows.
fn plain(address: &str) -> String {
    let (mut bytes, mut rest) = (Vec::new(), address.as_bytes());
    while let Some((first, more)) = rest.split_first() {
        let code = (*first == b'%').then(|| u8::from_str_radix(std::str::from_utf8(more.get(..2)?).ok()?, 16).ok()).flatten();
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &more[2..] } else { more };
    }
    String::from_utf8_lossy(&bytes).replace('/', "\\")
}

/// Pictures of packaged apps exist in several sizes, and none of them has the plain name.
fn scaled(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().to_lowercase() + ".";
    let all = std::fs::read_dir(path.parent()?).ok()?.flatten().map(|entry| entry.path());
    all.filter(|other| other.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase().starts_with(&stem))).max_by_key(|other| other.metadata().map_or(0, |about| about.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(xml: &str) -> Toast {
        Toast::read(xml, &HashMap::new(), |address| Some(address.into())).unwrap()
    }

    #[test]
    fn a_message_with_everything() {
        let toast = read(r#"<?xml version="1.0"?><toast launch="chat=5&amp;x" duration="long"><visual><binding template="ToastGeneric">
            <text>Ann &lt;3</text><text>Hello</text><text>there</text><text placement="attribution">via Web</text>
            <image placement="appLogoOverride" hint-crop="circle" src="a.png"/><image src="b.png"/><image placement="hero" src="c.png"/>
            </binding></visual><actions><input id="reply" type="text"/><action content="Send" arguments="s" hint-inputId="reply"/>
            <action content="Like" arguments="like"/><action content="Site" activationType="protocol" arguments="https://example.com"/>
            <action content="Later" activationType="system" arguments="dismiss"/><action content="More" arguments="m"/></actions><audio silent="true"/></toast>"#);
        assert_eq!((toast.title.as_str(), toast.text.as_str(), toast.source.as_str()), ("Ann <3", "Hello\nthere", "via Web"));
        assert_eq!((toast.logo, toast.round_logo, toast.picture), (Some("a.png".into()), true, Some("b.png".into())));
        assert_eq!((toast.click, toast.sound, toast.is_long, toast.waits), (Act::App("chat=5&x".into()), Sound::None, true, false));
        assert_eq!(toast.buttons, [("Like".into(), Act::App("like".into())), ("Site".into(), Act::Open("https://example.com".into())), ("Later".into(), Act::Close)]);
    }

    #[test]
    fn old_and_bare_ones() {
        let toast = read(r#"<toast><visual><binding template="ToastImageAndText02"><image id="1" src="x.png"/><text id="1">One</text><text id="2"/></binding></visual><audio src="ms-winsoundevent:Notification.Mail"/></toast>"#);
        assert_eq!((toast.title.as_str(), toast.text.as_str(), toast.logo), ("One", "", Some("x.png".into())));
        assert_eq!((toast.sound, toast.click), (Sound::Named("Notification.Mail".into()), Act::App(String::new())));
        for broken in ["", "<toast>", "<toast/>", "not xml", "<toast><visual></toast>"] {
            assert!(Toast::read(broken, &HashMap::new(), |_| None).is_none(), "{broken}");
        }
    }

    #[test]
    fn values_that_change_are_filled_in() {
        let data = [("part".to_string(), "0.4".to_string()), ("name".into(), "song.mp3".into())].into();
        let toast = Toast::read(r#"<toast><visual><binding template="ToastGeneric"><text>Get {name}</text><progress value="{part}" status="Copying"/></binding></visual></toast>"#, &data, |_| None).unwrap();
        assert_eq!((toast.title.as_str(), toast.progress), ("Get song.mp3", Some((Some(0.4), "Copying".into()))));
    }

    #[test]
    fn pictures_come_from_this_pc_only() {
        let here = std::env::temp_dir().join(format!("kshell toast {}.png", std::process::id()));
        std::fs::write(&here, "x").unwrap();
        let address = format!("file:///{}", here.to_string_lossy().replace('\\', "/").replace(' ', "%20"));
        assert_eq!(picture(&address, "", || None), Some(here.clone()));
        assert_eq!(picture(&here.to_string_lossy(), "", || None), Some(here.clone()));
        let home = || Some(std::env::temp_dir());
        assert_eq!(picture(&format!("ms-appx:///{}", here.file_name().unwrap().to_string_lossy()), "", home), Some(here.clone()));
        for elsewhere in ["https://example.com/a.png", r"\\server\share\a.png", "file://server/share/a.png", "file:///%5C%5Cserver/a.png", "ms-appx:///../../a.png"] {
            assert_eq!(picture(elsewhere, "a!b", home), None, "{elsewhere}");
        }
        std::fs::remove_file(here).unwrap();
    }
}
