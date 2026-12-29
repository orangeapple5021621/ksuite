use cef::{CefString, CefStringUserfree};

pub fn string(text: impl AsRef<str>) -> CefString {
    CefString::from(text.as_ref())
}

pub fn plain(text: &CefStringUserfree) -> String {
    CefString::from(text).to_string()
}
