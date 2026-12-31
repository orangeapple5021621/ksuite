//! Every settings page worth finding, and where the suite's own Settings covers the same.

use crate::art::Art;

pub struct Page {
    pub name: &'static str,
    /// Windows' page, opened as `ms-settings:PAGE`.
    pub windows: &'static str,
    /// Its sign in Windows' icon font, for a Windows without the picture.
    pub glyph: &'static str,
    pub art: Art,
    /// The page of `ksettings.exe`, or empty where only Windows has it.
    pub own: &'static str,
}

const fn page(name: &'static str, windows: &'static str, glyph: &'static str, art: Art, own: &'static str) -> Page {
    Page { name, windows, glyph, art, own }
}

pub const PAGES: [Page; 40] = [
    page("Display settings", "display", "\u{E7F4}", ("Display.dll", 1), "display"),
    page("Night light", "nightlight", "\u{E708}", ("imageres.dll", 101), "display"),
    page("Sound settings", "sound", "\u{E767}", ("mmres.dll", 3004), "sound"),
    page("Volume mixer", "apps-volume", "\u{E9E9}", ("mmres.dll", 3010), "sound"),
    page("Notifications", "notifications", "\u{EA8F}", ("ActionCenterCPL.dll", 1), "notifications"),
    page("Power settings", "powersleep", "\u{E945}", ("powercpl.dll", 1), "power"),
    page("Storage settings", "storagesense", "\u{EDA2}", ("imageres.dll", 36), "storage"),
    page("Clipboard settings", "clipboard", "\u{E77F}", ("shell32.dll", 16763), "mouse"),
    page("About this PC", "about", "\u{E977}", ("imageres.dll", 149), "about"),
    page("Bluetooth & devices", "bluetooth", "\u{E702}", ("netshell.dll", 1613), "devices"),
    page("Printers & scanners", "printers", "\u{E749}", ("imageres.dll", 51), "devices"),
    page("Mouse settings", "mousetouchpad", "\u{E962}", ("ddores.dll", 2212), "mouse"),
    page("Keyboard settings", "typing", "\u{E765}", ("ddores.dll", 2210), "mouse"),
    page("USB settings", "usb", "\u{E88E}", ("ddores.dll", 2389), "devices"),
    page("Network & internet", "network-status", "\u{E774}", ("netcenter.dll", 1), "network"),
    page("Wi-Fi settings", "network-wifi", "\u{E701}", ("NetworkExplorer.dll", 118), "network"),
    page("Ethernet settings", "network-ethernet", "\u{E839}", ("shell32.dll", 19), "network"),
    page("VPN settings", "network-vpn", "\u{E705}", ("NetworkExplorer.dll", 101), "network"),
    page("Proxy settings", "network-proxy", "\u{E968}", ("shell32.dll", 14), "network"),
    page("Personalization", "personalization", "\u{E771}", ("imageres.dll", 197), "look"),
    page("Background settings", "personalization-background", "\u{E91B}", ("imageres.dll", 1003), "wallpaper"),
    page("Colors", "colors", "\u{E790}", ("DiagCpl.dll", 508), "look"),
    page("Themes", "themes", "\u{E793}", ("themecpl.dll", 1), "themes"),
    page("Lock screen settings", "lockscreen", "\u{EE3F}", ("imageres.dll", 59), "look"),
    page("Fonts", "fonts", "\u{E8D2}", ("imageres.dll", 77), "look"),
    page("Installed apps", "appsfeatures", "\u{E71D}", ("imageres.dll", 87), "apps"),
    page("Default apps", "defaultapps", "\u{ECAA}", ("imageres.dll", 24), "apps"),
    page("Startup apps", "startupapps", "\u{E768}", ("imageres.dll", 5362), "apps"),
    page("Your account", "yourinfo", "\u{E77B}", ("usercpl.dll", 1), "account"),
    page("Sign-in options", "signinoptions", "\u{E8D7}", ("imageres.dll", 82), "account"),
    page("Date & time", "dateandtime", "\u{E823}", ("timedate.cpl", 50), "time"),
    page("Language & region", "regionlanguage", "\u{F2B7}", ("input.dll", 200), "time"),
    page("Game Mode", "gaming-gamemode", "\u{E7FC}", ("ddores.dll", 2207), "gaming"),
    page("Graphics settings", "display-advancedgraphics", "\u{E950}", ("imageres.dll", 109), "gaming"),
    page("Accessibility", "easeofaccess", "\u{E776}", ("imageres.dll", 86), "access"),
    page("Microphone privacy", "privacy-microphone", "\u{E720}", ("ddores.dll", 2014), "privacy"),
    page("Camera privacy", "privacy-webcam", "\u{E722}", ("imageres.dll", 57), "privacy"),
    page("Windows Update", "windowsupdate", "\u{E895}", ("shell32.dll", 16739), "updates"),
    page("Recovery options", "recovery", "\u{E81C}", ("imageres.dll", 1022), "about"),
    page("Developer settings", "developers", "\u{EC7A}", ("imageres.dll", 5372), "about"),
];

/// How the less known addresses of Windows' pages begin, and our page for them. The longest that fits counts.
pub const OTHERS: &[(&str, &[&str])] = &[
    ("access", &["easeofaccess"]),
    ("account", &["signinoptions", "yourinfo", "emailandaccounts", "sync", "workplace", "family-group"]),
    ("about", &["activation", "developers", "recovery", "findmydevice"]),
    ("adapters", &["network-dialup", "network-advancedsettings", "network-vpn"]),
    ("apps", &["apps", "startup", "default", "maps", "videoplayback"]),
    ("devices", &["bluetooth", "connecteddevices", "camera", "mobile-devices", "printers", "usb", "project", "cloudprint"]),
    ("backups", &["backup"]),
    ("disks", &["disksandvolumes"]),
    ("display", &["display", "screenrotation", "nightlight"]),
    ("effects", &["easeofaccess-visualeffects"]),
    ("encryption", &["deviceencryption"]),
    ("features", &["optionalfeatures"]),
    ("gaming", &["gaming", "xbox"]),
    ("lean", &["privacy-feedback", "privacy-general", "privacy-activityhistory"]),
    ("themes", &["themes"]),
    ("look", &["personalization", "colors", "lockscreen", "fonts", "taskbar", "multitasking", "tabletmode"]),
    ("indexing", &["search-moredetails", "cortana-windowssearch"]),
    ("mouse", &["mouse", "devices-touchpad", "typing", "pen", "wheel", "clipboard", "keyboard-advanced", "devicestyping"]),
    ("network", &["network", "wifi", "proximity", "delivery-optimization-activity"]),
    ("notifications", &["notifications", "quiet"]),
    ("people", &["otherusers", "assignedaccess"]),
    ("plugged", &["autoplay"]),
    ("pools", &["storagespaces"]),
    ("power", &["power", "battery", "energy", "presence"]),
    ("privacy", &["privacy", "search", "cortana", "crossdevice"]),
    ("protection", &["windowsdefender", "security"]),
    ("sound", &["sound", "apps-volume"]),
    ("speech", &["speech", "easeofaccess-speechrecognition", "privacy-speech"]),
    ("storage", &["storage", "savelocations"]),
    ("system", &["remotedesktop"]),
    ("time", &["dateandtime", "region", "keyboard", "language"]),
    ("repairs", &["troubleshoot"]),
    ("updates", &["windowsupdate", "windowsinsider", "delivery-optimization"]),
];

/// Links from before there was `ms-settings:`, which programs still use.
pub const OLD_LINKS: [(&str, &str); 17] = [
    ("ms-availablenetworks", "network"),
    ("ms-settings-airplanemode", "network"),
    ("ms-settings-bluetooth", "devices"),
    ("ms-settings-cellular", "network"),
    ("ms-settings-displays-topology", "display"),
    ("ms-settings-emailandaccounts", "account"),
    ("ms-settings-language", "time"),
    ("ms-settings-location", "privacy"),
    ("ms-settings-lock", "look"),
    ("ms-settings-mobilehotspot", "network"),
    ("ms-settings-notifications", "notifications"),
    ("ms-settings-power", "power"),
    ("ms-settings-privacy", "privacy"),
    ("ms-settings-proximity", "network"),
    ("ms-settings-screenrotation", "display"),
    ("ms-settings-wifi", "network"),
    ("ms-settings-workplace", "account"),
];

/// The suite's page for a `ms-settings:` address, or for an older link. An address without a page is the front page.
pub fn own(address: &str) -> Option<&'static str> {
    let old = |(link, own): &(&'static str, &'static str)| address.strip_prefix(link).is_some_and(|rest| rest.starts_with(':')).then_some(*own);
    if let Some(own) = OLD_LINKS.iter().find_map(old) {
        return Some(own);
    }
    let windows = address.strip_prefix("ms-settings:")?;
    if windows.is_empty() {
        return Some("display");
    }
    let windows = windows.split(['?', '&']).next().unwrap_or_default();
    let known = PAGES.iter().find(|page| page.windows == windows).map(|page| page.own).filter(|own| !own.is_empty());
    known.or_else(|| {
        let fitting = OTHERS.iter().flat_map(|(own, begins)| begins.iter().map(move |begin| (*own, *begin))).filter(|(_, begin)| windows.starts_with(begin));
        fitting.max_by_key(|(_, begin)| begin.len()).map(|(own, _)| own)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_lead_to_the_own_page_only_where_there_is_one() {
        assert_eq!(own("ms-settings:"), Some("display"));
        assert_eq!((own("ms-settings-wifi:"), own("ms-availablenetworks:"), own("ms-settings-wifi"), own("ms-settings-sound:")), (Some("network"), Some("network"), None, None));
        assert!(OLD_LINKS.iter().all(|(_, page)| PAGES.iter().any(|known| known.own == *page)));
        assert_eq!(own("ms-settings:typing"), Some("mouse"));
        assert_eq!(own("ms-settings:easeofaccess-visualeffects"), Some("effects"));
        assert_eq!(own("ms-settings:network-mobilehotspot?x=1"), Some("network"));
        assert_eq!(own("ms-settings:signinoptions-launchfingerprintenrollment"), Some("account"));
        assert_eq!((own("ms-settings:signinoptions"), own("ms-settings:nothing"), own(r"C:\a.exe")), (Some("account"), None, None));
    }
}
