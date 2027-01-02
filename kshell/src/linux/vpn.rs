//! Mullvad's own program says what becomes of the tunnel, line by line.

use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::time::Duration;

/// Has `changed` called whenever the tunnel may be another one, from then on.
pub fn follow(changed: fn()) {
    /// Its service can start later than the bar, or start anew.
    const PAUSE: Duration = Duration::from_secs(20);
    std::thread::spawn(move || loop {
        let listener = kit::mullvad::command(&["status", "listen"]).and_then(|mut command| command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok());
        if let Some(mut listener) = listener {
            let lines = listener.stdout.take().map(BufReader::new).into_iter().flat_map(BufRead::lines);
            lines.map_while(Result::ok).for_each(|_| changed());
            let _ = listener.wait();
            changed();
        }
        std::thread::sleep(PAUSE);
    });
}

/// Opens Mullvad's own window, for everything beyond on and off.
pub fn open_app() {
    let _ = kit::apps::launch(&[kit::mullvad::app().to_string_lossy().into_owned()], None, None);
}
