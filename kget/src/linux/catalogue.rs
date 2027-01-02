//! Everything that can be installed: what the tool of the system has, and what there is in Flatpak's places.

use super::flatpak::{self, Home};
use super::offer::Offer;
use super::there::There;
use super::tool::{self, Package, Tool};
use super::{apt, known, pacman, root, stream, work};
use crate::about::{About, Source};
use crate::view::host;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// No package can be called that.
pub const WHOLE: &str = "system:";
pub const FLATHUB: &str = "flathub:";
/// It changes every few hours, but nobody needs it that new.
const GOOD_FOR: Duration = Duration::from_secs(12 * 3600);

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    Tool,
    Flatpak(Home),
    /// A file with a program in it.
    File,
    /// All of the system at once.
    Whole,
    /// The place for Flatpaks itself, which has to be added first.
    Flathub,
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// What its tool calls it, or the path of a file.
    pub id: String,
    pub name: String,
    pub version: String,
    pub from: From,
    about: String,
    /// What is meant for people has this, the many parts that programs are made from do not.
    app: Option<Arc<stream::App>>,
    /// Everything it can be found by beside that, in small letters.
    others: String,
}

impl Entry {
    fn new(id: &str, name: &str, about: &str, from: From) -> Self {
        Self { id: id.into(), name: name.into(), version: String::new(), from, about: about.into(), app: None, others: String::new() }
    }

    fn of_package(package: Package, mut apps: Vec<stream::App>) -> Self {
        // A package may bring several. Its own name tells which one it is about.
        let is_main = |app: &stream::App| (app.name.eq_ignore_ascii_case(&package.name), app.id.to_lowercase().contains(&package.name), std::cmp::Reverse(app.id.len()));
        let main = apps.iter().enumerate().max_by_key(|(_, app)| is_main(app)).map(|(at, _)| at).map(|at| apps.swap_remove(at));
        let others = apps.iter().map(|app| format!("{}\n{}", app.name, app.about)).chain(main.as_ref().map(|app| format!("{}\n{}", app.others, app.id))).collect::<Vec<_>>();
        Self {
            name: main.as_ref().map_or(&package.name, |app| &app.name).clone(),
            about: main.as_ref().map(|app| app.about.clone()).filter(|about| !about.is_empty()).unwrap_or(package.about),
            id: package.name,
            version: package.version,
            from: From::Tool,
            app: main.map(Arc::new),
            others: others.join("\n").to_lowercase(),
        }
    }

    fn of_flatpak(app: stream::App, home: Home) -> Self {
        Self {
            id: app.id.clone(),
            name: app.name.clone(),
            version: app.version.clone(),
            about: app.about.clone(),
            others: app.others.to_lowercase(),
            from: From::Flatpak(home),
            app: Some(Arc::new(app)),
        }
    }

    /// What it is for, in a few words.
    pub fn words(&self) -> String {
        known::words_of(&self.id).map_or_else(|| self.about.clone(), String::from)
    }

    /// For `Shelf`. Themes have icons for many programs that are not installed, by the name of the package.
    pub fn icon(&self) -> &str {
        self.app.as_ref().map(|app| app.icon.as_str()).filter(|icon| !icon.is_empty()).unwrap_or(if matches!(self.from, From::Tool | From::Flatpak(_)) { &self.id } else { "" })
    }

    pub fn is_app(&self) -> bool {
        self.app.is_some()
    }

    /// Where it comes from, if that is not the system.
    pub fn origin(&self) -> &str {
        match &self.from {
            From::Flatpak(home) => place(home),
            _ => "",
        }
    }
}

fn place(home: &Home) -> &str {
    if home.place == flatpak::FLATHUB { "Flathub" } else { &home.place }
}

#[derive(Clone, Default)]
pub struct Catalogue {
    /// By their ids.
    all: Vec<Entry>,
    pub has_flathub: bool,
}

/// The list, and why it is not the newest. New ones are only fetched if `is_new` wants that.
pub fn load(is_new: bool) -> Result<(Catalogue, Option<String>), String> {
    let problem = is_new.then(|| bring().err()).flatten();
    let all = Catalogue::read();
    if !all.all.iter().any(|one| one.from == From::Tool || one.is_app()) && Tool::here().is_none() && !flatpak::is_there() {
        return Err("Neither apt nor pacman nor Flatpak is on this PC, and Get knows no other way".into());
    }
    Ok((all, problem.map(|why| format!("No newer list came. {why}."))))
}

/// Whether the list is so old that a newer one is fetched without being asked for, which nobody has to allow.
pub fn is_behind() -> bool {
    let age = match Tool::here() {
        Some(Tool::Apt) if root::may_look() => apt::age(),
        Some(Tool::Pacman) => pacman::age(),
        _ => return false,
    };
    age.is_none_or(|age| age > GOOD_FOR)
}

fn bring() -> Result<(), String> {
    let of_system = match Tool::here() {
        Some(Tool::Apt) => work::look(),
        Some(Tool::Pacman) => pacman::bring(),
        None => Ok(()),
    };
    of_system.and(flatpak::bring())
}

/// Only for pictures of the window on a PC without such lists.
pub fn example() -> Option<About> {
    None
}

impl Catalogue {
    /// For pictures of the window.
    pub fn open(_: &Path) -> Option<Self> {
        Some(Self::read())
    }

    fn read() -> Self {
        let (packages, apps, flatpaks, has_flathub) = std::thread::scope(|scope| {
            let packages = scope.spawn(|| Tool::here().map(Tool::all).unwrap_or_default());
            let apps = scope.spawn(stream::of_system);
            let has_flathub = scope.spawn(flatpak::has_flathub);
            let flatpaks: Vec<Entry> = stream::flatpaks().into_iter().filter(|_| flatpak::is_there()).flat_map(|(place, is_for_all, folder)| {
                stream::of_flatpak(&folder).into_iter().map(move |app| Entry::of_flatpak(app, Home { place: place.clone(), is_for_all }))
            }).collect();
            (packages.join().unwrap_or_default(), apps.join().unwrap_or_default(), flatpaks, has_flathub.join().unwrap_or_default())
        });
        Self::from(packages, apps, flatpaks, has_flathub)
    }

    fn from(packages: Vec<Package>, apps: Vec<stream::App>, flatpaks: Vec<Entry>, has_flathub: bool) -> Self {
        let mut by_package: HashMap<String, Vec<stream::App>> = HashMap::new();
        apps.into_iter().for_each(|app| by_package.entry(app.package.clone()).or_default().push(app));
        let of_system = packages.into_iter().map(|package| {
            let apps = by_package.remove(&package.name).unwrap_or_default();
            Entry::of_package(package, apps)
        });
        let mut all: Vec<Entry> = of_system.chain(flatpaks).collect();
        all.push(Entry::new(WHOLE, "The system and its programs", "", From::Whole));
        all.push(Entry::new(FLATHUB, "Flathub", "Has thousands more programs, such as Steam, Spotify and Discord", From::Flathub));
        // Sorting keeps those in order that are the same, so that what is there for everyone comes first.
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all.dedup_by(|a, b| a.id == b.id);
        let mut all = Self { all, has_flathub };
        known::same().for_each(|ids| all.lend(ids));
        all
    }

    /// Not every system comes with words and icons for its programs. What another place says about the same one will do.
    fn lend(&mut self, ids: &[&str]) {
        let Some(app) = ids.iter().find_map(|id| self.named(id)?.app.clone()) else { return };
        for id in ids {
            let found = self.all.binary_search_by(|one| one.id.as_str().cmp(id));
            if let Some(one) = found.ok().map(|at| &mut self.all[at]).filter(|one| one.app.is_none()) {
                (one.name, one.app) = (app.name.clone(), Some(app.clone()));
            }
        }
    }

    pub fn named(&self, id: &str) -> Option<&Entry> {
        self.all.binary_search_by(|one| one.id.as_str().cmp(id)).ok().map(|at| &self.all[at])
    }

    /// Has a file with a program in the list as well, so that it can be shown and installed like the others.
    pub fn take_in(&mut self, file: &str) {
        let Err(at) = self.all.binary_search_by(|one| one.id.as_str().cmp(file)) else { return };
        let offer = about_file(file);
        let name = Path::new(file).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut entry = Entry::new(file, &offer.as_ref().map_or(name, |offer| offer.name.clone()), "A file", From::File);
        entry.version = offer.map(|offer| offer.version).unwrap_or_default();
        if kit::newer::is_genuine(Path::new(file)) {
            entry.app = Some(Arc::new(stream::App { icon: "ksuite-kshell".into(), ..stream::App::default() }));
            entry.name = "K Suite".into();
        }
        self.all.insert(at, entry);
    }

    /// What fits these words, the best first.
    pub fn find(&self, words: &str, most: usize) -> Vec<&Entry> {
        let asked = words.trim().to_lowercase();
        if asked.is_empty() {
            return Vec::new();
        }
        let parts: Vec<&str> = asked.split_whitespace().collect();
        let is_offered = |one: &&Entry| match one.from {
            From::Tool | From::Flatpak(_) => true,
            From::Flathub => !self.has_flathub,
            From::Whole | From::File => false,
        };
        let mut found: Vec<(i32, &Entry)> = self.all.iter().filter(is_offered).filter_map(|one| Some((fit(one, &asked, &parts)?, one))).collect();
        found.sort_by(|(a, one), (b, other)| b.cmp(a).then_with(|| one.name.len().cmp(&other.name.len())).then_with(|| one.id.cmp(&other.id)));
        found.truncate(most);
        if found.is_empty() && !self.has_flathub {
            return self.named(FLATHUB).into_iter().collect();
        }
        found.into_iter().map(|(_, one)| one).collect()
    }

    /// Everything there is to know about one of them, and what this PC would get.
    pub fn about(&self, one: &Entry, old: Option<&There>) -> Result<About, String> {
        let from_here = |trial: tool::Trial| Source { site: Some(trial.origin).filter(|origin| !origin.is_empty()).unwrap_or_else(system), needs: few(trial.needs), ..Source::default() };
        Ok(match (&one.from, Tool::here()) {
            (From::Tool, Some(tool)) => {
                // What is there already needs nothing any more.
                let from = if old.is_some() { Ok(tool::Trial::default()) } else { tool.with(&one.id) };
                About { offer: told(tool.about(&one.id), one), from: from.map(from_here) }
            }
            (From::Flatpak(home), _) => About { offer: told(Offer::default(), one), from: Ok(Source { site: place(home).into(), ..Source::default() }) },
            (From::Whole, Some(tool)) => About { offer: Offer { id: WHOLE.into(), about: listed(&tool.newer()), maker: system(), ..Offer::default() }, from: Ok(Source { site: system(), ..Source::default() }) },
            (From::Flathub, Some(tool)) => About {
                offer: Offer {
                    id: FLATHUB.into(),
                    maker: "Shop for Linux programs".into(),
                    about: "Many makers put their programs only there, as they run on every Linux that way. They come with everything they need, so they are larger, and most of them are kept apart from the rest of the PC.\nThis installs Flatpak and adds Flathub to it. After that you find its programs here among the others.".into(),
                    site: "https://flathub.org".into(),
                    ..Offer::default()
                },
                from: tool.with("flatpak").map(|trial| Source { site: host(flatpak::ADDRESS), needs: few(trial.needs), ..Source::default() }),
            },
            (From::File, tool) => {
                let offer = about_file(&one.id).ok_or("What is in this file could not be read")?;
                let from = if is_flatpak(&one.id) { Ok(tool::Trial::default()) } else { tool.ok_or("This PC cannot install such files".to_string()).and_then(|tool| tool.with(&one.id)) };
                let hint = if kit::newer::is_genuine(Path::new(&one.id)) { "It is signed by who makes the suite." } else { "Nobody has checked this file. Once it is installed, it can do anything on this PC." };
                About { offer: Offer { hint: hint.into(), ..offer }, from: from.map(|trial| Source { site: one.id.clone(), needs: few(trial.needs), ..Source::default() }) }
            }
            _ => return Err("This PC has nothing to install it with".into()),
        })
    }
}

pub fn is_flatpak(file: &str) -> bool {
    file.ends_with(".flatpakref") || file.ends_with(".flatpak")
}

fn about_file(file: &str) -> Option<Offer> {
    if !is_flatpak(file) {
        return Tool::here()?.about_file(Path::new(file));
    }
    let name = Path::new(file).file_stem()?.to_string_lossy().into_owned();
    let text = if file.ends_with(".flatpakref") { std::fs::read_to_string(file).unwrap_or_default() } else { String::new() };
    let value = |key: &str| text.lines().filter_map(|line| line.split_once('=')).find(|(own, _)| own.trim() == key).map(|(_, value)| value.trim().to_string());
    Some(Offer {
        id: file.into(),
        about: value("Description").or_else(|| value("Comment")).unwrap_or_default(),
        maker: value("Url").map(|address| host(&address)).unwrap_or_default(),
        site: value("Homepage").unwrap_or_default(),
        name: value("Title").or_else(|| value("Name")).unwrap_or(name),
        ..Offer::default()
    })
}

/// What AppStream says is written for people, and goes before what the package says.
fn told(offer: Offer, one: &Entry) -> Offer {
    let Some(app) = &one.app else { return Offer { id: one.id.clone(), ..offer } };
    let or = |own: &String, other: String| if own.is_empty() { other } else { own.clone() };
    Offer {
        id: one.id.clone(),
        name: app.name.clone(),
        version: or(&one.version, app.version.clone()),
        maker: or(&app.maker, offer.maker),
        about: if app.words.is_empty() { format!("{}\n{}", app.about, offer.about) } else { app.words.clone() },
        site: or(&app.site, offer.site),
        licence: or(&app.licence, offer.licence).trim_start_matches("LicenseRef-proprietary=").into(),
        ..offer
    }
}

/// Of many names only the first ones.
fn few(mut names: Vec<String>) -> Vec<String> {
    const MOST: usize = 10;
    if let Some(more) = names.len().checked_sub(MOST).filter(|more| *more > 1) {
        names.truncate(MOST);
        names.push(format!("and {more} more"));
    }
    names
}

/// What would be renewed, as long as anybody reads that.
fn listed(newer: &[tool::Newer]) -> String {
    const MOST: usize = 20;
    let rows = newer.iter().take(MOST).map(|one| format!("{}  {} to {}", one.name, one.old, one.new));
    rows.chain((newer.len() > MOST).then(|| format!("and {} more", newer.len() - MOST))).collect::<Vec<_>>().join("\n")
}

/// What the Linux here calls itself.
pub fn system() -> String {
    let about = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = about.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="));
    name.map_or("Linux".into(), |name| name.trim_matches(['"', '\'']).into())
}

/// How well it fits, if at all.
fn fit(one: &Entry, asked: &str, parts: &[&str]) -> Option<i32> {
    let starts_a_word = |text: &str, part: &str| text.match_indices(part).any(|(at, _)| text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric()));
    let all_start_in = |text: &str| parts.iter().all(|part| starts_a_word(text, part));
    let (name, id, about) = (one.name.to_lowercase(), one.id.to_lowercase(), one.about.to_lowercase());
    let known = known::words_of(&one.id).map(str::to_lowercase);
    let is_for_that = known.as_ref().is_some_and(|words| all_start_in(words));
    if !is_for_that && !parts.iter().all(|part| [&name, &id, &about, &one.others].iter().any(|text| text.contains(part))) {
        return None;
    }
    let last = id.rsplit('.').next().unwrap_or(&id);
    let fits = if name == asked || id == asked {
        100
    } else if last == asked || name.replace(' ', "") == parts.concat() {
        96
    } else if name.starts_with(asked) {
        if name[asked.len()..].starts_with(|c: char| c.is_alphanumeric()) { 74 } else { 80 }
    } else if all_start_in(&name) {
        60
    } else if all_start_in(&id) {
        50
    } else if all_start_in(&about) || all_start_in(&one.others) {
        44
    } else {
        30
    };
    // The many packages that programs are put together from come after them.
    let is_part = ["lib", "python3-", "python-", "node-", "ruby-", "golang-", "r-cran-", "haskell-", "fonts-"].iter().any(|start| id.starts_with(start)) || ["-dev", "-doc", "-dbg", "-data", "-common", "-l10n", "-debug"].iter().any(|end| id.ends_with(end) || id.contains(&format!("{end}-")));
    let below = if one.is_app() { 0 } else if is_part { 24 } else { 12 };
    let is_other = matches!(one.from, From::Flatpak(_)) as i32;
    Some(if is_for_that { fits.max(91) } else { fits } + known.is_some() as i32 * 3 - if fits == 100 { below / 4 } else { below } - is_other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, about: &str) -> Package {
        Package { name: name.into(), version: "1".into(), about: about.into() }
    }

    fn app(id: &str, package: &str, name: &str, about: &str) -> stream::App {
        stream::App { id: id.into(), package: package.into(), name: name.into(), about: about.into(), ..stream::App::default() }
    }

    fn all(has_flathub: bool) -> Catalogue {
        let packages = vec![package("vlc", "multimedia player"), package("libvlc-dev", "development files for VLC"), package("vlc-plugin-qt", "plugin for vlc"), package("git", "fast version control"), package("git-gui", "graphical git"), package("office", "suite"), package("python3-git", "git for python")];
        let apps = vec![app("org.videolan.vlc", "vlc", "VLC media player", "Plays films"), app("org.office.writer", "office", "Office Writer", "Letters"), app("org.office", "office", "Office", "Documents"), app("gone", "gone", "Gone", "")];
        let flatpak = |app| Entry::of_flatpak(app, Home { place: "flathub".into(), is_for_all: true });
        Catalogue::from(packages, apps, vec![flatpak(app("org.videolan.VLC", "", "VLC", "Plays films")), flatpak(app("com.spotify.Client", "", "Spotify", "Music"))], has_flathub)
    }

    #[test]
    fn the_program_itself_comes_first() {
        let all = all(true);
        let found = |words: &str| all.find(words, 9).iter().map(|one| one.id.clone()).collect::<Vec<_>>();
        assert_eq!(found("vlc"), ["vlc", "org.videolan.VLC", "vlc-plugin-qt", "libvlc-dev"]);
        assert_eq!(found("git")[..2], ["git", "git-gui"]);
        assert_eq!(found("writer"), ["office"]);
        assert_eq!(found("music from")[0], "com.spotify.Client");
        assert!(found("nothing of that").is_empty() && found(" ").is_empty() && found("gone").is_empty());
    }

    #[test]
    fn what_has_more_is_offered_where_it_is_missing() {
        let found = |has_flathub, words: &str| all(has_flathub).find(words, 9).iter().map(|one| one.id.clone()).collect::<Vec<_>>();
        assert_eq!((found(false, "steam").as_slice(), found(false, "zzz").as_slice()), (&[FLATHUB.to_string()][..], &[FLATHUB.to_string()][..]));
        assert!(found(true, "zzz").is_empty());
        let first = |has_flathub| known::groups(&all(has_flathub))[0].name;
        assert_eq!((first(false), first(true)), ("More programs", "Music and video"));
    }

    #[test]
    fn packages_are_called_what_people_call_them() {
        let all = all(true);
        let name = |id: &str| all.named(id).map(|one| (one.name.clone(), one.is_app()));
        assert_eq!((name("office"), name("git"), name("gone")), (Some(("Office".into(), true)), Some(("git".into(), false)), None));
        assert_eq!(all.named("com.spotify.Client").unwrap().origin(), "Flathub");
        assert_eq!((all.named("git").unwrap().icon(), all.named(WHOLE).unwrap().icon()), ("git", ""));
    }

    #[test]
    fn what_one_place_knows_helps_the_other() {
        let flatpak = Entry::of_flatpak(app("com.obsproject.Studio", "", "OBS Studio", "Records"), Home { place: "flathub".into(), is_for_all: true });
        let all = Catalogue::from(vec![package("obs-studio", "recorder")], Vec::new(), vec![flatpak], true);
        let own = all.named("obs-studio").unwrap();
        assert_eq!((own.name.as_str(), own.version.as_str(), own.from == From::Tool, own.origin()), ("OBS Studio", "1", true, ""));
    }
}
