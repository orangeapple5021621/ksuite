//! The list of programs that Microsoft and thousands of volunteers keep for everyone, the same that `winget` uses.

use super::offer::Offer;
use super::there::{self, There};
use super::{known, names, version};
use crate::about::{About, Source};
use crate::view::host;
use crate::folder;
use crate::yaml;
use kit::installed::Installed;
use kit::sqlite::Database;
use kit::{fetch, trust};
use std::collections::{HashMap, HashSet};
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows::core::{w, HSTRING};
use windows::Win32::Storage::Compression::*;
use windows::Win32::Storage::Packaging::Appx::{AppxFactory, IAppxFactory};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, STGM_READ, STGM_SHARE_DENY_WRITE};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

const FAMILY: &str = "Microsoft.Winget.Source_8wekyb3d8bbwe";
/// It changes every few minutes, but nobody needs it that new.
const GOOD_FOR: Duration = Duration::from_secs(12 * 3600);
/// Many times what it is today.
const MOST: usize = 256 << 20;
const MOST_TEXT: usize = 8 << 20;

#[derive(Clone, Debug, Default)]
pub struct Entry {
    row: i64,
    pub id: String,
    pub name: String,
    pub version: String,
    /// The versions as programs of this version write them down themselves, where that is something else.
    from: String,
    sum: String,
    /// Everything it can be found by, in small letters.
    words: String,
    /// Whether a later one of the same family is there: "Python 3.12" beside "Python 3.14".
    is_outdone: bool,
}

/// The family of "Python.Python.3.14" is "python.python".
fn family(id: &str) -> String {
    let parts: Vec<&str> = id.split('.').collect();
    let kept = parts.len() - parts.iter().rev().take_while(|part| part.bytes().all(|c| c.is_ascii_digit())).count();
    parts[..kept.max(2).min(parts.len())].join(".").to_lowercase()
}

impl Entry {
    /// What it is for, in a few words.
    pub fn words(&self) -> String {
        known::words_of(&self.id).map_or_else(|| self.id.clone(), String::from)
    }

    /// The list has no icons.
    pub fn icon(&self) -> &str {
        ""
    }

    /// There is only one list.
    pub fn origin(&self) -> &str {
        ""
    }

    /// Whether that is older than what the catalogue has.
    pub fn is_newer_than(&self, there: &str) -> bool {
        version::is_known(there) && version::compare(there, if self.from.is_empty() { &self.version } else { &self.from }).is_lt()
    }
}

pub struct Catalogue {
    file: PathBuf,
    pub all: Vec<Entry>,
    by_row: HashMap<i64, usize>,
    by_id: HashMap<String, usize>,
}

fn home() -> String {
    let other = std::env::var("KGET_FROM").ok().filter(|_| cfg!(feature = "rehearse"));
    other.unwrap_or("https://cdn.winget.microsoft.com/cache".into())
}

fn trouble(words: &str) -> Error {
    Error::other(words)
}

/// `load` itself sees to that, before anything is shown.
pub fn is_behind() -> bool {
    false
}

/// The catalogue, a new one if this one is old or `is_new` wants it. Without a connection the old one does, and why comes along.
pub fn load(is_new: bool) -> Result<(Catalogue, Option<Error>)> {
    let file = folder().join("catalogue.db");
    let age = file.metadata().and_then(|about| about.modified()).ok().and_then(|then| SystemTime::now().duration_since(then).ok());
    let problem = (is_new || age.is_none_or(|age| age > GOOD_FOR)).then(|| bring(&file).err()).flatten();
    if age.is_none() {
        problem.map_or(Ok(()), Err)?;
        return open(&file).map(|all| (all, None));
    }
    open(&file).map(|all| (all, problem.map(|problem| trouble(&format!("No newer list came. {problem}.")))))
}

fn open(file: &Path) -> Result<Catalogue> {
    Catalogue::open(file).ok_or_else(|| {
        let _ = std::fs::remove_file(file);
        trouble("The list of programs could not be read")
    })
}

fn bring(to: &Path) -> Result<()> {
    let pack = to.with_extension("msix");
    let bytes = fetch::whole(&format!("{}/source2.msix", home()), MOST)?.ok_or(trouble("The list of programs is not where it was"))?;
    std::fs::write(&pack, bytes)?;
    let done = take_out(&pack, to);
    let _ = std::fs::remove_file(&pack);
    done
}

/// Only takes what Microsoft has signed.
fn take_out(pack: &Path, to: &Path) -> Result<()> {
    let (answer, signer) = trust::signed(pack, None);
    if !cfg!(feature = "rehearse") && (answer.is_err() || signer != "Microsoft Corporation") {
        return Err(trouble("The list of programs was not signed by Microsoft, so it was not used"));
    }
    let new = to.with_extension("new");
    unsafe {
        let factory: IAppxFactory = CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateStreamOnFileEx(&HSTRING::from(pack), (STGM_READ | STGM_SHARE_DENY_WRITE).0, 0, false, None)?;
        let reader = factory.CreatePackageReader(&stream)?;
        let family = reader.GetManifest()?.GetPackageId()?.GetPackageFamilyName()?;
        let is_it = family.to_string().is_ok_and(|family| family == FAMILY);
        windows::Win32::System::Com::CoTaskMemFree(Some(family.0.cast()));
        if !is_it && !cfg!(feature = "rehearse") {
            return Err(trouble("The list of programs is something else"));
        }
        let from = reader.GetPayloadFile(w!(r"Public\index.db"))?.GetStream()?;
        let mut file = std::fs::File::create(&new)?;
        let mut part = vec![0u8; 1 << 18];
        loop {
            let mut read = 0;
            from.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut read)).ok()?;
            if read == 0 {
                break;
            }
            std::io::Write::write_all(&mut file, &part[..read as usize])?;
        }
    }
    std::fs::rename(&new, to)
}

/// What the file in KGET_ONE says about a program, for pictures of the window.
pub fn example() -> Option<About> {
    let offer = Offer::from(&yaml::read(&std::fs::read_to_string(std::env::var_os("KGET_ONE")?).ok()?)?)?;
    let from = offer.best(&there::place(None)).map(|one| Source { site: host(&one.address), needs: one.needs.clone(), commands: Vec::new() });
    Some(About { from: from.map_err(String::from), offer })
}

/// A text for a question to the database.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''").replace('\0', ""))
}

impl Catalogue {
    pub fn open(file: &Path) -> Option<Self> {
        let index = Database::open(file.to_str()?)?;
        let mut all = index.ask("SELECT rowid, id, name, moniker, latest_version, arp_min_version, hex(hash) FROM packages", |row| {
            let (id, name, short) = (row.text(1), row.text(2), row.text(3));
            let words = format!("{}\n{}\n{}", name.to_lowercase(), id.to_lowercase(), short.to_lowercase());
            Entry { row: row.number(0), version: row.text(4), from: row.text(5), sum: row.text(6).to_lowercase(), is_outdone: false, id, name, words }
        })?;
        let mut newest: HashMap<String, usize> = HashMap::new();
        for (at, one) in all.iter().enumerate() {
            let best = newest.entry(family(&one.id)).or_insert(at);
            if version::compare(&all[*best].version, &one.version).is_lt() {
                *best = at;
            }
        }
        let best: HashSet<usize> = newest.into_values().collect();
        all.iter_mut().enumerate().for_each(|(at, one)| one.is_outdone = !best.contains(&at));
        let by_row = all.iter().enumerate().map(|(at, one)| (one.row, at)).collect();
        let by_id = all.iter().enumerate().map(|(at, one)| (one.id.to_lowercase(), at)).collect();
        Some(Self { file: file.into(), all, by_row, by_id })
    }

    pub fn named(&self, id: &str) -> Option<&Entry> {
        self.by_id.get(&id.to_lowercase()).map(|at| &self.all[*at])
    }

    fn rows(&self, question: &str) -> Vec<usize> {
        let found = self.file.to_str().and_then(Database::open).and_then(|index| index.ask(question, |row| row.number(0)));
        found.unwrap_or_default().iter().filter_map(|row| self.by_row.get(row).copied()).collect()
    }

    /// What fits these words, the best first.
    pub fn find(&self, words: &str, most: usize) -> Vec<&Entry> {
        let asked = words.trim().to_lowercase();
        if asked.is_empty() {
            return Vec::new();
        }
        let tagged = self.rows(&format!(
            "SELECT package FROM tags2_map WHERE tag IN (SELECT rowid FROM tags2 WHERE tag = {0}) UNION SELECT package FROM commands2_map WHERE command IN (SELECT rowid FROM commands2 WHERE command = {0})",
            quoted(&asked)
        ));
        let tagged: HashSet<usize> = tagged.into_iter().collect();
        let parts: Vec<&str> = asked.split_whitespace().collect();
        let mut found: Vec<(i32, &Entry)> = self.all.iter().enumerate().filter_map(|(at, one)| Some((fit(one, &asked, &parts, tagged.contains(&at))?, one))).collect();
        found.sort_by(|(a, one), (b, other)| b.cmp(a).then_with(|| one.name.len().cmp(&other.name.len())).then_with(|| one.id.cmp(&other.id)));
        found.truncate(most);
        found.into_iter().map(|(_, one)| one).collect()
    }

    /// What an installed program is called here: by the name of its entry, or else by its own and its maker's.
    pub fn of_installed(&self, there: &Installed) -> Option<&Entry> {
        let (short, with_processor) = names::of_program(&there.name);
        let maker = names::of_maker(&there.maker);
        let names = std::iter::once(&short).chain(&with_processor).map(|name| quoted(name)).collect::<Vec<_>>().join(", ");
        let by_name = self.rows(&format!(
            "SELECT package FROM norm_names2 WHERE norm_name IN ({names}) INTERSECT SELECT package FROM norm_publishers2 WHERE norm_publisher = {}",
            quoted(&maker)
        ));
        let by_key = self.rows(&format!("SELECT package FROM productcodes2 WHERE productcode = {}", quoted(&there.key.to_lowercase())));
        let both: Vec<usize> = by_key.iter().copied().filter(|at| by_name.contains(at)).collect();
        [both, by_key, by_name].iter().find(|found| !found.is_empty()).and_then(|found| self.main(found))
    }

    /// An app in a package.
    pub fn of_family(&self, family: &str) -> Option<&Entry> {
        self.main(&self.rows(&format!("SELECT package FROM pfns2 WHERE pfn = {}", quoted(&family.to_lowercase()))))
    }

    /// Many programs are there once more for every language. Of others that share a name nobody knows which it is.
    fn main(&self, found: &[usize]) -> Option<&Entry> {
        let first = found.iter().map(|at| &self.all[*at]).min_by_key(|one| (one.id.len(), &one.id))?;
        let (own, below) = (first.id.to_lowercase(), format!("{}.", first.id.to_lowercase()));
        found.iter().map(|at| self.all[*at].id.to_lowercase()).all(|id| id == own || id.starts_with(&below)).then_some(first)
    }

    /// Everything there is to know about one of them, and what this PC would get.
    pub fn about(&self, one: &Entry, old: Option<&There>) -> Result<About> {
        let offer = self.describe(one)?;
        let from = offer.best(&there::place(old)).map(|one| Source {
            site: host(&one.address),
            needs: one.needs.iter().filter_map(|id| Some(self.named(id)?.name.clone())).collect(),
            commands: one.files.iter().map(|(_, command)| command.clone()).filter(|command| !command.is_empty()).collect(),
        });
        Ok(About { from: from.map_err(String::from), offer })
    }

    pub fn describe(&self, one: &Entry) -> Result<Offer> {
        let unread = || trouble("What the list says about it could not be read");
        let start = one.sum.get(..8).ok_or_else(unread)?;
        let versions = sure(&format!("packages/{}/{start}/versionData.mszyml", one.id), &one.sum)?;
        let versions = unpacked(&versions).and_then(|bytes| yaml::read(&String::from_utf8_lossy(&bytes))).ok_or_else(unread)?;
        let all = versions.list("vD");
        let newest = all.iter().find(|node| node.text("v") == one.version).or_else(|| all.iter().max_by(|a, b| version::compare(&a.text("v"), &b.text("v"))));
        let newest = newest.ok_or_else(unread)?;
        let text = sure(&newest.text("rP"), &newest.text("s256H"))?;
        yaml::read(&String::from_utf8_lossy(&text)).as_ref().and_then(Offer::from).ok_or_else(unread)
    }
}

/// How well it fits, if at all.
fn fit(one: &Entry, asked: &str, parts: &[&str], is_tagged: bool) -> Option<i32> {
    let starts_a_word = |text: &str, part: &str| text.match_indices(part).any(|(at, _)| text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric()));
    // "pdf" and "browser" are asked for by those who want one that is well known.
    let known = known::words_of(&one.id).map(str::to_lowercase);
    let is_for_that = known.as_ref().is_some_and(|words| parts.iter().all(|part| starts_a_word(words, part))) || known.is_some() && is_tagged;
    if !parts.iter().all(|part| one.words.contains(part)) {
        return if is_for_that { Some(91) } else { is_tagged.then_some(20) };
    }
    let mut lines = one.words.split('\n');
    let (name, id, short) = (lines.next()?, lines.next()?, lines.next()?);
    let last = id.rsplit('.').next().unwrap_or(id);
    let fits = if short == asked || id == asked || short == parts.concat() {
        100
    } else if name == asked {
        96
    } else if last == asked {
        90
    } else if name.starts_with(asked) && starts_a_word(name, asked) {
        if name[asked.len()..].starts_with(|c: char| c.is_alphanumeric()) { 74 } else { 80 }
    } else if parts.iter().all(|part| starts_a_word(name, part)) {
        60
    } else if parts.iter().all(|part| starts_a_word(id, part)) {
        50
    } else {
        30
    };
    // Trial versions, other languages and older ones come after the program itself.
    let below = id.split('.').skip(2).filter(|part| !part.bytes().all(|c| c.is_ascii_digit())).count() as i32;
    Some(if is_for_that { fits.max(91) } else { fits } + known.is_some() as i32 * 3 - 3 * below - 8 * one.is_outdone as i32)
}

/// A file of the catalogue, if it is the one that was promised.
fn sure(path: &str, sum: &str) -> Result<Vec<u8>> {
    if path.split('/').any(|part| part == ".." || part.is_empty()) {
        return Err(trouble("The list leads somewhere else"));
    }
    let bytes = fetch::whole(&format!("{}/{path}", home()), MOST_TEXT)?.ok_or(trouble("What the list says about it is not where it was. Look for a newer list."))?;
    if trust::sum(&bytes).is_none_or(|own| !own.eq_ignore_ascii_case(sum)) {
        return Err(trouble("What the list says about it was changed on its way"));
    }
    Ok(bytes)
}

fn unpacked(bytes: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let mut opener = DECOMPRESSOR_HANDLE::default();
        CreateDecompressor(COMPRESS_ALGORITHM_MSZIP, None, &mut opener).ok()?;
        let mut size = 0;
        let _ = Decompress(opener, Some(bytes.as_ptr().cast()), bytes.len(), None, 0, Some(&mut size));
        let mut all = vec![0u8; size.min(MOST_TEXT)];
        let done = Decompress(opener, Some(bytes.as_ptr().cast()), bytes.len(), Some(all.as_mut_ptr().cast()), all.len(), Some(&mut size));
        let _ = CloseDecompressor(opener);
        all.truncate(size);
        done.is_ok().then_some(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str, short: &str) -> Entry {
        Entry { id: id.into(), name: name.into(), words: format!("{name}\n{id}\n{short}").to_lowercase(), ..Entry::default() }
    }

    #[test]
    fn the_program_itself_comes_first() {
        let fits = |id: &str, name: &str, short: &str, asked: &str| fit(&entry(id, name, short), asked, &asked.split(' ').collect::<Vec<_>>(), false);
        assert!(fits("VideoLAN.VLC", "VLC media player", "vlc", "vlc") > fits("Dave.VLCRemote", "VLC Remote", "", "vlc"));
        assert!(fits("Mozilla.Firefox", "Mozilla Firefox (en-US)", "firefox", "firefox") > fits("Mozilla.Firefox.de", "Mozilla Firefox (de)", "", "firefox"));
        assert!(fits("A.Media", "Media Player", "", "media play").is_some() && fits("A.Media", "Media Player", "", "media x").is_none());
        assert!(fits("A.B", "Paint", "", "paint") > fits("A.C", "Painter", "", "paint") && fits("A.C", "Painter", "", "paint") > fits("A.D", "My Paint", "", "paint"));
    }

    #[test]
    fn families_have_no_numbers() {
        assert_eq!((family("Python.Python.3.14"), family("OpenJS.NodeJS"), family("A.7")), ("python.python".into(), "openjs.nodejs".into(), "a.7".into()));
    }

    #[test]
    fn newer_is_measured_as_the_program_does() {
        let one = |version: &str, from: &str| Entry { version: version.into(), from: from.into(), ..Entry::default() };
        assert!(one("3.13.17", "3.13.17150.0").is_newer_than("3.13.2150.0") && !one("3.13.17", "3.13.17150.0").is_newer_than("3.13.17150.0"));
        assert!(one("26.07", "").is_newer_than("26.01") && !one("26.07", "").is_newer_than("26.7") && !one("26.07", "").is_newer_than("Unknown"));
    }

    #[test]
    fn quotes_cannot_leave_their_text() {
        assert_eq!(quoted("a'; DROP"), "'a''; DROP'");
    }

    #[test]
    #[ignore = "wants the catalogue in KGET_INDEX"]
    fn programs_are_found_and_known_again() {
        let began = std::time::Instant::now();
        let all = Catalogue::open(Path::new(&std::env::var("KGET_INDEX").unwrap())).unwrap();
        println!("{} programs in {:?}", all.all.len(), began.elapsed());
        for asked in ["browser", "password", "video editor", "minecraft", "mail", "vlc", "firefox", "chrome", "7zip", "obs", "vs code", "python", "discord", "photo editor", "pdf", "spotify", "git", "node", "steam", "notepad"] {
            let began = std::time::Instant::now();
            println!("{asked}: {:?} in {:?}", all.find(asked, 6).iter().map(|one| one.id.as_str()).collect::<Vec<_>>(), began.elapsed());
        }
        for (id, _) in known::GROUPS.iter().flat_map(|(_, group)| *group) {
            assert!(all.named(id).is_some(), "{id} is not in the list");
        }
        let there = kit::installed::all();
        let (mut known, began) = (0, std::time::Instant::now());
        for one in &there {
            match all.of_installed(one) {
                Some(entry) => {
                    known += 1;
                    println!("  {} {} = {} {}{}", one.name, one.version, entry.id, entry.version, if entry.is_newer_than(&one.version) { "  NEW" } else { "" });
                }
                None => println!("? {} by {}", one.name, one.maker),
            }
        }
        println!("{known} of {} known in {:?}", there.len(), began.elapsed());
    }

    #[test]
    #[ignore = "wants a folder with what winget keeps in KGET_CACHE"]
    fn what_winget_keeps_can_be_read() {
        fn files(folder: &Path, all: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() { files(&entry.path(), all) } else { all.push(entry.path()) }
            }
        }
        let mut all = Vec::new();
        files(Path::new(&std::env::var("KGET_CACHE").unwrap()), &mut all);
        for file in all {
            let bytes = std::fs::read(&file).unwrap();
            if file.extension().is_some_and(|ending| ending == "mszyml") {
                let node = yaml::read(&String::from_utf8(unpacked(&bytes).unwrap()).unwrap()).unwrap();
                println!("{} versions, {:?}", node.list("vD").len(), node.list("vD")[0]);
                continue;
            }
            let offer = Offer::from(&yaml::read(&String::from_utf8(bytes).unwrap()).unwrap()).unwrap();
            println!("{offer:#?}");
        }
    }
}
