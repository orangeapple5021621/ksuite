//! Where Discord lives. A build for rehearsals may talk to a made-up one on this PC instead.

/// The made-up Discord, which `stage.py` plays.
#[cfg(feature = "rehearse")]
fn stage() -> Option<String> {
    std::env::var("KCORD_STAGE").ok()
}

#[cfg(not(feature = "rehearse"))]
fn stage() -> Option<String> {
    None
}

pub fn is_rehearsal() -> bool {
    cfg!(feature = "rehearse")
}

/// Whether a rehearsal begins before the door.
pub fn is_outside() -> bool {
    stage().is_none() || std::env::var_os("KCORD_OUTSIDE").is_some()
}

/// The address of `path` in Discord's interface.
pub fn ask(path: &str) -> String {
    stage().map_or_else(|| format!("https://discord.com/api/v9{path}"), |stage| format!("http://{stage}/api{path}"))
}

/// What the addresses of Discord's own pages start with.
pub fn pages() -> String {
    stage().map_or_else(|| "https://discord.com/".into(), |stage| format!("http://{stage}/"))
}

pub fn line() -> String {
    stage().map_or_else(|| "wss://gateway.discord.gg".into(), |stage| format!("ws://{stage}/line"))
}

/// Pictures of people, servers and the like.
pub fn picture(path: &str) -> String {
    stage().map_or_else(|| format!("https://cdn.discordapp.com{path}"), |stage| format!("http://{stage}/pictures{path}"))
}
