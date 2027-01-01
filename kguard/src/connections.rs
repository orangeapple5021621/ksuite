//! Who speaks with whom right now.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

#[derive(Clone, PartialEq, Debug)]
pub struct Connection {
    pub process: u32,
    pub address: IpAddr,
    pub port: u16,
}

pub fn all() -> Vec<Connection> {
    let mut all = Vec::new();
    unsafe {
        let four = table(AF_INET.0 as u32);
        if let Some(count) = four.first().map(|count| *count as usize) {
            let rows = four.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>();
            all.extend((0..count).map(|i| rows.add(i).read_unaligned()).filter(|row| row.dwState == MIB_TCP_STATE_ESTAB.0 as u32).map(|row| Connection { process: row.dwOwningPid, address: Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()).into(), port: (row.dwRemotePort as u16).swap_bytes() }));
        }
        let six = table(AF_INET6.0 as u32);
        if let Some(count) = six.first().map(|count| *count as usize) {
            let rows = six.as_ptr().add(1).cast::<MIB_TCP6ROW_OWNER_PID>();
            all.extend((0..count).map(|i| rows.add(i).read_unaligned()).filter(|row| row.dwState == MIB_TCP_STATE_ESTAB.0 as u32).map(|row| Connection { process: row.dwOwningPid, address: Ipv6Addr::from(row.ucRemoteAddr).into(), port: (row.dwRemotePort as u16).swap_bytes() }));
        }
    }
    all.retain(|connection| !connection.address.is_loopback());
    all
}

unsafe fn table(family: u32) -> Vec<u32> {
    let mut size = 1 << 16;
    for _ in 0..4 {
        let mut room = vec![0u32; (size as usize).div_ceil(4)];
        if GetExtendedTcpTable(Some(room.as_mut_ptr().cast()), &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) == 0 {
            return room;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_of_this_test_is_not_told_because_it_stays_inside() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _client = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        assert!(all().iter().all(|connection| connection.process != std::process::id() && connection.port != 0));
    }
}
