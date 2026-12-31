//! What is in a help file: its contents, its pages, and where they lead.

use crate::book::{Entry, Shown};
use crate::charset;
use crate::chm::Chm;
use crate::dom::{self, Node};
use crate::html::{self, Reader};

/// What a help file says about itself, by Microsoft's numbers.
const CONTENTS: u16 = 0;
const FIRST: u16 = 2;
const TITLE: u16 = 3;
const LANGUAGE: u16 = 4;

pub struct Help {
    chm: Chm,
    /// The alphabet its lists are written in.
    page: u32,
    about: Vec<(u16, Vec<u8>)>,
    title: String,
    entries: Vec<Entry>,
}

/// Where a link leads.
#[derive(Debug, PartialEq)]
pub enum Goal {
    /// In this file.
    Page(String),
    /// Another help file beside this one, and the page in it.
    File(String, String),
    /// The web, or a mail.
    Outside(String),
    Nowhere,
}

/// `%20` and the like as what they stand for.
fn unescaped(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes.get(at + 1..at + 3).filter(|_| bytes[at] == b'%').and_then(|two| std::str::from_utf8(two).ok()).and_then(|two| u8::from_str_radix(two, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| text.into())
}

/// The address of `link` as it is written on the page `from`, with what stands behind `#`.
pub fn goal(from: &str, link: &str) -> Goal {
    let link = link.trim();
    let low = link.to_lowercase();
    if let Some((_, page)) = link.split_once("::") {
        let file = link.split("::").next().unwrap_or_default().rsplit([':', '/', '\\']).next().unwrap_or_default();
        let page = unescaped(page).replace('\\', "/");
        let page = if page.starts_with('/') { page } else { format!("/{page}") };
        return if file.to_lowercase().ends_with(".chm") { Goal::File(unescaped(file), page) } else { Goal::Page(page) };
    }
    let kind = low.split_once(':').map(|(kind, _)| kind).filter(|kind| kind.len() > 1 && kind.chars().all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter)));
    match kind {
        Some("http" | "https" | "mailto") => return Goal::Outside(link.into()),
        Some(_) => return Goal::Nowhere,
        None => {}
    }
    let (path, mark) = link.split_once('#').map_or((link, None), |(path, mark)| (path, Some(mark)));
    let path = unescaped(path.split('?').next().unwrap_or_default()).replace('\\', "/");
    let own = from.split('#').next().unwrap_or_default();
    let mut parts: Vec<&str> = if path.is_empty() {
        own.split('/').collect()
    } else if path.starts_with('/') {
        Vec::new()
    } else {
        own.rsplit_once('/').map_or(Vec::new(), |(folder, _)| folder.split('/').collect())
    };
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => _ = parts.pop(),
            _ => parts.push(part),
        }
    }
    parts.retain(|part| !part.is_empty());
    let mark = mark.map(|mark| format!("#{}", unescaped(mark))).unwrap_or_default();
    Goal::Page(format!("/{}{mark}", parts.join("/")))
}

fn param<'a>(object: &'a Node, name: &str) -> Option<&'a str> {
    object.nodes().find(|node| node.name == "param" && node.get("name").is_some_and(|own| own.eq_ignore_ascii_case(name))).and_then(|node| node.get("value"))
}

/// Reads a list of contents, which is a web page as well.
fn contents(node: &Node, depth: usize, entries: &mut Vec<Entry>) {
    for node in node.nodes() {
        match node.name.as_str() {
            "ul" => contents(node, depth + 1, entries),
            "object" if node.get("type").is_some_and(|kind| kind.eq_ignore_ascii_case("text/sitemap")) => {
                let Some(name) = param(node, "Name").map(html::tidy).filter(|name| !name.is_empty()) else { continue };
                let goes = param(node, "Local").filter(|local| !local.trim().is_empty()).and_then(|local| if let Goal::Page(page) = goal("/", local) { Some(page) } else { None });
                entries.push(Entry { name, depth: depth.saturating_sub(1), goes });
            }
            _ => contents(node, depth, entries),
        }
    }
}

impl Help {
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        let chm = Chm::open(bytes)?;
        let mut help = Self { page: charset::of_language(chm.language()), about: Vec::new(), title: String::new(), entries: Vec::new(), chm };
        help.about = help.chm.read("/#SYSTEM").map(|bytes| about(&bytes)).unwrap_or_default();
        if let Some(language) = help.told(LANGUAGE).and_then(|bytes| bytes.get(..4)).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])) {
            help.page = charset::of_language(language);
        }
        help.title = html::tidy(&help.text(TITLE).unwrap_or_default());
        help.entries = help.list();
        Some(help)
    }

    /// The same once more, for work beside the window.
    pub fn twin(&self) -> Self {
        Self { chm: self.chm.twin(), page: self.page, about: self.about.clone(), title: self.title.clone(), entries: self.entries.clone() }
    }

    fn told(&self, what: u16) -> Option<&[u8]> {
        self.about.iter().find(|(code, _)| *code == what).map(|(_, bytes)| bytes.as_slice())
    }

    fn text(&self, what: u16) -> Option<String> {
        let bytes = self.told(what)?;
        let bytes = bytes.split(|byte| *byte == 0).next()?;
        Some(charset::decode(bytes, None, self.page)).filter(|text| !text.is_empty())
    }

    fn list(&self) -> Vec<Entry> {
        let told = self.text(CONTENTS).map(|name| format!("/{}", name.trim_start_matches('/')));
        let file = told.filter(|name| self.chm.has(name)).or_else(|| self.chm.names().find(|name| name.to_lowercase().ends_with(".hhc")).map(String::from));
        let mut entries = Vec::new();
        if let Some(bytes) = file.and_then(|file| self.chm.read(&file)) {
            contents(&dom::parse(&charset::decode_page(&bytes, None, self.page)), 0, &mut entries);
        }
        if entries.is_empty() {
            // Without a list, its pages by the names of their files.
            entries = self.pages().map(|name| Entry { name: name.rsplit('/').next().unwrap_or(name).into(), depth: 0, goes: Some(name.into()) }).collect();
        }
        entries
    }

    fn pages(&self) -> impl Iterator<Item = &str> {
        self.chm.names().filter(|name| [".htm", ".html"].iter().any(|ending| name.to_lowercase().ends_with(ending)))
    }

    pub fn title(&self) -> Option<&str> {
        Some(self.title.as_str()).filter(|title| !title.is_empty())
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.entries.clone()
    }

    pub fn home(&self) -> String {
        let told = self.text(FIRST).and_then(|page| if let Goal::Page(page) = goal("/", &page) { Some(page) } else { None });
        let is_there = |page: &String| self.chm.has(page.split('#').next().unwrap_or_default());
        told.filter(is_there).or_else(|| self.entries.iter().find_map(|entry| entry.goes.clone().filter(is_there))).or_else(|| self.pages().next().map(String::from)).unwrap_or_default()
    }

    /// The page that programs call by a number.
    pub fn numbered(&self, number: u32) -> Option<String> {
        let (list, texts) = (self.chm.read("/#IVB")?, self.chm.read("/#STRINGS")?);
        let word = |bytes: &[u8]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let at = list.get(4..)?.chunks_exact(8).find(|pair| word(pair) == number).map(|pair| word(&pair[4..]) as usize)?;
        let name = texts.get(at..)?.split(|byte| *byte == 0).next()?;
        if let Goal::Page(page) = goal("/", &charset::decode(name, None, self.page)) { Some(page) } else { None }
    }

    fn page(&self, path: &str) -> Option<String> {
        self.chm.read(path).map(|bytes| charset::decode_page(&bytes, None, self.page))
    }

    pub fn show(&self, address: &str) -> Option<Shown> {
        let (path, mark) = address.split_once('#').map_or((address, None), |(path, mark)| (path, Some(mark)));
        let get = |from: &str, link: &str| if let Goal::Page(page) = goal(from, link) { self.chm.read(page.split('#').next()?) } else { None };
        let page = html::read(&self.page(path)?, &Reader { get: &|link| get(path, link), mark, shows_hidden: true });
        // A page that is only a frame shows what belongs into it.
        if page.document.blocks.is_empty() {
            let framed = page.frames.iter().filter_map(|frame| if let Goal::Page(inner) = goal(path, frame) { Some(inner) } else { None });
            let framed = framed.filter(|inner| inner != path).find_map(|inner| {
                let inner = inner.split('#').next()?.to_string();
                Some(html::read(&self.page(&inner)?, &Reader { get: &|link| get(&inner, link), mark, shows_hidden: true })).filter(|page| !page.document.blocks.is_empty())
            });
            if let Some(page) = framed {
                return Some(Shown { document: page.document, missing: Vec::new() });
            }
        }
        Some(Shown { document: page.document, missing: Vec::new() })
    }

    /// Every page with `what` in it, with the names from the contents. `goes_on` is asked now and then.
    pub fn search(&self, what: &str, goes_on: &dyn Fn() -> bool) -> Vec<Entry> {
        const MOST: usize = 500;
        let words: Vec<String> = what.to_lowercase().split_whitespace().map(String::from).collect();
        let mut found: Vec<(bool, Entry)> = Vec::new();
        for path in self.pages() {
            if !goes_on() || found.len() >= MOST {
                break;
            }
            let Some(text) = self.page(path) else { continue };
            let page = dom::parse(&text);
            let mut words_of = String::new();
            readable(&page, &mut words_of);
            let low = words_of.to_lowercase();
            if !words.iter().all(|word| low.contains(word)) {
                continue;
            }
            let listed = self.entries.iter().find(|entry| entry.goes.as_deref().is_some_and(|goes| goes.split('#').next().is_some_and(|goes| goes.eq_ignore_ascii_case(path))));
            let name = listed.map(|entry| entry.name.clone()).or(page.first("title").map(|title| html::tidy(&title.text()))).filter(|name| !name.is_empty()).unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).into());
            let is_named = words.iter().all(|word| name.to_lowercase().contains(word));
            found.push((!is_named, Entry { name, depth: 0, goes: Some(path.into()) }));
        }
        // Those that have it in their names come first.
        found.sort_by_key(|(is_other, entry)| (*is_other, entry.name.to_lowercase()));
        found.into_iter().map(|(_, entry)| entry).collect()
    }
}

/// What there is to read on a page, without its programs.
fn readable(node: &Node, text: &mut String) {
    for part in &node.inside {
        match part {
            dom::Part::Text(piece) => text.push_str(piece),
            dom::Part::Node(node) if ["script", "style"].contains(&node.name.as_str()) => {}
            dom::Part::Node(node) => {
                readable(node, text);
                text.push(' ');
            }
        }
    }
}

fn about(bytes: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut left = bytes.get(4..).unwrap_or_default();
    let mut about = Vec::new();
    while let [a, b, c, d, rest @ ..] = left {
        let long = u16::from_le_bytes([*c, *d]) as usize;
        let Some(value) = rest.get(..long) else { break };
        about.push((u16::from_le_bytes([*a, *b]), value.to_vec()));
        left = &rest[long..];
    }
    about
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_somewhere() {
        let page = |text: &str| Goal::Page(text.into());
        assert_eq!(goal("/a/b.htm", "c.htm#d"), page("/a/c.htm#d"));
        assert_eq!(goal("/a/b.htm", "../x%20y.htm?z"), page("/x y.htm"));
        assert_eq!(goal("/a/b.htm#old", "#new"), page("/a/b.htm#new"));
        assert_eq!(goal("/", "a\\b.htm"), page("/a/b.htm"));
        assert_eq!(goal("/a.htm", "ms-its:other.chm::/p.htm#q"), Goal::File("other.chm".into(), "/p.htm#q".into()));
        assert_eq!(goal("/a.htm", "mk:@MSITStore:C:\\x\\other.chm::p.htm"), Goal::File("other.chm".into(), "/p.htm".into()));
        assert_eq!(goal("/a.htm", "https://a.b/c"), Goal::Outside("https://a.b/c".into()));
        assert_eq!([goal("/a.htm", "javascript:x()"), goal("/a.htm", "file:///c:/x.exe"), goal("/a.htm", "ms-settings:x")], [Goal::Nowhere, Goal::Nowhere, Goal::Nowhere]);
    }

    #[test]
    fn contents_have_their_depths() {
        let mut entries = Vec::new();
        let list = "<UL><LI><OBJECT type='text/sitemap'><param name=Name value='A &amp; B'><param name=Local value='a.htm'></OBJECT><UL><LI><OBJECT type='text/sitemap'><param name=Name value=C></OBJECT></UL><LI><OBJECT type='text/sitemap'><param name=Name value=D><param name=Local value='x/d.htm#e'></OBJECT></UL>";
        contents(&dom::parse(list), 0, &mut entries);
        let entry = |name: &str, depth, goes: Option<&str>| Entry { name: name.into(), depth, goes: goes.map(String::from) };
        assert_eq!(entries, [entry("A & B", 0, Some("/a.htm")), entry("C", 1, None), entry("D", 0, Some("/x/d.htm#e"))]);
    }

    /// A whole help file, page by page: `CHM`.
    #[test]
    #[ignore]
    fn every_page_can_be_shown() {
        let help = Help::open(std::fs::read(std::env::var("CHM").unwrap()).unwrap()).unwrap();
        let start = std::time::Instant::now();
        let mut slowest = (std::time::Duration::ZERO, String::new());
        let pages: Vec<String> = help.pages().map(String::from).collect();
        let mut empty = 0;
        for page in &pages {
            let begun = std::time::Instant::now();
            let shown = help.show(page).unwrap_or_else(|| panic!("{page}"));
            empty += shown.document.blocks.is_empty() as usize;
            slowest = slowest.max((begun.elapsed(), page.clone()));
        }
        println!("{:?}, home {}, {} entries, {} pages in {:?}, slowest {slowest:?}, {empty} empty", help.title(), help.home(), help.entries.len(), pages.len(), start.elapsed());
        let begun = std::time::Instant::now();
        println!("search: {} found in {:?}", help.search("kernel stack", &|| true).len(), begun.elapsed());
    }
}
