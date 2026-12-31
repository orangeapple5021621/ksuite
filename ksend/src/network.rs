//! The addresses under which others in the same network find this PC.

use std::net::Ipv4Addr;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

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
