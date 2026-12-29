//! What a plugin for Kcord is made with.
//!
//! A plugin is a type that implements [`Plugin`], in a crate of the kind `cdylib`, handed out with [`plugin!`].
//! Kcord calls it from the thread of its window, so nothing here has to be locked. The file that comes out belongs
//! into Kcord's folder for plugins, which its settings open. A plugin is off until somebody switches it on.

pub mod raw;

use std::ffi::{c_char, c_int, CString};

/// Who a plugin is. The id must be its own, like `com.example.mine`.
pub struct About {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub author: &'static str,
    pub about: &'static str,
}

pub trait Plugin: Sized + 'static {
    const ABOUT: About;

    /// The plugin was switched on, or Kcord started.
    fn load(host: Host) -> Self;
    /// Discord can be reached.
    fn ready(&mut self) {}
    /// The line to Discord was cut.
    fn cut(&mut self) {}
    /// Another conversation was opened.
    fn opened(&mut self, _channel: u64) {}
    fn call_began(&mut self, _channel: u64) {}
    fn call_ended(&mut self) {}
}

/// Kcord, as the plugin sees it.
#[derive(Clone, Copy)]
pub struct Host {
    raw: &'static raw::Host,
    id: &'static str,
}

/// Something on a panel whose content can change.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Label(raw::Thing);
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Switch(raw::Thing);
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Field(raw::Thing);

/// Things below each other, for a tab or a window.
#[derive(Clone, Copy)]
pub struct Panel {
    raw: &'static raw::Host,
    panel: raw::Thing,
}

/// A text as C has it. What comes after a zero inside it is lost.
fn text(text: &str) -> CString {
    CString::new(text.split('\0').next().unwrap_or_default()).unwrap_or_default()
}

extern "C" fn clicked<F: FnMut()>(own: raw::Own) {
    unsafe { (*own.cast::<F>())() }
}

extern "C" fn flipped<F: FnMut(bool)>(on: c_int, own: raw::Own) {
    unsafe { (*own.cast::<F>())(on != 0) }
}

/// Kcord may call it as long as the plugin is there, so it is never given back.
fn keep<F>(action: F) -> raw::Own {
    Box::into_raw(Box::new(action)).cast()
}

fn read(fill: impl Fn(*mut c_char, usize) -> c_int) -> String {
    let mut room = vec![0u8; 4096];
    let long = fill(room.as_mut_ptr().cast(), room.len()).max(0) as usize;
    String::from_utf8_lossy(&room[..long.min(room.len())]).into_owned()
}

impl Host {
    #[doc(hidden)]
    pub fn new(raw: *const raw::Host, id: &'static str) -> Self {
        Self { raw: unsafe { &*raw }, id }
    }

    /// Changes something about Kcord itself. It knows `hide_voice_modal`, which leaves out what opens by itself in a call.
    pub fn set_feature(&self, name: &str, on: bool) {
        (self.raw.set_feature)(text(self.id).as_ptr(), text(name).as_ptr(), on as c_int);
    }

    pub fn feature(&self, name: &str) -> bool {
        (self.raw.get_feature)(text(name).as_ptr()) != 0
    }

    /// Remembers something for the next time.
    pub fn keep_bool(&self, name: &str, on: bool) {
        (self.raw.set_bool)(text(self.id).as_ptr(), text(name).as_ptr(), on as c_int);
    }

    pub fn kept_bool(&self, name: &str, or: bool) -> bool {
        (self.raw.get_bool)(text(self.id).as_ptr(), text(name).as_ptr(), or as c_int) != 0
    }

    pub fn keep_text(&self, name: &str, value: &str) {
        (self.raw.set_string)(text(self.id).as_ptr(), text(name).as_ptr(), text(value).as_ptr());
    }

    pub fn kept_text(&self, name: &str, or: &str) -> String {
        read(|room, long| (self.raw.get_string)(text(self.id).as_ptr(), text(name).as_ptr(), text(or).as_ptr(), room, long))
    }

    /// A choice below the plugin's name in Kcord's settings.
    pub fn option<F: FnMut(bool) + 'static>(&self, name: &str, label: &str, about: &str, or: bool, change: F) {
        (self.raw.register_toggle_option)(text(self.id).as_ptr(), text(name).as_ptr(), text(label).as_ptr(), text(about).as_ptr(), or as c_int, Some(flipped::<F>), keep(change));
    }

    pub fn panel(&self, space: i32, edge: i32) -> Panel {
        Panel { raw: self.raw, panel: (self.raw.ui_create_panel)(text(self.id).as_ptr(), space, edge) }
    }

    pub fn tab(&self, name: &str, title: &str, panel: Panel) {
        (self.raw.add_tab)(text(self.id).as_ptr(), text(name).as_ptr(), text(title).as_ptr(), (self.raw.ui_panel_widget)(panel.panel));
    }

    pub fn close_tab(&self, name: &str) {
        (self.raw.remove_tab)(text(self.id).as_ptr(), text(name).as_ptr());
    }

    pub fn show_tab(&self, name: &str) {
        (self.raw.focus_tab)(text(self.id).as_ptr(), text(name).as_ptr());
    }

    pub fn window(&self, name: &str, title: &str, (w, h): (i32, i32), panel: Panel) {
        (self.raw.open_window)(text(self.id).as_ptr(), text(name).as_ptr(), text(title).as_ptr(), w, h, (self.raw.ui_panel_widget)(panel.panel));
    }

    pub fn close_window(&self, name: &str) {
        (self.raw.close_window)(text(self.id).as_ptr(), text(name).as_ptr());
    }

    /// An entry in Kcord's menu.
    pub fn menu<F: FnMut() + 'static>(&self, label: &str, click: F) {
        (self.raw.add_menu_item)(text(self.id).as_ptr(), text(label).as_ptr(), Some(clicked::<F>), keep(click));
    }

    pub fn is_connected(&self) -> bool {
        (self.raw.is_discord_connected)() != 0
    }

    /// The number of this account, or zero before it is there.
    pub fn me(&self) -> u64 {
        (self.raw.get_self_user_id)()
    }

    /// The conversation that is open.
    pub fn channel(&self) -> Option<u64> {
        Some((self.raw.get_active_channel_id)()).filter(|id| *id != 0)
    }

    /// Where this account is in a call.
    pub fn call(&self) -> Option<u64> {
        Some((self.raw.get_voice_channel_id)()).filter(|id| *id != 0 && (self.raw.is_in_voice)() != 0)
    }

    pub fn open(&self, channel: u64) {
        (self.raw.open_channel)(channel);
    }

    pub fn join(&self, channel: u64) {
        (self.raw.join_voice_channel)(channel);
    }

    pub fn hang_up(&self) {
        (self.raw.disconnect_voice)();
    }

    pub fn mute(&self, on: bool) {
        (self.raw.set_voice_muted)(on as c_int);
    }

    pub fn deafen(&self, on: bool) {
        (self.raw.set_voice_deafened)(on as c_int);
    }

    /// Writes a line into `log.txt` in the folder for plugins.
    pub fn log(&self, words: &str) {
        (self.raw.log_info)(text(self.id).as_ptr(), text(words).as_ptr());
    }

    pub fn warn(&self, words: &str) {
        (self.raw.log_warn)(text(self.id).as_ptr(), text(words).as_ptr());
    }

    pub fn set_label(&self, label: Label, words: &str) {
        (self.raw.ui_set_label_text)(label.0, text(words).as_ptr());
    }

    /// Moves a switch without calling what belongs to it.
    pub fn set_switch(&self, switch: Switch, on: bool) {
        (self.raw.ui_set_toggle_state)(switch.0, on as c_int);
    }

    pub fn text_of(&self, field: Field) -> String {
        read(|room, long| (self.raw.ui_get_entry_text)(field.0, room, long))
    }
}

impl Panel {
    pub fn header(&self, title: &str, below: &str) {
        (self.raw.ui_add_header)(self.panel, text(title).as_ptr(), text(below).as_ptr());
    }

    pub fn label(&self, words: &str) -> Label {
        Label((self.raw.ui_add_label)(self.panel, text(words).as_ptr()))
    }

    pub fn switch<F: FnMut(bool) + 'static>(&self, label: &str, on: bool, change: F) -> Switch {
        Switch((self.raw.ui_add_toggle)(self.panel, text(label).as_ptr(), on as c_int, Some(flipped::<F>), keep(change)))
    }

    pub fn button<F: FnMut() + 'static>(&self, label: &str, click: F) {
        (self.raw.ui_add_button)(self.panel, text(label).as_ptr(), Some(clicked::<F>), keep(click));
    }

    pub fn field(&self, place: &str, words: &str) -> Field {
        Field((self.raw.ui_add_entry)(self.panel, text(place).as_ptr(), text(words).as_ptr()))
    }

    pub fn line(&self) {
        (self.raw.ui_add_separator)(self.panel);
    }
}

/// Hands a plugin out to Kcord.
#[macro_export]
macro_rules! plugin {
    ($plugin:ty) => {
        #[no_mangle]
        pub extern "C" fn akeno_plugin_query(out: *mut $crate::raw::Callbacks) -> *const $crate::raw::Meta {
            $crate::hand_out::<$plugin>(out)
        }
    };
}

#[doc(hidden)]
pub fn hand_out<P: Plugin>(out: *mut raw::Callbacks) -> *const raw::Meta {
    extern "C" fn load<P: Plugin>(host: *const raw::Host, own: raw::Own) {
        let place = unsafe { &mut *own.cast::<Option<P>>() };
        *place = Some(P::load(Host::new(host, P::ABOUT.id)));
    }
    fn with<P: Plugin>(own: raw::Own, act: impl FnOnce(&mut P)) {
        if let Some(plugin) = unsafe { &mut *own.cast::<Option<P>>() } {
            act(plugin);
        }
    }
    extern "C" fn unload<P: Plugin>(own: raw::Own) {
        unsafe { *own.cast::<Option<P>>() = None };
    }
    extern "C" fn ready<P: Plugin>(own: raw::Own) {
        with::<P>(own, P::ready);
    }
    extern "C" fn cut<P: Plugin>(own: raw::Own) {
        with::<P>(own, P::cut);
    }
    extern "C" fn opened<P: Plugin>(channel: u64, own: raw::Own) {
        with::<P>(own, |plugin| plugin.opened(channel));
    }
    extern "C" fn began<P: Plugin>(channel: u64, own: raw::Own) {
        with::<P>(own, |plugin| plugin.call_began(channel));
    }
    extern "C" fn ended<P: Plugin>(own: raw::Own) {
        with::<P>(own, P::call_ended);
    }
    if let Some(out) = unsafe { out.as_mut() } {
        *out = raw::Callbacks {
            on_load: Some(load::<P>),
            on_unload: Some(unload::<P>),
            on_ready: Some(ready::<P>),
            on_disconnect: Some(cut::<P>),
            on_channel_changed: Some(opened::<P>),
            on_voice_connected: Some(began::<P>),
            on_voice_disconnected: Some(ended::<P>),
            user_data: keep(None::<P>),
        };
    }
    let About { id, name, version, author, about } = P::ABOUT;
    let word = |words: &str| text(words).into_raw().cast_const();
    Box::into_raw(Box::new(raw::Meta { api_version: raw::VERSION, id: word(id), name: word(name), version: word(version), author: word(author), description: word(about) }))
}
