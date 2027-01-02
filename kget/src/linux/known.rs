//! Programs that many people want, with a few words on what they are for. Every Linux calls them something else, and some
//! are only to be had from Flathub: the first name that the list knows is the one.

use super::catalogue::{Catalogue, FLATHUB};
use crate::about::{Card, Group};

const GROUPS: [(&str, &[(&[&str], &str)]); 8] = [
    ("Browsers", &[
        (&["firefox", "firefox-esr", "org.mozilla.firefox"], "Browser that belongs to nobody's shop"),
        (&["brave-browser", "com.brave.Browser"], "Browser that blocks adverts"),
        (&["chromium", "org.chromium.Chromium"], "What Chrome is made from"),
        (&["google-chrome-stable", "com.google.Chrome"], "Google's browser"),
        (&["vivaldi", "com.vivaldi.Vivaldi"], "Browser with a switch for everything"),
        (&["zen-browser", "app.zen_browser.zen"], "Calm browser made from Firefox"),
        (&["librewolf", "io.gitlab.librewolf-community"], "Firefox with nothing that reports home"),
    ]),
    ("Talk", &[
        (&["discord", "com.discordapp.Discord"], "Voice, video and text chat"),
        (&["telegram-desktop", "org.telegram.desktop"], "Messenger"),
        (&["signal-desktop", "org.signal.Signal"], "Private messenger"),
        (&["us.zoom.Zoom"], "Video meetings"),
        (&["teamspeak3", "com.teamspeak.TeamSpeak"], "Voice chat for games"),
        (&["thunderbird", "org.mozilla.Thunderbird"], "Mail and email, calendar and contacts"),
    ]),
    ("Games", &[
        (&["steam", "steam-installer", "com.valvesoftware.Steam"], "Game shop and library"),
        (&["org.vinegarhq.Sober"], "Plays Roblox"),
        (&["heroic-games-launcher", "com.heroicgameslauncher.hgl"], "Games from Epic and GOG"),
        (&["lutris", "net.lutris.Lutris"], "Brings Windows games to Linux"),
        (&["prismlauncher", "org.prismlauncher.PrismLauncher"], "Minecraft with mods"),
        (&["com.usebottles.bottles"], "Runs Windows programs"),
    ]),
    ("Music and video", &[
        (&["vlc", "org.videolan.VLC"], "Plays every video and music file"),
        (&["spotify-launcher", "spotify-client", "com.spotify.Client"], "Music from the internet"),
        (&["obs-studio", "com.obsproject.Studio"], "Records the screen and streams it"),
        (&["audacity", "org.audacityteam.Audacity"], "Audio and sound editor"),
        (&["kdenlive", "org.kde.kdenlive"], "Video editor"),
        (&["handbrake", "fr.handbrake.ghb"], "Video converter that makes films smaller"),
    ]),
    ("Pictures", &[
        (&["gimp", "org.gimp.GIMP"], "Photo and picture editor"),
        (&["krita", "org.kde.krita"], "Painting and drawing"),
        (&["inkscape", "org.inkscape.Inkscape"], "Drawings and logos that stay sharp"),
        (&["pinta", "com.github.PintaProject.Pinta"], "Simple photo and picture editor"),
        (&["blender", "org.blender.Blender"], "3D models and films"),
        (&["darktable", "org.darktable.Darktable"], "Develops photos from cameras"),
    ]),
    ("Work", &[
        (&["libreoffice", "libreoffice-fresh", "org.libreoffice.LibreOffice"], "Office with documents, sheets and slides"),
        (&["obsidian", "md.obsidian.Obsidian"], "Notes that stay on this PC"),
        (&["okular", "org.kde.okular"], "PDF reader that can write into them"),
        (&["xournalpp", "com.github.xournalpp.xournalpp"], "Notes by hand"),
        (&["bitwarden", "com.bitwarden.desktop"], "Password manager"),
        (&["keepassxc", "keepassxc-full", "org.keepassxc.KeePassXC"], "Password manager without the internet"),
    ]),
    ("Tools", &[
        (&["qbittorrent", "org.qbittorrent.qBittorrent"], "Torrent downloads"),
        (&["localsend", "org.localsend.localsend_app"], "Sends files to phones and PCs nearby"),
        (&["gparted", "partitionmanager"], "Changes how drives are divided"),
        (&["timeshift"], "Goes back to how the system was"),
        (&["virtualbox", "virt-manager", "org.gnome.Boxes"], "Whole computers in a window"),
        (&["btop", "htop"], "What the PC is busy with, in a terminal"),
    ]),
    ("Code", &[
        (&["code", "com.visualstudio.code", "com.vscodium.codium"], "Code editor"),
        (&["git"], "Keeps every version of your code"),
        (&["io.github.shiftey.Desktop", "gitg"], "Git without commands"),
        (&["python", "python3"], "Programming language"),
        (&["nodejs"], "JavaScript outside the browser"),
        (&["geany", "kate"], "Text and code editor"),
    ]),
];

/// What the same program is called in different places.
pub fn same() -> impl Iterator<Item = &'static [&'static str]> {
    GROUPS.iter().flat_map(|(_, all)| *all).map(|(ids, _)| *ids)
}

pub fn words_of(id: &str) -> Option<&'static str> {
    GROUPS.iter().flat_map(|(_, all)| *all).find(|(ids, _)| ids.contains(&id)).map(|(_, words)| *words)
}

/// Those of them that the list has, and before them what has the others, if that is not asked yet.
pub fn groups(all: &Catalogue) -> Vec<Group> {
    let card = |id: &str, words| all.named(id).map(|entry| Card { id: id.into(), name: entry.name.clone(), words, icon: entry.icon().into() });
    let more = card(FLATHUB, "Steam, Spotify, Discord and thousands more").filter(|_| !all.has_flathub);
    let first = Group { name: "More programs", cards: more.into_iter().collect() };
    let groups = GROUPS.iter().map(|(name, those)| Group { name, cards: those.iter().filter_map(|(ids, words)| ids.iter().find_map(|id| card(id, words))).collect() });
    std::iter::once(first).chain(groups).filter(|group| !group.cards.is_empty()).collect()
}
