//! The files of a package, and the three ways to wrap them up.

use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Result, Write};
use std::time::{SystemTime, UNIX_EPOCH};

const NAME: &str = "ksuite";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const ABOUT: &str = "A bar, Start, Files and everyday programs in one look";
const MORE: &str = "A bar with Start, Files, Settings, Write, Notepad, Photos, Paint, Player,\n Terminal, Task Manager and a dozen more, for desktops with Wayland or X11. They\n bring along everything they need.";
const SITE: &str = "https://github.com/orangeapple5021621/ksuite";
const MAKER: &str = "orangeapple5021621 <301081538+orangeapple5021621@users.noreply.github.com>";

pub enum Item {
    File(Vec<u8>),
    Program(Vec<u8>),
    Link(String),
}

impl Item {
    fn mode(&self) -> u32 {
        match self {
            Self::File(_) => 0o644,
            Self::Program(_) => 0o755,
            Self::Link(_) => 0o777,
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Self::File(bytes) | Self::Program(bytes) => bytes,
            Self::Link(_) => &[],
        }
    }
}

#[derive(Default)]
pub struct Tree(BTreeMap<String, Item>);

type Package = (String, Vec<u8>);

impl Tree {
    /// `path` counts from the root of the system.
    pub fn add(&mut self, path: String, item: Item) {
        self.0.insert(path, item);
    }

    fn size(&self) -> usize {
        self.0.values().map(|item| item.bytes().len()).sum()
    }

    fn folders(&self) -> BTreeSet<String> {
        let above = |path: &String| path.match_indices('/').map(|(at, _)| path[..at].to_string()).collect::<Vec<_>>();
        self.0.keys().flat_map(above).collect()
    }

    /// Everything as a packed `tar`, after the files that say something about the package itself.
    fn packed(&self, before: &[(&str, Vec<u8>)], root: &str) -> Result<Vec<u8>> {
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
        for (name, bytes) in before {
            put(&mut tar, name, &Item::File(bytes.clone()))?;
        }
        for folder in self.folders() {
            let mut header = header(0o755);
            header.set_entry_type(tar::EntryType::Directory);
            tar.append_data(&mut header, format!("{root}{folder}/"), &[][..])?;
        }
        for (path, item) in &self.0 {
            put(&mut tar, &format!("{root}{path}"), item)?;
        }
        tar.into_inner()?.finish()
    }

    /// https://manpages.debian.org/stable/dpkg-dev/deb.5.en.html
    pub fn for_debian(&self) -> Result<Package> {
        let about = format!(
            "Package: {NAME}\nVersion: {VERSION}\nArchitecture: amd64\nMaintainer: {MAKER}\nInstalled-Size: {}\nRecommends: xdg-utils\nSuggests: pkexec, ffmpeg, tesseract-ocr, sane-utils\nSection: x11\nPriority: optional\nHomepage: {SITE}\nDescription: {ABOUT}\n {MORE}\n",
            self.size().div_ceil(1024)
        );
        let control = Self::default().packed(&[("./control", about.into())], "")?;
        let parts = [("debian-binary", b"2.0\n".to_vec()), ("control.tar.gz", control), ("data.tar.gz", self.packed(&[], "./")?)];
        let mut file = b"!<arch>\n".to_vec();
        for (name, bytes) in parts {
            write!(file, "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", now(), 0, 0, 100644, bytes.len())?;
            file.extend(&bytes);
            // Every part begins at an even place.
            file.extend(std::iter::repeat_n(b'\n', bytes.len() % 2));
        }
        Ok((format!("{NAME}_{VERSION}_amd64.deb"), file))
    }

    /// https://man.archlinux.org/man/PKGBUILD.5 and https://wiki.archlinux.org/title/Creating_packages
    pub fn for_arch(&self) -> Result<Package> {
        let about = format!(
            "pkgname = {NAME}\npkgbase = {NAME}\nxdata = pkgtype=pkg\npkgver = {VERSION}-1\npkgdesc = {ABOUT}\nurl = {SITE}\nbuilddate = {}\npackager = {MAKER}\nsize = {}\narch = x86_64\nlicense = MIT\noptdepend = xdg-utils: open files and addresses with other programs\noptdepend = polkit: change what only an administrator may\noptdepend = ffmpeg: play and record films, and show pictures of them in Files\noptdepend = tesseract: copy text off the screen\noptdepend = sane: take pages from a scanner\n",
            now(), self.size()
        );
        let list = self.list(about.as_bytes())?;
        Ok((format!("{NAME}-{VERSION}-1-x86_64.pkg.tar.gz"), self.packed(&[(".PKGINFO", about.into()), (".MTREE", list)], "")?))
    }

    pub fn for_all(&self) -> Result<Package> {
        Ok((format!("{NAME}-{VERSION}-linux-x86_64.tar.gz"), self.packed(&[], "./")?))
    }

    /// What `pacman -Qkk` compares the installed files with.
    /// https://man.archlinux.org/man/mtree.5
    fn list(&self, about: &[u8]) -> Result<Vec<u8>> {
        let now = now();
        let mut all = GzEncoder::new(Vec::new(), Compression::best());
        let file = |path: &str, mode: u32, bytes: &[u8]| {
            let sum: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
            format!("./{path} time={now}.0 mode={mode:o} size={} type=file sha256digest={sum}\n", bytes.len())
        };
        write!(all, "#mtree\n/set type=file uid=0 gid=0 mode=644\n{}", file(".PKGINFO", 0o644, about))?;
        for folder in self.folders() {
            writeln!(all, "./{folder} time={now}.0 mode=755 type=dir")?;
        }
        for (path, item) in &self.0 {
            match item {
                Item::Link(to) => writeln!(all, "./{path} time={now}.0 mode=777 type=link link={to}")?,
                _ => write!(all, "{}", file(path, item.mode(), item.bytes()))?,
            }
        }
        all.finish()
    }
}

fn header(mode: u32) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_mode(mode);
    header.set_mtime(now());
    (header.set_uid(0), header.set_gid(0), header.set_size(0));
    let _ = (header.set_username("root"), header.set_groupname("root"));
    header
}

fn put(tar: &mut tar::Builder<impl Write>, path: &str, item: &Item) -> Result<()> {
    let mut header = header(item.mode());
    if let Item::Link(to) = item {
        header.set_entry_type(tar::EntryType::Symlink);
        return tar.append_link(&mut header, path, to);
    }
    header.set_size(item.bytes().len() as u64);
    tar.append_data(&mut header, path, item.bytes())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
