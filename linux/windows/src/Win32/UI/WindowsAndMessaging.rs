pub const WM_NULL: u32 = 0x0;
pub const WM_MOVE: u32 = 0x3;
pub const WM_SIZE: u32 = 0x5;
pub const WM_CLOSE: u32 = 0x10;
pub const WM_SETTINGCHANGE: u32 = 0x1A;
pub const WM_ENDSESSION: u32 = 0x16;
pub const WM_COPYDATA: u32 = 0x4A;
pub const WM_DISPLAYCHANGE: u32 = 0x7E;
pub const WM_TIMER: u32 = 0x113;
pub const WM_DEVICECHANGE: u32 = 0x219;
pub const WM_CUT: u32 = 0x300;
pub const WM_COPY: u32 = 0x301;
pub const WM_PASTE: u32 = 0x302;
pub const WM_HOTKEY: u32 = 0x312;
pub const WM_APP: u32 = 0x8000;
/// Added to `SC_MOVE`, the mouse moves the window.
pub const HTCAPTION: u32 = 2;
pub const SC_MOVE: u32 = 0xF010;
pub const SC_MINIMIZE: u32 = 0xF020;
pub const SC_MAXIMIZE: u32 = 0xF030;
pub const SC_CLOSE: u32 = 0xF060;
pub const SC_RESTORE: u32 = 0xF120;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct SHOW_WINDOW_CMD(pub i32);

pub const SW_HIDE: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(0);
pub const SW_SHOWNORMAL: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(1);
pub const SW_SHOWMINIMIZED: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(2);
pub const SW_SHOWMAXIMIZED: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(3);
pub const SW_SHOWNOACTIVATE: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(4);
pub const SW_SHOW: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(5);
pub const SW_MINIMIZE: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(6);
pub const SW_SHOWNA: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(8);
pub const SW_RESTORE: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(9);

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct WINDOW_EX_STYLE(pub u32);

impl WINDOW_EX_STYLE {
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for WINDOW_EX_STYLE {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

pub const WS_EX_TOPMOST: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x8);
pub const WS_EX_TRANSPARENT: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x20);
pub const WS_EX_TOOLWINDOW: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x80);
pub const WS_EX_LAYERED: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x80000);
pub const WS_EX_NOREDIRECTIONBITMAP: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x200000);
pub const WS_EX_NOACTIVATE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x8000000);
