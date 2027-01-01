//! Asks the router at home to let the helper through from the internet, for as long as it takes.
//! Routers call this UPnP. Nothing here speaks to anything but the router.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

const EVERYBODY: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
const ROUTER: &str = "urn:schemas-upnp-org:device:InternetGatewayDevice:1";
const SERVICES: [&str; 3] = ["urn:schemas-upnp-org:service:WANIPConnection:1", "urn:schemas-upnp-org:service:WANIPConnection:2", "urn:schemas-upnp-org:service:WANPPPConnection:1"];
const PATIENCE: Duration = Duration::from_secs(3);
const MOST: usize = 512 * 1024;
/// The router forgets it after so many seconds, should this program never get to say so.
const LEASE: u32 = 6 * 3600;
/// Some routers only know "for good".
const NOT_FOR_A_WHILE: u32 = 725;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trouble {
    /// No router answers to this.
    Nobody,
    /// It says no.
    Refused,
    /// The router has no address of its own in the internet.
    Shared,
}

impl Trouble {
    pub fn words(self) -> &'static str {
        match self {
            Trouble::Nobody => "Your router does not answer to this. A VPN between both PCs works instead.",
            Trouble::Refused => "Your router says no. Maybe UPnP is switched off there. A VPN between both PCs works instead.",
            Trouble::Shared => "Your internet provider gives one address to many homes, so nobody can come in. A VPN between both PCs works instead.",
        }
    }
}

/// An open way through the router. It is shut when this goes.
#[derive(Debug)]
pub struct Way {
    router: SocketAddr,
    path: String,
    service: &'static str,
    pub port: u16,
    /// What the helper has to go to.
    pub address: Ipv4Addr,
}

impl Way {
    /// Opens one to `port` of this PC, which has the address `own` at home.
    pub fn open(own: Ipv4Addr, port: u16) -> Result<Self, Trouble> {
        let (router, path) = find(own).ok_or(Trouble::Nobody)?;
        Self::through(router, &path, own, port)
    }

    fn through(router: SocketAddr, path: &str, own: Ipv4Addr, port: u16) -> Result<Self, Trouble> {
        let about = ask(router, &format!("GET {path} HTTP/1.1\r\nHost: {router}\r\nConnection: close\r\n\r\n")).ok_or(Trouble::Nobody)?;
        let (service, path) = service(&about.1).ok_or(Trouble::Nobody)?;
        let mut way = Self { router, path, service, port: 0, address: Ipv4Addr::UNSPECIFIED };
        let answer = way.say("GetExternalIPAddress", "").map_err(|_| Trouble::Refused)?;
        way.address = inner(&answer, "NewExternalIPAddress").and_then(|address| address.parse().ok()).ok_or(Trouble::Refused)?;
        if !is_public(way.address) {
            return Err(Trouble::Shared);
        }
        let ask = |lease: u32| format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>TCP</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{own}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>Quick Help</NewPortMappingDescription><NewLeaseDuration>{lease}</NewLeaseDuration>");
        let mut told = way.say("AddPortMapping", &ask(LEASE));
        if told == Err(NOT_FOR_A_WHILE) {
            told = way.say("AddPortMapping", &ask(0));
        }
        told.map_err(|_| Trouble::Refused)?;
        way.port = port;
        Ok(way)
    }

    /// Returns the answer, or the number of what is wrong.
    fn say(&self, what: &str, with: &str) -> Result<String, u32> {
        let Self { router, path, service, .. } = self;
        let body = format!("<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{what} xmlns:u=\"{service}\">{with}</u:{what}></s:Body></s:Envelope>\r\n");
        let (code, answer) = ask(*router, &format!("POST {path} HTTP/1.1\r\nHost: {router}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nSOAPAction: \"{service}#{what}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())).ok_or(0u32)?;
        if code == 200 { Ok(answer) } else { Err(inner(&answer, "errorCode").and_then(|code| code.parse().ok()).unwrap_or(0)) }
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        if self.port != 0 {
            let _ = self.say("DeletePortMapping", &format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{}</NewExternalPort><NewProtocol>TCP</NewProtocol>", self.port));
        }
    }
}

/// Looks for the router in the network that this PC has the address `own` in.
fn find(own: Ipv4Addr) -> Option<(SocketAddr, String)> {
    #[cfg(feature = "rehearse")]
    if let Ok(pretend) = std::env::var("KHELP_ROUTER") {
        return place(&pretend);
    }
    let socket = UdpSocket::bind((own, 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    let question = format!("M-SEARCH * HTTP/1.1\r\nHOST: {EVERYBODY}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {ROUTER}\r\n\r\n");
    let end = Instant::now() + PATIENCE;
    let mut heard = [0; 2048];
    while Instant::now() < end {
        // A question that got lost is asked again.
        socket.send_to(question.as_bytes(), EVERYBODY).ok()?;
        while let Ok((size, SocketAddr::V4(from))) = socket.recv_from(&mut heard) {
            if let Some(found) = answered(&String::from_utf8_lossy(&heard[..size]), *from.ip()) {
                return Some(found);
            }
            if Instant::now() > end {
                break;
            }
        }
    }
    None
}

/// Where the router describes itself. Anybody in the network could answer, so it has to be about whoever did.
fn answered(answer: &str, from: Ipv4Addr) -> Option<(SocketAddr, String)> {
    let location = answer.lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.trim().eq_ignore_ascii_case("location")))?.1.trim();
    place(location).filter(|(router, _)| router.ip() == IpAddr::V4(from) && !is_public(from))
}

fn place(address: &str) -> Option<(SocketAddr, String)> {
    let rest = address.strip_prefix("http://")?;
    let (host, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
    let host = if host.contains(':') { host.into() } else { format!("{host}:80") };
    is_plain(path).then_some((host.parse().ok()?, path.into()))
}

/// Nothing that could end a line of what is sent.
fn is_plain(path: &str) -> bool {
    path.starts_with('/') && path.chars().all(|c| c.is_ascii_graphic())
}

/// The part of the router that opens ways, and where it is asked.
fn service(about: &str) -> Option<(&'static str, String)> {
    about.split("<service>").skip(1).find_map(|part| {
        let part = part.split_once("</service>")?.0;
        let kind = inner(part, "serviceType")?;
        let service = SERVICES.into_iter().find(|service| *service == kind)?;
        let path = inner(part, "controlURL")?.replace("&amp;", "&");
        // Some write down the whole address, but it is the same router all the same.
        let path = place(&path).map(|(_, path)| path).unwrap_or(if path.starts_with('/') { path } else { format!("/{path}") });
        is_plain(&path).then_some((service, path))
    })
}

fn inner(text: &str, name: &str) -> Option<String> {
    let from = text.split_once(&format!("<{name}"))?.1.split_once('>')?.1;
    Some(from.split_once("</")?.0.trim().to_string())
}

/// Returns the number and the text of the answer.
fn ask(router: SocketAddr, question: &str) -> Option<(u32, String)> {
    let end = Instant::now() + 2 * PATIENCE;
    let mut line = TcpStream::connect_timeout(&router, PATIENCE).ok()?;
    line.set_read_timeout(Some(PATIENCE)).ok()?;
    line.set_write_timeout(Some(PATIENCE)).ok()?;
    line.write_all(question.as_bytes()).ok()?;
    let (mut answer, mut part) = (Vec::new(), [0; 4096]);
    // Some routers never hang up, so what has come by then has to do.
    while answer.len() < MOST && !is_whole(&answer) && Instant::now() < end {
        match line.read(&mut part) {
            Ok(size) if size > 0 => answer.extend_from_slice(&part[..size]),
            _ => break,
        }
    }
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let code = answer.split_whitespace().nth(1)?.parse().ok()?;
    Some((code, answer))
}

/// Whether as much has come as the answer said there would be.
fn is_whole(answer: &[u8]) -> bool {
    let Some(at) = answer.windows(4).position(|four| four == b"\r\n\r\n") else { return false };
    let front = String::from_utf8_lossy(&answer[..at]);
    let long = front.lines().filter_map(|line| line.split_once(':')).find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"));
    long.and_then(|(_, long)| long.trim().parse::<usize>().ok()).is_some_and(|long| answer.len() - at - 4 >= long)
}

/// Whether the internet knows this address. Many homes share those that start with 100.64.
pub fn is_public(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    !(address.is_private() || address.is_loopback() || address.is_link_local() || address.is_unspecified() || address.is_multicast() || address.is_broadcast() || address.is_documentation() || a == 0 || a == 100 && (64..128).contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const ABOUT: &str = "<root><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/no</controlURL></service></serviceList><deviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>ctl/IPConn</controlURL></service></deviceList></device></root>";

    /// A router that knows its lines, and writes down what it is asked.
    fn router(address: &'static str, only_for_good: bool) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, heard) = (door.local_addr().unwrap(), Arc::new(Mutex::new(Vec::new())));
        let ears = heard.clone();
        std::thread::spawn(move || for line in door.incoming() {
            let mut line = line.unwrap();
            let (mut text, mut part) = (String::new(), [0; 4096]);
            while !text.contains("\r\n\r\n") || text.starts_with("POST") && !text.contains("</s:Envelope>") {
                let size = line.read(&mut part).unwrap();
                text.push_str(&String::from_utf8_lossy(&part[..size]));
            }
            let (code, answer) = if text.starts_with("GET /about.xml ") {
                (200, ABOUT.to_string())
            } else if text.contains("#GetExternalIPAddress") {
                (200, format!("<s:Body><u:x><NewExternalIPAddress>{address}</NewExternalIPAddress></u:x></s:Body>"))
            } else if only_for_good && text.contains("<NewLeaseDuration>21600<") {
                (500, "<UPnPError><errorCode>725</errorCode></UPnPError>".into())
            } else {
                (200, String::new())
            };
            ears.lock().unwrap().push(text);
            let _ = write!(line, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
        });
        (at, heard)
    }

    #[test]
    fn a_way_is_opened_and_shut_again() {
        for only_for_good in [false, true] {
            let (at, heard) = router("81.2.69.142", only_for_good);
            let way = Way::through(at, "/about.xml", Ipv4Addr::new(192, 168, 1, 20), 49807).unwrap();
            assert_eq!(way.address, Ipv4Addr::new(81, 2, 69, 142));
            drop(way);
            let heard = heard.lock().unwrap();
            assert_eq!(heard.len(), 4 + only_for_good as usize);
            assert!(heard[1].starts_with("POST /ctl/IPConn "));
            assert!(heard[2].contains("<NewInternalClient>192.168.1.20<") && heard[2].contains("<NewExternalPort>49807<"));
            assert!(heard.last().unwrap().contains("#DeletePortMapping") && heard.last().unwrap().contains("<NewExternalPort>49807<"));
        }
    }

    #[test]
    fn a_shared_address_is_no_way_in() {
        let (at, heard) = router("100.72.3.4", false);
        assert_eq!(Way::through(at, "/about.xml", Ipv4Addr::new(192, 168, 1, 20), 49807).unwrap_err(), Trouble::Shared);
        assert!(!heard.lock().unwrap().iter().any(|text| text.contains("PortMapping")));
        assert_eq!(Way::through(at, "/other.xml", Ipv4Addr::new(192, 168, 1, 20), 1).unwrap_err(), Trouble::Nobody);
    }

    #[test]
    fn only_the_router_itself_is_believed() {
        let answer = "HTTP/1.1 200 OK\r\nLocation: http://192.168.1.1:5000/about.xml\r\nST: x\r\n\r\n";
        assert_eq!(answered(answer, Ipv4Addr::new(192, 168, 1, 1)), Some(("192.168.1.1:5000".parse().unwrap(), "/about.xml".into())));
        assert_eq!(answered(answer, Ipv4Addr::new(192, 168, 1, 7)), None);
        assert_eq!(answered("LOCATION: http://81.2.69.142/x", Ipv4Addr::new(81, 2, 69, 142)), None);
        assert!(place("https://192.168.1.1/").is_none() && place("http://router/").is_none() && place("http://192.168.1.1/a b").is_none());
        assert_eq!(place("http://192.168.1.1").unwrap().1, "/");
    }

    #[test]
    fn nobody_waits_longer_than_the_answer_takes() {
        assert!(!is_whole(b"HTTP/1.1 200 OK\r\nContent-Le") && !is_whole(b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\nab"));
        assert!(is_whole(b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\nabc") && is_whole(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"));
        assert!(!is_whole(b"HTTP/1.1 200 OK\r\n\r\nabc"));
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = door.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut line, _) = door.accept().unwrap();
            let _ = line.read(&mut [0; 64]);
            let _ = line.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
            // This router never hangs up.
            std::thread::sleep(Duration::from_secs(10));
        });
        let start = Instant::now();
        assert_eq!(ask(at, "x").unwrap().0, 200);
        assert!(start.elapsed() < PATIENCE / 2);
    }

    #[test]
    fn public_addresses_are_told_apart() {
        let is = |text: &str| is_public(text.parse().unwrap());
        assert!(is("81.2.69.142") && is("100.63.0.1") && is("172.32.0.1"));
        assert!(!is("10.0.0.1") && !is("172.16.0.1") && !is("192.168.0.1") && !is("100.64.0.1") && !is("169.254.1.1") && !is("127.0.0.1"));
    }
}
