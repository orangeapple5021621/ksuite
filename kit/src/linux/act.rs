//! Places that windows are minimised into on Windows. Here that is up to the desktop.

use windows::core::{w, PCWSTR};

pub const HOME: PCWSTR = w!("ksuite home");
pub const CPU: PCWSTR = w!("ksuite cpu");
pub const BROWSER: PCWSTR = w!("ksuite browser");
