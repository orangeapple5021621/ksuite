//! Shows what a plugin can do: a tab, a window, a choice in the settings, and calls.
//! It came with Akeno, written in C++; this is the same in Rust.

use kcord_plugin::{plugin, About, Field, Host, Label, Plugin, Switch};
use std::cell::Cell;
use std::rc::Rc;

/// Leaves out the people that open over a conversation when this account goes into its call.
const HIDE: &str = "hide_voice_modal";
const HIDE_LABEL: &str = "Hide what opens in a call";

/// What changes on the tab and in the window.
#[derive(Default)]
struct Seen {
    labels: [Cell<Option<Label>>; 2],
    switches: [Cell<Option<Switch>>; 2],
}

struct Example {
    host: Host,
    seen: Rc<Seen>,
}

fn status(host: Host) -> String {
    match host.call() {
        _ if !host.is_connected() => "Discord can't be reached.".into(),
        Some(channel) => format!("In a call, in channel {channel}."),
        None => "Connected to Discord, and not in a call.".into(),
    }
}

impl Seen {
    fn renew(&self, host: Host) {
        self.labels.iter().filter_map(Cell::get).for_each(|label| host.set_label(label, &status(host)));
        self.switches.iter().filter_map(Cell::get).for_each(|switch| host.set_switch(switch, host.feature(HIDE)));
    }
}

fn hide(host: Host, seen: &Rc<Seen>) -> impl FnMut(bool) + 'static {
    let seen = seen.clone();
    move |on| {
        host.set_feature(HIDE, on);
        seen.renew(host);
    }
}

fn join(host: Host, field: Field) {
    match host.text_of(field).trim().parse() {
        Ok(channel) => host.join(channel),
        Err(_) => host.warn("That is not the number of a channel."),
    }
}

fn open_window(host: Host, seen: &Rc<Seen>) {
    let panel = host.panel(10, 16);
    panel.header("Example window", "Opened by a plugin.");
    seen.labels[1].set(Some(panel.label(&status(host))));
    seen.switches[1].set(Some(panel.switch(HIDE_LABEL, host.feature(HIDE), hide(host, seen))));
    panel.line();
    let field = panel.field("Number of a voice channel", "");
    panel.button("Join", move || join(host, field));
    panel.button("Hang up", move || host.hang_up());
    host.window("window", "Example plugin", (420, 320), panel);
}

impl Plugin for Example {
    const ABOUT: About = About { id: "akeno.plugin.example", name: "Example Plugin", version: "2.0.0", author: "Akeno, K Suite", about: "Shows tabs, windows, calls and choices, and hides what opens in a call." };

    fn load(host: Host) -> Self {
        let seen = Rc::new(Seen::default());
        host.option(HIDE, HIDE_LABEL, "The people in a call don't open over the conversation any more.", host.feature(HIDE), hide(host, &seen));

        let panel = host.panel(12, 20);
        panel.header("Example tab", "Made by a plugin that is written in Rust.");
        seen.labels[0].set(Some(panel.label(&status(host))));
        seen.switches[0].set(Some(panel.switch(HIDE_LABEL, host.feature(HIDE), hide(host, &seen))));
        panel.line();
        let own = seen.clone();
        panel.button("Open a window", move || open_window(host, &own));
        panel.button("Hang up", move || host.hang_up());
        host.tab("home", "Example", panel);

        let own = seen.clone();
        host.menu("Example window", move || open_window(host, &own));
        Self { host, seen }
    }

    fn ready(&mut self) {
        self.seen.renew(self.host);
    }

    fn cut(&mut self) {
        self.seen.renew(self.host);
    }

    fn call_began(&mut self, channel: u64) {
        self.host.log(&format!("In a call in {channel}"));
        self.seen.renew(self.host);
    }

    fn call_ended(&mut self) {
        self.host.log("The call is over");
        self.seen.renew(self.host);
    }
}

plugin!(Example);
