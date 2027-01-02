//! What AppStream says about programs: names, icons and words that are meant for people. Debian writes it down in one way,
//! everybody else in another.

use crate::yaml::{self, Node as Part};
use flate2::read::GzDecoder;
use roxmltree::{Document, Node};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Many times what the largest one is today.
const MOST: u64 = 512 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// What it is known by everywhere, such as `org.kde.krita`.
    pub id: String,
    /// What it is installed with by the tool of the system.
    pub package: String,
    pub name: String,
    pub about: String,
    pub words: String,
    /// The file of its icon.
    pub icon: String,
    pub licence: String,
    pub site: String,
    pub maker: String,
    pub version: String,
    /// Further words that people look for.
    pub others: String,
}

/// What the tool of the system knows about its packages.
pub fn of_system() -> Vec<App> {
    let (mut all, mut seen) = (Vec::new(), Vec::new());
    for home in ["/var/lib/swcatalog", "/usr/share/swcatalog", "/var/lib/app-info", "/usr/share/app-info", "/var/cache/swcatalog"].map(Path::new) {
        for (folder, reads) in [("yaml", of_debian as fn(&str, &Path) -> Vec<App>), ("xml", of_others), ("xmls", of_others)] {
            let files = std::fs::read_dir(home.join(folder)).into_iter().flatten().flatten().map(|file| file.path());
            for file in files {
                // The old place often leads to the new one.
                let real = file.canonicalize().unwrap_or(file);
                if !seen.contains(&real) {
                    all.extend(text_of(&real).map(|text| reads(&text, &home.join("icons"))).unwrap_or_default());
                    seen.push(real);
                }
            }
        }
    }
    all
}

/// What a place for Flatpaks has, from the folder that it keeps for that.
pub fn of_flatpak(folder: &Path) -> Vec<App> {
    let text = text_of(&folder.join("appstream.xml.gz")).or_else(|| text_of(&folder.join("appstream.xml")));
    text.map(|text| of_others(&text, &folder.join("icons"))).unwrap_or_default()
}

fn text_of(file: &Path) -> Option<String> {
    let bytes = std::fs::read(file).ok()?;
    if !bytes.starts_with(&[0x1F, 0x8B]) {
        return String::from_utf8(bytes).ok();
    }
    let mut text = String::new();
    GzDecoder::new(&bytes[..]).take(MOST).read_to_string(&mut text).ok()?;
    Some(text)
}

fn is_program(kind: &str) -> bool {
    ["desktop-application", "desktop", "console-application", "web-application"].contains(&kind)
}

/// Of several sizes, the one that is sharp everywhere and not larger than it has to be.
fn best_icon(all: impl Iterator<Item = (u32, String)>) -> Option<(u32, String)> {
    all.min_by_key(|(size, _)| size.abs_diff(128))
}

/// Documents in YAML with a head that says whose they are.
fn of_debian(text: &str, icons: &Path) -> Vec<App> {
    let mut parts = text.split("\n---\n");
    let origin = parts.next().and_then(|head| yaml::read(head.trim_start_matches("---\n"))).map(|head| head.text("Origin")).unwrap_or_default();
    parts.filter_map(|part| debian_app(part, &icons.join(&origin))).collect()
}

/// The words are there in a hundred languages. Only ours are read.
fn in_our_language(part: &str) -> String {
    const SPOKEN: [&str; 5] = ["Name:", "Summary:", "Description:", "DeveloperName:", "Keywords:"];
    let (mut own, mut is_spoken, mut is_ours) = (String::new(), false, true);
    for line in part.lines() {
        if !line.starts_with([' ', '-']) && !line.is_empty() {
            (is_spoken, is_ours) = (SPOKEN.contains(&line), true);
        } else if is_spoken && line.starts_with("  ") && !line.starts_with("   ") && !line.starts_with("  -") {
            is_ours = line.starts_with("  C:");
        }
        if is_ours {
            own.push_str(line);
            own.push('\n');
        }
    }
    own
}

fn debian_app(part: &str, icons: &Path) -> Option<App> {
    let kind = part.lines().find_map(|line| line.strip_prefix("Type:")).map(str::trim)?;
    if !is_program(kind) || part.lines().any(|line| line.starts_with("Merge:")) {
        return None;
    }
    let about = yaml::read(&in_our_language(part))?;
    let spoken = |name: &str| about.get(name).text("C");
    let icon = best_icon(about.get("Icon").list("cached").iter().filter(|one| one.text("scale").is_empty()).filter_map(|one| Some((one.text("width").parse().ok()?, one.text("name")))));
    let maker = [about.get("Developer").get("name").text("C"), spoken("DeveloperName")].into_iter().find(|name| !name.is_empty());
    let version = if let Part::List(all) = about.get("Releases") { all.first().map(|one| one.text("version")) } else { None };
    Some(App {
        id: about.text("ID"),
        package: about.text("Package"),
        name: spoken("Name"),
        about: spoken("Summary"),
        words: plain(&spoken("Description")),
        icon: icon.map(|(size, name)| icons.join(format!("{size}x{size}")).join(name).to_string_lossy().into_owned()).unwrap_or_default(),
        licence: about.text("ProjectLicense"),
        site: about.get("Url").text("homepage"),
        maker: maker.unwrap_or_default(),
        version: version.unwrap_or_default(),
        others: about.get("Keywords").words("C").join(" "),
    }).filter(|app| !app.name.is_empty())
}

/// A very long list in XML. Each program is read by itself, as all at once would take ten times as much memory.
fn of_others(text: &str, icons: &Path) -> Vec<App> {
    const END: &str = "</component>";
    let head = text.split("<component ").next().unwrap_or_default();
    let origin = head.split("origin=\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or_default();
    // Flatpak keeps the icons of a place in the folder itself.
    let icons = Some(icons.join(origin)).filter(|folder| !origin.is_empty() && folder.is_dir()).unwrap_or(icons.into());
    let (mut all, mut rest) = (Vec::new(), text);
    while let Some(start) = rest.find("<component ") {
        let Some(long) = rest[start..].find(END) else { break };
        let one = &rest[start..start + long + END.len()];
        rest = &rest[start + long + END.len()..];
        all.extend(Document::parse(one).ok().and_then(|one| other_app(one.root_element(), &icons)));
    }
    all
}

fn other_app(about: Node, icons: &Path) -> Option<App> {
    let parts = |name: &'static str| about.children().filter(move |part| part.tag_name().name() == name);
    // Other languages are beside ours, and say which they are.
    let is_ours = |part: &Node| !part.attributes().any(|own| own.name() == "lang");
    let text = |name| parts(name).find(is_ours).and_then(|part| part.text()).unwrap_or_default().trim().to_string();
    if !is_program(about.attribute("type")?) || about.attribute("merge").is_some() {
        return None;
    }
    let bundle = parts("bundle").find(|part| part.attribute("type") == Some("flatpak")).and_then(|part| part.text());
    let id = bundle.and_then(|bundle| bundle.trim().split('/').nth(1)).map_or_else(|| text("id"), String::from);
    let icon = best_icon(parts("icon").filter(|part| part.attribute("type") == Some("cached") && part.attribute("scale").is_none()).filter_map(|part| Some((part.attribute("width")?.parse().ok()?, part.text()?.trim().to_string()))));
    let maker = parts("developer").next().and_then(|part| part.children().find(|part| part.tag_name().name() == "name" && is_ours(part))?.text()).map(|name| name.trim().to_string());
    let keywords = parts("keywords").filter(is_ours).flat_map(|part| part.children()).filter(is_ours).filter_map(|part| part.text()).map(str::trim).filter(|word| !word.is_empty());
    Some(App {
        package: text("pkgname"),
        name: text("name"),
        about: text("summary"),
        words: parts("description").find(is_ours).map(written).unwrap_or_default(),
        icon: icon.map(|(size, name)| icons.join(format!("{size}x{size}")).join(name).to_string_lossy().into_owned()).unwrap_or_default(),
        licence: text("project_license"),
        site: parts("url").find(|part| part.attribute("type") == Some("homepage")).and_then(|part| part.text()).unwrap_or_default().trim().into(),
        maker: maker.unwrap_or_else(|| text("developer_name")),
        version: parts("releases").flat_map(|part| part.children()).find_map(|part| part.attribute("version")).unwrap_or_default().into(),
        others: keywords.collect::<Vec<_>>().join(" "),
        id,
    }).filter(|app| !app.name.is_empty() && !app.id.is_empty())
}

/// Paragraphs and lists, each in a row of its own.
fn written(about: Node) -> String {
    let rows = about.descendants().filter(|part| ["p", "li"].contains(&part.tag_name().name()) && !part.attributes().any(|own| own.name() == "lang"));
    rows.filter_map(|part| {
        let words = part.descendants().filter_map(|part| part.text().filter(|_| part.is_text())).collect::<String>();
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        (!words.is_empty()).then(|| if part.tag_name().name() == "li" { format!("\u{2022} {words}") } else { words })
    }).collect::<Vec<_>>().join("\n")
}

/// The same from a text with such marks in it.
fn plain(text: &str) -> String {
    Document::parse(&format!("<all>{text}</all>")).map_or_else(|_| text.into(), |all| written(all.root_element()))
}

/// Where Flatpak keeps what the places say that it knows: their names, whether they are for everyone, and the folders.
pub fn flatpaks() -> Vec<(String, bool, PathBuf)> {
    let own = kit::settings::folder().parent().map(|data| data.join("flatpak/appstream"));
    let homes = [(true, Some(PathBuf::from("/var/lib/flatpak/appstream"))), (false, own)];
    homes.into_iter().filter_map(|(is_for_all, home)| Some((is_for_all, home?))).flat_map(|(is_for_all, home)| {
        std::fs::read_dir(home).into_iter().flatten().flatten().map(move |place| (place.file_name().to_string_lossy().into_owned(), is_for_all, place.path().join(std::env::consts::ARCH).join("active")))
    }).filter(|(_, _, folder)| folder.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debian_says_it_in_its_own_way() {
        let text = "---\nFile: DEP-11\nOrigin: debian-x\n---\nType: desktop-application\nID: org.gnome.gitg\nPackage: gitg\nProjectLicense: GPL-2.0+\nName:\n  de: Gitg!\n  C: gitg\nSummary:\n  C: 'A viewer: for git'\n  fr: Autre\nDescription:\n  de: >-\n    <p>Ein Betrachter</p>\n  C: >-\n    <p>gitg is a viewer\n    for git.</p>\n\n    <ul>\n      <li>Look</li>\n    </ul>\nDeveloper:\n  name:\n    C: GNOME\nKeywords:\n  C:\n  - git\n  - tree\n  de:\n  - Baum\nUrl:\n  homepage: https://x.y\nIcon:\n  cached:\n  - name: a.png\n    width: 64\n    height: 64\n  - name: b.png\n    width: 128\n    height: 128\n  stock: gitg\nReleases:\n- version: '44'\n  type: stable\n---\nType: addon\nID: x\nPackage: y\nName:\n  C: no\n";
        let all = of_debian(text, Path::new("/icons"));
        assert_eq!(all, [App {
            id: "org.gnome.gitg".into(), package: "gitg".into(), name: "gitg".into(), about: "A viewer: for git".into(), words: "gitg is a viewer for git.\n\u{2022} Look".into(), icon: "/icons/debian-x/128x128/b.png".into(),
            licence: "GPL-2.0+".into(), site: "https://x.y".into(), maker: "GNOME".into(), version: "44".into(), others: "git tree".into(),
        }]);
    }

    #[test]
    fn others_say_it_in_xml() {
        let text = r#"<?xml version="1.0"?><components version="0.14" origin="flatpak"><component type="desktop-application"><id>org.x.Y.desktop</id><name>Why</name><name xml:lang="de">Warum</name><summary xml:lang="de">Nein</summary><summary>A thing</summary><description><p>One <em>two</em></p><ul><li>three</li></ul></description><icon type="cached" width="64" height="64">y.png</icon><icon type="remote">https://z</icon><project_license>MIT</project_license><developer id="x"><name>X</name></developer><url type="homepage">https://x.y</url><keywords><keyword>foo</keyword><keyword xml:lang="de">bar</keyword></keywords><releases><release version="2.0"/><release version="1.0"/></releases><bundle type="flatpak" runtime="r">app/org.x.Y/x86_64/stable</bundle></component><component type="runtime"><id>r</id><name>R</name></component></components>"#;
        let all = of_others(text, Path::new("/icons"));
        assert_eq!(all, [App {
            id: "org.x.Y".into(), package: String::new(), name: "Why".into(), about: "A thing".into(), words: "One two\n\u{2022} three".into(), icon: "/icons/64x64/y.png".into(),
            licence: "MIT".into(), site: "https://x.y".into(), maker: "X".into(), version: "2.0".into(), others: "foo".into(),
        }]);
        assert!(of_others(&text[..text.len() - 200], Path::new("/")).len() <= 1);
    }
}
