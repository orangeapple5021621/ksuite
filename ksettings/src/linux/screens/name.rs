//! What a screen calls itself.

/// The name from the screen in this socket, or one that helps as well.
pub fn of(socket: &str) -> String {
    if socket.starts_with("eDP") || socket.starts_with("LVDS") || socket.starts_with("DSI") {
        return "Built-in screen".into();
    }
    let sockets = std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten();
    let own = sockets.filter(|one| one.file_name().to_string_lossy().split_once('-').is_some_and(|(_, name)| name == socket));
    own.filter_map(|one| std::fs::read(one.path().join("edid")).ok()).find_map(|about| in_edid(&about)).unwrap_or_else(|| format!("Screen {socket}"))
}

/// Four descriptions of 18 bytes each, one of which may be its name.
fn in_edid(about: &[u8]) -> Option<String> {
    const NAME: [u8; 4] = [0, 0, 0, 0xFC];
    let text = about.get(54..126)?.chunks_exact(18).find(|one| one[..4] == NAME)?;
    let name = String::from_utf8_lossy(&text[5..]).split('\n').next().unwrap_or_default().trim().to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_found_in_what_a_screen_says() {
        let mut about = vec![0u8; 128];
        about[72..90].copy_from_slice(b"\0\0\0\xFC\0DELL U2720Q\n ");
        assert_eq!(in_edid(&about).as_deref(), Some("DELL U2720Q"));
        assert_eq!((in_edid(&[0; 128]), in_edid(&[])), (None, None));
        assert_eq!(of("eDP-1"), "Built-in screen");
    }
}
