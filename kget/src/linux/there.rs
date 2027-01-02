//! What is on this PC, and what the lists have to say about it.

use super::catalogue::{system, Catalogue, WHOLE};
use super::flatpak::{self, Home};
use super::tool::{Newer, Tool};
use kit::apps::{self, App};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Package,
    Flatpak(Home),
    /// Everything that the tool of the system has installed.
    Whole,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct There {
    pub name: String,
    pub maker: String,
    pub version: String,
    /// For `Shelf`.
    pub icon: String,
    /// What it is called in the list, if that knows it, and the newer version it has.
    pub id: Option<String>,
    pub newer: Option<String>,
    pub kind: Kind,
    /// What its tool calls it.
    pub package: String,
    /// What opens it.
    file: Option<PathBuf>,
    /// For all at once, what would be renewed.
    sum: String,
}

impl There {
    /// Whether it is the same as this one, looked at again later.
    pub fn is(&self, other: &Self) -> bool {
        self.package == other.package && self.kind == other.kind
    }

    /// The system is put together from thousands of packages, and only some of them are for people.
    pub fn is_program(&self) -> bool {
        self.file.is_some() || matches!(self.kind, Kind::Flatpak(_))
    }

    /// Packages are made for each other, so they are renewed together and not one by one.
    pub fn is_outdated(&self) -> bool {
        self.newer.is_some() && self.kind != Kind::Package
    }

    /// From which version to which it would go.
    pub fn change(&self) -> String {
        if self.kind == Kind::Whole {
            return self.sum.clone();
        }
        match self.newer.as_deref().unwrap_or_default() {
            "" => "There is a newer one".into(),
            new if self.version.is_empty() || new == self.version => format!("{new}, made anew"),
            new => format!("{} to {new}", self.version),
        }
    }

    /// Why it cannot be renewed by itself.
    pub fn stays(&self) -> Option<&'static str> {
        (self.kind == Kind::Package).then_some("It is renewed together with the system")
    }

    /// Whether the person may say that it shall stay as it is.
    pub fn may_stay(&self) -> bool {
        matches!(self.kind, Kind::Flatpak(_))
    }

    pub fn may_go(&self) -> bool {
        self.kind != Kind::Whole
    }

    /// What happens if it is removed.
    pub fn farewell(&self) -> String {
        const STAYS: &str = "Its settings may stay on this PC.";
        let others = match (&self.kind, Tool::here()) {
            (Kind::Package, Some(tool)) => tool.without(&self.package),
            _ => Ok(Vec::new()),
        };
        match others {
            Ok(others) if others.is_empty() => STAYS.into(),
            Ok(others) => format!("{} removed with it: {}. {STAYS}", if others.len() == 1 { "This is" } else { "These are" }, some(&others, 12)),
            Err(why) => format!("This may not work. {why}."),
        }
    }

    /// Where it lies, if that is worth a word.
    pub fn place(&self) -> Option<&'static str> {
        match &self.kind {
            Kind::Flatpak(home) if !home.is_for_all => Some("Your own folder, so nobody else on this PC has it"),
            Kind::Flatpak(_) => Some("A place of its own, apart from the system"),
            _ => None,
        }
    }

    /// The menu opens it.
    pub fn link(&self) -> Option<PathBuf> {
        self.file.clone()
    }
}

/// The first of them, and how many more there are.
fn some(all: &[String], most: usize) -> String {
    match all.len().saturating_sub(most) {
        0 | 1 if all.len() > 1 => format!("{} and {}", all[..all.len() - 1].join(", "), all[all.len() - 1]),
        0 | 1 => all.join(""),
        more => format!("{} and {more} more", all[..most].join(", ")),
    }
}

/// Everything that is installed, by name.
pub fn all(all: &Catalogue) -> Vec<There> {
    apps::forget();
    let apps = apps::all();
    let shown: Vec<&App> = apps.iter().filter(|app| app.is_shown).collect();
    let Some(tool) = Tool::here() else { return by_name(flatpaks(&shown)) };
    let (packages, newer, owners, mut found) = std::thread::scope(|scope| {
        let packages = scope.spawn(|| tool.there());
        let newer = scope.spawn(|| tool.newer());
        let owners = scope.spawn(|| tool.owners(&shown.iter().filter(|app| app.file.starts_with("/usr")).map(|app| app.file.clone()).collect::<Vec<_>>()));
        let flatpaks = flatpaks(&shown);
        (packages.join().unwrap_or_default(), newer.join().unwrap_or_default(), owners.join().unwrap_or_default(), flatpaks)
    });
    found.extend(system_of(&newer));
    found.extend(of_packages(all, packages, &newer, &owners, &shown));
    by_name(found)
}

fn by_name(mut all: Vec<There>) -> Vec<There> {
    all.sort_by_cached_key(|one| (one.kind != Kind::Whole, one.name.to_lowercase()));
    all
}

fn of_packages(all: &Catalogue, packages: HashMap<String, String>, newer: &[Newer], owners: &[(String, PathBuf)], shown: &[&App]) -> Vec<There> {
    let newer: HashMap<&str, &str> = newer.iter().map(|one| (one.name.as_str(), one.new.as_str())).collect();
    let mut by_package: HashMap<&str, Vec<&App>> = HashMap::new();
    for (package, file) in owners {
        by_package.entry(package).or_default().extend(shown.iter().find(|app| app.file == *file));
    }
    packages.into_iter().map(|(package, version)| {
        let entry = all.named(&package);
        let own = by_package.remove(package.as_str()).unwrap_or_default();
        let called = entry.filter(|entry| entry.is_app()).map(|entry| entry.name.as_str());
        let is_main = |app: &&&App| (Some(app.name.as_str()) == called, app.id.to_lowercase().ends_with(&package), std::cmp::Reverse(app.name.len()));
        let main = own.iter().max_by_key(is_main);
        let name = match (&own[..], called) {
            ([one], _) => one.name.clone(),
            (_, Some(called)) => called.into(),
            _ => package.clone(),
        };
        There {
            name,
            icon: main.map_or_else(String::new, |app| app.picture()),
            file: main.map(|app| app.file.clone()),
            id: entry.map(|entry| entry.id.clone()),
            newer: newer.get(package.as_str()).map(|new| new.to_string()),
            version,
            package,
            ..There::default()
        }
    }).collect()
}

/// One line for everything that the system would renew at once.
fn system_of(newer: &[Newer]) -> Option<There> {
    let names: Vec<String> = newer.iter().map(|one| one.name.clone()).collect();
    let sum = format!("{}: {}", if newer.len() == 1 { "One package".into() } else { format!("{} packages", newer.len()) }, some(&names, 3));
    (!newer.is_empty()).then(|| There {
        name: "The system and its programs".into(),
        version: system(),
        icon: "system-software-update".into(),
        id: Some(WHOLE.into()),
        newer: Some(String::new()),
        kind: Kind::Whole,
        sum,
        ..There::default()
    })
}

fn flatpaks(shown: &[&App]) -> Vec<There> {
    let installed = flatpak::installed();
    let newer: HashMap<String, String> = if installed.is_empty() { HashMap::new() } else { flatpak::newer().into_iter().collect() };
    installed.into_iter().map(|one| {
        let app = shown.iter().find(|app| app.id == one.id);
        There {
            icon: app.map_or_else(|| one.id.clone(), |app| app.picture()),
            file: app.map(|app| app.file.clone()),
            newer: newer.get(&one.id).cloned(),
            id: Some(one.id.clone()),
            name: one.name,
            version: one.version,
            kind: Kind::Flatpak(one.home),
            package: one.id,
            ..There::default()
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lists_are_kept_short() {
        let names = |count: usize| (0..count).map(|at| format!("p{at}")).collect::<Vec<_>>();
        assert_eq!((some(&names(1), 3), some(&names(2), 3), some(&names(4), 3), some(&names(9), 3)), ("p0".into(), "p0 and p1".into(), "p0, p1, p2 and p3".into(), "p0, p1, p2 and 6 more".into()));
    }

    #[test]
    fn packages_are_renewed_together() {
        let newer = [Newer { name: "a".into(), old: "1".into(), new: "2".into() }];
        let mut app = App::default();
        (app.id, app.name, app.file, app.is_shown) = ("org.a".into(), "The A".into(), "/usr/share/applications/org.a.desktop".into(), true);
        let packages = [("a", "1"), ("b", "1")].map(|(name, version)| (name.to_string(), version.to_string())).into();
        let found = by_name(of_packages(&Catalogue::default(), packages, &newer, &[("a".into(), app.file.clone())], &[&app]).into_iter().chain(system_of(&newer)).collect());
        assert_eq!(found.iter().map(|one| (one.name.as_str(), one.is_program(), one.is_outdated(), one.change())).collect::<Vec<_>>(), [
            ("The system and its programs", false, true, "One package: a".into()),
            ("b", false, false, "There is a newer one".into()),
            ("The A", true, false, "1 to 2".into()),
        ]);
        assert!(system_of(&[]).is_none());
    }
}
