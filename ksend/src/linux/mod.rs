//! What Linux knows of this PC: its addresses, its room and its firewall.

pub mod wall;

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::Path;

pub use kit::show_in_folder as show;

pub const WALLED: &str = "This PC has a firewall that keeps the phone away.";
/// Firewalls here know doors and not programs, so it is the same one every time. It is below those that the system gives
/// to programs by itself.
pub const DOOR: u16 = 27801;

/// Fills this with what nobody can guess.
pub fn chance(bytes: &mut [u8]) -> Option<()> {
    std::fs::File::open("/dev/urandom").ok()?.read_exact(bytes).ok()
}

pub fn free(folder: &Path) -> u64 {
    rustix::fs::statvfs(folder).map_or(0, |about| about.f_bavail * about.f_frsize)
}

/// The cards that lead out of this network, and who takes what goes there.
fn ways(table: &str) -> Vec<(String, Ipv4Addr)> {
    table.lines().skip(1).filter_map(|line| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let address = |text: &str| u32::from_str_radix(text, 16).ok().map(|number| Ipv4Addr::from(number.to_le_bytes()));
        let (name, to, by) = (parts.first()?, address(parts.get(1)?)?, address(parts.get(2)?)?);
        (to.is_unspecified() && !by.is_unspecified()).then(|| (name.to_string(), by))
    }).collect()
}

/// The addresses under which others in the same network find this PC. Wi-Fi comes first, as phones are mostly there. A VPN
/// has cards too, but no phone behind them.
pub fn own() -> Vec<Ipv4Addr> {
    let card = |name: &str| Path::new("/sys/class/net").join(name);
    let is_real = |name: &str| std::fs::read_to_string(card(name).join("type")).is_ok_and(|kind| kind.trim() == "1") && !card(name).join("tun_flags").exists();
    let mut found: Vec<(bool, Ipv4Addr)> = ways(&std::fs::read_to_string("/proc/net/route").unwrap_or_default()).into_iter().filter(|(name, _)| is_real(name)).filter_map(|(name, by)| {
        // Nothing is sent: the system only says which address it would use.
        let line = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        line.connect((by, 9)).ok()?;
        let IpAddr::V4(own) = line.local_addr().ok()?.ip() else { return None };
        own.is_private().then(|| (!card(&name).join("wireless").exists() && !card(&name).join("phy80211").exists(), own))
    }).collect();
    found.sort_by_key(|(is_wired, _)| *is_wired);
    found.dedup_by_key(|(_, own)| *own);
    found.into_iter().map(|(_, own)| own).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ways_out_count() {
        let table = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\nwlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\nwlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\ntun0\t00000000\t00000000\t0001\t0\t0\t50\t00000000\t0\t0\t0\n";
        assert_eq!(ways(table), [("wlan0".to_string(), Ipv4Addr::new(192, 168, 1, 1))]);
        assert!(ways("").is_empty());
    }

    #[test]
    fn chance_is_never_the_same() {
        let (mut one, mut other) = ([0; 12], [0; 12]);
        assert!(chance(&mut one).is_some() && chance(&mut other).is_some() && one != other);
        assert!(free(Path::new("/tmp")) > 0 && free(Path::new("/nothing here")) == 0);
    }
}
