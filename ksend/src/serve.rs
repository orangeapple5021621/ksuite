//! Hands files to whoever knows the address, and takes some from them. It answers the small part of HTTP that browsers
//! need for this, only in the own network, and nothing without the key in the address.

use crate::page;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

const PATIENCE: Duration = Duration::from_secs(30);
/// More at once than this is no phone.
const MOST: usize = 12;
const LONGEST_HEAD: usize = 16 * 1024;
const PIECE: usize = 256 * 1024;
/// Stays free on the disk.
const SPARE: u64 = 1 << 30;

#[derive(Clone, PartialEq, Debug)]
pub enum News {
    /// Somebody opened the page.
    Looks(Ipv4Addr),
    /// A file is on its way to them, or here: its name, and how much of it, up to 1.
    Goes(String, f32),
    Went(String, Ipv4Addr),
    Comes(String, f32),
    Came(PathBuf, Ipv4Addr),
    Broke(String),
}

pub struct Server {
    pub address: SocketAddrV4,
    shared: Arc<Shared>,
}

struct Shared {
    key: String,
    files: Mutex<Vec<PathBuf>>,
    folder: PathBuf,
    busy: AtomicUsize,
    is_over: AtomicBool,
    tell: Box<dyn Fn(News) + Send + Sync>,
}

struct Request {
    method: String,
    path: String,
    length: Option<u64>,
    from: Option<u64>,
    waits: bool,
    /// What came along with the head.
    body: Vec<u8>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.is_over.store(true, Relaxed);
        // The one who waits at the door has to look up.
        let _ = TcpStream::connect_timeout(&SocketAddr::V4(self.address), Duration::from_millis(200));
    }
}

impl Server {
    /// Listens on this address of the PC and on no other.
    pub fn open(own: Ipv4Addr, folder: PathBuf, tell: impl Fn(News) + Send + Sync + 'static) -> io::Result<Self> {
        let door = TcpListener::bind((own, 0))?;
        let SocketAddr::V4(address) = door.local_addr()? else { return Err(ErrorKind::Unsupported.into()) };
        let shared = Arc::new(Shared {
            key: key().ok_or(ErrorKind::Other)?,
            files: Mutex::default(),
            folder,
            busy: AtomicUsize::new(0),
            is_over: AtomicBool::new(false),
            tell: Box::new(tell),
        });
        let inside = shared.clone();
        std::thread::spawn(move || {
            for line in door.incoming() {
                if inside.is_over.load(Relaxed) {
                    return;
                }
                let Ok(line) = line else { continue };
                if inside.busy.load(Relaxed) >= MOST {
                    continue;
                }
                inside.busy.fetch_add(1, Relaxed);
                let shared = inside.clone();
                std::thread::spawn(move || {
                    let _ = shared.serve(line);
                    shared.busy.fetch_sub(1, Relaxed);
                });
            }
        });
        Ok(Self { address, shared })
    }

    pub fn link(&self) -> String {
        format!("http://{}/{}/", self.address, self.shared.key)
    }

    pub fn offer(&self, files: &[PathBuf]) {
        *self.shared.files.lock().unwrap() = files.to_vec();
    }
}

/// 96 bits by chance, in letters that an address may have.
fn key() -> Option<String> {
    let mut chance = [0u8; 12];
    unsafe { BCryptGenRandom(None, &mut chance, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().ok()?;
    Some(kit::base64::write(&chance, true))
}

impl Shared {
    fn serve(&self, mut line: TcpStream) -> io::Result<()> {
        line.set_read_timeout(Some(PATIENCE))?;
        line.set_write_timeout(Some(PATIENCE))?;
        let SocketAddr::V4(guest) = line.peer_addr()? else { return Ok(()) };
        let guest = *guest.ip();
        let request = Request::read(&mut line)?;
        let is_near = guest.is_private() || guest.is_loopback() || guest.is_link_local();
        let Some(what) = request.path.strip_prefix(&format!("/{}/", self.key)).filter(|_| is_near) else {
            return answer(&mut line, "404 Not Found", "text/plain", b"Not here");
        };
        match (request.method.as_str(), what) {
            ("GET" | "HEAD", "") => {
                let files = self.files.lock().unwrap().clone();
                (self.tell)(News::Looks(guest));
                answer(&mut line, "200 OK", "text/html; charset=utf-8", page::of(&files).as_bytes())
            }
            ("GET" | "HEAD", number) => {
                let file = number.parse::<usize>().ok().and_then(|number| self.files.lock().unwrap().get(number).cloned());
                match file {
                    Some(file) => self.hand_out(&mut line, &file, &request, guest),
                    None => answer(&mut line, "404 Not Found", "text/plain", b"Not here anymore"),
                }
            }
            ("PUT", what) => match what.strip_prefix("in/").and_then(unescaped) {
                Some(name) => self.take_in(&mut line, &name, request, guest),
                None => answer(&mut line, "404 Not Found", "text/plain", b"Not here"),
            },
            _ => answer(&mut line, "405 Method Not Allowed", "text/plain", b"No"),
        }
    }

    fn hand_out(&self, line: &mut TcpStream, path: &Path, request: &Request, guest: Ipv4Addr) -> io::Result<()> {
        let name = page::name(path);
        let Ok(mut file) = File::open(path) else {
            (self.tell)(News::Broke(format!("{name} cannot be read")));
            return answer(line, "404 Not Found", "text/plain", b"This file cannot be read anymore");
        };
        let long = file.metadata()?.len();
        let from = request.from.filter(|from| *from < long);
        let start = from.unwrap_or(0);
        file.seek(SeekFrom::Start(start))?;
        let kind = page::picture_kind(path);
        let mut head = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n",
            if from.is_some() { "206 Partial Content" } else { "200 OK" }, kind.unwrap_or("application/octet-stream"), long - start,
        );
        if from.is_some() {
            head += &format!("Content-Range: bytes {start}-{}/{long}\r\n", long - 1);
        }
        // Without a name of its own a phone calls it after its number.
        head += &format!("Content-Disposition: {}; filename*=UTF-8''{}\r\n\r\n", if kind.is_some() { "inline" } else { "attachment" }, page::escaped(&name));
        line.write_all(head.as_bytes())?;
        if request.method == "HEAD" {
            return Ok(());
        }
        let sent = pour(&mut file, line, long - start, &|part| (self.tell)(News::Goes(name.clone(), (start + part) as f32 / long.max(1) as f32)));
        (self.tell)(if sent.is_ok() { News::Went(name, guest) } else { News::Broke(format!("{name} did not get through")) });
        sent
    }

    fn take_in(&self, line: &mut TcpStream, name: &str, request: Request, guest: Ipv4Addr) -> io::Result<()> {
        let Some(long) = request.length else { return answer(line, "411 Length Required", "text/plain", b"How long is it?") };
        if free(&self.folder) < long.saturating_add(SPARE) {
            (self.tell)(News::Broke(format!("There is no room for {}", kit::gift::tame(name))));
            return answer(line, "507 Insufficient Storage", "text/plain", b"There is no room on the PC");
        }
        let (path, mut file) = kit::gift::create(&self.folder, name)?;
        if request.waits {
            line.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let shown = page::name(&path);
        let had = request.body.len().min(long as usize);
        let taken = file.write_all(&request.body[..had]).and_then(|_| pour(line, &mut file, long - had as u64, &|part| (self.tell)(News::Comes(shown.clone(), (had as u64 + part) as f32 / long.max(1) as f32))));
        drop(file);
        if let Err(problem) = taken {
            let _ = std::fs::remove_file(&path);
            (self.tell)(News::Broke(format!("{shown} did not arrive")));
            return Err(problem);
        }
        kit::gift::mark(&path);
        (self.tell)(News::Came(path, guest));
        answer(line, "200 OK", "text/plain", b"Thank you")
    }
}

/// Moves exactly this many bytes, and says how far it is now and then.
fn pour(from: &mut impl Read, to: &mut impl Write, long: u64, tell: &dyn Fn(u64)) -> io::Result<()> {
    let (mut buffer, mut done, mut told) = (vec![0; PIECE], 0, 0);
    while done < long {
        let want = (long - done).min(PIECE as u64) as usize;
        let read = from.read(&mut buffer[..want])?;
        if read == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        to.write_all(&buffer[..read])?;
        done += read as u64;
        if done - told > long / 50 {
            told = done;
            tell(done);
        }
    }
    to.flush()
}

fn free(folder: &Path) -> u64 {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.map_or(0, |_| free)
}

fn answer(line: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nContent-Security-Policy: {}\r\nConnection: close\r\n\r\n",
        body.len(), page::POLICY,
    );
    line.write_all(head.as_bytes())?;
    line.write_all(body)?;
    line.flush()
}

impl Request {
    fn read(line: &mut impl Read) -> io::Result<Self> {
        let (mut seen, mut buffer) = (Vec::new(), [0; 4096]);
        let end = loop {
            if let Some(end) = seen.windows(4).position(|part| part == b"\r\n\r\n") {
                break end;
            }
            let read = line.read(&mut buffer)?;
            if read == 0 || seen.len() > LONGEST_HEAD {
                return Err(ErrorKind::InvalidData.into());
            }
            seen.extend(&buffer[..read]);
        };
        let body = seen.split_off(end + 4);
        let head = String::from_utf8(seen).map_err(|_| ErrorKind::InvalidData)?;
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or_default().split(' ');
        let (method, path) = (first.next().unwrap_or_default().to_string(), first.next().unwrap_or_default().to_string());
        let mut request = Self { method, path, length: None, from: None, waits: false, body };
        for (name, value) in lines.filter_map(|line| line.split_once(':')) {
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => request.length = value.parse().ok(),
                // Only the rest of a file, which is what a broken download asks for.
                "range" => request.from = value.strip_prefix("bytes=").and_then(|part| part.strip_suffix('-')).and_then(|from| from.parse().ok()),
                "expect" => request.waits = value.eq_ignore_ascii_case("100-continue"),
                _ => {}
            }
        }
        Ok(request)
    }
}

/// Undoes what an address does to letters.
fn unescaped(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, others @ ..] = rest {
        rest = others;
        bytes.push(if *first == b'%' {
            let (code, others) = others.split_at_checked(2)?;
            rest = others;
            u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok()?
        } else {
            *first
        });
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ksend {name} {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn ask(server: &Server, request: &str, body: &[u8]) -> (String, Vec<u8>) {
        let mut line = TcpStream::connect(server.address).unwrap();
        line.write_all(request.replace("KEY", &server.shared.key).as_bytes()).unwrap();
        line.write_all(body).unwrap();
        let mut all = Vec::new();
        let _ = line.read_to_end(&mut all);
        let end = all.windows(4).position(|part| part == b"\r\n\r\n").unwrap();
        (String::from_utf8(all[..end].to_vec()).unwrap(), all[end + 4..].to_vec())
    }

    #[test]
    fn files_go_out_and_come_in() {
        let folder = folder("both");
        let (send, news) = channel();
        let send = Mutex::new(send);
        let server = Server::open(HERE, folder.clone(), move |news| _ = send.lock().unwrap().send(news)).unwrap();
        let data: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(folder.join("ä b.bin"), &data).unwrap();
        server.offer(&[folder.join("ä b.bin")]);

        let (head, page) = ask(&server, "GET /KEY/ HTTP/1.1\r\n\r\n", b"");
        assert!(head.starts_with("HTTP/1.1 200") && String::from_utf8(page).unwrap().contains("ä b.bin"));
        let (head, body) = ask(&server, "GET /KEY/0 HTTP/1.1\r\n\r\n", b"");
        assert!(head.contains("attachment; filename*=UTF-8''%C3%A4%20b.bin") && body == data);
        let (head, body) = ask(&server, "GET /KEY/0 HTTP/1.1\r\nRange: bytes=699990-\r\n\r\n", b"");
        assert!(head.starts_with("HTTP/1.1 206") && head.contains("bytes 699990-699999/700000") && body == data[699_990..]);

        let put = format!("PUT /KEY/in/..%2F..%2Fphoto%201.jpg HTTP/1.1\r\nContent-Length: {}\r\n\r\n", data.len());
        assert!(ask(&server, &put, &data).0.starts_with("HTTP/1.1 200"));
        assert_eq!(std::fs::read(folder.join("photo 1.jpg")).unwrap(), data);
        assert!(std::fs::read_to_string(folder.join("photo 1.jpg:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        let all: Vec<News> = news.try_iter().collect();
        assert!(all.contains(&News::Went("ä b.bin".into(), HERE)) && all.contains(&News::Came(folder.join("photo 1.jpg"), HERE)));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_the_key_there_is_nothing() {
        let folder = folder("shut");
        std::fs::write(folder.join("a.txt"), "secret").unwrap();
        let server = Server::open(HERE, folder.clone(), |_| ()).unwrap();
        server.offer(&[folder.join("a.txt")]);
        for path in ["/", "/0", "/KEY", "/KEYx/0", "/x/KEY/0", "/KEY/1", "/KEY/../a.txt", "/KEY/a.txt", "/KEY/-1"] {
            let (head, body) = ask(&server, &format!("GET {path} HTTP/1.1\r\n\r\n"), b"");
            assert!(head.starts_with("HTTP/1.1 404") && !String::from_utf8_lossy(&body).contains("secret"), "{path}");
        }
        assert!(ask(&server, "PUT /in/a.txt HTTP/1.1\r\nContent-Length: 1\r\n\r\n", b"x").0.starts_with("HTTP/1.1 404"));
        assert!(ask(&server, "POST /KEY/ HTTP/1.1\r\n\r\n", b"").0.starts_with("HTTP/1.1 405"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn half_a_file_is_not_kept() {
        let folder = folder("half");
        let server = Server::open(HERE, folder.clone(), |_| ()).unwrap();
        let mut line = TcpStream::connect(server.address).unwrap();
        line.write_all(format!("PUT /{}/in/a.bin HTTP/1.1\r\nContent-Length: 900000\r\n\r\nonly this", server.shared.key).as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        drop(line);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nobody_answers_once_it_is_over() {
        let folder = folder("over");
        let server = Server::open(HERE, folder.clone(), |_| ()).unwrap();
        let address = server.address;
        drop(server);
        std::thread::sleep(Duration::from_millis(100));
        assert!(TcpStream::connect_timeout(&SocketAddr::V4(address), Duration::from_millis(300)).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn addresses_are_read_back() {
        assert_eq!(unescaped("a%20b%C3%A4").as_deref(), Some("a bä"));
        assert_eq!((unescaped("a%2"), unescaped("%zz"), unescaped("%FF")), (None, None, None));
    }
}
