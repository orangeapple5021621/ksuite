//! What other programs ask for: a page, a program by a link, or a file that is to be installed.

use crate::view::Page;
use kit::address::decoded;

pub const NAME: &str = "Flathub";
/// What is said where nothing was found.
pub const NOTHING: &str = "Nothing is called that.";

#[derive(PartialEq, Debug)]
pub enum Wish {
    Page(Page),
    /// Something that is known by its name in AppStream.
    Product(String),
}

pub fn read(text: &str) -> Wish {
    let Some((kind, rest)) = text.split_once(':').filter(|_| !text.starts_with('/')) else {
        // A file is named from the folder where that was done.
        let file = Some(text).filter(|text| text.contains('/') || text.contains('.')).and_then(|text| std::path::absolute(text).ok()).filter(|file| file.is_file());
        return Wish::Page(Page::named(&file.map_or(text.into(), |file| file.to_string_lossy().into_owned())));
    };
    let name = decoded(rest.trim_start_matches('/').split(['?', '#']).next().unwrap_or_default());
    match kind.to_ascii_lowercase().as_str() {
        "file" => Wish::Page(Page::named(&format!("/{name}"))),
        "apt" | "pacman" => Wish::Page(Page::named(name.split(',').next().unwrap_or_default())),
        "appstream" if !name.is_empty() => Wish::Product(name.trim_end_matches('/').into()),
        _ => Wish::Page(Page::Front),
    }
}

/// Where the web shows it.
pub fn site(product: &str) -> String {
    format!("https://flathub.org/apps/{}", product.trim_end_matches(".desktop"))
}

/// The last part of what it is known by is nearly always what it is called.
pub fn name(product: &str) -> Option<String> {
    product.trim_end_matches(".desktop").rsplit('.').next().filter(|name| !name.is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_say_what_they_want() {
        let one = |id: &str| Wish::Page(Page::One(id.into()));
        assert_eq!((read("firefox"), read("apt://vlc?section=x"), read("apt:a,b")), (one("firefox"), one("vlc"), one("a")));
        assert_eq!(read("appstream://org.kde.krita.desktop"), Wish::Product("org.kde.krita.desktop".into()));
        assert_eq!(name("org.kde.krita.desktop").as_deref(), Some("krita"));
        assert_eq!((read("file:///a/b%20c.deb"), read("/a:b.deb")), (one("/a/b c.deb"), one("/a:b.deb")));
        assert_eq!((read(""), read("updates"), read("x-other://a")), (Wish::Page(Page::Front), Wish::Page(Page::Newer), Wish::Page(Page::Front)));
    }
}
