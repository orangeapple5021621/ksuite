//! Passwords that Windows keeps for servers and programs. They are only ever written here, never shown.

use super::List;
use crate::rows::{Group, Row};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Security::Credentials::*;

static LIST: List = List::new();
/// A new one that is being put together: the server and the name to sign in with.
static DRAFT: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

#[derive(Clone, PartialEq, Debug)]
struct Secret {
    target: String,
    user: String,
    kind: u32,
    written: u64,
}

pub fn read() -> Vec<Group> {
    let mut all = all();
    all.sort_by_key(|secret| secret.shown().to_lowercase());
    let (servers, programs): (Vec<_>, Vec<_>) = all.into_iter().filter(|secret| LIST.fits(&format!("{} {}", secret.shown(), secret.user))).partition(|secret| secret.kind != CRED_TYPE_GENERIC.0);
    let rows = |secrets: Vec<Secret>| secrets.into_iter().flat_map(one).collect::<Vec<Row>>();
    let empty = |rows: Vec<Row>| if rows.is_empty() { vec![Row::value("\u{E8D7}", "Nothing is kept here", "")] } else { rows };
    vec![
        Group::new("", vec![LIST.search("A server, program or name")]),
        Group::new("For servers and other PCs", empty(rows(servers))),
        Group::new("A new one", draft()),
        Group::new("Kept by programs", empty(rows(programs))),
    ]
}

fn one(secret: Secret) -> Vec<Row> {
    let note = if secret.user.is_empty() { "No name".into() } else { secret.user.clone() };
    LIST.entry(&format!("{} {}", secret.kind, secret.target), "\u{E8D7}", secret.shown(), note, || {
        let (new, gone) = (secret.clone(), secret.clone());
        let mut rows = vec![Row::value("", "Changed", crate::dates::stamp(secret.written))];
        if secret.kind != CRED_TYPE_GENERIC.0 {
            rows.push(Row::secret("", "New password", "Type it here", move |password| if !password.is_empty() { keep(&new.target, &new.user, password) }));
        }
        rows.push(Row::careful("", "Forget it", "Forget", move || {
            let _ = unsafe { CredDeleteW(&HSTRING::from(&gone.target), CRED_TYPE(gone.kind), None) };
        }).note("Whoever needs it asks again"));
        rows
    })
}

fn draft() -> Vec<Row> {
    let (server, user) = DRAFT.lock().unwrap().clone();
    let mut rows = vec![
        Row::field("\u{E968}", "Server", server.clone(), "Such as nas or 192.168.1.5", |text| DRAFT.lock().unwrap().0 = text.trim().into()),
        Row::field("\u{E77B}", "Name", user.clone(), "Who signs in there", |text| DRAFT.lock().unwrap().1 = text.trim().into()),
    ];
    if !server.is_empty() && !user.is_empty() {
        rows.push(Row::secret("\u{E8D7}", "Password", "Keeps all three", move |password| if !password.is_empty() {
            keep(&server, &user, password);
            *DRAFT.lock().unwrap() = Default::default();
        }));
    }
    rows
}

fn keep(server: &str, user: &str, password: &str) {
    let (mut target, mut user): (Vec<u16>, Vec<u16>) = (server.encode_utf16().chain([0]).collect(), user.encode_utf16().chain([0]).collect());
    let mut password: Vec<u16> = password.encode_utf16().collect();
    let secret = CREDENTIALW {
        Type: CRED_TYPE_DOMAIN_PASSWORD,
        TargetName: PWSTR(target.as_mut_ptr()),
        UserName: PWSTR(user.as_mut_ptr()),
        CredentialBlob: password.as_mut_ptr().cast(),
        CredentialBlobSize: password.len() as u32 * 2,
        Persist: CRED_PERSIST_ENTERPRISE,
        ..Default::default()
    };
    let _ = unsafe { CredWriteW(&secret, 0) };
    password.iter_mut().for_each(|unit| unsafe { std::ptr::write_volatile(unit, 0) });
}

fn all() -> Vec<Secret> {
    let (mut count, mut list) = (0, std::ptr::null_mut());
    unsafe {
        if CredEnumerateW(PCWSTR::null(), None, &mut count, &mut list).is_err() {
            return Vec::new();
        }
        let words = |text: PWSTR| if text.is_null() { String::new() } else { text.to_string().unwrap_or_default() };
        let found = std::slice::from_raw_parts(list, count as usize).iter().map(|secret| {
            let secret = &**secret;
            let written = (secret.LastWritten.dwHighDateTime as u64) << 32 | secret.LastWritten.dwLowDateTime as u64;
            Secret { target: words(secret.TargetName), user: words(secret.UserName), kind: secret.Type.0, written }
        }).collect();
        CredFree(list as *const _);
        found
    }
}

impl Secret {
    /// Without what Windows puts before the name.
    fn shown(&self) -> &str {
        let name = self.target.split_once(":target=").map_or(self.target.as_str(), |(_, name)| name);
        name.strip_prefix("TERMSRV/").unwrap_or(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_and_forgotten() {
        let server = format!("ksuite-test-{}", std::process::id());
        let mine = || all().into_iter().find(|secret| secret.shown() == server);
        assert_eq!(mine(), None);
        keep(&server, "tester", "made up");
        let secret = mine().unwrap();
        assert_eq!((secret.user.as_str(), secret.kind), ("tester", CRED_TYPE_DOMAIN_PASSWORD.0));
        let _ = unsafe { CredDeleteW(&HSTRING::from(&server), CRED_TYPE_DOMAIN_PASSWORD, None) };
        assert_eq!(mine(), None);
    }

    #[test]
    fn names_read_well() {
        let shown = |target: &str| Secret { target: target.into(), user: String::new(), kind: 1, written: 0 }.shown().to_string();
        assert_eq!(["LegacyGeneric:target=git:https://x.org", "Domain:target=TERMSRV/office", "plain"].map(shown), ["git:https://x.org", "office", "plain"]);
    }
}
