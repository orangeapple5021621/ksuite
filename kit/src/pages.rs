//! Every settings page worth finding, and where the suite's own Settings covers the same.

pub struct Page {
    pub name: &'static str,
    /// Windows' page, opened as `ms-settings:PAGE`.
    pub windows: &'static str,
    /// Its sign in Windows' icon font.
    pub glyph: &'static str,
    /// The page of `ksettings.exe`, or empty where only Windows has it.
    pub own: &'static str,
}

const fn page(name: &'static str, windows: &'static str, glyph: &'static str, own: &'static str) -> Page {
    Page { name, windows, glyph, own }
}

pub const PAGES: [Page; 40] = [
    page("Display settings", "display", "\u{E7F4}", "display"),
    page("Night light", "nightlight", "\u{E708}", "display"),
    page("Sound settings", "sound", "\u{E767}", "sound"),
    page("Volume mixer", "apps-volume", "\u{E9E9}", "sound"),
    page("Notifications", "notifications", "\u{EA8F}", "notifications"),
    page("Power settings", "powersleep", "\u{E945}", "power"),
    page("Storage settings", "storagesense", "\u{EDA2}", "storage"),
    page("Clipboard settings", "clipboard", "\u{E77F}", "mouse"),
    page("About this PC", "about", "\u{E977}", "about"),
    page("Bluetooth & devices", "bluetooth", "\u{E702}", "devices"),
    page("Printers & scanners", "printers", "\u{E749}", "devices"),
    page("Mouse settings", "mousetouchpad", "\u{E962}", "mouse"),
    page("Keyboard settings", "typing", "\u{E765}", "mouse"),
    page("USB settings", "usb", "\u{E88E}", "devices"),
    page("Network & internet", "network-status", "\u{E774}", "network"),
    page("Wi-Fi settings", "network-wifi", "\u{E701}", "network"),
    page("Ethernet settings", "network-ethernet", "\u{E839}", "network"),
    page("VPN settings", "network-vpn", "\u{E705}", "network"),
    page("Proxy settings", "network-proxy", "\u{E968}", "network"),
    page("Personalization", "personalization", "\u{E771}", "look"),
    page("Background settings", "personalization-background", "\u{E91B}", "wallpaper"),
    page("Colors", "colors", "\u{E790}", "look"),
    page("Themes", "themes", "\u{E793}", "look"),
    page("Lock screen settings", "lockscreen", "\u{EE3F}", "look"),
    page("Fonts", "fonts", "\u{E8D2}", "look"),
    page("Installed apps", "appsfeatures", "\u{E71D}", "apps"),
    page("Default apps", "defaultapps", "\u{ECAA}", "apps"),
    page("Startup apps", "startupapps", "\u{E768}", "apps"),
    page("Your account", "yourinfo", "\u{E77B}", "account"),
    page("Sign-in options", "signinoptions", "\u{E8D7}", "account"),
    page("Date & time", "dateandtime", "\u{E823}", "time"),
    page("Language & region", "regionlanguage", "\u{F2B7}", "time"),
    page("Game Mode", "gaming-gamemode", "\u{E7FC}", "gaming"),
    page("Graphics settings", "display-advancedgraphics", "\u{E950}", "gaming"),
    page("Accessibility", "easeofaccess", "\u{E776}", "access"),
    page("Microphone privacy", "privacy-microphone", "\u{E720}", "privacy"),
    page("Camera privacy", "privacy-webcam", "\u{E722}", "privacy"),
    page("Windows Update", "windowsupdate", "\u{E895}", "updates"),
    page("Recovery options", "recovery", "\u{E81C}", "about"),
    page("Developer settings", "developers", "\u{EC7A}", "about"),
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
    ("look", &["personalization", "colors", "themes", "lockscreen", "fonts", "taskbar", "multitasking", "tabletmode"]),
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

/// The suite's page for a `ms-settings:` address. An address without a page is the front page.
pub fn own(address: &str) -> Option<&'static str> {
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
        assert_eq!(own("ms-settings:typing"), Some("mouse"));
        assert_eq!(own("ms-settings:easeofaccess-visualeffects"), Some("effects"));
        assert_eq!(own("ms-settings:network-mobilehotspot?x=1"), Some("network"));
        assert_eq!(own("ms-settings:signinoptions-launchfingerprintenrollment"), Some("account"));
        assert_eq!((own("ms-settings:signinoptions"), own("ms-settings:nothing"), own(r"C:\a.exe")), (Some("account"), None, None));
    }
}
