//! What Windows knows of this PC: its addresses, its room and its firewall.

use std::net::Ipv4Addr;
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

pub use kit::wall;

pub const WALLED: &str = "Windows' firewall still keeps the phone away.";
/// Its firewall knows programs and not doors, so any door will do.
pub const DOOR: u16 = 0;

/// Fills this with what nobody can guess.
pub fn chance(bytes: &mut [u8]) -> Option<()> {
    unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().ok()
}

pub fn free(folder: &Path) -> u64 {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.map_or(0, |_| free)
}

/// Shows a file in its folder.
pub fn show(file: &Path) {
    if let Some(files) = kit::sibling("kfiles.exe") {
        let _ = std::process::Command::new(files).arg("--select").arg(file).spawn();
    }
}

/// The addresses under which others in the same network find this PC.
/// Of real network cards that lead somewhere, Wi-Fi first, as phones are mostly there. A VPN has cards too, but no phone
/// behind them.
pub fn own() -> Vec<Ipv4Addr> {
    let mut size = 32 * 1024u32;
    // The list holds pointers, so it needs their alignment.
    let mut buffer = vec![0u64; size as usize / 8];
    let first = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    if unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(first), &mut size) } != 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut next = first as *const IP_ADAPTER_ADDRESSES_LH;
    while let Some(card) = unsafe { next.as_ref() } {
        next = card.Next;
        let is_real = [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211].contains(&card.IfType);
        if !is_real || card.OperStatus != IfOperStatusUp || card.FirstGatewayAddress.is_null() {
            continue;
        }
        let mut address = card.FirstUnicastAddress;
        while let Some(one) = unsafe { address.as_ref() } {
            address = one.Next;
            let bytes = unsafe { (*(one.Address.lpSockaddr as *const SOCKADDR_IN)).sin_addr.S_un.S_addr }.to_ne_bytes();
            found.push((card.IfType != IF_TYPE_IEEE80211, Ipv4Addr::from(bytes)));
        }
    }
    found.retain(|(_, address)| address.is_private());
    found.sort_by_key(|(is_wired, _)| *is_wired);
    found.into_iter().map(|(_, address)| address).collect()
}
