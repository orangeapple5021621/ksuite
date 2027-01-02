//! Programs that many people want, with a few words on what they are for. The catalogue has no such words in its
//! list, and nothing that tells the well-known ones from the rest.

use super::catalogue::Catalogue;
use crate::about::{Card, Group};

pub const GROUPS: [(&str, &[(&str, &str)]); 8] = [
    ("Browsers", &[
        ("Mozilla.Firefox", "Browser that belongs to nobody's shop"),
        ("Brave.Brave", "Browser that blocks adverts"),
        ("Google.Chrome", "Google's browser"),
        ("Vivaldi.Vivaldi", "Browser with a switch for everything"),
        ("Zen-Team.Zen-Browser", "Calm browser made from Firefox"),
        ("LibreWolf.LibreWolf", "Firefox with nothing that reports home"),
    ]),
    ("Talk", &[
        ("Discord.Discord", "Voice, video and text chat"),
        ("Telegram.TelegramDesktop", "Messenger"),
        ("OpenWhisperSystems.Signal", "Private messenger"),
        ("Zoom.Zoom", "Video meetings"),
        ("TeamSpeakSystems.TeamSpeakClient", "Voice chat for games"),
        ("Mozilla.Thunderbird", "Mail and email, calendar and contacts"),
    ]),
    ("Games", &[
        ("Valve.Steam", "Game shop and library"),
        ("EpicGames.EpicGamesLauncher", "Game shop with a free game every week"),
        ("GOG.Galaxy", "Games without copy protection"),
        ("PrismLauncher.PrismLauncher", "Minecraft with mods"),
        ("Ubisoft.Connect", "Ubisoft's games"),
        ("ElectronicArts.EADesktop", "EA's games"),
    ]),
    ("Music and video", &[
        ("VideoLAN.VLC", "Plays every video and music file"),
        ("Spotify.Spotify", "Music from the internet"),
        ("OBSProject.OBSStudio", "Records the screen and streams it"),
        ("Audacity.Audacity", "Audio and sound editor"),
        ("KDE.Kdenlive", "Video editor"),
        ("HandBrake.HandBrake", "Video converter that makes films smaller"),
    ]),
    ("Pictures", &[
        ("GIMP.GIMP.3", "Photo and picture editor"),
        ("KDE.Krita", "Painting and drawing"),
        ("Inkscape.Inkscape", "Drawings and logos that stay sharp"),
        ("dotPDN.PaintDotNet", "Simple photo and picture editor"),
        ("BlenderFoundation.Blender", "3D models and films"),
        ("Figma.Figma", "Design with others"),
    ]),
    ("Work", &[
        ("TheDocumentFoundation.LibreOffice", "Office with documents, sheets and slides"),
        ("Obsidian.Obsidian", "Notes that stay on this PC"),
        ("SumatraPDF.SumatraPDF", "Fast PDF reader"),
        ("Notion.Notion", "Notes and plans with others"),
        ("Bitwarden.Bitwarden", "Password manager"),
        ("KeePassXCTeam.KeePassXC", "Password manager without the internet"),
    ]),
    ("Tools", &[
        ("7zip.7zip", "Packs and unpacks archives"),
        ("voidtools.Everything", "Finds every file at once"),
        ("qBittorrent.qBittorrent", "Torrent downloads"),
        ("LocalSend.LocalSend", "Sends files to phones and PCs nearby"),
        ("REALiX.HWiNFO", "Temperatures and hardware"),
        ("Guru3D.Afterburner", "Graphics card tuning"),
    ]),
    ("Code", &[
        ("Microsoft.VisualStudioCode", "Code editor"),
        ("Git.Git", "Keeps every version of your code"),
        ("GitHub.GitHubDesktop", "GitHub without commands"),
        ("Python.Python.3.14", "Programming language"),
        ("OpenJS.NodeJS.LTS", "JavaScript outside the browser"),
        ("Notepad++.Notepad++", "Text and code editor"),
    ]),
];

pub fn words_of(id: &str) -> Option<&'static str> {
    GROUPS.iter().flat_map(|(_, all)| *all).find(|(own, _)| own.eq_ignore_ascii_case(id)).map(|(_, words)| *words)
}

/// Those of them that the catalogue has.
pub fn groups(all: &Catalogue) -> Vec<Group> {
    let card = |(id, words): &(&str, &'static str)| Some(Card { id: id.to_string(), name: all.named(id)?.name.clone(), words, icon: String::new() });
    GROUPS.iter().map(|(name, those)| Group { name, cards: those.iter().filter_map(card).collect() }).collect()
}
