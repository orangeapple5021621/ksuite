//! Keeps advertising, tracking and cookie questions off the pages. The rules come from the lists that the
//! best known blockers use. One program turns them into a file, and every page looks things up in that same
//! file in memory, without a copy of its own.

pub mod lists;
mod map;
mod page;
mod pauses;

use adblock::request::Request;
use adblock::resources::{InMemoryResourceStorage, Resource, ResourceImpl, ResourceStorageBackend};
use adblock::Engine;
use map::Map;
pub use page::{hide, Page, SCRIPT};
pub use pauses::{site, Pauses};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const RULES: &str = "rules.dat";
const SCRIPTS: &str = "scripts.txt";

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Fine,
    Blocked,
    /// Blocked, and the page gets this harmless piece instead so that it does not break: a `data:` address.
    Replaced(String),
    /// Fine without the part of the address that only follows people around.
    Shorter(String),
}

pub struct Shield {
    engine: Engine,
}

impl Shield {
    /// `folder` holds the newest rules, `program` what came with the browser.
    pub fn open(folder: &Path, program: &Path) -> Option<Self> {
        let mut engine = Engine::default();
        // Safety: a new version of the file takes the place of the old one, which is never written to.
        unsafe { engine.deserialize_from_owner(Map::open(&newest(folder)?)?) }.ok()?;
        engine.use_resource_storage(Scripts(Arc::new(Map::open(&program.join(SCRIPTS))?)));
        Some(Self { engine })
    }

    /// Judges one request of a page. `kind` is one of the types that the lists know, such as "script".
    pub fn judge(&self, address: &str, page: &str, kind: &str, method: &str) -> Verdict {
        let Ok(request) = Request::new(address, page, kind, method) else { return Verdict::Fine };
        let found = self.engine.check_network_request(&request);
        match (found.should_block(), found.redirect, found.rewritten_url) {
            (true, Some(instead), _) => Verdict::Replaced(instead),
            (true, None, _) => Verdict::Blocked,
            (false, _, Some(shorter)) => Verdict::Shorter(shorter),
            _ => Verdict::Fine,
        }
    }

    pub fn page(&self, address: &str) -> Page {
        Page::new(self.engine.url_cosmetic_resources(address))
    }

    /// What to hide because of the classes and ids that turned up on a page.
    pub fn hides(&self, page: &Page, classes: &[String], ids: &[String]) -> Vec<String> {
        self.engine.hidden_class_id_selectors(classes, ids, &page.exceptions)
    }
}

/// The scripts and stand-ins that rules refer to by name, one per line.
struct Scripts(Arc<Map>);

impl ResourceStorageBackend for Scripts {
    fn get_resource(&self, name: &str) -> Option<ResourceImpl> {
        let text = std::str::from_utf8(self.0.as_ref().as_ref()).ok()?;
        let mut lines = text.lines().filter_map(|line| line.split_once('\t'));
        let (_, found) = lines.find(|(names, _)| names.split(' ').any(|known| known == name))?;
        let resource: Resource = serde_json::from_str(found).ok()?;
        InMemoryResourceStorage::from_resources([resource]).get_resource(name)
    }
}

/// A file in use cannot be replaced, so every version has a number.
fn versions(folder: &Path) -> Vec<(u32, PathBuf)> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let number = |file: std::fs::DirEntry| Some((file.file_name().to_str()?.strip_suffix(RULES)?.trim_end().parse().ok()?, file.path()));
    let mut found: Vec<_> = files.filter_map(number).collect();
    found.sort();
    found
}

pub fn newest(folder: &Path) -> Option<PathBuf> {
    Some(versions(folder).pop()?.1)
}

/// Puts new rules in place. Older ones go as soon as no page uses them any more.
fn save(folder: &Path, rules: &[u8]) -> std::io::Result<()> {
    let old = versions(folder);
    let next = old.last().map_or(1, |(number, _)| number + 1);
    let draft = folder.join("draft");
    std::fs::write(&draft, rules)?;
    std::fs::rename(draft, folder.join(format!("{next} {RULES}")))?;
    old.iter().for_each(|(_, file)| _ = std::fs::remove_file(file));
    Ok(())
}

#[cfg(test)]
mod tests;
