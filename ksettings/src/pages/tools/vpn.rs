//! VPN connections that Windows makes itself, instead of the page and the old windows it had for them.

use super::{devices, List};
use crate::rows::Row;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::NetworkManagement::Rras::*;
use windows::Win32::System::Com::CoCreateGuid;

/// Windows makes the adapters for its VPN with these when they are needed. Without them it would wait for ever.
const MAKERS: [&str; 2] = [r"ROOT\COMPOSITEBUS\", r"ROOT\NDISVIRTUALBUS\"];

/// What a server may speak: how it is called here, its number in Windows, and the adapter that carries it.
const KINDS: [(&str, u32, &str); 5] = [
    ("Whatever the server offers", VS_Default, "WAN Miniport (IKEv2)"),
    ("IKEv2", VS_Ikev2Only, "WAN Miniport (IKEv2)"),
    ("SSTP", VS_SstpOnly, "WAN Miniport (SSTP)"),
    ("L2TP with a key", VS_L2tpOnly, "WAN Miniport (L2TP)"),
    ("PPTP, old and unsafe", VS_PptpOnly, "WAN Miniport (PPTP)"),
];
const WITH_A_KEY: usize = 3;

static LIST: List = List::new();
static TROUBLE: Mutex<Option<(String, String)>> = Mutex::new(None);
static REFUSED: Mutex<bool> = Mutex::new(false);
static DRAFT: Mutex<Draft> = Mutex::new(Draft::new());

#[derive(Clone)]
struct Draft {
    name: String,
    server: String,
    kind: usize,
    key: String,
    user: String,
    password: String,
}

impl Draft {
    const fn new() -> Self {
        Self { name: String::new(), server: String::new(), kind: 0, key: String::new(), user: String::new(), password: String::new() }
    }

    fn is_whole(&self) -> bool {
        is_name(&self.name) && is_server(&self.server) && (self.kind != WITH_A_KEY || !self.key.is_empty())
    }
}

/// Whether Windows can make such connections.
pub fn is_possible() -> bool {
    !MAKERS.iter().any(|maker| devices::is_off(maker))
}

pub fn rows() -> Vec<Row> {
    if !is_possible() {
        return vec![Row::value("\u{E705}", "Windows' own VPN is switched off on this PC", "").note("It needs \u{201C}Composite Bus Enumerator\u{201D} and \u{201C}NDIS Virtual Network Adapter Enumerator\u{201D}, under Devices")];
    }
    let all = names();
    if all.is_empty() {
        return vec![Row::value("\u{E705}", "None yet", "").note("Mullvad and other VPN programs are not listed here")];
    }
    all.iter().filter_map(|name| Some((name, Entry::read(name)?))).flat_map(|(name, entry)| about(name, &entry)).collect()
}

fn about(name: &str, entry: &Entry) -> Vec<Row> {
    let (server, is_on) = (entry.server(), !lines(name).is_empty());
    let trouble = TROUBLE.lock().unwrap().as_ref().filter(|(at, _)| at == name).map(|(_, words)| words.clone());
    let note = trouble.unwrap_or_else(|| format!("{}  \u{B7}  {server}", if is_on { "Connected" } else { "Not connected" }));
    LIST.entry(name, "\u{E705}", name, note, || {
        let kind = entry.kind();
        let own = name.to_string();
        let mut rows = vec![Row::switch("", "Connected", is_on, move |on| if on { connect(&own) } else { hang_up(&own) })];
        let own = name.to_string();
        rows.push(Row::field("", "Server", server.clone(), "vpn.example.com", move |server| if is_server(server) {
            change(&own, |entry| entry.set_server(server));
        }));
        let own = name.to_string();
        rows.push(Row::pick("", "Speaks", KINDS.iter().map(|(name, ..)| name.to_string()).collect(), kind, move |kind| change(&own, |entry| entry.set_kind(kind))));
        if kind == WITH_A_KEY {
            let own = name.to_string();
            rows.push(Row::secret("", "The server's key", "Type a new one", move |key| remember(&own, None, None, Some(key))));
        }
        let own = name.to_string();
        rows.push(Row::switch("", "Send everything through it", entry.takes_everything(), move |all| change(&own, |entry| entry.take_everything(all))).note("Otherwise only what belongs to its network"));
        let own = name.to_string();
        rows.push(Row::field("", "User name", user_of(name), "Name", move |user| remember(&own, Some(user), None, None)));
        let own = name.to_string();
        rows.push(Row::secret("", "Password", "Type a new one", move |password| remember(&own, None, Some(password), None)).note("Windows keeps it, encrypted, on this PC only"));
        let own = name.to_string();
        rows.push(Row::careful("", "Forget this VPN", "Remove", move || forget(&own)));
        rows
    })
}

/// Asks for a new one, bit by bit.
pub fn draft() -> Vec<Row> {
    if !is_possible() {
        return Vec::new();
    }
    let draft = DRAFT.lock().unwrap().clone();
    let typed = |put: fn(&mut Draft, &str)| move |text: &str| put(&mut DRAFT.lock().unwrap(), text.trim());
    let mut rows = vec![
        Row::field("\u{E710}", "Name", draft.name.clone(), "Such as Work", typed(|draft, text| draft.name = text.into())),
        Row::field("", "Server", draft.server.clone(), "vpn.example.com", typed(|draft, text| draft.server = text.into())),
        Row::pick("", "Speaks", KINDS.iter().map(|(name, ..)| name.to_string()).collect(), draft.kind, |kind| DRAFT.lock().unwrap().kind = kind),
    ];
    if draft.kind == WITH_A_KEY {
        rows.push(Row::secret("", "The server's key", "Whoever runs it knows it", typed(|draft, text| draft.key = text.into())));
    }
    rows.push(Row::field("", "User name", draft.user.clone(), "Can be left out", typed(|draft, text| draft.user = text.into())));
    rows.push(Row::secret("", "Password", if draft.password.is_empty() { "Can be left out" } else { "Typed" }, |text| DRAFT.lock().unwrap().password = text.into()));
    if draft.is_whole() {
        rows.push(Row::button("", if std::mem::take(&mut *REFUSED.lock().unwrap()) { "Windows did not take it. Is there one with this name already?" } else { "All set" }, "Add it", move || {
            if add(&draft) {
                *DRAFT.lock().unwrap() = Draft::new();
            } else {
                *REFUSED.lock().unwrap() = true;
            }
        }));
    }
    rows
}

/// Windows writes these into a file as they are, so nothing may be hidden in them.
fn is_name(name: &str) -> bool {
    (1..=128).contains(&name.chars().count()) && !name.starts_with('.') && !name.chars().any(|letter| letter.is_control() || r#"\/:*?"<>|[]"#.contains(letter))
}

fn is_server(server: &str) -> bool {
    (1..=128).contains(&server.len()) && server.chars().all(|letter| letter.is_alphanumeric() || ".-:[]".contains(letter))
}

fn say(name: &str, words: &str) {
    *TROUBLE.lock().unwrap() = Some((name.into(), words.into()));
}

/// A connection as Windows keeps it.
struct Entry(Box<RASENTRYW>);

impl Entry {
    /// Without a name, this is what Windows starts new ones with.
    fn read(name: &str) -> Option<Self> {
        let mut entry = Box::new(RASENTRYW { dwSize: size_of::<RASENTRYW>() as u32, ..Default::default() });
        let mut size = entry.dwSize;
        let read = unsafe { RasGetEntryPropertiesW(PCWSTR::null(), &HSTRING::from(name), Some(&mut *entry), &mut size, None, None) };
        (read == 0).then_some(Self(entry))
    }

    fn write(&self, name: &str) -> bool {
        unsafe { RasSetEntryPropertiesW(PCWSTR::null(), &HSTRING::from(name), &*self.0, self.0.dwSize, None, 0) == 0 }
    }

    fn server(&self) -> String {
        until_the_end(&self.0.szLocalPhoneNumber)
    }

    fn set_server(&mut self, server: &str) {
        self.0.szLocalPhoneNumber = [0; 129];
        fill(&mut self.0.szLocalPhoneNumber, server);
    }

    fn kind(&self) -> usize {
        KINDS.iter().position(|(_, number, _)| *number == self.0.dwVpnStrategy).unwrap_or(0)
    }

    fn set_kind(&mut self, kind: usize) {
        const HOW_TO_SIGN_IN: u32 = RASEO_RequireEAP | RASEO_RequireMsCHAP2 | RASEO_RequireMsCHAP | RASEO_RequireCHAP | RASEO_RequirePAP | RASEO_RequireEncryptedPw;
        /// The number of "a name and a password" among the ways to sign in with IKEv2.
        const NAME_AND_PASSWORD: u32 = 26;
        let (_, number, adapter) = KINDS[kind];
        let entry = &mut self.0;
        entry.dwVpnStrategy = number;
        entry.szDeviceName = [0; 129];
        fill(&mut entry.szDeviceName, adapter);
        let is_ikev2 = number == VS_Ikev2Only;
        // IKEv2 brings its own protection for the password, and Windows refuses to hear about it twice.
        entry.dwfOptions = entry.dwfOptions & !HOW_TO_SIGN_IN | if is_ikev2 { RASEO_RequireEAP } else { RASEO_RequireMsCHAP2 | RASEO_RequireEncryptedPw };
        entry.dwCustomAuthKey = if is_ikev2 { NAME_AND_PASSWORD } else { 0 };
        entry.dwfOptions2 = entry.dwfOptions2 & !RASEO2_UsePreSharedKey | if kind == WITH_A_KEY { RASEO2_UsePreSharedKey } else { 0 };
    }

    fn takes_everything(&self) -> bool {
        self.0.dwfOptions & RASEO_RemoteDefaultGateway != 0
    }

    fn take_everything(&mut self, all: bool) {
        self.0.dwfOptions = self.0.dwfOptions & !RASEO_RemoteDefaultGateway | if all { RASEO_RemoteDefaultGateway } else { 0 };
        self.0.dwfOptions2 = self.0.dwfOptions2 & !RASEO2_IPv6RemoteDefaultGateway | if all { RASEO2_IPv6RemoteDefaultGateway } else { 0 };
    }

    fn new(server: &str, kind: usize) -> Option<Self> {
        let mut own = Self::read("")?;
        let entry = &mut own.0;
        entry.dwfOptions = RASEO_RequireDataEncryption | RASEO_PreviewUserPw;
        entry.dwfOptions2 = RASEO2_Internet | RASEO2_DontNegotiateMultilink | RASEO2_ReconnectIfDropped;
        entry.dwType = RASET_Vpn;
        entry.dwEncryptionType = ET_Require;
        entry.dwfNetProtocols = RASNP_Ip | RASNP_Ipv6;
        entry.dwFramingProtocol = RASFP_Ppp;
        (entry.dwRedialCount, entry.dwRedialPause) = (3, 60);
        entry.guidId = unsafe { CoCreateGuid() }.ok()?;
        entry.szDeviceType = [0; 17];
        fill(&mut entry.szDeviceType, "vpn");
        own.set_server(server);
        own.set_kind(kind);
        own.take_everything(true);
        Some(own)
    }
}

fn until_the_end(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

fn names() -> Vec<String> {
    let mut all = vec![RASENTRYNAMEW { dwSize: size_of::<RASENTRYNAMEW>() as u32, ..Default::default() }; 64];
    let (mut size, mut count) = (size_of_val(all.as_slice()) as u32, 0);
    let read = unsafe { RasEnumEntriesW(PCWSTR::null(), PCWSTR::null(), Some(all.as_mut_ptr()), &mut size, &mut count) };
    all.truncate(if read == 0 { count as usize } else { 0 });
    all.iter().map(|entry| until_the_end(&entry.szEntryName)).collect()
}

fn add(draft: &Draft) -> bool {
    let name = HSTRING::from(draft.name.as_str());
    // Says that a name is taken, too.
    let is_free = unsafe { RasValidateEntryNameW(PCWSTR::null(), &name) } == 0;
    if !is_free || !Entry::new(&draft.server, draft.kind).is_some_and(|entry| entry.write(&draft.name)) {
        return false;
    }
    let given = |text: &'_ String| (!text.is_empty()).then(|| text.clone());
    let (user, password, key) = (given(&draft.user), given(&draft.password), given(&draft.key).filter(|_| draft.kind == WITH_A_KEY));
    if user.is_some() || password.is_some() || key.is_some() {
        remember(&draft.name, user.as_deref(), password.as_deref(), key.as_deref());
    }
    true
}

fn change(name: &str, how: impl FnOnce(&mut Entry)) {
    *TROUBLE.lock().unwrap() = None;
    let done = Entry::read(name).is_some_and(|mut entry| {
        how(&mut entry);
        entry.write(name)
    });
    if !done {
        say(name, "Windows did not take that");
    }
}

fn forget(name: &str) {
    hang_up(name);
    unsafe { RasDeleteEntryW(PCWSTR::null(), &HSTRING::from(name)) };
}

fn fill(to: &mut [u16], text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let fits = units.len() < to.len();
    if fits {
        to[..units.len()].copy_from_slice(&units);
    }
    fits
}

/// A name and password belong to whoever is signed in, a key to the connection itself.
fn remember(name: &str, user: Option<&str>, password: Option<&str>, key: Option<&str>) {
    let set = |mask: u32, user: &str, password: &str| {
        let mut own = RASCREDENTIALSW { dwSize: size_of::<RASCREDENTIALSW>() as u32, dwMask: mask, ..Default::default() };
        let fits = fill(&mut own.szUserName, user) && fill(&mut own.szPassword, password);
        let done = fits && unsafe { RasSetCredentialsW(PCWSTR::null(), &HSTRING::from(name), &own, false) } == 0;
        own.szPassword.fill(0);
        done
    };
    let mask = user.map_or(0, |_| RASCM_UserName) | password.map_or(0, |_| RASCM_Password);
    let done = (mask == 0 || set(mask, user.unwrap_or_default(), password.unwrap_or_default())) && key.is_none_or(|key| set(RASCM_PreSharedKey, "", key));
    *TROUBLE.lock().unwrap() = None;
    if !done {
        say(name, "Windows did not take that");
    }
}

fn user_of(name: &str) -> String {
    let mut own = RASCREDENTIALSW { dwSize: size_of::<RASCREDENTIALSW>() as u32, dwMask: RASCM_UserName, ..Default::default() };
    let read = unsafe { RasGetCredentialsW(PCWSTR::null(), &HSTRING::from(name), &mut own) };
    if read == 0 { until_the_end(&own.szUserName) } else { String::new() }
}

/// Waits until it stands or has failed.
fn connect(name: &str) {
    let mut own = RASDIALPARAMSW { dwSize: size_of::<RASDIALPARAMSW>() as u32, ..Default::default() };
    let mut entry = [0u16; 257];
    if !fill(&mut entry, name) {
        return;
    }
    own.szEntryName = entry;
    let (mut keeps, mut line) = (BOOL::default(), HRASCONN::default());
    let result = unsafe {
        RasGetEntryDialParamsW(PCWSTR::null(), &mut own, &mut keeps);
        RasDialW(None, PCWSTR::null(), &own, 0, None, &mut line)
    };
    *TROUBLE.lock().unwrap() = None;
    if result != 0 {
        if !line.is_invalid() {
            unsafe { RasHangUpW(line) };
        }
        say(name, &why(result));
    }
}

fn why(number: u32) -> String {
    let mut words = [0u16; 512];
    let known = unsafe { RasGetErrorStringW(number, &mut words) } == 0;
    let words = until_the_end(&words);
    match words.trim() {
        text if known && !text.is_empty() => text.split(". ").next().unwrap_or_default().trim_end_matches('.').into(),
        _ => format!("It did not connect ({number})"),
    }
}

/// Its connections that stand or are being made.
fn lines(name: &str) -> Vec<HRASCONN> {
    let mut all = vec![RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..Default::default() }; 16];
    let (mut size, mut count) = (size_of_val(all.as_slice()) as u32, 0);
    let read = unsafe { RasEnumConnectionsW(Some(all.as_mut_ptr()), &mut size, &mut count) };
    all.truncate(if read == 0 { count as usize } else { 0 });
    all.iter().filter(|line| until_the_end(&{ line.szEntryName }) == name).map(|line| line.hrasconn).collect()
}

fn hang_up(name: &str) {
    for line in lines(name) {
        unsafe { RasHangUpW(line) };
        // Windows needs a moment to put it down.
        let mut state = RASCONNSTATUSW { dwSize: size_of::<RASCONNSTATUSW>() as u32, ..Default::default() };
        for _ in 0..40 {
            if unsafe { RasGetConnectStatusW(line, &mut state) } != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    *TROUBLE.lock().unwrap() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_can_be_hidden_in_names() {
        assert!(is_name("Work") && is_name("Caf\u{E9} 2") && !is_name("") && !is_name("a]\nb") && !is_name("[a]") && !is_name(".a"));
        assert!(is_server("vpn.example.com") && is_server("[2001:db8::1]") && !is_server("a b") && !is_server("a\nb") && !is_server(""));
    }

    /// Adds one to a server that cannot exist, changes it, and takes it away again.
    #[test]
    fn one_can_be_added_changed_and_removed() {
        crate::worker::prepare();
        if !is_possible() {
            return;
        }
        let name = format!("ksuite test {}", std::process::id());
        let draft = Draft { name: name.clone(), server: "vpn.invalid".into(), kind: WITH_A_KEY, key: "a key".into(), user: "someone".into(), password: "secret".into() };
        assert!(add(&draft) && !add(&draft) && names().contains(&name));
        let made = Entry::read(&name).unwrap();
        assert!(made.server() == "vpn.invalid" && made.kind() == WITH_A_KEY && made.takes_everything() && user_of(&name) == "someone");
        change(&name, |entry| {
            entry.set_server("other.invalid");
            entry.set_kind(1);
            entry.take_everything(false);
        });
        let made = Entry::read(&name).unwrap();
        assert_eq!((made.server().as_str(), made.kind(), made.takes_everything(), lines(&name)), ("other.invalid", 1, false, Vec::new()));
        for kind in 0..KINDS.len() {
            change(&name, |entry| entry.set_kind(kind));
            assert_eq!(Entry::read(&name).map(|entry| entry.kind()), Some(kind));
        }
        forget(&name);
        assert!(!names().contains(&name));
    }
}
