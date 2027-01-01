//! Speaks with Windows' own filter for the network. What is written there stays when the guard ends, so
//! nothing is open for a moment.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;

const PROVIDER: GUID = GUID::from_u128(0x6b1f0a52_5a0e_4a7d_9d27_0c5f0ed6b1a1);
const LAYER: GUID = GUID::from_u128(0x6b1f0a52_5a0e_4a7d_9d27_0c5f0ed6b1a2);
const TITLE: PWSTR = PWSTR(w!("K Suite Guard").0 as *mut u16);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Out,
    In,
}

#[derive(Clone, PartialEq, Debug)]
pub enum If {
    Program(PathBuf),
    /// Within this PC.
    Inside,
    /// Devices in the same house.
    Home,
    Protocol(u8),
    Port(u16),
}

/// The heavier one decides.
#[derive(Clone, PartialEq, Debug)]
pub struct Filter {
    pub weight: u8,
    pub way: Way,
    pub allows: bool,
    pub all: Vec<If>,
}

/// Something that was not let through.
#[derive(Clone, PartialEq, Debug)]
pub struct Dropped {
    pub filter: u64,
    pub program: PathBuf,
    pub address: String,
    pub port: u16,
    pub way: Way,
}

pub struct Engine(HANDLE);

unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

fn check(code: u32) -> Result<()> {
    WIN32_ERROR(code).ok()
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = unsafe { FwpmEngineClose0(self.0) };
    }
}

/// `System` stands for what Windows' core does itself, such as sharing folders.
struct Id(*mut FWP_BYTE_BLOB);

impl Id {
    fn of(program: &Path) -> Result<Self> {
        let mut id = std::ptr::null_mut();
        check(unsafe { FwpmGetAppIdFromFileName0(&HSTRING::from(program.as_os_str()), &mut id) })?;
        Ok(Self(id))
    }
}

impl Drop for Id {
    fn drop(&mut self) {
        unsafe { FwpmFreeMemory0((&raw mut self.0).cast()) };
    }
}

const HOME_4: [(u32, u32); 6] = [(0x0A00_0000, 8), (0xAC10_0000, 12), (0xC0A8_0000, 16), (0xA9FE_0000, 16), (0xE000_0000, 4), (0xFFFF_FFFF, 32)];
const HOME_6: [([u8; 2], u8); 3] = [([0xFE, 0x80], 10), ([0xFC, 0], 7), ([0xFF, 0], 8)];

pub fn is_home(address: &std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(address) => HOME_4.iter().any(|(start, bits)| (u32::from(*address) ^ start).checked_shr(32 - bits).unwrap_or(0) == 0),
        std::net::IpAddr::V6(address) => {
            let first = address.segments()[0];
            HOME_6.iter().any(|(start, bits)| (first ^ u16::from_be_bytes(*start)) >> (16 - bits) == 0)
        }
    }
}

impl Engine {
    pub fn open() -> Result<Self> {
        let mut engine = HANDLE::default();
        check(unsafe { FwpmEngineOpen0(None, RPC_C_AUTHN_DEFAULT as u32, None, None, &mut engine) })?;
        Ok(Self(engine))
    }

    /// Exchanges all filters of the guard for these, at once. Returns their numbers; a program that is gone has
    /// none.
    pub fn set(&self, filters: &[Filter]) -> Result<Vec<Vec<u64>>> {
        unsafe {
            check(FwpmTransactionBegin0(self.0, 0))?;
            let done = self.exchange(filters);
            match &done {
                Ok(_) => check(FwpmTransactionCommit0(self.0))?,
                Err(_) => _ = FwpmTransactionAbort0(self.0),
            }
            done
        }
    }

    unsafe fn exchange(&self, filters: &[Filter]) -> Result<Vec<Vec<u64>>> {
        for layer in [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6] {
            for id in self.there(layer)? {
                check(FwpmFilterDeleteById0(self.0, id))?;
            }
        }
        if filters.is_empty() {
            for code in [FwpmSubLayerDeleteByKey0(self.0, &LAYER), FwpmProviderDeleteByKey0(self.0, &PROVIDER)] {
                let is_gone = code == FWP_E_SUBLAYER_NOT_FOUND.0 as u32 || code == FWP_E_PROVIDER_NOT_FOUND.0 as u32;
                check(if is_gone { 0 } else { code })?;
            }
            return Ok(Vec::new());
        }
        let known = |code: u32| check(if code == FWP_E_ALREADY_EXISTS.0 as u32 { 0 } else { code });
        let (name, mut provider) = (FWPM_DISPLAY_DATA0 { name: TITLE, description: PWSTR::null() }, PROVIDER);
        known(FwpmProviderAdd0(self.0, &FWPM_PROVIDER0 { providerKey: PROVIDER, displayData: name, flags: FWPM_PROVIDER_FLAG_PERSISTENT, ..Default::default() }, None))?;
        known(FwpmSubLayerAdd0(self.0, &FWPM_SUBLAYER0 { subLayerKey: LAYER, displayData: name, flags: FWPM_SUBLAYER_FLAG_PERSISTENT, providerKey: &mut provider, weight: 0x8000, ..Default::default() }, None))?;
        filters.iter().map(|filter| {
            let id = match filter.all.iter().find_map(|part| if let If::Program(program) = part { Some(program) } else { None }) {
                Some(program) => match Id::of(program) {
                    Ok(id) => Some(id),
                    Err(_) => return Ok(Vec::new()),
                },
                None => None,
            };
            [false, true].into_iter().map(|is_new| self.add(filter, is_new, id.as_ref())).collect()
        }).collect()
    }

    unsafe fn add(&self, filter: &Filter, is_6: bool, program: Option<&Id>) -> Result<u64> {
        let mut four: Vec<FWP_V4_ADDR_AND_MASK> = HOME_4.iter().map(|(addr, bits)| FWP_V4_ADDR_AND_MASK { addr: *addr, mask: u32::MAX << (32 - bits) }).collect();
        let mut six: Vec<FWP_V6_ADDR_AND_MASK> = HOME_6.iter().map(|(start, bits)| {
            let mut addr = [0; 16];
            addr[..2].copy_from_slice(start);
            FWP_V6_ADDR_AND_MASK { addr, prefixLength: *bits }
        }).collect();
        let mut parts = Vec::new();
        let mut part = |field: GUID, how: FWP_MATCH_TYPE, r#type: FWP_DATA_TYPE, value: FWP_CONDITION_VALUE0_0| parts.push(FWPM_FILTER_CONDITION0 { fieldKey: field, matchType: how, conditionValue: FWP_CONDITION_VALUE0 { r#type, Anonymous: value } });
        for one in &filter.all {
            match one {
                If::Program(_) => part(FWPM_CONDITION_ALE_APP_ID, FWP_MATCH_EQUAL, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_VALUE0_0 { byteBlob: program.map_or(std::ptr::null_mut(), |id| id.0) }),
                If::Inside => part(FWPM_CONDITION_FLAGS, FWP_MATCH_FLAGS_ALL_SET, FWP_UINT32, FWP_CONDITION_VALUE0_0 { uint32: FWP_CONDITION_FLAG_IS_LOOPBACK }),
                If::Home if is_6 => six.iter_mut().for_each(|address| part(FWPM_CONDITION_IP_REMOTE_ADDRESS, FWP_MATCH_EQUAL, FWP_V6_ADDR_MASK, FWP_CONDITION_VALUE0_0 { v6AddrMask: address })),
                If::Home => four.iter_mut().for_each(|address| part(FWPM_CONDITION_IP_REMOTE_ADDRESS, FWP_MATCH_EQUAL, FWP_V4_ADDR_MASK, FWP_CONDITION_VALUE0_0 { v4AddrMask: address })),
                If::Protocol(number) => part(FWPM_CONDITION_IP_PROTOCOL, FWP_MATCH_EQUAL, FWP_UINT8, FWP_CONDITION_VALUE0_0 { uint8: *number }),
                If::Port(number) => part(FWPM_CONDITION_IP_LOCAL_PORT, FWP_MATCH_EQUAL, FWP_UINT16, FWP_CONDITION_VALUE0_0 { uint16: *number }),
            }
        }
        let layer = match (filter.way, is_6) {
            (Way::Out, false) => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            (Way::Out, true) => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
            (Way::In, false) => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
            (Way::In, true) => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        };
        let mut provider = PROVIDER;
        let entry = FWPM_FILTER0 {
            displayData: FWPM_DISPLAY_DATA0 { name: TITLE, description: PWSTR::null() },
            flags: FWPM_FILTER_FLAG_PERSISTENT,
            providerKey: &mut provider,
            layerKey: layer,
            subLayerKey: LAYER,
            weight: FWP_VALUE0 { r#type: FWP_UINT8, Anonymous: FWP_VALUE0_0 { uint8: filter.weight } },
            numFilterConditions: parts.len() as u32,
            filterCondition: parts.as_mut_ptr(),
            action: FWPM_ACTION0 { r#type: if filter.allows { FWP_ACTION_PERMIT } else { FWP_ACTION_BLOCK }, ..Default::default() },
            ..Default::default()
        };
        let mut id = 0;
        check(FwpmFilterAdd0(self.0, &entry, None, Some(&mut id)))?;
        Ok(id)
    }

    unsafe fn there(&self, layer: GUID) -> Result<Vec<u64>> {
        let mut provider = PROVIDER;
        let which = FWPM_FILTER_ENUM_TEMPLATE0 { providerKey: &mut provider, layerKey: layer, enumType: FWP_FILTER_ENUM_OVERLAPPING, actionMask: u32::MAX, ..Default::default() };
        let (mut list, mut ids) = (HANDLE::default(), Vec::new());
        check(FwpmFilterCreateEnumHandle0(self.0, Some(&which), &mut list))?;
        loop {
            let (mut entries, mut count) = (std::ptr::null_mut::<*mut FWPM_FILTER0>(), 0);
            let got = check(FwpmFilterEnum0(self.0, list, 256, &mut entries, &mut count));
            if got.is_err() || count == 0 {
                let _ = FwpmFilterDestroyEnumHandle0(self.0, list);
                return got.map(|_| ids);
            }
            ids.extend(std::slice::from_raw_parts(entries, count as usize).iter().map(|entry| (**entry).filterId));
            FwpmFreeMemory0((&raw mut entries).cast());
        }
    }

    pub fn count(&self) -> usize {
        [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6].into_iter().map(|layer| unsafe { self.there(layer) }.map_or(0, |ids| ids.len())).sum()
    }

    /// Calls `tell` for everything that is not let through, as long as this engine is open.
    pub fn listen(&self, tell: Box<dyn Fn(Dropped) + Send + Sync>) -> Result<()> {
        unsafe {
            let on = FWP_VALUE0 { r#type: FWP_UINT32, Anonymous: FWP_VALUE0_0 { uint32: 1 } };
            check(FwpmEngineSetOption0(self.0, FWPM_ENGINE_COLLECT_NET_EVENTS, &on))?;
            let mut events = HANDLE::default();
            // Stays for the rest of the life of the service.
            let tell: &'static mut Box<dyn Fn(Dropped) + Send + Sync> = Box::leak(Box::new(tell));
            check(FwpmNetEventSubscribe1(self.0, &FWPM_NET_EVENT_SUBSCRIPTION0::default(), Some(heard), Some((tell as *const Box<dyn Fn(Dropped) + Send + Sync>).cast()), &mut events))
        }
    }
}

/// Windows 11 also hands this older and shorter form to those who ask for the next one, `FWPM_NET_EVENT3`.
unsafe extern "system" fn heard(tell: *mut c_void, event: *const FWPM_NET_EVENT2) {
    let (tell, event) = (&*tell.cast::<Box<dyn Fn(Dropped) + Send + Sync>>(), &*event);
    if event.r#type != FWPM_NET_EVENT_TYPE_CLASSIFY_DROP || event.header.flags & FWPM_NET_EVENT_FLAG_APP_ID_SET == 0 || event.Anonymous.classifyDrop.is_null() {
        return;
    }
    let (about, head) = (&*event.Anonymous.classifyDrop, &event.header);
    let id = std::slice::from_raw_parts(head.appId.data.cast::<u16>(), head.appId.size as usize / 2);
    let address = match head.ipVersion {
        FWP_IP_VERSION_V4 => std::net::Ipv4Addr::from(head.Anonymous2.remoteAddrV4).to_string(),
        _ => std::net::Ipv6Addr::from(head.Anonymous2.remoteAddrV6.byteArray16).to_string(),
    };
    let way = if about.msFwpDirection == FWP_DIRECTION_INBOUND.0 as u32 || about.msFwpDirection == 0x3900 { Way::In } else { Way::Out };
    tell(Dropped { filter: about.filterId, program: usual(&String::from_utf16_lossy(id)), address, port: head.remotePort, way });
}

/// `\device\harddiskvolume3\a.exe` as everybody else writes it.
pub fn usual(id: &str) -> PathBuf {
    let id = id.trim_end_matches('\0');
    let place = ('A'..='Z').find_map(|letter| {
        let mut name = [0u16; 512];
        let length = unsafe { QueryDosDeviceW(&HSTRING::from(format!("{letter}:")), Some(&mut name)) } as usize;
        let device = String::from_utf16_lossy(&name[..length]).split('\0').next()?.to_lowercase();
        let rest = id.to_lowercase().strip_prefix(&device).filter(|rest| !device.is_empty() && rest.starts_with('\\'))?.to_string();
        Some(PathBuf::from(format!("{letter}:{}", &id[id.len() - rest.len()..])))
    });
    // The name comes in small letters. The file itself knows better.
    let path = place.unwrap_or(id.into());
    std::fs::File::open(&path).ok().and_then(|file| crate::journal::name_of(&file)).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn houses_are_told_from_the_internet() {
        for (address, home) in [("192.168.1.9", true), ("10.0.0.1", true), ("172.31.255.1", true), ("172.32.0.1", false), ("224.0.0.251", true), ("255.255.255.255", true), ("8.8.8.8", false), ("fe80::1", true), ("fd12::1", true), ("2606:4700::1111", false)] {
            assert_eq!(is_home(&address.parse().unwrap()), home, "{address}");
        }
    }

    #[test]
    fn programs_get_their_usual_name() {
        let mut name = [0u16; 512];
        let length = unsafe { QueryDosDeviceW(w!("C:"), Some(&mut name)) } as usize;
        let device = String::from_utf16_lossy(&name[..length]).split('\0').next().unwrap().to_lowercase();
        assert_eq!(usual(&format!("{device}\\windows\\system32\\cmd.exe\0")), PathBuf::from(r"C:\Windows\System32\cmd.exe"));
        assert_eq!(usual("System"), PathBuf::from("System"));
    }
}
