//! What kind of file something is, by what is in it before what it is called.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Program,
    Script,
    Shortcut,
    Document,
    Archive,
    Installer,
    Other,
}

const SCRIPTS: [&str; 22] = ["ps1", "psm1", "psd1", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "sct", "py", "pyw", "lua", "luau", "ahk", "au3", "reg", "url", "rbxmx"];
const OLD_OFFICE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const SHORTCUT: &[u8] = &[0x4C, 0, 0, 0, 0x01, 0x14, 0x02, 0];

pub fn ending(name: &str) -> String {
    let name = name.rsplit(['\\', '/']).next().unwrap_or_default();
    name.rsplit_once('.').map(|(_, ending)| ending.trim_end().to_lowercase()).unwrap_or_default()
}

/// The start of the file is enough for this.
pub fn kind(name: &str, data: &[u8]) -> Kind {
    let ending = ending(name);
    match data {
        _ if data.starts_with(b"MZ") => Kind::Program,
        _ if data.starts_with(SHORTCUT) => Kind::Shortcut,
        _ if data.starts_with(OLD_OFFICE) => if ending == "msi" || ending == "msp" { Kind::Installer } else { Kind::Document },
        _ if data.starts_with(b"PK\x03\x04") => if ["docm", "xlsm", "pptm", "docx", "xlsx", "pptx"].contains(&ending.as_str()) { Kind::Document } else { Kind::Archive },
        _ if data.starts_with(b"%PDF") || data.starts_with(b"{\\rtf") => Kind::Document,
        _ if [&b"Rar!"[..], b"7z\xBC\xAF", b"\x1F\x8B", b"MSCF"].iter().any(|start| data.starts_with(start)) => Kind::Archive,
        _ if SCRIPTS.contains(&ending.as_str()) => Kind::Script,
        _ => Kind::Other,
    }
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Program => "Program",
            Self::Script => "Script",
            Self::Shortcut => "Shortcut",
            Self::Document => "Document",
            Self::Archive => "Archive",
            Self::Installer => "Installer",
            Self::Other => "Other file",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_inside_counts_more_than_the_name() {
        assert_eq!(kind("photo.jpg", b"MZ\x90\0"), Kind::Program);
        assert_eq!(kind("a.docm", b"PK\x03\x04"), Kind::Document);
        assert_eq!(kind(r"C:\x.y\setup.PS1", b"write-host"), Kind::Script);
        assert_eq!(kind("readme", b"hello"), Kind::Other);
    }
}
