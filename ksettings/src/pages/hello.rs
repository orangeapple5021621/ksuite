//! PIN, fingerprint and face. Windows keeps the dialog where they are typed or shown to itself, and that is
//! asked for here directly, without its Settings.

#![allow(non_snake_case)]

use super::Page;
use crate::rows::Row;
use crate::{admin, worker};
use kit::registry::{number, MACHINE};
use std::ffi::c_void;
use std::path::Path;
use std::sync::Mutex;
use windows::core::*;
use windows::Foundation::Rect;
use windows::Win32::System::WinRT::RoActivateInstance;
use windows_future::IAsyncOperation;

const PIN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\{D6886603-9D2F-4EB2-B667-1971041FA96B}";
/// Windows' own Settings.
const THEIRS: &str = r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe";
const GLYPH: &str = "\u{E928}";
const FACE: u32 = 1;
const FINGERPRINT: u32 = 2;

static ANSWER: Mutex<&str> = Mutex::new("");

/// What every object of this kind can do. Nothing of it is needed here.
#[interface("af86e2e0-b12d-4c6a-9c5a-d7aa65101e90")]
unsafe trait Inspectable: IUnknown {
    fn GetIids(&self, count: *mut u32, ids: *mut *mut GUID) -> HRESULT;
    fn GetRuntimeClassName(&self, name: *mut *mut c_void) -> HRESULT;
    fn GetTrustLevel(&self, level: *mut i32) -> HRESULT;
}

#[interface("d426100e-c74d-4169-b40c-7b60dd590560")]
unsafe trait IHelloEnrollmentManager: Inspectable {
    fn GetSupportedEnrollmentKindsAsync(&self, kinds: *mut *mut c_void) -> HRESULT;
    fn ShowEnrollmentAsync(&self, kind: u32, look: i32, place: Rect, result: *mut *mut c_void) -> HRESULT;
}

#[repr(transparent)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Kinds(u32);

impl TypeKind for Kinds {
    type TypeKind = CopyType;
}

impl RuntimeType for Kinds {
    const SIGNATURE: imp::ConstBuffer = imp::ConstBuffer::from_slice(b"enum(CloudExperienceHostBroker.Hello.EnrollmentFlags;u4)");
}

#[repr(transparent)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Enrolled(i32);

impl TypeKind for Enrolled {
    type TypeKind = CopyType;
}

impl RuntimeType for Enrolled {
    const SIGNATURE: imp::ConstBuffer = imp::ConstBuffer::from_slice(b"enum(CloudExperienceHostBroker.Hello.EnrollmentResult;i4)");
}

/// `user` is the number of the user, and `is_online` says whether Microsoft keeps the account.
pub fn rows(user: &str, is_online: bool) -> Vec<Row> {
    let has_pin = number(MACHINE, &format!(r"{PIN}\{user}"), "LogonCredsAvailable") == Some(1);
    let mut rows = vec![if has_pin {
        Row::careful(GLYPH, "PIN", "Remove", remove_pin).note("To change it, press Ctrl, Alt and Delete, then Change a password")
    } else if is_online {
        Row::button(GLYPH, "PIN", "Set up", || crate::open("ms-cxh://MSAPINENROLL", "")).note(*ANSWER.lock().unwrap())
    } else if Path::new(THEIRS).exists() {
        Row::button(GLYPH, "PIN", "Set up", || crate::open("windows:signinoptions", "")).note("Opens Windows' own page. Without a Microsoft account, only that one may do it")
    } else {
        Row::value(GLYPH, "PIN", "Needs Windows' own Settings").note("Bring them back under Look, set the PIN and remove them again. It keeps working")
    }];
    let kinds = kinds().unwrap_or_default().0;
    for (kind, name, glyph) in [(FINGERPRINT, "Fingerprint", "\u{E928}"), (FACE, "Face", "\u{E8D4}")] {
        if kinds & kind != 0 {
            let row = Row::button(glyph, name, if has_pin { "Set up" } else { "" }, move || during("Windows is asking\u{2026}", move || enrol(kind)));
            rows.push(if has_pin { row } else { Row::value(glyph, name, "Needs a PIN first") });
        }
    }
    rows
}

fn say(words: &'static str) {
    *ANSWER.lock().unwrap() = words;
    worker::load(Page::Account);
}

/// The dialog stays open for as long as the user likes.
fn during(words: &'static str, act: impl FnOnce() -> Result<()> + Send + 'static) {
    say(words);
    std::thread::spawn(move || {
        worker::prepare();
        say(match act() {
            Ok(()) => "",
            Err(error) if error.code() == CANCELLED || error.code() == ABORTED => "",
            Err(_) => "Windows did not allow it",
        });
    });
}

const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);
const ABORTED: HRESULT = HRESULT(0x8000_4004_u32 as i32);

fn remove_pin() {
    admin::quietly("certutil.exe", &["-deletehellocontainer"]);
}

fn hello() -> Result<IHelloEnrollmentManager> {
    unsafe { RoActivateInstance(h!("CloudExperienceHostBroker.Hello.HelloEnrollmentManager"))?.cast() }
}

/// What this PC has a reader or a camera for.
fn kinds() -> Result<Kinds> {
    unsafe {
        let mut kinds = std::ptr::null_mut();
        hello()?.GetSupportedEnrollmentKindsAsync(&mut kinds).ok()?;
        IAsyncOperation::<Kinds>::from_raw(kinds).join()
    }
}

fn enrol(kind: u32) -> Result<()> {
    unsafe {
        let mut result = std::ptr::null_mut();
        hello()?.ShowEnrollmentAsync(kind, 0, Rect::default(), &mut result).ok()?;
        IAsyncOperation::<Enrolled>::from_raw(result).join().map(|_| ())
    }
}
