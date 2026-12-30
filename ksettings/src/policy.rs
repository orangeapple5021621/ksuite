//! Every rule that Windows and its programs can be given, read from the descriptions that Windows itself keeps of them.

use crate::regfile::{self, Step, Value};
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::System::Registry::{REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_SZ};

const FOLDER: &str = r"C:\Windows\PolicyDefinitions";
const ENGLISH: &str = "en-US";
/// Where rules go whose place nobody describes.
const OTHERS: &str = "Others";
/// Between the entries of a list, and between the name and the text of one that has both.
pub const BETWEEN: char = '|';
const IS: char = '=';

#[derive(Clone, PartialEq, Debug)]
pub enum Datum {
    Number(u32),
    Text(String),
    Gone,
}

/// Something that has to stand in the registry, below the key that all rules of its kind have.
#[derive(Clone, PartialEq, Debug)]
pub struct Put {
    key: String,
    name: String,
    to: Datum,
}

#[derive(Debug)]
pub enum Kind {
    Switch { on: Vec<Put>, off: Vec<Put>, first: bool },
    Number { least: u32, most: u32, is_text: bool, first: u32 },
    Text { is_path: bool, first: String },
    Choice { all: Vec<(String, Vec<Put>)>, first: usize },
    List { prefix: Option<String>, has_names: bool, is_path: bool },
    Lines,
}

/// What can be set about a rule that is on.
#[derive(Debug)]
pub struct Part {
    pub label: String,
    pub kind: Kind,
    key: String,
    name: String,
}

#[derive(Debug)]
pub struct Rule {
    pub name: String,
    pub about: String,
    pub needs: String,
    pub place: String,
    pub is_for_user: bool,
    pub parts: Vec<Part>,
    /// The first of `on` is a value of its own.
    has_switch: bool,
    on: Vec<Put>,
    off: Vec<Put>,
}

#[derive(Debug)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub above: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Unset,
    On,
    Off,
}

#[derive(Default)]
pub struct Book {
    pub places: Vec<Place>,
    pub rules: Vec<Rule>,
    /// Which rule a value in the registry belongs to.
    owners: HashMap<String, usize>,
}

pub fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| Book::read(Path::new(FOLDER)))
}

impl Book {
    fn read(folder: &Path) -> Self {
        let mut book = Self::default();
        let mut supports = HashMap::new();
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path()).filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("admx"))).collect();
        files.sort();
        for file in files {
            let Some((form, words)) = read_file(&file).zip(words_for(folder, &file)) else { continue };
            let (Ok(form), Ok(words)) = (Document::parse(&form), Document::parse(&words)) else { continue };
            book.add(&Source::new(form.root_element(), words.root_element()), form.root_element(), &mut supports);
        }
        let known: HashSet<&str> = book.places.iter().map(|place| place.id.as_str()).collect();
        for rule in &mut book.rules {
            rule.needs = supports.get(&rule.needs).cloned().unwrap_or_default();
            if !known.contains(rule.place.as_str()) {
                rule.place = OTHERS.into();
            }
        }
        book.places.push(Place { id: OTHERS.into(), name: OTHERS.into(), above: None });
        // Some rules also set values of others. Those still belong to the others.
        for own in [true, false] {
            for (at, rule) in book.rules.iter().enumerate() {
                for (key, name) in if own { rule.own_values() } else { rule.all_puts().map(|put| (put.key.as_str(), put.name.as_str())).collect() } {
                    book.owners.entry(owner_key(&rule.root(key), name)).or_insert(at);
                }
            }
        }
        book
    }

    fn add(&mut self, source: &Source, form: Node, supports: &mut HashMap<String, String>) {
        for definition in all(form, "supportedOn").flat_map(|node| all(node, "definitions")).flat_map(|node| all(node, "definition")) {
            supports.insert(source.own(attr(definition, "name")), source.word(attr(definition, "displayName")));
        }
        for category in all(form, "categories").flat_map(|node| all(node, "category")) {
            self.places.push(Place {
                id: source.own(attr(category, "name")),
                name: source.word(attr(category, "displayName")),
                above: first(category, "parentCategory").map(|above| source.full(attr(above, "ref"))),
            });
        }
        for policy in all(form, "policies").flat_map(|node| all(node, "policy")) {
            self.rules.push(source.rule(policy));
        }
    }

    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|place| place.id == id)
    }

    /// The rule that a value belongs to. `key` begins with its root.
    pub fn owner(&self, key: &str, name: &str) -> Option<usize> {
        self.owners.get(&owner_key(key, name)).copied()
    }
}

fn owner_key(key: &str, name: &str) -> String {
    format!("{key}\n{name}").to_lowercase()
}

fn read_file(file: &Path) -> Option<String> {
    let bytes = std::fs::read(file).ok()?;
    Some(match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => regfile::as_text(rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        rest => String::from_utf8_lossy(rest).into_owned(),
    })
}

/// The words for a file, in the language of this person or else in English.
fn words_for(folder: &Path, file: &Path) -> Option<String> {
    let name = file.with_extension("adml");
    [language(), ENGLISH.into()].iter().find_map(|language| read_file(&folder.join(language).join(name.file_name()?)))
}

fn language() -> String {
    let mut name = [0u16; 85];
    let length = unsafe { GetUserDefaultLocaleName(&mut name) };
    String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize])
}

fn all<'a>(node: Node<'a, 'a>, name: &'a str) -> impl Iterator<Item = Node<'a, 'a>> {
    node.children().filter(move |child| child.has_tag_name_like(name))
}

fn first<'a>(node: Node<'a, 'a>, name: &'a str) -> Option<Node<'a, 'a>> {
    node.children().find(|child| child.has_tag_name_like(name))
}

/// Files of other makers put the same names into other spaces of names.
trait Likeness {
    fn has_tag_name_like(&self, name: &str) -> bool;
}

impl Likeness for Node<'_, '_> {
    fn has_tag_name_like(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

fn attr<'a>(node: Node<'a, 'a>, name: &str) -> &'a str {
    node.attribute(name).unwrap_or_default()
}

/// A file and its words.
struct Source<'a> {
    own: String,
    others: HashMap<&'a str, &'a str>,
    words: HashMap<&'a str, &'a str>,
    /// How the parts of a rule are called and what they begin with, by the name of the form and of the part.
    labels: HashMap<(&'a str, &'a str), (String, &'a str)>,
}

impl<'a> Source<'a> {
    fn new(form: Node<'a, 'a>, words: Node<'a, 'a>) -> Self {
        let mut source = Self { own: String::new(), others: HashMap::new(), words: HashMap::new(), labels: HashMap::new() };
        for space in all(form, "policyNamespaces").flat_map(|node| node.children().filter(Node::is_element)) {
            if space.has_tag_name_like("target") {
                source.own = attr(space, "namespace").into();
            }
            source.others.insert(attr(space, "prefix"), attr(space, "namespace"));
        }
        for table in all(words, "resources").flat_map(|node| node.children().filter(Node::is_element)) {
            for word in all(table, "string") {
                source.words.insert(attr(word, "id"), word.text().unwrap_or_default());
            }
            for form in all(table, "presentation") {
                for part in form.children().filter(|part| part.has_attribute("refId")) {
                    let label = first(part, "label").unwrap_or(part).text().unwrap_or_default();
                    let begins = ["defaultValue", "defaultItem", "defaultChecked"].iter().find_map(|name| part.attribute(*name));
                    let begins = begins.or_else(|| first(part, "defaultValue")?.text()).unwrap_or_default();
                    source.labels.insert((attr(form, "id"), attr(part, "refId")), (label.trim().trim_end_matches(':').into(), begins.trim()));
                }
            }
        }
        source
    }

    fn own(&self, name: &str) -> String {
        format!("{}:{name}", self.own)
    }

    /// A name that may belong to another file.
    fn full(&self, name: &str) -> String {
        match name.split_once(':') {
            Some((prefix, name)) => format!("{}:{name}", self.others.get(prefix).copied().unwrap_or(prefix)),
            None => self.own(name),
        }
    }

    /// What `$(string.Name)` stands for.
    fn word(&self, text: &str) -> String {
        let name = text.trim().strip_prefix("$(string.").and_then(|rest| rest.strip_suffix(')'));
        name.map_or(text, |name| self.words.get(name).copied().unwrap_or(name)).trim().into()
    }

    fn rule(&self, policy: Node<'a, 'a>) -> Rule {
        let (key, name) = (attr(policy, "key"), attr(policy, "valueName"));
        let own = |node: &'a str, usual: Datum| -> Vec<Put> {
            let to = first(policy, node).and_then(datum).unwrap_or(usual);
            if name.is_empty() { Vec::new() } else { vec![Put { key: key.into(), name: name.into(), to }] }
        };
        let mut on = own("enabledValue", Datum::Number(1));
        on.extend(first(policy, "enabledList").map(|list| puts(list, key)).unwrap_or_default());
        let mut off = own("disabledValue", Datum::Gone);
        off.extend(first(policy, "disabledList").map(|list| puts(list, key)).unwrap_or_default());
        let form = attr(policy, "presentation").strip_prefix("$(presentation.").and_then(|rest| rest.strip_suffix(')')).unwrap_or_default();
        Rule {
            name: self.word(attr(policy, "displayName")),
            about: self.word(attr(policy, "explainText")),
            needs: first(policy, "supportedOn").map(|on| self.full(attr(on, "ref"))).unwrap_or_default(),
            place: first(policy, "parentCategory").map(|above| self.full(attr(above, "ref"))).unwrap_or_default(),
            is_for_user: attr(policy, "class") == "User",
            parts: first(policy, "elements").into_iter().flat_map(|parts| parts.children().filter(Node::is_element)).filter_map(|part| self.part(part, form, key)).collect(),
            has_switch: !name.is_empty(),
            on,
            off,
        }
    }

    fn part(&self, node: Node<'a, 'a>, form: &'a str, key: &'a str) -> Option<Part> {
        let id = attr(node, "id");
        let (label, begins) = self.labels.get(&(form, id)).cloned().unwrap_or_else(|| (id.into(), ""));
        let (key, name) = (node.attribute("key").unwrap_or(key), attr(node, "valueName"));
        let is_true = |name: &str| node.attribute(name) == Some("true");
        let number = |name: &str, usual: u32| node.attribute(name).and_then(|text| text.parse().ok()).unwrap_or(usual);
        let side = |value: &'a str, list: &'a str, usual: Datum| {
            let mut side = vec![Put { key: key.into(), name: name.into(), to: first(node, value).and_then(datum).unwrap_or(usual) }];
            side.extend(first(node, list).map(|list| puts(list, key)).unwrap_or_default());
            side
        };
        let kind = match node.tag_name().name() {
            "boolean" => Kind::Switch { on: side("trueValue", "trueList", Datum::Number(1)), off: side("falseValue", "falseList", Datum::Gone), first: begins == "true" },
            "decimal" => Kind::Number { least: number("minValue", 0), most: number("maxValue", 9999), is_text: is_true("storeAsText"), first: begins.parse().unwrap_or(1).max(number("minValue", 0)) },
            "text" => Kind::Text { is_path: is_true("expandable"), first: begins.into() },
            "enum" => Kind::Choice {
                all: all(node, "item").map(|item| {
                    let mut own: Vec<Put> = first(item, "value").and_then(datum).map(|to| Put { key: key.into(), name: name.into(), to }).into_iter().collect();
                    own.extend(first(item, "valueList").map(|list| puts(list, key)).unwrap_or_default());
                    (self.word(attr(item, "displayName")), own)
                }).collect(),
                first: begins.parse().unwrap_or(0),
            },
            "list" => Kind::List { prefix: node.attribute("valuePrefix").map(Into::into), has_names: is_true("explicitValue"), is_path: is_true("expandable") },
            "multiText" => Kind::Lines,
            _ => return None,
        };
        Some(Part { label: if label.is_empty() { id.into() } else { label }, kind, key: key.into(), name: name.into() })
    }
}

fn datum(value: Node) -> Option<Datum> {
    value.children().find(Node::is_element).and_then(|node| match node.tag_name().name() {
        "decimal" => node.attribute("value")?.parse().ok().map(Datum::Number),
        "string" => Some(Datum::Text(node.text().unwrap_or_default().into())),
        "delete" => Some(Datum::Gone),
        _ => None,
    })
}

fn puts(list: Node, key: &str) -> Vec<Put> {
    let key = list.attribute("defaultKey").unwrap_or(key);
    list.children().filter(|item| item.has_tag_name_like("item")).filter_map(|item| {
        let value = item.children().find(|child| child.has_tag_name_like("value"))?;
        Some(Put { key: item.attribute("key").unwrap_or(key).into(), name: item.attribute("valueName")?.into(), to: datum(value)? })
    }).collect()
}

impl Rule {
    /// The whole path of a key. What is for one person lies with that person.
    fn root(&self, key: &str) -> String {
        format!("{}\\{}", if self.is_for_user { "HKEY_CURRENT_USER" } else { "HKEY_LOCAL_MACHINE" }, key.trim_matches('\\'))
    }

    fn own_values(&self) -> Vec<(&str, &str)> {
        let switch = self.has_switch.then(|| self.on.first()).flatten().map(|put| (put.key.as_str(), put.name.as_str()));
        switch.into_iter().chain(self.parts.iter().map(|part| (part.key.as_str(), part.name.as_str())).filter(|(_, name)| !name.is_empty())).collect()
    }

    fn all_puts(&self) -> impl Iterator<Item = &Put> {
        self.on.iter().chain(&self.off).chain(self.parts.iter().flat_map(Part::all_puts))
    }

    /// Without this, being off is the same as not being set.
    pub fn can_be_off(&self) -> bool {
        self.off.iter().any(|put| put.to != Datum::Gone)
    }

    /// It has no switch of its own and is on as soon as one of its parts is set.
    pub fn is_only_parts(&self) -> bool {
        self.on.is_empty()
    }

    pub fn state(&self) -> State {
        let has_part = || self.parts.iter().any(|part| self.is_set(part));
        if self.holds(&self.on) || self.is_only_parts() && has_part() {
            State::On
        } else if self.holds(&self.off) {
            State::Off
        } else {
            State::Unset
        }
    }

    fn holds(&self, puts: &[Put]) -> bool {
        puts.iter().any(|put| put.to != Datum::Gone) && puts.iter().all(|put| self.is_there(put))
    }

    fn is_there(&self, put: &Put) -> bool {
        let found = regfile::get(&self.root(&put.key), &put.name);
        match (&put.to, found) {
            (Datum::Gone, found) => found.is_none(),
            (Datum::Number(number), Some(value)) => value.kind == REG_DWORD.0 && value.bytes == number.to_le_bytes(),
            (Datum::Text(text), Some(value)) => [REG_SZ.0, REG_EXPAND_SZ.0].contains(&value.kind) && regfile::as_text(&value.bytes) == *text,
            _ => false,
        }
    }

    fn is_set(&self, part: &Part) -> bool {
        match &part.kind {
            Kind::List { .. } => !self.names(part).is_empty(),
            Kind::Switch { on, .. } => self.holds(on),
            Kind::Choice { all, .. } => all.iter().any(|(_, puts)| self.holds(puts)),
            _ => regfile::get(&self.root(&part.key), &part.name).is_some(),
        }
    }

    /// The values that a list has now.
    fn names(&self, part: &Part) -> Vec<String> {
        let Kind::List { prefix, .. } = &part.kind else { return Vec::new() };
        let path = self.root(&part.key);
        let Some((root, rest)) = regfile::root(&path) else { return Vec::new() };
        let names = kit::registry::values(root, rest).into_iter();
        // A list usually has a key for itself. Where it has not, its values are told by how they begin.
        let shares = self.on.iter().chain(&self.off).any(|put| put.key == part.key);
        names.filter(|name| !shares || prefix.as_ref().is_some_and(|prefix| !prefix.is_empty() && name.starts_with(prefix.as_str()))).collect()
    }

    fn step(&self, put: &Put) -> Step {
        let path = self.root(&put.key);
        match &put.to {
            Datum::Number(number) => Step::Set(path, put.name.clone(), Value { kind: REG_DWORD.0, bytes: number.to_le_bytes().to_vec() }),
            Datum::Text(text) => Step::Set(path, put.name.clone(), Value { kind: REG_SZ.0, bytes: regfile::text_bytes(text) }),
            Datum::Gone => Step::ValueGone(path, put.name.clone()),
        }
    }

    /// What has to be done so that the rule has this state.
    pub fn steps(&self, state: State) -> Vec<Step> {
        let mut steps = match state {
            State::On => self.parts.iter().filter(|part| !self.is_set(part)).flat_map(|part| self.begin(part)).collect(),
            _ => self.parts.iter().flat_map(|part| self.forget(part)).collect::<Vec<_>>(),
        };
        let (wanted, others): (&[Put], &[Put]) = match state {
            State::On => (&self.on, &self.off),
            State::Off => (&self.off, &self.on),
            State::Unset => (&[], &self.on),
        };
        let gone = others.iter().chain(if state == State::Unset { self.off.as_slice() } else { &[] });
        steps.extend(gone.filter(|put| !wanted.iter().any(|own| own.key == put.key && own.name == put.name)).map(|put| Step::ValueGone(self.root(&put.key), put.name.clone())));
        steps.extend(wanted.iter().map(|put| self.step(put)));
        steps
    }

    fn begin(&self, part: &Part) -> Vec<Step> {
        match &part.kind {
            Kind::Switch { first, .. } => self.switch(part, *first),
            Kind::Choice { first, .. } => self.choose(part, *first),
            Kind::Number { first, .. } => self.write(part, &first.to_string()).unwrap_or_default(),
            Kind::Text { first, .. } if !first.is_empty() => self.write(part, first).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn forget(&self, part: &Part) -> Vec<Step> {
        let gone = |key: &str, name: &str| Step::ValueGone(self.root(key), name.into());
        match &part.kind {
            Kind::List { .. } => self.names(part).iter().map(|name| gone(&part.key, name)).collect(),
            Kind::Number { .. } | Kind::Text { .. } | Kind::Lines => vec![gone(&part.key, &part.name)],
            _ => part.all_puts().map(|put| gone(&put.key, &put.name)).collect(),
        }
    }

    pub fn is_on(&self, part: &Part) -> bool {
        matches!(&part.kind, Kind::Switch { on, .. } if self.holds(on))
    }

    pub fn switch(&self, part: &Part, to: bool) -> Vec<Step> {
        let Kind::Switch { on, off, .. } = &part.kind else { return Vec::new() };
        (if to { on } else { off }).iter().map(|put| self.step(put)).collect()
    }

    pub fn chosen(&self, part: &Part) -> Option<usize> {
        let Kind::Choice { all, .. } = &part.kind else { return None };
        all.iter().position(|(_, puts)| self.holds(puts))
    }

    pub fn choose(&self, part: &Part, which: usize) -> Vec<Step> {
        let Kind::Choice { all, .. } = &part.kind else { return Vec::new() };
        all.get(which).map(|(_, puts)| puts.iter().map(|put| self.step(put)).collect()).unwrap_or_default()
    }

    /// The part as it can be typed.
    pub fn text(&self, part: &Part) -> String {
        let path = self.root(&part.key);
        let between = format!(" {BETWEEN} ");
        let read = |name: &str| regfile::get(&path, name).map(|value| match value.bytes.as_slice() {
            &[a, b, c, d] if value.kind == REG_DWORD.0 => u32::from_le_bytes([a, b, c, d]).to_string(),
            bytes => regfile::as_text(bytes).replace('\0', &between),
        });
        match &part.kind {
            Kind::List { has_names, .. } => self.names(part).iter().map(|name| {
                let text = read(name).unwrap_or_default();
                if *has_names { format!("{name} {IS} {text}") } else { text }
            }).collect::<Vec<_>>().join(&between),
            _ => read(&part.name).unwrap_or_default(),
        }
    }

    /// What has to be done for something typed. None if it does not fit.
    pub fn write(&self, part: &Part, text: &str) -> Option<Vec<Step>> {
        let (path, text) = (self.root(&part.key), text.trim());
        let set = |name: &str, kind: u32, bytes: Vec<u8>| Step::Set(path.clone(), name.into(), Value { kind, bytes });
        let words = |is_path: bool| if is_path { REG_EXPAND_SZ.0 } else { REG_SZ.0 };
        let entries = || text.split(BETWEEN).map(str::trim).filter(|entry| !entry.is_empty());
        if text.is_empty() {
            return Some(self.forget(part));
        }
        Some(match &part.kind {
            Kind::Number { least, most, is_text, .. } => {
                let number = text.parse::<u32>().ok().filter(|number| (*least..=*most).contains(number))?;
                vec![if *is_text { set(&part.name, REG_SZ.0, regfile::text_bytes(text)) } else { set(&part.name, REG_DWORD.0, number.to_le_bytes().to_vec()) }]
            }
            Kind::Text { is_path, .. } => vec![set(&part.name, words(*is_path), regfile::text_bytes(text))],
            Kind::Lines => vec![set(&part.name, REG_MULTI_SZ.0, regfile::text_bytes(&(entries().collect::<Vec<_>>().join("\0") + "\0")))],
            Kind::List { prefix, has_names, is_path } => {
                let mut steps = self.forget(part);
                for (at, entry) in entries().enumerate() {
                    let (name, text) = match prefix {
                        _ if *has_names => entry.split_once(IS).map(|(name, text)| (name.trim().to_string(), text.trim()))?,
                        Some(prefix) => (format!("{prefix}{}", at + 1), entry),
                        None => (entry.to_string(), entry),
                    };
                    steps.push(set(&name, words(*is_path), regfile::text_bytes(text)));
                }
                steps
            }
            _ => return None,
        })
    }
}

impl Part {
    fn all_puts(&self) -> Box<dyn Iterator<Item = &Put> + '_> {
        match &self.kind {
            Kind::Switch { on, off, .. } => Box::new(on.iter().chain(off)),
            Kind::Choice { all, .. } => Box::new(all.iter().flat_map(|(_, puts)| puts)),
            _ => Box::new(std::iter::empty()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"HKEY_CURRENT_USER\Software\ksuite test\policy";
    const FORM: &str = r#"<?xml version="1.0"?><policyDefinitions xmlns="x"><policyNamespaces><target prefix="t" namespace="T"/><using prefix="w" namespace="W"/></policyNamespaces>
        <supportedOn><definitions><definition name="NEW" displayName="$(string.New)"/></definitions></supportedOn>
        <categories><category name="Top" displayName="$(string.Top)"/><category name="In" displayName="$(string.In)"><parentCategory ref="Top"/></category></categories>
        <policies>
        <policy name="One" class="User" displayName="$(string.One)" explainText="$(string.Help)" key="Software\ksuite test\policy" valueName="One" presentation="$(presentation.One)">
            <parentCategory ref="t:In"/><supportedOn ref="NEW"/><enabledValue><decimal value="2"/></enabledValue><disabledValue><decimal value="0"/></disabledValue>
            <elements>
                <enum id="E" valueName="Enum"><item displayName="$(string.A)"><value><decimal value="7"/></value></item><item displayName="$(string.B)"><value><string>b</string></value><valueList><item key="Software\ksuite test\policy\more" valueName="Extra"><value><decimal value="9"/></value></item></valueList></item></enum>
                <boolean id="S" valueName="Bool"/><decimal id="N" valueName="Num" minValue="5" maxValue="20"/><text id="T" valueName="Text"/>
                <list id="L" key="Software\ksuite test\policy\list" valuePrefix="p"/><list id="P" key="Software\ksuite test\policy\pairs" explicitValue="true"/><multiText id="M" valueName="Many"/>
            </elements></policy>
        <policy name="Two" class="User" displayName="Two" key="Software\ksuite test\policy" valueName="Two"/>
        <policy name="Three" class="User" displayName="Three" key="Software\ksuite test\policy"><elements><text id="T" valueName="Three"/></elements></policy>
        </policies></policyDefinitions>"#;
    const WORDS: &str = r#"<policyDefinitionResources xmlns="y"><resources><stringTable><string id="New">From now on</string><string id="Top">Top</string><string id="In">Inside</string><string id="One">The first</string><string id="Help">Says
 what</string><string id="A">a</string><string id="B">b</string></stringTable>
        <presentationTable><presentation id="One"><dropdownList refId="E" defaultItem="1">Kind:</dropdownList><checkBox refId="S" defaultChecked="true">Switch</checkBox><decimalTextBox refId="N" defaultValue="12">Number</decimalTextBox><textBox refId="T"><label>Words:</label><defaultValue>hm</defaultValue></textBox><listBox refId="L">List</listBox></presentation></presentationTable></resources></policyDefinitionResources>"#;

    fn made() -> Book {
        let (form, words) = (Document::parse(FORM).unwrap(), Document::parse(WORDS).unwrap());
        let mut book = Book::default();
        let mut supports = HashMap::new();
        book.add(&Source::new(form.root_element(), words.root_element()), form.root_element(), &mut supports);
        assert_eq!(supports.get(&book.rules[0].needs).map(String::as_str), Some("From now on"));
        book
    }

    #[test]
    fn a_description_is_understood() {
        let book = made();
        let rule = &book.rules[0];
        assert_eq!((rule.name.as_str(), rule.about.as_str()), ("The first", "Says\n what"));
        assert_eq!((book.place(&rule.place).unwrap().name.as_str(), book.place("T:In").unwrap().above.as_deref()), ("Inside", Some("T:Top")));
        assert_eq!(rule.parts.iter().map(|part| part.label.as_str()).collect::<Vec<_>>(), ["Kind", "Switch", "Number", "Words", "List", "P", "M"]);
        assert!(rule.can_be_off() && !book.rules[1].can_be_off() && book.rules[2].is_only_parts() && !rule.is_only_parts());
    }

    #[test]
    fn a_rule_goes_on_and_off_and_leaves_nothing() {
        let book = made();
        let rule = &book.rules[0];
        let part = |id: usize| &rule.parts[id];
        let apply = |steps: Vec<Step>| regfile::apply(&steps).unwrap();
        apply(vec![Step::KeyGone(HOME.into())]);
        assert_eq!(rule.state(), State::Unset);

        apply(rule.steps(State::On));
        assert_eq!((rule.state(), rule.chosen(part(0)), rule.is_on(part(1))), (State::On, Some(1), true));
        assert_eq!((rule.text(part(2)), rule.text(part(3)), rule.text(part(4))), ("12".into(), "hm".into(), String::new()));

        apply(rule.choose(part(0), 0));
        apply(rule.switch(part(1), false));
        apply(rule.write(part(4), "one | two").unwrap());
        apply(rule.write(part(5), "a = b | c=d = e").unwrap());
        apply(rule.write(part(6), "x|y").unwrap());
        assert_eq!((rule.chosen(part(0)), rule.is_on(part(1)), rule.state()), (Some(0), false, State::On));
        assert_eq!((rule.text(part(4)), rule.text(part(5)), rule.text(part(6))), ("one | two".into(), "a = b | c = d = e".into(), "x | y".into()));
        apply(rule.write(part(4), "three").unwrap());
        assert_eq!(rule.text(part(4)), "three");
        assert!(rule.write(part(2), "4").is_none() && rule.write(part(2), "words").is_none() && rule.write(part(5), "no name").is_none());

        apply(rule.steps(State::Off));
        assert_eq!((rule.state(), rule.text(part(2)), rule.text(part(4))), (State::Off, String::new(), String::new()));
        apply(rule.steps(State::Unset));
        assert_eq!(rule.state(), State::Unset);
        assert!(!regfile::all_of(HOME).unwrap().iter().any(|step| matches!(step, Step::Set(..))), "nothing stays behind");

        apply(book.rules[2].write(&book.rules[2].parts[0], "words").unwrap());
        assert_eq!(book.rules[2].state(), State::On);
        apply(book.rules[2].steps(State::Unset));
        assert_eq!(book.rules[2].state(), State::Unset);
        apply(vec![Step::KeyGone(HOME.into())]);
    }

    /// Reads all that Windows has on this PC.
    #[test]
    fn all_of_windows_own_are_understood() {
        let book = book();
        assert!(book.rules.len() > 2500 && book.places.len() > 100, "{} rules, {} places", book.rules.len(), book.places.len());
        for rule in &book.rules {
            assert!(!rule.name.is_empty() && !rule.name.contains("$("), "{rule:?}");
            assert!(book.place(&rule.place).is_some(), "{} lies nowhere: {}", rule.name, rule.place);
            assert!(!rule.on.is_empty() || !rule.parts.is_empty(), "{} does nothing", rule.name);
            for part in &rule.parts {
                assert!(!matches!(&part.kind, Kind::Choice { all, first } if all.is_empty() || *first >= all.len()), "{}: {}", rule.name, part.label);
            }
        }
        let updates = book.rules.iter().find(|rule| rule.name == "Configure Automatic Updates").unwrap();
        assert!(updates.parts.len() > 5 && updates.can_be_off() && !updates.about.is_empty() && !updates.needs.is_empty());
        assert_eq!(book.owner(r"HKEY_LOCAL_MACHINE\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "noautoupdate").map(|at| book.rules[at].name.as_str()), Some("Configure Automatic Updates"));
    }
}
