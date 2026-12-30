//! Plugins: the small programs that people write for Spicetify. Spicetify's own program works them into a copy of
//! Spotify's pages, away from Spotify itself, and the look goes over that copy as it does over Spotify's own.

use crate::{spa, spotify};
use std::collections::BTreeSet;
use std::io::{Error, Read, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

/// The versions that were tried together with ours, and what their files have to add up to.
const TOOL: (&str, &str) = ("https://github.com/spicetify/cli/releases/download/v2.46.7/spicetify-2.46.7-windows-x64.zip", "c5a723d31eae529ba13f6922a7a027124238c7f3da7edd182a73eab03c447e9e");
const MARKET: (&str, &str) = ("https://github.com/spicetify/marketplace/releases/download/v1.0.12/marketplace.zip", "43c8ccff189636cf2a8e8b5ca77e87487d22599ff8dc53b692170f92cbbb4e16");
const VERSIONS: &str = "2.46.7 1.0.12";
const TOO_LONG: Duration = Duration::from_secs(180);

/// Names and words for the ones that come along, in place of what their files say.
const KNOWN: [(&str, &str, &str); 14] = [
    ("marketplace", "Marketplace", "Everything people have shared, to add from inside Spotify"),
    ("lyrics-plus", "Lyrics", "Words from several places that move along with the song"),
    ("new-releases", "New releases", "What the artists you follow have just brought out"),
    ("reddit", "Reddit", "Songs that people post there"),
    ("autoSkipExplicit.js", "Skip explicit songs", "Turn it on in Spotify's menu behind your picture"),
    ("autoSkipVideo.js", "Skip videos", "Goes on to the next song when a video comes"),
    ("bookmark.js", "Bookmarks", "Keeps pages, songs and moments in them for later"),
    ("fullAppDisplay.js", "Full screen cover", "The song's cover over the whole window"),
    ("keyboardShortcut.js", "More keys", "Go through Spotify without the mouse"),
    ("loopyLoop.js", "Loop a part", "Right-click the time line to repeat a piece of a song"),
    ("popupLyrics.js", "Lyrics window", "The words in a small window of their own"),
    ("shuffle+.js", "True shuffle", "Shuffles without favourites"),
    ("trashbin.js", "Bin", "Songs and artists you throw in there never play again"),
    ("webnowplaying.js", "Now playing", "Tells Rainmeter which song plays"),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Plugin {
    /// A script's file or an app's folder.
    pub name: String,
    pub title: String,
    pub about: String,
    pub is_on: bool,
    place: PathBuf,
}

impl Plugin {
    fn is_app(&self) -> bool {
        !self.name.ends_with(".js")
    }
}

pub struct Plugins {
    /// Where all of it lies.
    home: PathBuf,
    /// The folder that belongs to a Spicetify of the user's own.
    theirs: PathBuf,
}

fn trouble(what: &str) -> Error {
    Error::other(what)
}

impl Plugins {
    pub fn here() -> Self {
        Self { home: kit::settings::folder().join("music").join("plugins"), theirs: spotify::spicetify() }
    }

    fn tool(&self) -> PathBuf {
        self.home.join("program")
    }

    fn own(&self) -> PathBuf {
        self.home.join("own")
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.home.join(name)).unwrap_or_default()
    }

    /// Whether they were asked for.
    pub fn are_wanted(&self) -> bool {
        self.home.join("versions.txt").exists()
    }

    fn off(&self) -> BTreeSet<String> {
        self.text("off.txt").lines().map(String::from).collect()
    }

    pub fn turn(&self, name: &str, on: bool) -> Result<()> {
        let mut off = self.off();
        if on { off.remove(name) } else { off.insert(name.into()) };
        std::fs::write(self.home.join("off.txt"), off.into_iter().collect::<Vec<_>>().join("\n"))
    }

    /// All there are: the user's own first, then the ones of their Spicetify, then the ones that come along.
    pub fn list(&self) -> Vec<Plugin> {
        let (mut all, off) = (Vec::<Plugin>::new(), self.off());
        if !self.are_wanted() {
            return all;
        }
        for home in [self.own(), self.theirs.clone(), self.tool()] {
            for place in ["CustomApps", "Extensions"].iter().flat_map(|kind| std::fs::read_dir(home.join(kind)).into_iter().flatten().flatten()).map(|file| file.path()) {
                let name = place.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let is_fine = if place.is_dir() { place.join("manifest.json").exists() && place.join("index.js").exists() } else { name.ends_with(".js") };
                // These signs part the names in the list that Spicetify reads.
                if !is_fine || name.contains(['|', '\n']) || all.iter().any(|known| known.name == name) {
                    continue;
                }
                let (title, about) = told(&place, &name);
                all.push(Plugin { is_on: !off.contains(&name), title, about, place, name });
            }
        }
        all.sort_by_key(|plugin| (!plugin.is_app(), plugin.name != "marketplace", plugin.title.to_lowercase()));
        all
    }

    /// Adds a script or an app's folder of the user's own.
    pub fn add(&self, from: &Path) -> Result<()> {
        let kind = if from.is_dir() { "CustomApps" } else { "Extensions" };
        let to = self.own().join(kind).join(from.file_name().ok_or(trouble("This can't be added"))?);
        copy(from, &to)
    }

    pub fn folder(&self) -> PathBuf {
        self.own().join("Extensions")
    }

    /// Fetches Spicetify and its marketplace, if they aren't there in the version that belongs to ours.
    pub fn fetch(&self) -> Result<()> {
        if self.text("versions.txt") == VERSIONS {
            return Ok(());
        }
        let (tool, market) = (self.tool(), self.own().join("CustomApps").join("marketplace"));
        for ((address, sum), to, top) in [(TOOL, &tool, ""), (MARKET, &market, "marketplace-dist/")] {
            let file = download(address, sum)?;
            let _ = std::fs::remove_dir_all(to);
            for entry in spa::read(&file)? {
                let place = to.join(entry.name.strip_prefix(top).unwrap_or(&entry.name));
                std::fs::create_dir_all(place.parent().unwrap_or(to))?;
                std::fs::write(place, entry.content)?;
            }
        }
        std::fs::create_dir_all(self.folder())?;
        std::fs::write(self.home.join("versions.txt"), VERSIONS)
    }

    /// What the pages depend on. Pages with another key are old ones; no plugins have an empty key.
    pub fn key(&self, version: &str) -> String {
        let on: Vec<_> = self.list().into_iter().filter(|plugin| plugin.is_on).collect();
        if on.is_empty() {
            return String::new();
        }
        let when = |plugin: &Plugin| {
            let main = if plugin.is_app() { plugin.place.join("index.js") } else { plugin.place.clone() };
            main.metadata().and_then(|about| about.modified()).map_or(0, |time| time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
        };
        let names: Vec<String> = on.iter().map(|plugin| format!("{} {}", plugin.name, when(plugin))).collect();
        format!("{version} {VERSIONS}\n{}", names.join("\n"))
    }

    /// Spotify's pages with the plugins in them, made from its package if they aren't there yet.
    pub fn pages(&self, version: &str, package: &[u8]) -> Result<Option<PathBuf>> {
        let (key, pages) = (self.key(version), self.home.join("pages"));
        if key.is_empty() {
            let _ = std::fs::remove_dir_all(pages);
            return Ok(None);
        }
        if self.text("pages.txt") == key && pages.join("index.html").exists() {
            return Ok(Some(pages));
        }
        self.fetch()?;
        let work = self.home.join("work");
        let _ = std::fs::remove_dir_all(&work);
        let made = self.work_in(&work, version, package).and_then(|made| {
            let _ = std::fs::remove_dir_all(&pages);
            std::fs::rename(made, &pages)?;
            std::fs::write(self.home.join("pages.txt"), key)
        });
        let _ = std::fs::remove_dir_all(work);
        made.map(|()| Some(pages))
    }

    /// Gives Spicetify a folder that looks like Spotify's, and lets it do its work there.
    fn work_in(&self, work: &Path, version: &str, package: &[u8]) -> Result<PathBuf> {
        let (fake, config) = (work.join("Spotify"), work.join("config"));
        for folder in [fake.join("Apps"), config.join("Extensions"), config.join("CustomApps")] {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(fake.join("Apps").join("xpui.spa"), package)?;
        std::fs::write(fake.join("Spotify.exe"), "")?;
        std::fs::write(fake.join("prefs"), format!("app.last-launched-version=\"{version}.g0\"\n"))?;
        // Newer pages keep most of their scripts in there.
        const SCRIPTS: &str = "v8_context_snapshot.bin";
        let scripts = spotify::program().with_file_name(SCRIPTS);
        if scripts.exists() {
            std::fs::copy(scripts, fake.join(SCRIPTS))?;
        }
        let (mut scripts, mut apps) = (Vec::new(), Vec::new());
        for plugin in self.list().into_iter().filter(|plugin| plugin.is_on) {
            let (kind, names) = if plugin.is_app() { ("CustomApps", &mut apps) } else { ("Extensions", &mut scripts) };
            copy(&plugin.place, &config.join(kind).join(&plugin.name))?;
            names.push(plugin.name);
        }
        std::fs::write(config.join("config-xpui.ini"), settings(&fake, &scripts, &apps))?;

        // Everything it needs is there, so it gets no way out.
        const NOWHERE: &str = "http://127.0.0.1:9";
        let mut run = Command::new(self.tool().join("spicetify.exe"))
            .args(["-n", "-q", "backup", "apply"])
            .envs([("APPDATA", work), ("LOCALAPPDATA", work), ("SPICETIFY_CONFIG", &config)])
            .envs([("HTTP_PROXY", NOWHERE), ("HTTPS_PROXY", NOWHERE)])
            .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
            .spawn()?;
        let began = Instant::now();
        let ended = loop {
            match run.try_wait()? {
                Some(ended) => break ended,
                None if began.elapsed() > TOO_LONG => {
                    let _ = run.kill();
                    return Err(trouble("Getting the plugins ready took too long"));
                }
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let made = fake.join("Apps").join("xpui");
        if ended.success() && are_whole(&made) { Ok(made) } else { Err(trouble("The plugins don't work with this version of Spotify yet")) }
    }
}

/// Whether every script that the first page asks for is there, Spicetify's among them.
fn are_whole(pages: &Path) -> bool {
    let page = std::fs::read_to_string(pages.join("index.html")).unwrap_or_default();
    let mut names = page.split("src=").skip(1).filter_map(|rest| {
        let quote = rest.chars().next().filter(|sign| "\"'".contains(*sign))?;
        rest[1..].split(quote).next()
    });
    page.contains("spicetifyWrapper.js") && names.all(|name| name.contains("://") || pages.join(name.trim_start_matches('/')).exists())
}

/// The look is ours, so Spicetify leaves the colours alone.
fn settings(spotify: &Path, scripts: &[String], apps: &[String]) -> String {
    let place = spotify.display();
    format!("[Setting]\r\nspotify_path = {place}\r\nprefs_path = {place}\\prefs\r\ncurrent_theme =\r\ncolor_scheme =\r\ninject_css = 0\r\nreplace_colors = 0\r\ninject_theme_js = 0\r\noverwrite_assets = 0\r\nspotify_launch_flags =\r\nalways_enable_devtools = 0\r\ncheck_spicetify_update = 0\r\n\r\n\
        [Preprocesses]\r\ndisable_sentry = 1\r\ndisable_ui_logging = 1\r\nremove_rtl_rule = 1\r\nexpose_apis = 1\r\n\r\n\
        [AdditionalOptions]\r\nextensions = {}\r\ncustom_apps = {}\r\nsidebar_config = 0\r\nhome_config = 1\r\nexperimental_features = 1\r\n\r\n[Patch]\r\n\r\n[Backup]\r\nversion =\r\nwith =\r\n", scripts.join("|"), apps.join("|"))
}

/// What a plugin is called and what it does.
fn told(place: &Path, name: &str) -> (String, String) {
    if let Some((_, title, about)) = KNOWN.iter().find(|(known, ..)| *known == name) {
        return (title.to_string(), about.to_string());
    }
    let mut start = String::new();
    if place.is_file() {
        let _ = std::fs::File::open(place).map(|file| file.take(2048).read_to_string(&mut start));
    }
    let said = |what: &str| start.lines().find_map(|line| line.trim_start_matches(['/', '*', ' ']).strip_prefix(what)).map(|rest| rest.trim_start_matches([':', ' ']).trim().to_string());
    let plain = name.trim_end_matches(".js").replace(['-', '_'], " ");
    (said("NAME").filter(|title| !title.is_empty()).unwrap_or(plain), said("DESCRIPTION").unwrap_or_default())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    if from.is_file() {
        std::fs::create_dir_all(to.parent().unwrap_or(to))?;
        return std::fs::copy(from, to).map(drop);
    }
    std::fs::create_dir_all(to)?;
    std::fs::read_dir(from)?.try_for_each(|file| file.and_then(|file| copy(&file.path(), &to.join(file.file_name()))))
}

/// Fetches a file with the program that Windows has for it, and takes it only if it is the one we know.
fn download(address: &str, sum: &str) -> Result<Vec<u8>> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let file = std::env::temp_dir().join(format!("ksuite {stamp}.zip"));
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join("curl.exe");
    let went = Command::new(system).args(["--fail", "--silent", "--location", "--proto", "=https", "--max-time", "300", "--user-agent", "K Suite", "--output"]).arg(&file).arg(address).creation_flags(CREATE_NO_WINDOW.0).status()?.success();
    let content = std::fs::read(&file);
    let _ = std::fs::remove_file(file);
    let content = content.ok().filter(|_| went).ok_or(trouble("The plugins couldn't be fetched. Is the internet there?"))?;
    if sum_of(&content) == sum { Ok(content) } else { Err(trouble("What arrived isn't what was asked for, so it was thrown away")) }
}

fn sum_of(content: &[u8]) -> String {
    let mut sum = [0u8; 32];
    let _ = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, content, &mut sum) };
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(name: &str) -> (Plugins, PathBuf) {
        let base = std::env::temp_dir().join(format!("kmusic {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let plugins = Plugins { home: base.join("home"), theirs: base.join("theirs") };
        for (place, content) in [
            (plugins.tool().join("Extensions/bookmark.js"), "// NAME: other"),
            (plugins.tool().join("Extensions/read me.txt"), ""),
            (plugins.theirs.join("Extensions/night_mode.js"), "let a"),
            (plugins.theirs.join("CustomApps/marketplace/index.js"), "old"),
            (plugins.theirs.join("CustomApps/marketplace/manifest.json"), "{}"),
            (plugins.theirs.join("CustomApps/half/manifest.json"), "{}"),
        ] {
            std::fs::create_dir_all(place.parent().unwrap()).unwrap();
            std::fs::write(place, content).unwrap();
        }
        (plugins, base)
    }

    #[test]
    fn all_are_found_and_turned() {
        let (plugins, base) = made("list");
        assert!(plugins.list().is_empty() && plugins.key("1").is_empty(), "nobody asked for them yet");
        std::fs::write(plugins.home.join("versions.txt"), VERSIONS).unwrap();
        let own = base.join("Mine.js");
        std::fs::write(&own, "/* x */\n// NAME: My own\n// DESCRIPTION: Does things\n").unwrap();
        plugins.add(&own).unwrap();
        let list = plugins.list();
        assert_eq!(list.iter().map(|plugin| plugin.title.as_str()).collect::<Vec<_>>(), ["Marketplace", "Bookmarks", "My own", "night mode"]);
        assert!(list[2].about == "Does things" && list.iter().all(|plugin| plugin.is_on));
        let key = plugins.key("1");
        plugins.turn("Mine.js", false).unwrap();
        assert!(!plugins.list()[2].is_on && plugins.key("1") != key && plugins.key("2") != plugins.key("1"));
        plugins.turn("Mine.js", true).unwrap();
        assert_eq!(plugins.key("1"), key);
        list.iter().for_each(|plugin| plugins.turn(&plugin.name, false).unwrap());
        assert!(plugins.key("1").is_empty() && plugins.pages("1", b"").unwrap().is_none());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn half_made_pages_are_noticed() {
        let base = std::env::temp_dir().join(format!("kmusic whole {}", std::process::id()));
        std::fs::create_dir_all(base.join("helper")).unwrap();
        std::fs::write(base.join("index.html"), "<script src='helper/spicetifyWrapper.js'></script><script defer=\"defer\" src=\"/xpui-modules.js\"></script>").unwrap();
        std::fs::write(base.join("helper/spicetifyWrapper.js"), "").unwrap();
        assert!(!are_whole(&base));
        std::fs::write(base.join("xpui-modules.js"), "").unwrap();
        assert!(are_whole(&base));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn sums_are_right() {
        assert_eq!(sum_of(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    /// `cargo test -p kmusic the_whole_way -- --ignored --nocapture`
    #[test]
    #[ignore = "fetches Spicetify, and needs a Spotify that wears our look; writes only to a folder of its own"]
    fn the_whole_way() {
        let base = std::env::temp_dir().join(format!("kmusic way {}", std::process::id()));
        let plugins = Plugins { home: base.join("home"), theirs: spotify::spicetify() };
        let mut before = Instant::now();
        let mut took = || std::mem::replace(&mut before, Instant::now()).elapsed();
        plugins.fetch().unwrap();
        println!("fetched in {:?}", took());
        let package = std::fs::read(kit::settings::folder().join("music").join("xpui.spa")).unwrap();
        let version = spotify::version(&spotify::program());
        let pages = plugins.pages(&version, &package).unwrap().unwrap();
        println!("made in {:?}: {}", took(), pages.display());
        plugins.pages(&version, &package).unwrap().unwrap();
        println!("known in {:?}", took());
        plugins.list().iter().for_each(|plugin| println!("{}: {}", plugin.title, plugin.about));
    }
}
