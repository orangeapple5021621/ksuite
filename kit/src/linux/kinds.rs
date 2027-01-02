//! What kind a file is, by the lists that every Linux desktop shares.

use super::places;
use std::collections::HashMap;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::OnceLock;

pub const FOLDER: &str = "inode/directory";
pub const TEXT: &str = "text/plain";
pub const ANYTHING: &str = "application/octet-stream";
pub const PROGRAM: &str = "application/x-executable";

#[derive(Default)]
struct Lists {
    /// By the end of a name, such as "tar.gz", or the whole name after a slash, such as "/makefile".
    names: HashMap<String, (u32, String)>,
    /// What is one only with these very letters: "C".
    strict: HashMap<String, (u32, String)>,
    icons: HashMap<String, String>,
    rough_icons: HashMap<String, String>,
    parents: HashMap<String, String>,
    other_names: HashMap<String, String>,
}

fn pairs(file: &str, between: char) -> HashMap<String, String> {
    let mut all = HashMap::new();
    // The user's own come first, and the first one counts.
    for folder in places::data() {
        let text = std::fs::read_to_string(folder.join("mime").join(file)).unwrap_or_default();
        for (name, other) in text.lines().filter_map(|line| line.split_once(between)) {
            all.entry(name.to_string()).or_insert_with(|| other.trim().to_string());
        }
    }
    all
}

fn lists() -> &'static Lists {
    static LISTS: OnceLock<Lists> = OnceLock::new();
    LISTS.get_or_init(|| {
        let mut all = Lists { icons: pairs("icons", ':'), rough_icons: pairs("generic-icons", ':'), parents: pairs("subclasses", ' '), other_names: pairs("aliases", ' '), ..Lists::default() };
        for folder in places::data() {
            let text = std::fs::read_to_string(folder.join("mime/globs2")).unwrap_or_default();
            text.lines().filter(|line| !line.starts_with('#')).for_each(|line| all.learn(line));
        }
        all
    })
}

impl Lists {
    /// A line such as "50:image/png:*.png".
    fn learn(&mut self, line: &str) {
        let mut parts = line.split(':');
        let (Some(Ok(weight)), Some(kind), Some(name)) = (parts.next().map(str::parse), parts.next(), parts.next()) else { return };
        let is_strict = parts.next().is_some_and(|flags| flags.split(',').any(|flag| flag == "cs"));
        let name = name.strip_prefix("*.").map(String::from).unwrap_or_else(|| format!("/{name}"));
        // Few have other signs for "anything" in them, and nobody misses those.
        if name.contains(['*', '?', '[']) {
            return;
        }
        let (list, name) = if is_strict { (&mut self.strict, name) } else { (&mut self.names, name.to_lowercase()) };
        let known = list.entry(name).or_insert_with(|| (0, String::new()));
        if weight > known.0 {
            *known = (weight, kind.into());
        }
    }

    fn by_name(&self, name: &str) -> Option<&str> {
        let small = name.to_lowercase();
        let ends = |name: &str| -> Vec<String> { [format!("/{name}")].into_iter().chain(name.match_indices('.').map(|(at, _)| name[at + 1..].to_string())).collect() };
        let strict = ends(name).into_iter().filter_map(|end| Some((&self.strict.get(&end)?, end.len())).map(|(found, long)| (found.0, long, &found.1)));
        let usual = ends(&small).into_iter().filter_map(|end| self.names.get(&end).map(|found| (found.0, end.len(), &found.1)));
        let found = strict.max_by_key(|found| (found.0, found.1)).or_else(|| usual.max_by_key(|found| (found.0, found.1)))?;
        Some(found.2)
    }
}

/// The kind of files with this name, whether there is one or not.
pub fn of_name(name: &str) -> Option<&'static str> {
    lists().by_name(name)
}

/// What a file or a folder is, such as "image/png".
pub fn of(path: &Path) -> String {
    let about = std::fs::metadata(path);
    if about.as_ref().is_ok_and(|about| about.is_dir()) {
        return FOLDER.into();
    }
    if let Some(kind) = path.file_name().and_then(|name| of_name(&name.to_string_lossy())) {
        return kind.into();
    }
    let mut head = Vec::new();
    let _ = std::fs::File::open(path).and_then(|file| file.take(1024).read_to_end(&mut head));
    let is_text = std::str::from_utf8(&head).map_or_else(|error| error.error_len().is_none(), |_| true) && !head.contains(&0);
    match &head[..] {
        [0x7F, b'E', b'L', b'F', ..] => PROGRAM,
        [b'#', b'!', ..] if about.is_ok_and(|about| about.permissions().mode() & 0o111 != 0) => "application/x-shellscript",
        _ if is_text => TEXT,
        _ => ANYTHING,
    }.into()
}

/// The names of icons that fit a kind, the best one first.
pub fn icons(kind: &str) -> Vec<String> {
    let lists = lists();
    let rough = kind.split('/').next().unwrap_or_default();
    [lists.icons.get(kind).cloned(), Some(kind.replace('/', "-")), lists.rough_icons.get(kind).cloned(), Some(format!("{rough}-x-generic")), Some("unknown".into()), Some("text-x-generic".into())].into_iter().flatten().collect()
}

/// Everything that a kind is as well: a program in C is a text, too.
pub fn wider(kind: &str) -> Vec<String> {
    let lists = lists();
    let kind = lists.other_names.get(kind).cloned().unwrap_or_else(|| kind.into());
    let mut all = vec![kind];
    while let Some(parent) = lists.parents.get(&all[all.len() - 1]).filter(|parent| !all.contains(parent)) {
        all.push(parent.clone());
    }
    if all[0].starts_with("text/") && !all.iter().any(|kind| kind == TEXT) {
        all.push(TEXT.into());
    }
    all
}

/// What people call a kind, such as "PNG image".
pub fn words(kind: &str) -> Option<String> {
    places::data().iter().find_map(|folder| {
        let text = std::fs::read_to_string(folder.join("mime").join(format!("{kind}.xml"))).ok()?;
        let (_, rest) = text.split_once("<comment>")?;
        rest.split_once("</comment>").map(|(words, _)| words.replace("&amp;", "&"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_and_the_strictest_name_counts() {
        let mut all = Lists::default();
        for line in ["50:image/png:*.png", "50:application/gzip:*.gz", "50:application/x-compressed-tar:*.tar.gz", "50:text/x-csrc:*.c", "50:text/x-c++src:*.C:cs", "50:text/x-makefile:makefile", "10:text/x-readme:readme*", "40:image/other:*.png", "nonsense"] {
            all.learn(line);
        }
        let of = |name| all.by_name(name).unwrap_or("none");
        assert_eq!([of("a.PNG"), of("b.tar.gz"), of("b.x.gz"), of("c.c"), of("c.C"), of("Makefile"), of("png"), of("x.nothing")],
            ["image/png", "application/x-compressed-tar", "application/gzip", "text/x-csrc", "text/x-c++src", "text/x-makefile", "none", "none"]);
    }
}
