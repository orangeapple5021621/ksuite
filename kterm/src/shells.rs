//! The shells that can be picked.

use crate::look::{Book, Values};
use crate::native::shells::{found, is_here};
pub use crate::native::shells::{call, expand, said};

#[derive(Clone, PartialEq, Debug)]
pub struct Shell {
    pub name: String,
    pub command: String,
    pub folder: String,
}

/// Every shell that can be picked, with the user's own ones and without those they hid.
pub fn all(book: &Book) -> Vec<Shell> {
    join(found(), book)
}

fn join(found: Vec<(String, String)>, book: &Book) -> Vec<Shell> {
    let nothing = Values::new();
    let own = |name: &str| book.shells.iter().find(|(known, _)| known == name).map_or(&nothing, |(_, values)| values);
    let get = |values: &Values, name: &str| values.get(name).cloned().unwrap_or_default();
    let known: Vec<String> = found.iter().map(|(name, _)| name.clone()).collect();
    let mut all: Vec<Shell> = found.into_iter().map(|(name, command)| {
        let values = own(&name);
        Shell { command: Some(get(values, "command")).filter(|own| !own.is_empty()).unwrap_or(command), folder: get(values, "folder"), name }
    }).collect();
    let more = book.shells.iter().filter(|(name, values)| !known.contains(name) && values.contains_key("command"));
    all.extend(more.map(|(name, values)| Shell { name: name.clone(), command: get(values, "command"), folder: get(values, "folder") }));
    // Settings that came from elsewhere may name programs that are not here any more.
    all.retain(|shell| get(own(&shell.name), "hidden") != "yes" && is_here(&expand(&shell.command)));
    all
}

/// The one that opens by itself.
pub fn usual(book: &Book, all: &[Shell]) -> usize {
    let wanted = book.value("", "shell");
    all.iter().position(|shell| shell.name == wanted).unwrap_or(0)
}

/// The command and the variables to start a shell with, so that it says where it is.
pub struct Call {
    pub command: String,
    pub more: Vec<(&'static str, String)>,
    pub folder: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_of_the_file_join_the_installed_ones() {
        let found = vec![("A".to_string(), "a.exe".to_string()), ("B".into(), "b.exe".into())];
        let book = Book::parse("shell = Mine\n[shell A]\ncommand = other.exe\n[shell B]\nhidden = yes\n[shell Mine]\ncommand = mine.exe\nfolder = C:\\x\n[shell Lost]\ncommand = /no/such\n[shell Gone]\nsolid = 50\n");
        let all = join(found, &book);
        assert_eq!(all.iter().map(|shell| shell.command.as_str()).collect::<Vec<_>>(), ["other.exe", "mine.exe"]);
        assert_eq!((usual(&book, &all), usual(&Book::default(), &all)), (1, 0));
    }
}
