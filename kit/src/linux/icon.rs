//! Icons of files, folders and programs, from the theme that the desktop uses.

use super::apps::{self, App};
use super::{folder, ini, kinds, looks, places, small};
use crate::canvas::Sprite;
pub use crate::squares::{fill_square, normalise};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use windows::Win32::UI::Shell::*;

/// Themes lean on each other, and in the end all of them on this one.
const LAST: &str = "hicolor";

/// A folder of icons that are made for one size or for a few.
struct Shelf {
    path: PathBuf,
    least: f32,
    most: f32,
}

/// The theme of the desktop, and those that help out where it has nothing.
struct Themes(Vec<Vec<Shelf>>);

fn homes() -> Vec<PathBuf> {
    let old = std::env::var_os("HOME").map(|home| Path::new(&home).join(".icons"));
    old.into_iter().chain(places::data().into_iter().map(|folder| folder.join("icons"))).collect()
}

/// The shelves of one theme, and the names of the themes that it leans on.
fn theme(name: &str, homes: &[PathBuf]) -> (Vec<Shelf>, Vec<String>) {
    let folders: Vec<PathBuf> = homes.iter().map(|home| home.join(name)).filter(|folder| folder.is_dir()).collect();
    let Some(text) = folders.iter().find_map(|folder| std::fs::read_to_string(folder.join("index.theme")).ok()) else { return Default::default() };
    let parts = ini::parts(&text);
    let list = |name: &str| parts.get("Icon Theme").and_then(|about| about.get(name)).map(|all| all.split(',').map(str::trim).filter(|one| !one.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
    let shelves = list("Directories").into_iter().chain(list("ScaledDirectories")).flat_map(|own| {
        let about = parts.get(own);
        let number = |name: &str| about.and_then(|about| about.get(name)).and_then(|number| number.parse::<f32>().ok());
        let (size, scale) = (number("Size").unwrap_or(48.0), number("Scale").unwrap_or(1.0));
        let (least, most) = match about.and_then(|about| about.get("Type")) {
            Some(&"Fixed") => (size, size),
            Some(&"Scalable") => (number("MinSize").unwrap_or(size), number("MaxSize").unwrap_or(size)),
            _ => {
                let more = number("Threshold").unwrap_or(2.0);
                (size - more, size + more)
            }
        };
        folders.iter().map(move |folder| Shelf { path: folder.join(own), least: least * scale, most: most * scale })
    }).collect();
    (shelves, list("Inherits").into_iter().map(String::from).collect())
}

impl Themes {
    fn of(first: Vec<String>, homes: &[PathBuf]) -> Self {
        let (mut waiting, mut known, mut all) = (first, Vec::new(), Vec::new());
        while !waiting.is_empty() {
            let name = waiting.remove(0);
            if name == LAST || known.contains(&name) {
                continue;
            }
            let (shelves, more) = theme(&name, homes);
            known.push(name);
            all.push(shelves);
            waiting.splice(0..0, more);
        }
        all.push(theme(LAST, homes).0);
        Self(all)
    }

    /// The file of an icon that comes closest to a size.
    fn find(&self, names: &[String], size: f32) -> Option<PathBuf> {
        for shelves in &self.0 {
            for name in names {
                let fits = |shelf: &Shelf| {
                    // Making a small one larger looks worse than the other way round.
                    if size < shelf.least { shelf.least - size } else { (size - shelf.most).max(0.0) * 8.0 }
                };
                let there = shelves.iter().flat_map(|shelf| ["svg", "png"].map(|ending| (fits(shelf), shelf.path.join(format!("{name}.{ending}")))));
                let best = there.filter(|(_, path)| path.is_file()).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, path)) = best {
                    return Some(path);
                }
            }
        }
        None
    }
}

/// The file behind a name of the theme, or behind the first of these names that is known.
pub fn find(names: &[String], size: f32) -> Option<PathBuf> {
    static THEMES: Mutex<Option<(Vec<String>, Themes)>> = Mutex::new(None);
    static LOOSE: OnceLock<Vec<PathBuf>> = OnceLock::new();
    // A name may also be a file.
    if let Some(path) = names.iter().map(PathBuf::from).find(|path| path.is_absolute() && path.is_file()) {
        return Some(path);
    }
    let wanted = looks::icon_themes();
    let mut kept = THEMES.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.as_ref().is_none_or(|(names, _)| *names != wanted) {
        *kept = Some((wanted.clone(), Themes::of(wanted, &homes())));
    }
    let found = kept.as_ref().and_then(|(_, themes)| themes.find(names, size));
    let loose = LOOSE.get_or_init(|| homes().into_iter().chain(places::data().into_iter().map(|folder| folder.join("pixmaps"))).collect());
    found.or_else(|| names.iter().flat_map(|name| loose.iter().flat_map(move |folder| ["svg", "png"].map(|ending| folder.join(format!("{name}.{ending}"))))).find(|path| path.is_file()))
}

/// The first of these icons that there is, by their names in the theme.
pub fn named(names: &[String], size: i32) -> Option<Sprite> {
    drawn(&find(names, size as f32)?, size)
}

/// A file with a picture as an icon.
pub fn drawn(path: &Path, size: i32) -> Option<Sprite> {
    let bytes = std::fs::read(path).ok()?;
    let side = size.max(1) as usize;
    if path.extension().is_some_and(|ending| ending == "svg" || ending == "svgz") {
        return lines(&bytes, side);
    }
    let picture = small::squared(crate::pictures::read(&bytes)?);
    Some(if picture.size == side { picture } else { fill_square(&picture, side) })
}

/// A picture made of lines, which are as sharp in every size.
pub fn lines(bytes: &[u8], side: usize) -> Option<Sprite> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let grow = side as f32 / w.max(h);
    let mut picture = tiny_skia::Pixmap::new(side as u32, side as u32)?;
    let place = tiny_skia::Transform::from_scale(grow, grow).post_translate((side as f32 - w * grow) / 2.0, (side as f32 - h * grow) / 2.0);
    resvg::render(&tree, place, &mut picture.as_mut());
    // Some drawings consist of what can't be drawn here, such as written words.
    let shows = picture.data().iter().any(|part| *part != 0);
    shows.then(|| Sprite::new(side, picture.data().chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect()))
}

/// The names that the icon of a file or folder may have.
fn names_of(path: &Path) -> Vec<String> {
    let kind = kinds::of(path);
    if kind == "application/x-desktop" {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let own = ini::parts(&text).get("Desktop Entry").and_then(|about| about.get("Icon")).map(|name| bare(name));
        return own.into_iter().chain(["application-x-executable".into()]).collect();
    }
    if kind != kinds::FOLDER {
        return kinds::icons(&kind);
    }
    let special: [(windows::core::GUID, &[&str]); 7] = [
        (FOLDERID_Profile, &["user-home"]),
        (FOLDERID_Desktop, &["user-desktop"]),
        (FOLDERID_Documents, &["folder-documents"]),
        (FOLDERID_Downloads, &["folder-download", "folder-downloads"]),
        (FOLDERID_Music, &["folder-music"]),
        (FOLDERID_Pictures, &["folder-pictures", "folder-image", "folder-images"]),
        (FOLDERID_Videos, &["folder-videos", "folder-video"]),
    ];
    let own = special.iter().find(|(which, _)| folder::known(which).is_some_and(|own| own == path)).map_or(&[][..], |(_, names)| names);
    own.iter().chain(&["folder", "inode-directory"]).map(|name| name.to_string()).collect()
}

/// Some programs write the ending of a file behind the name of their icon.
fn bare(name: &str) -> String {
    let short = [".png", ".svg", ".xpm"].iter().find_map(|ending| name.strip_suffix(ending));
    short.filter(|_| !name.starts_with('/')).unwrap_or(name).into()
}

/// The icon of a file or folder. One that is not there looks like its kind if it lies in an archive.
pub fn load(path: &str, size: i32) -> Option<Sprite> {
    let path = Path::new(path);
    let is_in_archive = || path.ancestors().skip(1).any(Path::is_file);
    if !path.exists() && !is_in_archive() {
        return None;
    }
    named(&names_of(path), size)
}

/// A preview of a picture, or of whatever another program has made one of.
pub fn thumbnail(path: &str, size: i32) -> Option<Sprite> {
    small::preview(Path::new(path), size)
}

/// What themes have for the programs of the suite.
const OWN: [(&str, &[&str]); 16] = [
    ("kcalc", &["accessories-calculator"]),
    ("kclock", &["preferences-system-time", "clock", "org.gnome.clocks"]),
    ("kfiles", &["system-file-manager", "folder"]),
    ("kget", &["system-software-install", "package-x-generic"]),
    ("knote", &["accessories-text-editor", "text-x-generic"]),
    ("kpaint", &["applications-graphics", "image-x-generic"]),
    ("kplay", &["multimedia-video-player", "applications-multimedia", "video-x-generic"]),
    ("kprint", &["printer"]),
    ("kread", &["document-viewer", "application-pdf", "x-office-document"]),
    ("kscan", &["scanner"]),
    ("ksettings", &["preferences-system", "systemsettings"]),
    ("kshell", &["start-here", "user-desktop"]),
    ("ktask", &["utilities-system-monitor"]),
    ("kterm", &["utilities-terminal", "terminal"]),
    ("kview", &["image-viewer", "multimedia-photo-viewer", "image-x-generic"]),
    ("kwrite", &["x-office-document", "office-document"]),
];

/// The icon of a program, which is called as the program is.
pub fn of_program(path: &str, size: i32) -> Option<Sprite> {
    let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
    let given = OWN.iter().find(|(own, _)| *own == name).map_or(&[][..], |(_, names)| names);
    let own = named(&std::iter::once(format!("ksuite-{name}")).chain(given.iter().map(|name| name.to_string())).collect::<Vec<_>>(), size);
    own.or_else(|| of_app(&apps::of_program(path)?, size)).or_else(|| named(&[name], size))
}

pub fn of_app(app: &App, size: i32) -> Option<Sprite> {
    let picture = app.picture();
    if picture.starts_with('/') { drawn(Path::new(&picture), size) } else { named(&[bare(&picture)], size) }
}

/// The icon that all files with this ending have.
pub fn of_ending(ending: &str, size: i32) -> Option<Sprite> {
    let kind = kinds::of_name(&format!("x{ending}")).filter(|_| ending.starts_with('.')).unwrap_or(kinds::ANYTHING);
    named(&kinds::icons(kind), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_gives_what_fits_best_and_asks_the_others() {
        let home = std::env::temp_dir().join(format!("kit icons {}", std::process::id()));
        let put = |path: &str, what: &[u8]| {
            let path = home.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, what).unwrap();
        };
        put("own/index.theme", b"[Icon Theme]\nInherits=other\nDirectories=16/apps,48/apps,any/apps\n[16/apps]\nSize=16\nType=Fixed\n[48/apps]\nSize=48\n[any/apps]\nSize=128\nMinSize=64\nMaxSize=512\nType=Scalable\n");
        put("other/index.theme", b"[Icon Theme]\nDirectories=32/apps\n[32/apps]\nSize=32\n");
        put("hicolor/index.theme", b"[Icon Theme]\nDirectories=32/apps\n[32/apps]\nSize=32\n");
        for path in ["own/16/apps/a.png", "own/48/apps/a.png", "own/any/apps/a.svg", "other/32/apps/b.png", "hicolor/32/apps/b.png", "hicolor/32/apps/c.png"] {
            put(path, b"");
        }
        let themes = Themes::of(vec!["own".into(), "missing".into()], &[home.clone()]);
        let find = |names: &[&str], size| themes.find(&names.iter().map(|name| name.to_string()).collect::<Vec<_>>(), size).map(|path| path.strip_prefix(&home).unwrap().to_string_lossy().into_owned()).unwrap_or_default();
        assert_eq!([find(&["a"], 16.0), find(&["a"], 20.0), find(&["a"], 46.0), find(&["a"], 200.0)], ["own/16/apps/a.png", "own/48/apps/a.png", "own/48/apps/a.png", "own/any/apps/a.svg"].map(String::from));
        assert_eq!([find(&["b"], 32.0), find(&["c", "b"], 32.0), find(&["nothing", "c"], 32.0), find(&["nothing"], 32.0)], ["other/32/apps/b.png", "other/32/apps/b.png", "hicolor/32/apps/c.png", ""].map(String::from));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn lines_become_pixels() {
        let red = lines(b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='2'><rect width='4' height='2' fill='#f00'/></svg>", 8).unwrap();
        assert_eq!((red.size, red.px[0], red.px[8 * 4 + 4]), (8, 0, 0xFFFF_0000));
        assert!(lines(b"nothing", 8).is_none());
    }
}
