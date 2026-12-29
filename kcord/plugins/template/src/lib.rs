//! A beginning for a plugin of your own.
//!
//! 1. Copy this folder and give the copy another name in `Cargo.toml`.
//! 2. Change `ABOUT`. The id must be different from that of every other plugin.
//! 3. Build it with `cargo build --release`.
//! 4. Put the `.dll` into Kcord's folder for plugins (Settings, Plugins, Open folder), press Reload, and switch it on.

use kcord_plugin::{plugin, About, Host, Label, Plugin};
use std::cell::Cell;
use std::rc::Rc;

const OPTION: &str = "example_option";
const SAVED: &str = "saved_text";

struct Mine {
    host: Host,
    /// The line in the window that says how things are.
    status: Rc<Cell<Option<Label>>>,
}

fn status(host: Host) -> String {
    let call = host.call().map_or(String::new(), |channel| format!(", in a call in {channel}"));
    if host.is_connected() { format!("Connected as {}{call}", host.me()) } else { "Not connected".into() }
}

fn open_window(host: Host, seen: &Cell<Option<Label>>) {
    let panel = host.panel(10, 16);
    panel.header("My plugin", "Made from the template.");
    seen.set(Some(panel.label(&status(host))));
    panel.switch("An option", host.kept_bool(OPTION, true), move |on| host.keep_bool(OPTION, on));
    panel.line();
    let field = panel.field("Something to remember", &host.kept_text(SAVED, ""));
    panel.button("Save", move || host.keep_text(SAVED, &host.text_of(field)));
    host.window("main", "My plugin", (420, 300), panel);
}

impl Plugin for Mine {
    const ABOUT: About = About { id: "com.example.my_plugin", name: "My Plugin", version: "1.0.0", author: "You", about: "A beginning for a plugin of your own." };

    fn load(host: Host) -> Self {
        let seen = Rc::new(Cell::new(None));
        host.option(OPTION, "An option", "Is remembered until the next start.", true, move |on| host.log(if on { "on" } else { "off" }));
        let own = seen.clone();
        host.menu("My plugin", move || open_window(host, &own));
        Self { host, status: seen }
    }

    fn ready(&mut self) {
        if let Some(label) = self.status.get() {
            self.host.set_label(label, &status(self.host));
        }
    }
}

plugin!(Mine);
