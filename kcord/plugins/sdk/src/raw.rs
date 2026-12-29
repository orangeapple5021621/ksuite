//! The interface between Kcord and a plugin, as it lies in memory. It is version 1 of Akeno's, so a plugin that was
//! built for Akeno with its own building blocks also runs in Kcord. The order of the fields must never change.

use std::ffi::{c_char, c_int, c_void};

pub const VERSION: u32 = 1;

/// What the function that a plugin hands out is called.
pub const ENTRY: &str = "akeno_plugin_query";

pub type Text = *const c_char;
/// Whatever a plugin wants to get back when it is called.
pub type Own = *mut c_void;
/// A panel, or something on one.
pub type Thing = *mut c_void;

pub type Click = extern "C" fn(Own);
pub type Flip = extern "C" fn(c_int, Own);

#[repr(C)]
pub struct Meta {
    pub api_version: u32,
    pub id: Text,
    pub name: Text,
    pub version: Text,
    pub author: Text,
    pub description: Text,
}

unsafe impl Sync for Meta {}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callbacks {
    pub on_load: Option<extern "C" fn(*const Host, Own)>,
    pub on_unload: Option<extern "C" fn(Own)>,
    pub on_ready: Option<extern "C" fn(Own)>,
    pub on_disconnect: Option<extern "C" fn(Own)>,
    pub on_channel_changed: Option<extern "C" fn(u64, Own)>,
    pub on_voice_connected: Option<extern "C" fn(u64, Own)>,
    pub on_voice_disconnected: Option<extern "C" fn(Own)>,
    pub user_data: Own,
}

// What a plugin gets back is only handed on, never looked at.
unsafe impl Send for Callbacks {}

pub type Query = extern "C" fn(*mut Callbacks) -> *const Meta;

#[repr(C)]
pub struct Host {
    pub api_version: u32,

    pub set_feature: extern "C" fn(Text, Text, c_int),
    pub get_feature: extern "C" fn(Text) -> c_int,

    pub set_bool: extern "C" fn(Text, Text, c_int),
    pub get_bool: extern "C" fn(Text, Text, c_int) -> c_int,
    pub set_string: extern "C" fn(Text, Text, Text),
    pub get_string: extern "C" fn(Text, Text, Text, *mut c_char, usize) -> c_int,

    pub register_toggle_option: extern "C" fn(Text, Text, Text, Text, c_int, Option<Flip>, Own),

    pub add_tab: extern "C" fn(Text, Text, Text, Thing),
    pub remove_tab: extern "C" fn(Text, Text),
    pub focus_tab: extern "C" fn(Text, Text),
    pub open_window: extern "C" fn(Text, Text, Text, c_int, c_int, Thing) -> Thing,
    pub close_window: extern "C" fn(Text, Text),
    pub add_menu_item: extern "C" fn(Text, Text, Option<Click>, Own),

    pub ui_create_panel: extern "C" fn(Text, c_int, c_int) -> Thing,
    pub ui_panel_widget: extern "C" fn(Thing) -> Thing,
    pub ui_add_header: extern "C" fn(Thing, Text, Text),
    pub ui_add_label: extern "C" fn(Thing, Text) -> Thing,
    pub ui_set_label_text: extern "C" fn(Thing, Text),
    pub ui_add_toggle: extern "C" fn(Thing, Text, c_int, Option<Flip>, Own) -> Thing,
    pub ui_set_toggle_state: extern "C" fn(Thing, c_int),
    pub ui_add_button: extern "C" fn(Thing, Text, Option<Click>, Own) -> Thing,
    pub ui_add_entry: extern "C" fn(Thing, Text, Text) -> Thing,
    pub ui_get_entry_text: extern "C" fn(Thing, *mut c_char, usize) -> c_int,
    pub ui_add_separator: extern "C" fn(Thing),

    pub is_discord_connected: extern "C" fn() -> c_int,
    pub is_in_voice: extern "C" fn() -> c_int,
    pub get_self_user_id: extern "C" fn() -> u64,
    pub get_active_channel_id: extern "C" fn() -> u64,
    pub get_voice_channel_id: extern "C" fn() -> u64,
    pub join_voice_channel: extern "C" fn(u64),
    pub disconnect_voice: extern "C" fn(),
    pub set_voice_muted: extern "C" fn(c_int),
    pub set_voice_deafened: extern "C" fn(c_int),
    pub open_channel: extern "C" fn(u64),

    pub log_info: extern "C" fn(Text, Text),
    pub log_warn: extern "C" fn(Text, Text),
}
