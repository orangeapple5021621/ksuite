//! How the menus and taskbars of Linux get to know the programs.
//! https://specifications.freedesktop.org/desktop-entry-spec/latest/

pub struct Program {
    pub file: &'static str,
    name: &'static str,
    about: &'static str,
    sorts: &'static str,
    /// What people may type to find it.
    words: &'static str,
    /// What files it opens.
    kinds: &'static [&'static str],
    /// What else it can be started for: the name of that, and the word for the command line.
    deeds: &'static [(&'static str, &'static str)],
    /// Lines that no other program has.
    more: &'static str,
}

const PICTURES: [&str; 12] = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/tiff", "image/svg+xml", "image/x-icon", "image/vnd.microsoft.icon", "image/x-tga", "image/x-portable-pixmap", "image/qoi"];
const TEXTS: [&str; 11] = ["text/plain", "text/markdown", "text/x-log", "text/csv", "text/css", "text/x-csrc", "text/x-python", "text/rust", "application/json", "application/xml", "application/x-shellscript"];
const WRITTEN: [&str; 9] = [
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "application/vnd.openxmlformats-officedocument.wordprocessingml.template", "application/vnd.ms-word.document.macroenabled.12",
    "application/vnd.ms-word.template.macroenabled.12", "application/msword", "application/rtf", "text/rtf", "application/vnd.oasis.opendocument.text", "application/vnd.oasis.opendocument.text-template",
];
const READ: [&str; 8] = ["message/rfc822", "application/vnd.ms-outlook", "text/vcard", "text/calendar", "application/vnd.ms-htmlhelp", "application/x-chm", "application/oxps", "application/vnd.ms-xpsdocument"];
const PACKED: [&str; 11] = ["inode/directory", "application/zip", "application/x-7z-compressed", "application/x-tar", "application/x-compressed-tar", "application/x-bzip-compressed-tar", "application/x-xz-compressed-tar", "application/x-zstd-compressed-tar", "application/gzip", "application/vnd.ms-cab-compressed", "application/x-java-archive"];

const INSTALLED: [&str; 9] = [
    "application/vnd.debian.binary-package", "application/x-deb", "application/x-alpm-package", "application/x-zstd-compressed-alpm-package", "application/vnd.flatpak.ref", "application/vnd.flatpak",
    "x-scheme-handler/appstream", "x-scheme-handler/apt", "x-scheme-handler/pacman",
];
const FONTS: [&str; 8] = ["font/ttf", "font/otf", "font/collection", "font/sfnt", "application/x-font-ttf", "application/x-font-otf", "application/vnd.ms-opentype", "application/x-font-truetype"];
const PLAYED: [&str; 34] = [
    "video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo", "video/vnd.avi", "video/x-ms-wmv", "video/mpeg", "video/mp2t", "video/3gpp", "video/3gpp2", "video/ogg", "video/x-m4v", "application/x-matroska",
    "audio/mpeg", "audio/mp4", "audio/x-m4a", "audio/x-m4b", "audio/aac", "audio/flac", "audio/x-flac", "audio/ogg", "audio/x-vorbis+ogg", "audio/x-opus+ogg", "audio/opus", "audio/wav", "audio/x-wav", "audio/vnd.wave", "audio/x-ms-wma",
    "audio/x-aiff", "audio/basic", "audio/x-matroska", "audio/x-mpegurl", "audio/x-scpls",
];
/// For what only opens with something in it.
const HIDDEN: &str = "NoDisplay=true\n";

pub const PROGRAMS: [Program; 22] = [
    Program { file: "kfiles", name: "Files", about: "Folders, drives and archives", sorts: "System;FileTools;FileManager", words: "explorer;folders;manager;unzip", kinds: &PACKED, deeds: &[], more: "" },
    Program { file: "knote", name: "Notepad", about: "Write and read plain text", sorts: "Utility;TextEditor", words: "text;editor;notes", kinds: &TEXTS, deeds: &[], more: "" },
    Program { file: "kwrite", name: "Write", about: "Letters and other documents", sorts: "Office;WordProcessor", words: "word;document;letter;docx;odt;rtf", kinds: &WRITTEN, deeds: &[("New document", "--new")], more: "" },
    Program { file: "kread", name: "Reader", about: "Saved mails, contacts, dates, help files and XPS sheets", sorts: "Office;Viewer", words: "mail;eml;msg;vcf;ics;chm;xps", kinds: &READ, deeds: &[], more: "" },
    Program { file: "kstick", name: "Sticky Notes", about: "Short notes on the desktop", sorts: "Utility", words: "notes;reminder", kinds: &[], deeds: &[], more: "" },
    Program { file: "kview", name: "Photos", about: "Look at pictures and turn them", sorts: "Graphics;Viewer;2DGraphics", words: "pictures;images;viewer;slideshow", kinds: &PICTURES, deeds: &[], more: "" },
    Program { file: "kpaint", name: "Paint", about: "Draw and change pictures", sorts: "Graphics;2DGraphics;RasterGraphics", words: "draw;image;editor", kinds: &PICTURES, deeds: &[], more: "" },
    Program {
        file: "ksnip", name: "Snipping Tool", about: "Pictures of the screen, and the text in them", sorts: "Graphics;Utility", words: "screenshot;screen;capture;print;colour;ocr",
        kinds: &[], deeds: &[("Whole screen", "--whole"), ("Window in front", "--front"), ("Copy text", "--text"), ("Pick a colour", "--colour")],
        // KWin gives pictures of the screen, and the places of windows, only to programs that ask for it in here.
        more: "X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\nX-KDE-Wayland-Interfaces=org_kde_plasma_window_management\n",
    },
    Program { file: "kcalc", name: "Calculator", about: "Sums, graphs, units and currencies", sorts: "Utility;Calculator", words: "sum;convert;units;maths", kinds: &[], deeds: &[], more: "" },
    Program { file: "kclock", name: "Clock", about: "Alarms, timers and the time elsewhere", sorts: "Utility;Clock", words: "alarm;timer;stopwatch;world", kinds: &[], deeds: &[], more: "" },
    Program { file: "kterm", name: "Terminal", about: "Commands, in tabs and splits", sorts: "System;TerminalEmulator", words: "shell;console;command;prompt", kinds: &[], deeds: &[], more: "" },
    Program { file: "ktask", name: "Task Manager", about: "What runs and what it takes", sorts: "System;Monitor", words: "process;performance;cpu;memory;kill", kinds: &[], deeds: &[], more: "" },
    Program { file: "ksettings", name: "Settings", about: "The look of the suite, sound, networks, drives and this PC", sorts: "Settings;DesktopSettings", words: "preferences;options;wifi;bluetooth;volume;theme;display", kinds: &[], deeds: &[], more: "" },
    Program { file: "kplay", name: "Player", about: "Play films and music", sorts: "AudioVideo;Audio;Video;Player", words: "music;song;film;movie;video;radio", kinds: &PLAYED, deeds: &[], more: "" },
    Program { file: "krec", name: "Recorder", about: "Record the microphone or what the computer plays", sorts: "AudioVideo;Audio;Recorder", words: "record;voice;microphone;dictation;sound", kinds: &[], deeds: &[], more: "" },
    Program { file: "kcam", name: "Camera", about: "Take photos and films", sorts: "AudioVideo;Video;Recorder", words: "webcam;photo;picture;film;video;qr", kinds: &[], deeds: &[], more: "" },
    Program { file: "kget", name: "Get", about: "Find programs, install them and keep them new", sorts: "System;PackageManager", words: "install;software;store;update;app;remove;apt;pacman;flatpak", kinds: &INSTALLED, deeds: &[("Updates", "updates"), ("Installed", "installed")], more: "" },
    Program { file: "kpage", name: "Scan", about: "Pages from a scanner into a PDF or pictures", sorts: "Graphics;Scanning", words: "scanner;scan;paper;page;document;pdf;copy", kinds: &[], deeds: &[], more: "" },
    Program { file: "ksend", name: "Quick Send", about: "Files to a phone and back, straight through your own network", sorts: "Network;FileTransfer", words: "phone;share;transfer;airdrop;qr;send", kinds: &[], deeds: &[], more: "" },
    Program { file: "kfont", name: "Font", about: "Look at a font and install it", sorts: "Graphics;Viewer", words: "letters;typeface;install", kinds: &FONTS, deeds: &[], more: HIDDEN },
    Program { file: "kprint", name: "Print", about: "Pictures and texts on paper, or as a PDF", sorts: "Utility;Printing", words: "printer;paper;pdf", kinds: &[], deeds: &[], more: HIDDEN },
    Program {
        file: "kshell", name: "K Suite", about: "The bar on top of the screen, and Start", sorts: "System", words: "bar;panel;start;launcher",
        kinds: &[], deeds: &[("Open Start", "--toggle"), ("Close the bar", "--quit")],
        // Plasma tells only programs that ask for it in here which windows are open.
        more: "X-KDE-Wayland-Interfaces=org_kde_plasma_window_management\n",
    },
];

/// What Get may do with the rights of the whole computer, and who has to say yes to that.
/// https://polkit.pages.freedesktop.org/polkit/polkit.8.html
pub const RIGHTS: (&str, &str) = ("usr/share/polkit-1/actions/ksuite.get.policy", include_str!("../../ksuite.get.policy"));

/// Where a package puts the programs, next to each other, because they start one another.
pub const HOME: &str = "usr/lib/ksuite";

impl Program {
    /// KDE has programs with some of these names.
    pub fn id(&self) -> String {
        format!("ksuite-{}", self.file)
    }

    pub fn entry(&self) -> String {
        let id = self.id();
        let (path, files) = (format!("/{HOME}/{}", self.file), if self.kinds.is_empty() { "" } else if self.kinds.iter().any(|kind| kind.starts_with("x-scheme-handler/")) { " %U" } else { " %F" });
        let list = |all: &str| if all.is_empty() { String::new() } else { format!("{all};") };
        let mut text = format!("[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={path}{files}\nTryExec={path}\nIcon={id}\nStartupWMClass={id}\nTerminal=false\nCategories={}\nKeywords={}\n", self.name, self.about, list(self.sorts), list(self.words));
        if !self.kinds.is_empty() {
            text += &format!("MimeType={}\n", list(&self.kinds.join(";")));
        }
        text += self.more;
        let names: Vec<String> = self.deeds.iter().map(|(_, word)| word.trim_start_matches('-').to_string()).collect();
        if !names.is_empty() {
            text += &format!("Actions={}\n", list(&names.join(";")));
        }
        for ((name, word), id) in self.deeds.iter().zip(names) {
            text += &format!("\n[Desktop Action {id}]\nName={name}\nExec={path} {word}\n");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_hold_what_a_menu_wants_to_know() {
        let of = |file: &str| PROGRAMS.iter().find(|program| program.file == file).unwrap().entry();
        let bar = of("kshell");
        assert!(bar.contains("\nExec=/usr/lib/ksuite/kshell\n") && bar.contains("\nX-KDE-Wayland-Interfaces=org_kde_plasma_window_management\nActions=toggle;quit;\n"));
        assert!(bar.ends_with("\n[Desktop Action quit]\nName=Close the bar\nExec=/usr/lib/ksuite/kshell --quit\n"));
        let files = of("kfiles");
        assert!(files.contains(" %F\n") && files.contains("\nMimeType=inode/directory;application/zip;") && files.contains("\nIcon=ksuite-kfiles\n"));
        assert!(!of("kcalc").contains("MimeType"));
        assert!(of("kget").contains("/kget %U\n") && of("kget").ends_with("\n[Desktop Action installed]\nName=Installed\nExec=/usr/lib/ksuite/kget installed\n"));
    }
}
