//! The accounts on this PC, instead of `netplwiz` and `lusrmgr.msc`. No password passes through here: whoever is
//! new, or has forgotten theirs, chooses one at the next sign-in.

use super::{ask, List};
use crate::rows::{Group, Row};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::NetworkManagement::NetManagement::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{CreateWellKnownSid, LookupAccountNameW, LookupAccountSidW, WinBuiltinAdministratorsSid, WinBuiltinUsersSid, PSID, SID_NAME_USE, WELL_KNOWN_SID_TYPE};
use windows::Win32::UI::Shell::DeleteProfileW;

/// Accounts that belong to Windows: its administrator, the guest, and two that it uses itself.
const BUILT_IN: std::ops::Range<u32> = 500..505;

static LIST: List = List::new();
/// The name of somebody new, while it is typed.
static DRAFT: Mutex<String> = Mutex::new(String::new());

struct Person {
    user: String,
    full_name: String,
    is_admin: bool,
    is_off: bool,
    is_built_in: bool,
}

pub fn read() -> Vec<Group> {
    let own = own_name();
    let (theirs, others): (Vec<Person>, Vec<Person>) = people().into_iter().partition(|person| person.is_built_in);
    let is_last = others.iter().chain(&theirs).filter(|person| person.is_admin && !person.is_off).count() < 2;
    let entries = |all: &[Person]| all.iter().flat_map(|person| rows(person, person.user.eq_ignore_ascii_case(&own), is_last)).collect();
    vec![Group::new("People", entries(&others)), Group::new("Somebody new", draft()), Group::new("Windows' own", entries(&theirs))]
}

fn rows(person: &Person, is_you: bool, is_last: bool) -> Vec<Row> {
    let shown = if person.full_name.is_empty() { &person.user } else { &person.full_name };
    let kind = if person.is_admin { "Administrator" } else { "Standard account" };
    let state = if person.is_off { "  \u{B7}  Off" } else if is_you { "  \u{B7}  You" } else { "" };
    LIST.entry(&person.user, "\u{E77B}", shown.clone(), format!("{kind}{state}"), || {
        let act = |what: &'static str| {
            let user = person.user.clone();
            move || ask(&["person", &user, what])
        };
        let mut rows = vec![Row::value("", "Signs in as", person.user.clone())];
        if is_you {
            rows.push(Row::inside("", "Your name, picture and password", crate::pages::Page::Account));
        }
        if person.is_admin && !person.is_off && is_last {
            rows.push(Row::value("", "The only administrator", "").note("Somebody has to be able to change this PC, so this stays"));
            return rows;
        }
        let (admin, plain) = (act("admin"), act("plain"));
        if !person.is_built_in {
            rows.push(Row::switch("", "May change everything on this PC", person.is_admin, move |on| if on { admin() } else { plain() }).note(if is_you { "Counts from the next sign-in" } else { "" }));
        }
        if !is_you {
            let (on, off) = (act("on"), act("off"));
            rows.push(Row::switch("", "May sign in", !person.is_off, move |may| if may { on() } else { off() }));
            if !person.is_built_in {
                rows.push(Row::careful("", "Forgot the password", "Take it away", act("fresh password")).note("They choose a new one when they sign in. Passwords and certificates that Windows kept for them are lost"));
                rows.push(Row::careful("", "Remove, but keep the files", "Remove", act("remove")));
                rows.push(Row::careful("", "Remove with all files", "Remove all", act("remove all")).note("Everything in their folder is gone for good"));
            }
        }
        rows
    })
}

fn draft() -> Vec<Row> {
    let name = DRAFT.lock().unwrap().clone();
    let mut rows = vec![Row::field("\u{E8FA}", "Name", name.clone(), "What they sign in with", |text| *DRAFT.lock().unwrap() = text.trim().into())];
    if is_name(&name) {
        rows.push(Row::button("\u{E73E}", "All set", "Add", move || {
            ask(&["new person", &name]);
            DRAFT.lock().unwrap().clear();
        }).note("They choose a password when they sign in for the first time"));
    } else if !name.is_empty() {
        rows.push(Row::value("\u{E7BA}", "This can't be a name", "").note("Up to 20 letters, digits and spaces"));
    }
    rows
}

fn own_name() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

/// What Windows takes as the name of an account.
fn is_name(name: &str) -> bool {
    let fits = (1..=20).contains(&name.encode_utf16().count()) && !name.starts_with(' ') && !name.ends_with(['.', ' ']);
    fits && !name.chars().any(|c| c.is_control() || "\"/\\[]:;|=,+*?<>@".contains(c)) && name.chars().any(char::is_alphanumeric)
}

fn words(text: PWSTR) -> String {
    if text.is_null() { String::new() } else { unsafe { text.to_string() }.unwrap_or_default() }
}

fn people() -> Vec<Person> {
    const ALL: u32 = u32::MAX;
    let (mut data, mut count, mut total) = (std::ptr::null_mut(), 0, 0);
    unsafe {
        if NetUserEnum(PCWSTR::null(), 3, FILTER_NORMAL_ACCOUNT, &mut data, ALL, &mut count, &mut total, None) != 0 {
            return Vec::new();
        }
        let all = std::slice::from_raw_parts(data.cast::<USER_INFO_3>(), count as usize).iter().map(|about| Person {
            user: words(about.usri3_name),
            full_name: words(about.usri3_full_name),
            is_admin: about.usri3_priv == USER_PRIV_ADMIN,
            is_off: about.usri3_flags.contains(UF_ACCOUNTDISABLE),
            is_built_in: BUILT_IN.contains(&about.usri3_user_id),
        }).collect();
        NetApiBufferFree(Some(data.cast()));
        all
    }
}

fn done(status: u32) -> Result<()> {
    if status == 0 { Ok(()) } else { Err(Error::from_hresult(HRESULT::from_win32(status))) }
}

/// Everything below runs with administrator rights.
pub fn set(user: &str, what: &str) -> bool {
    let all = people();
    let Some(person) = all.iter().find(|person| person.user.eq_ignore_ascii_case(user)) else { return false };
    let admins = all.iter().filter(|person| person.is_admin && !person.is_off).count();
    let loses_admin = person.is_admin && !person.is_off && matches!(what, "plain" | "off" | "remove" | "remove all");
    let is_own = person.user.eq_ignore_ascii_case(&own_name());
    if (loses_admin && admins < 2) || (is_own && !matches!(what, "admin" | "plain")) || (person.is_built_in && !matches!(what, "on" | "off")) {
        return false;
    }
    unsafe { change(&person.user, what) }.is_ok()
}

unsafe fn change(user: &str, what: &str) -> Result<()> {
    match what {
        "admin" => join(user, WinBuiltinAdministratorsSid),
        "plain" => {
            // Whoever is in no group could not sign in any more.
            let _ = join(user, WinBuiltinUsersSid);
            leave(user, WinBuiltinAdministratorsSid)
        }
        "on" => alter(user, |about| about.usri3_flags &= !UF_ACCOUNTDISABLE),
        "off" => alter(user, |about| about.usri3_flags |= UF_ACCOUNTDISABLE),
        "fresh password" => {
            let mut nothing = [0u16];
            let empty = USER_INFO_1003 { usri1003_password: PWSTR(nothing.as_mut_ptr()) };
            done(NetUserSetInfo(PCWSTR::null(), &HSTRING::from(user), 1003, (&raw const empty).cast(), None))?;
            alter(user, choose_one)
        }
        "remove" => done(NetUserDel(PCWSTR::null(), &HSTRING::from(user))),
        "remove all" => {
            let id = id_of(user)?;
            done(NetUserDel(PCWSTR::null(), &HSTRING::from(user)))?;
            // Somebody who never signed in has no folder.
            let _ = DeleteProfileW(&HSTRING::from(id), None, None);
            Ok(())
        }
        _ => Err(Error::empty()),
    }
}

/// The next sign-in asks for a new password.
fn choose_one(about: &mut USER_INFO_3) {
    about.usri3_password_expired = 1;
    about.usri3_flags &= !(UF_DONT_EXPIRE_PASSWD | UF_PASSWD_CANT_CHANGE);
}

unsafe fn alter(user: &str, change: impl FnOnce(&mut USER_INFO_3)) -> Result<()> {
    let (user, mut data) = (HSTRING::from(user), std::ptr::null_mut());
    done(NetUserGetInfo(PCWSTR::null(), &user, 3, &mut data))?;
    let about = &mut *data.cast::<USER_INFO_3>();
    change(about);
    let status = NetUserSetInfo(PCWSTR::null(), &user, 3, data, None);
    NetApiBufferFree(Some(data.cast()));
    done(status)
}

pub fn add(name: &str) -> bool {
    is_name(name) && unsafe { create(name) }.is_ok()
}

unsafe fn create(name: &str) -> Result<()> {
    let mut units: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let new = USER_INFO_1 { usri1_name: PWSTR(units.as_mut_ptr()), usri1_priv: USER_PRIV_USER, usri1_flags: UF_SCRIPT | USER_ACCOUNT_FLAGS(UF_NORMAL_ACCOUNT) | UF_PASSWD_NOTREQD, ..Default::default() };
    done(NetUserAdd(PCWSTR::null(), 1, (&raw const new).cast(), None))?;
    let ready = join(name, WinBuiltinUsersSid).and_then(|()| alter(name, choose_one));
    if ready.is_err() {
        // Nothing half made stays behind.
        NetUserDel(PCWSTR::null(), &HSTRING::from(name));
    }
    ready
}

unsafe fn join(user: &str, group: WELL_KNOWN_SID_TYPE) -> Result<()> {
    const ALREADY: u32 = 1378;
    let mut user: Vec<u16> = user.encode_utf16().chain([0]).collect();
    let member = LOCALGROUP_MEMBERS_INFO_3 { lgrmi3_domainandname: PWSTR(user.as_mut_ptr()) };
    match NetLocalGroupAddMembers(PCWSTR::null(), &group_name(group)?, 3, (&raw const member).cast(), 1) {
        ALREADY => Ok(()),
        status => done(status),
    }
}

unsafe fn leave(user: &str, group: WELL_KNOWN_SID_TYPE) -> Result<()> {
    let mut user: Vec<u16> = user.encode_utf16().chain([0]).collect();
    let member = LOCALGROUP_MEMBERS_INFO_3 { lgrmi3_domainandname: PWSTR(user.as_mut_ptr()) };
    done(NetLocalGroupDelMembers(PCWSTR::null(), &group_name(group)?, 3, (&raw const member).cast(), 1))
}

/// The groups are called differently in every language.
unsafe fn group_name(group: WELL_KNOWN_SID_TYPE) -> Result<HSTRING> {
    let (mut id, mut size) = ([0u64; 9], 72);
    let id = PSID(id.as_mut_ptr().cast());
    CreateWellKnownSid(group, None, Some(id), &mut size)?;
    let (mut name, mut place, mut kind) = ([0u16; 256], [0u16; 256], SID_NAME_USE::default());
    let (mut long, mut wide) = (256, 256);
    LookupAccountSidW(None, id, Some(PWSTR(name.as_mut_ptr())), &mut long, Some(PWSTR(place.as_mut_ptr())), &mut wide, &mut kind)?;
    Ok(HSTRING::from_wide(&name[..long as usize]))
}

pub unsafe fn id_of(user: &str) -> Result<String> {
    let (mut id, mut size) = ([0u64; 9], 72);
    let id = PSID(id.as_mut_ptr().cast());
    let (mut place, mut wide, mut kind) = ([0u16; 256], 256, SID_NAME_USE::default());
    LookupAccountNameW(None, &HSTRING::from(user), Some(id), &mut size, Some(PWSTR(place.as_mut_ptr())), &mut wide, &mut kind)?;
    let mut text = PWSTR::null();
    ConvertSidToStringSidW(id, &mut text)?;
    let id = text.to_string();
    LocalFree(Some(HLOCAL(text.0.cast())));
    Ok(id?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_found_and_the_groups_have_names() {
        let (all, own) = (people(), own_name());
        assert!(all.iter().any(|person| person.user.eq_ignore_ascii_case(&own) && !person.is_built_in && !person.is_off) && all.iter().any(|person| person.is_built_in));
        unsafe {
            assert!(!group_name(WinBuiltinAdministratorsSid).unwrap().is_empty() && group_name(WinBuiltinUsersSid).unwrap() != group_name(WinBuiltinAdministratorsSid).unwrap());
            assert!(id_of(&own).unwrap().starts_with("S-1-5-21-") && id_of("nobody of that name").is_err());
        }
    }

    #[test]
    fn nobody_can_lock_themselves_out() {
        let own = own_name();
        assert!(["off", "remove", "remove all", "fresh password", "something"].iter().all(|what| !set(&own, what)));
        assert!(!set("nobody of that name", "admin") && people().iter().filter(|person| person.is_built_in).all(|person| !set(&person.user, "remove") && !set(&person.user, "admin")));
        assert!(is_name("Mira") && is_name("Mira Holt") && is_name("J\u{F6}rg"));
        assert!(["", " a", "a.", "a/b", "a\"b", "...", "this name is far too long"].iter().all(|name| !is_name(name)));
    }
}
