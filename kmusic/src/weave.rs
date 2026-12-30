//! Puts our part into Spotify's pages, and takes it out again. Spotify itself stays as it is: it reads its pages from
//! a folder as well as from a package, so the folder is ours and the package waits in a safe place.

use crate::relight::relight;
use crate::spa;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

const PACKAGE: &str = "xpui.spa";
const FOLDER: &str = "xpui";
/// Our own files, within Spotify's folder.
pub const OURS: &str = "ksuite";
const KEY: &str = "plugins.txt";
const HEAD: &str = r#"<link rel="stylesheet" id="ksuite-look" href="/ksuite/look.css"><script src="/ksuite/page.js"></script>"#;

pub struct Place {
    /// Where Spotify's pages are.
    pub apps: PathBuf,
    /// Where we keep the package and what was there before us.
    pub safe: PathBuf,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum State {
    /// As Spotify came.
    Plain,
    Ours,
    /// Changed by something else, such as Spicetify.
    Others,
    Missing,
}

impl Place {
    pub fn here() -> Self {
        let roaming = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
        Self { apps: roaming.join("Spotify").join("Apps"), safe: kit::settings::folder().join("music") }
    }

    fn folder(&self) -> PathBuf {
        self.apps.join(FOLDER)
    }

    fn package(&self) -> PathBuf {
        self.apps.join(PACKAGE)
    }

    pub fn ours(&self) -> PathBuf {
        self.folder().join(OURS)
    }

    pub fn state(&self) -> State {
        match () {
            // Spotify's updates bring a fresh package, and it wins over what lies there from before.
            _ if self.package().exists() => State::Plain,
            _ if self.ours().join("page.js").exists() => State::Ours,
            _ if self.folder().join("index.html").exists() => State::Others,
            _ => State::Missing,
        }
    }

    /// The package that belongs to this Spotify. Spicetify moves it into a place of its own.
    pub fn source(&self, version: &str, spicetify: &Path) -> Result<Vec<u8>> {
        if self.package().exists() {
            return std::fs::read(self.package());
        }
        // Spicetify writes more behind the version: `1.2.88.484.g3a9ab868`.
        let fits = |known: &str| !version.is_empty() && known.trim().strip_prefix(version).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
        let text = |file: PathBuf| std::fs::read_to_string(file).unwrap_or_default();
        if fits(&text(self.safe.join("version.txt"))) {
            return std::fs::read(self.safe.join(PACKAGE));
        }
        if text(spicetify.join("config-xpui.ini")).lines().filter_map(|line| line.split_once('=')).any(|(name, value)| name.trim() == "version" && fits(value)) {
            return std::fs::read(spicetify.join("Backup").join(PACKAGE));
        }
        Err(Error::new(ErrorKind::NotFound, "Spotify's own pages are missing. Install Spotify once more, then try again"))
    }

    /// Puts our part in, over pages that have plugins in them if there are some. `key` tells later which plugins those
    /// are. Spotify should be closed.
    pub fn put(&self, version: &str, source: &[u8], with_plugins: Option<&Path>, key: &str) -> Result<()> {
        let state = self.state();
        let fresh = self.apps.join("xpui.fresh");
        let _ = std::fs::remove_dir_all(&fresh);
        for entry in with_plugins.map_or_else(|| spa::read(source), |pages| files(pages, ""))? {
            let file = fresh.join(&entry.name);
            std::fs::create_dir_all(file.parent().unwrap_or(&fresh))?;
            std::fs::write(file, woven(&entry.name, entry.content)?)?;
        }
        std::fs::create_dir_all(fresh.join(OURS))?;
        std::fs::write(fresh.join(OURS).join("page.js"), script())?;
        std::fs::write(fresh.join(OURS).join(KEY), key)?;

        std::fs::create_dir_all(&self.safe)?;
        std::fs::write(self.safe.join(PACKAGE), source)?;
        std::fs::write(self.safe.join("version.txt"), version)?;
        let before = self.safe.join("before");
        if state != State::Ours {
            // An update has made it useless.
            let _ = std::fs::remove_dir_all(&before);
        }
        if state == State::Others {
            std::fs::rename(self.folder(), &before)?;
        } else if self.folder().exists() {
            // What the look needs moves along with it.
            if self.ours().exists() {
                for file in std::fs::read_dir(self.ours())?.flatten().filter(|file| file.file_name() != "page.js" && file.file_name() != KEY) {
                    let _ = std::fs::rename(file.path(), fresh.join(OURS).join(file.file_name()));
                }
            }
            std::fs::remove_dir_all(self.folder())?;
        }
        std::fs::rename(&fresh, self.folder())?;
        if self.package().exists() {
            std::fs::remove_file(self.package())?;
        }
        Ok(())
    }

    /// Leaves Spotify as it was before us.
    pub fn take_out(&self) -> Result<()> {
        if self.state() != State::Ours {
            return Ok(());
        }
        let (before, package) = (self.safe.join("before"), self.safe.join(PACKAGE));
        if !before.exists() {
            std::fs::copy(&package, self.package())?;
        }
        std::fs::remove_dir_all(self.folder())?;
        if before.exists() {
            std::fs::rename(before, self.folder())?;
        }
        for name in [PACKAGE, "version.txt"] {
            std::fs::remove_file(self.safe.join(name))?;
        }
        Ok(())
    }

    /// Whether our part was put in, even if an update of Spotify or of the suite came in between.
    pub fn is_wanted(&self) -> bool {
        self.safe.join("version.txt").exists()
    }

    /// Whether our part is there just as this program would put it in, with the plugins that `key` stands for.
    pub fn is_current(&self, key: &str) -> bool {
        let is_there = |name: &str, wanted: &str| std::fs::read_to_string(self.ours().join(name)).unwrap_or_default() == wanted;
        self.state() == State::Ours && is_there("page.js", &script()) && is_there(KEY, key)
    }
}

/// The script says which suite it is from, so that an older one is noticed.
fn script() -> String {
    format!("// {}\n{}", env!("CARGO_PKG_VERSION"), include_str!("inside/page.js"))
}

/// All files of a folder, named the way a package names them.
fn files(folder: &Path, before: &str) -> Result<Vec<spa::Entry>> {
    let mut all = Vec::new();
    for file in std::fs::read_dir(folder)? {
        let file = file?;
        let name = format!("{before}{}", file.file_name().to_string_lossy());
        if file.file_type()?.is_dir() {
            all.extend(files(&file.path(), &format!("{name}/"))?);
        } else {
            all.push(spa::Entry { content: std::fs::read(file.path())?, name });
        }
    }
    Ok(all)
}

fn woven(name: &str, content: Vec<u8>) -> Result<Vec<u8>> {
    let text = |content: Vec<u8>| String::from_utf8(content).map_err(|_| Error::new(ErrorKind::InvalidData, "Spotify's pages have changed too much"));
    if name == "index.html" {
        let page = text(content)?;
        let at = page.find("</head>").ok_or(Error::new(ErrorKind::InvalidData, "Spotify's pages have changed too much"))?;
        return Ok(format!("{}{HEAD}{}", &page[..at], &page[at..]).into_bytes());
    }
    if name.ends_with(".css") {
        return Ok(relight(&text(content)?).into_bytes());
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spa::tests::made;

    fn place(name: &str) -> (Place, PathBuf) {
        let base = std::env::temp_dir().join(format!("kmusic {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Apps")).unwrap();
        (Place { apps: base.join("Apps"), safe: base.join("safe") }, base)
    }

    fn package() -> Vec<u8> {
        made(&[("index.html", "<html><head></head><body></body></html>"), ("xpui.css", ".a{color:#fff}"), ("xpui.js", "let a")])
    }

    fn put(place: &Place, version: &str, spicetify: &Path) -> Result<()> {
        place.put(version, &place.source(version, spicetify)?, None, "")
    }

    #[test]
    fn plugins_come_from_a_folder() {
        let (place, base) = place("plugins");
        let pages = base.join("pages");
        std::fs::create_dir_all(pages.join("extensions")).unwrap();
        std::fs::write(pages.join("index.html"), "<head></head>").unwrap();
        std::fs::write(pages.join("extensions/a.js"), "let b").unwrap();
        std::fs::write(place.package(), package()).unwrap();
        place.put("1.2.3", &package(), Some(&pages), "a").unwrap();
        assert!(place.is_current("a") && !place.is_current("") && place.folder().join("extensions/a.js").exists() && !place.folder().join("xpui.js").exists());
        put(&place, "1.2.3", &base).unwrap();
        assert!(place.is_current("") && !place.folder().join("extensions").exists() && place.folder().join("xpui.js").exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_plain_spotify_is_dressed_and_undressed() {
        let (place, base) = place("plain");
        assert_eq!(place.state(), State::Missing);
        std::fs::write(place.package(), package()).unwrap();
        assert_eq!(place.state(), State::Plain);
        put(&place, "1.2.3", &base).unwrap();
        assert_eq!(place.state(), State::Ours);
        let read = |name: &str| std::fs::read_to_string(place.folder().join(name)).unwrap();
        assert!(read("index.html").contains("ksuite/page.js\"></script></head>") && read("xpui.css").contains("var(--k-ink,#fff)") && read("xpui.js") == "let a");

        std::fs::write(place.ours().join("back.gif"), "picture").unwrap();
        put(&place, "1.2.3", &base).unwrap();
        assert!(place.ours().join("back.gif").exists(), "a second time keeps the look's files");
        std::fs::write(place.package(), package()).unwrap();
        put(&place, "1.2.4", &base).unwrap();
        assert!(place.state() == State::Ours && place.ours().join("back.gif").exists(), "so does an update of Spotify");

        place.take_out().unwrap();
        assert!(place.state() == State::Plain && std::fs::read(place.package()).unwrap() == package() && !place.folder().exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    /// `cargo test -p kmusic the_real_one -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a Spotify with Spicetify on this PC; writes only to a folder of its own"]
    fn the_real_one() {
        let (place, base) = place("real");
        let source = crate::spotify::spicetify().join("Backup").join(PACKAGE);
        std::fs::copy(source, place.package()).unwrap();
        let began = std::time::Instant::now();
        put(&place, "1", &base).unwrap();
        let took = began.elapsed().as_millis();
        let count = |folder: &Path, sign: &str| std::fs::read_dir(folder).unwrap().flatten().filter(|file| file.path().extension().is_some_and(|kind| kind == "css")).map(|file| std::fs::read_to_string(file.path()).unwrap().matches(sign).count()).sum::<usize>();
        let names = ["ink", "quiet", "page", "card", "lift", "press", "line", "under", "accent"].map(|name| format!("{name} {}", count(&place.folder(), &format!("--k-{name},"))));
        println!("{took} ms, {names:?}, open and closing signs {} {}", count(&place.folder(), "{"), count(&place.folder(), "}"));
        println!("version {}", crate::spotify::version(&crate::spotify::program()));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn what_spicetify_made_comes_back() {
        let (place, base) = place("spicetify");
        let theirs = base.join("spicetify");
        std::fs::create_dir_all(theirs.join("Backup")).unwrap();
        std::fs::create_dir_all(place.folder()).unwrap();
        std::fs::write(place.folder().join("index.html"), "theirs").unwrap();
        std::fs::write(theirs.join("Backup/xpui.spa"), package()).unwrap();
        std::fs::write(theirs.join("config-xpui.ini"), "[Backup]\r\nversion = 1.2.88.484.g3a9ab868\r\nwith = 2").unwrap();
        assert_eq!(place.state(), State::Others);
        assert!(put(&place, "1.3.1", &theirs).is_err() && put(&place, "", &theirs).is_err() && place.state() == State::Others, "a package of another version isn't used");
        put(&place, "1.2.88.484", &theirs).unwrap();
        assert_eq!(place.state(), State::Ours);
        put(&place, "1.2.88.484", &theirs).unwrap();
        place.take_out().unwrap();
        assert_eq!((place.state(), std::fs::read_to_string(place.folder().join("index.html")).unwrap().as_str()), (State::Others, "theirs"));
        std::fs::remove_dir_all(base).unwrap();
    }
}
