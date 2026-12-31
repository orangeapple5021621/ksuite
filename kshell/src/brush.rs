//! The brush in Spotify's own window: its page knocks here, and Kify's window for the looks opens.

use crate::apps;
use kit::door::Door;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

static LISTENS: AtomicBool = AtomicBool::new(false);
const LONGEST: Duration = Duration::from_secs(1);

/// Called now and then. Listens from the moment that Spotify wears one of Kify's looks.
pub fn see_to_it() {
    if LISTENS.load(Relaxed) || apps::dressed_spotify().is_none() {
        return;
    }
    let Some(door) = Door::known() else { return };
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, door.port)) else { return };
    let listen = move || listener.incoming().flatten().filter(|caller| is_ours(caller, &door)).for_each(|_| apps::open_kify("--looks"));
    LISTENS.store(std::thread::Builder::new().name("brush".into()).stack_size(64 * 1024).spawn(listen).is_ok(), Relaxed);
}

fn is_ours(mut caller: &TcpStream, door: &Door) -> bool {
    let mut request = [0; 256];
    let _ = (caller.set_read_timeout(Some(LONGEST)), caller.set_write_timeout(Some(LONGEST)));
    let length = caller.read(&mut request).unwrap_or(0);
    let is_ours = door.opens_for(&request[..length]);
    let answer = if is_ours { "204 No Content" } else { "404 Not Found" };
    let _ = write!(caller, "HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    is_ours
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_knock_is_answered_and_others_are_turned_away() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let door = Door { port: listener.local_addr().unwrap().port(), key: "0123456789abcdef0123456789abcdef".into() };
        for (path, expected, answer) in [(door.key.as_str(), true, "HTTP/1.1 204"), ("other", false, "HTTP/1.1 404")] {
            let mut page = TcpStream::connect((Ipv4Addr::LOCALHOST, door.port)).unwrap();
            write!(page, "POST /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            assert_eq!(is_ours(&listener.accept().unwrap().0, &door), expected);
            let mut heard = String::new();
            page.read_to_string(&mut heard).unwrap();
            assert!(heard.starts_with(answer), "{heard}");
        }
    }
}
