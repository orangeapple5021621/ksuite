use std::ffi::c_void;

/// A window of this program, by a number that it has nowhere else.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(transparent)]
pub struct HWND(pub *mut c_void);

impl HWND {
    pub fn is_invalid(&self) -> bool {
        self.0.is_null()
    }
}

impl Default for HWND {
    fn default() -> Self {
        Self(std::ptr::null_mut())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    /// From Sunday on, which is 0.
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}
