//! What plays now, and giving orders to it: https://specifications.freedesktop.org/mpris-spec

use crate::status::{media, plays, take_orders, Media, Order, MEDIA_CHANGED};
use kit::bus::{Bus, Value};
use kit::Win;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::Result;
use windows::Win32::Foundation::HWND;

const PLAYERS: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const BUS: &str = "org.freedesktop.DBus";

/// The player that orders go to.
static CURRENT: Mutex<Option<String>> = Mutex::new(None);

/// Follows all players, woken only when something changes.
pub fn watch_media(target: HWND) {
    const PAUSE: Duration = Duration::from_secs(10);
    let orders = take_orders();
    let target = target.0 as isize;
    std::thread::spawn(move || loop {
        let _ = follow(&|| Win { hwnd: HWND(target as *mut _) }.post(MEDIA_CHANGED, 0, 0));
        std::thread::sleep(PAUSE);
    });
    std::thread::spawn(move || {
        let mut bus = None;
        while let Ok(order) = orders.recv() {
            let name = match order {
                Order::Refresh => continue,
                Order::Toggle => "PlayPause",
                Order::Next => "Next",
                Order::Previous => "Previous",
            };
            let Some(player) = CURRENT.lock().unwrap().clone() else { continue };
            bus = bus.or_else(|| Bus::session().ok());
            if bus.as_mut().is_some_and(|bus| bus.ask(&player, PATH, PLAYER, name, &[]).is_err()) {
                bus = None;
            }
        }
    });
    media(Order::Refresh);
}

fn follow(tell: &impl Fn()) -> Result<()> {
    /// One song comes as a burst of messages.
    const CALM: Duration = Duration::from_millis(60);
    const LONG: Duration = Duration::from_secs(24 * 3600);
    let mut bus = Bus::session()?;
    bus.watch(&format!("type='signal',interface='{BUS}.Properties',member='PropertiesChanged',path='{PATH}'"))?;
    bus.watch(&format!("type='signal',interface='{BUS}',member='NameOwnerChanged',arg0namespace='{}'", PLAYERS.trim_end_matches('.')))?;
    loop {
        let found = find(&mut bus)?;
        *CURRENT.lock().unwrap() = found.as_ref().map(|(name, _)| name.clone());
        if plays(found.map(|(_, media)| media).unwrap_or_default()) {
            tell();
        }
        while bus.next(LONG)?.is_none() {}
        while bus.next(CALM)?.is_some() {}
    }
}

/// The player that plays. If none does, the one from before, or else the first that is paused.
fn find(bus: &mut Bus) -> Result<Option<(String, Media)>> {
    let names = bus.ask(BUS, "/org/freedesktop/DBus", BUS, "ListNames", &[])?;
    let names = names.first().map(Value::items).unwrap_or_default().iter().map(Value::text).filter(|name| name.starts_with(PLAYERS));
    let before = CURRENT.lock().unwrap().clone();
    let mut all = Vec::new();
    for name in names {
        // One that hangs is not waited for by the others.
        let about = bus.ask_for(Duration::from_secs(1), &name, PATH, &format!("{BUS}.Properties"), "GetAll", &[PLAYER.into()]);
        let Some(about) = about.ok().and_then(|about| about.into_iter().next()) else { continue };
        let state = about.get("PlaybackStatus").map(Value::text).unwrap_or_default();
        if state == "Playing" || state == "Paused" {
            all.push((name, read(&about)));
        }
    }
    let best = all.iter().position(|(name, media)| media.playing && Some(name) == before.as_ref()).or_else(|| all.iter().position(|(_, media)| media.playing));
    let best = best.or_else(|| all.iter().position(|(name, _)| Some(name) == before.as_ref())).unwrap_or(0);
    Ok((best < all.len()).then(|| all.swap_remove(best)))
}

fn read(about: &Value) -> Media {
    let song = about.get("Metadata");
    let said = |name: &str| song.and_then(|song| song.get(name));
    let artists: Vec<String> = said("xesam:artist").map(|all| all.items().iter().map(Value::text).collect()).unwrap_or_default();
    let title = said("xesam:title").map(Value::text).filter(|title| !title.is_empty());
    // Some only know where the song is.
    let file = || said("xesam:url").map(Value::text).and_then(|url| Some(kit::uri::to_path(&url)?.file_stem()?.to_string_lossy().into_owned()));
    Media {
        title: title.or_else(file).unwrap_or_default(),
        artist: artists.into_iter().filter(|artist| !artist.is_empty()).collect::<Vec<_>>().join(", "),
        playing: about.get("PlaybackStatus").is_some_and(|state| state.as_text() == Some("Playing")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_read_in_every_form() {
        let about = |state: &str, song: Vec<(&str, Value)>| Value::options([("PlaybackStatus", state.into()), ("Metadata", Value::options(song))]);
        let whole = read(&about("Playing", vec![("xesam:title", "Song".into()), ("xesam:artist", Value::texts(["A", "", "B"]))]));
        assert!(whole == Media { title: "Song".into(), artist: "A, B".into(), playing: true });
        let bare = read(&about("Paused", vec![("xesam:url", "file:///home/a/My%20song.ogg".into())]));
        assert!(bare == Media { title: "My song".into(), artist: String::new(), playing: false });
        assert!(read(&Value::options([])) == Media::default());
    }
}
