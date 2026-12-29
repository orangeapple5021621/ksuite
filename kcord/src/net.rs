//! Encrypted connections through Windows' own library: single questions, and the line that stays open.

use crate::veil::Veil;
use std::fs::File;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows::core::{w, Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_ACCESSDENIED, WIN32_ERROR};
use windows::Win32::Networking::WinHttp::*;

/// Says truthfully which program is asking.
const NAME: PCWSTR = w!("Kcord/1.0 (Windows)");
const PART: usize = 1 << 16;
/// Whom this program talks to. Nobody else ever hears from it, whatever stands in a message.
const HOMES: [&str; 5] = ["discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media"];

fn is_home(host: &str) -> bool {
    let is_below = |home: &str| host.strip_suffix(home).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    // Discord keeps files on their way in a place that it rents.
    HOMES.into_iter().any(is_below) || (host.starts_with("discord") && host.ends_with(".storage.googleapis.com"))
}

struct Handle(*mut core::ffi::c_void);

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    fn new(from: *mut core::ffi::c_void) -> Result<Self> {
        if from.is_null() { Err(Error::from_thread()) } else { Ok(Self(from)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn session() -> Result<&'static Handle> {
    static SESSION: OnceLock<Option<Handle>> = OnceLock::new();
    let open = || unsafe {
        let session = Handle::new(WinHttpOpen(NAME, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)).ok()?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 30_000, 30_000).ok()?;
        let packed = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_le_bytes();
        let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_DECOMPRESSION, Some(&packed));
        WinHttpSetOption(Some(session.0), WINHTTP_OPTION_SECURE_PROTOCOLS, Some(&(WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3).to_le_bytes())).ok()?;
        Some(session)
    };
    SESSION.get_or_init(open).as_ref().ok_or_else(Error::from_thread)
}

/// A piece of what is sent: words, or a file that is read while it goes out.
pub enum Piece {
    Bytes(Vec<u8>),
    /// With what others may see of it.
    File(File, Veil),
}

impl Piece {
    fn len(&self) -> u64 {
        match self {
            Self::Bytes(bytes) => bytes.len() as u64,
            Self::File(_, veil) => veil.len,
        }
    }
}

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

struct Request {
    request: Handle,
    /// Closed after the request, which needs it.
    _server: Handle,
}

fn open(method: &str, address: &str) -> Result<Request> {
    let (scheme, rest) = address.split_once("://").unwrap_or(("https", address));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // Nothing ever leaves this PC without encryption.
    let is_open = matches!(scheme, "http" | "ws");
    let Some((host, port)) = (match host.split_once(':') {
        Some((host, port)) => port.parse().ok().map(|port| (host, port)),
        None => Some((host, INTERNET_DEFAULT_HTTPS_PORT)),
    })
    .filter(|(host, _)| if is_open { *host == "127.0.0.1" } else { is_home(host) }) else {
        return Err(E_ACCESSDENIED.into());
    };
    unsafe {
        let server = Handle::new(WinHttpConnect(session()?.0, &HSTRING::from(host), port, 0))?;
        let how = if is_open { WINHTTP_OPEN_REQUEST_FLAGS(0) } else { WINHTTP_FLAG_SECURE };
        let request = WinHttpOpenRequest(server.0, &HSTRING::from(method), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), how);
        let request = Handle::new(request)?;
        // Cookies would only serve to know this PC again, and nobody may send it on to somebody else.
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_COOKIES.to_le_bytes()))?;
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes()))?;
        Ok(Request { request, _server: server })
    }
}

/// Asks one question and waits for the whole answer, but reads no more than `most` bytes of it.
/// `tell` hears how much has gone out.
pub fn ask(method: &str, address: &str, headers: &str, pieces: Vec<Piece>, most: usize, tell: &dyn Fn(u64)) -> Result<Answer> {
    let mut body = Vec::new();
    let status = ask_into(method, address, headers, pieces, tell, &mut |part| {
        body.extend_from_slice(&part[..part.len().min(most - body.len())]);
        body.len() < most
    })?;
    body.shrink_to_fit();
    Ok(Answer { status, body })
}

/// The same, but `take` gets the answer piece by piece, until it wants no more.
pub fn ask_into(method: &str, address: &str, headers: &str, pieces: Vec<Piece>, tell: &dyn Fn(u64), take: &mut dyn FnMut(&[u8]) -> bool) -> Result<u16> {
    let open = open(method, address)?;
    let request = open.request.0;
    let whole: u64 = pieces.iter().map(Piece::len).sum();
    let headers: Vec<u16> = headers.encode_utf16().collect();
    let mut part = vec![0; PART];
    unsafe {
        WinHttpSendRequest(request, (!headers.is_empty()).then_some(&headers[..]), None, 0, whole as u32, 0)?;
        let mut gone = 0;
        let mut send = |part: &[u8]| -> Result<()> {
            let mut written = 0;
            WinHttpWriteData(request, Some(part.as_ptr().cast()), part.len() as u32, &mut written)?;
            gone += part.len() as u64;
            tell(gone);
            Ok(())
        };
        for piece in pieces {
            match piece {
                Piece::Bytes(bytes) => bytes.chunks(PART).try_for_each(&mut send)?,
                Piece::File(file, veil) => {
                    let (mut file, mut at) = (file.take(veil.len), 0);
                    loop {
                        let read = file.read(&mut part)?;
                        if read == 0 {
                            break;
                        }
                        veil.cover(at, &mut part[..read]);
                        send(&part[..read])?;
                        at += read as u64;
                    }
                }
            }
        }
        WinHttpReceiveResponse(request, std::ptr::null_mut())?;
        let (mut status, mut size) = (0u32, 4);
        WinHttpQueryHeaders(request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, std::ptr::null_mut())?;
        loop {
            let mut read = 0;
            WinHttpReadData(request, part.as_mut_ptr().cast(), PART as u32, &mut read)?;
            if read == 0 || !take(&part[..read as usize]) {
                return Ok(status as u16);
            }
        }
    }
}

/// Discord says something at least this often, in milliseconds; otherwise the line is dead.
const SILENCE: u32 = 90_000;

/// A line that stays open. One thread may listen while another one speaks.
pub struct Line {
    socket: Handle,
    /// Windows takes only one message at a time.
    speaking: Mutex<()>,
    _server: Handle,
}

pub enum Heard {
    Message,
    /// The same, but not as text.
    Bytes,
    /// The other side hung up, and why.
    End(u16),
}

impl Line {
    pub fn open(address: &str, headers: &str) -> Result<Arc<Self>> {
        let open = open("GET", address)?;
        let headers: Vec<u16> = headers.encode_utf16().collect();
        unsafe {
            WinHttpSetOption(Some(open.request.0), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None)?;
            WinHttpSetTimeouts(open.request.0, 10_000, 10_000, 30_000, SILENCE as i32)?;
            WinHttpSendRequest(open.request.0, (!headers.is_empty()).then_some(&headers[..]), None, 0, 0, 0)?;
            WinHttpReceiveResponse(open.request.0, std::ptr::null_mut())?;
            let socket = Handle::new(WinHttpWebSocketCompleteUpgrade(open.request.0, None))?;
            Ok(Arc::new(Self { socket, speaking: Mutex::new(()), _server: open._server }))
        }
    }

    pub fn say(&self, text: &str) -> Result<()> {
        self.send(WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, text.as_bytes())
    }

    pub fn say_bytes(&self, bytes: &[u8]) -> Result<()> {
        self.send(WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE, bytes)
    }

    fn send(&self, kind: WINHTTP_WEB_SOCKET_BUFFER_TYPE, bytes: &[u8]) -> Result<()> {
        let _turn = self.speaking.lock().unwrap();
        check(unsafe { WinHttpWebSocketSend(self.socket.0, kind, Some(bytes)) })
    }

    /// Waits for the next message and puts it into `into`.
    pub fn hear(&self, into: &mut Vec<u8>) -> Result<Heard> {
        into.clear();
        loop {
            let (at, mut read, mut kind) = (into.len(), 0, WINHTTP_WEB_SOCKET_BUFFER_TYPE::default());
            into.resize(at + PART, 0);
            let code = unsafe { WinHttpWebSocketReceive(self.socket.0, into[at..].as_mut_ptr().cast(), PART as u32, &mut read, &mut kind) };
            into.truncate(at + read as usize);
            check(code)?;
            match kind {
                WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE => return Ok(Heard::End(self.why())),
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE => return Ok(Heard::Message),
                WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE => return Ok(Heard::Bytes),
                _ => {}
            }
        }
    }

    fn why(&self) -> u16 {
        let (mut code, mut reason, mut used) = (0, [0u8; 123], 0);
        unsafe { WinHttpWebSocketQueryCloseStatus(self.socket.0, &mut code, Some(reason.as_mut_ptr().cast()), reason.len() as u32, &mut used) };
        code
    }

    /// Hangs up; whoever listens hears the end of it. With `for_good`, the other side forgets this line.
    pub fn end(&self, for_good: bool) {
        let _turn = self.speaking.lock().unwrap();
        let code = if for_good { WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS.0 as u16 } else { 4000 };
        unsafe { WinHttpWebSocketShutdown(self.socket.0, code, None, 0) };
    }
}

fn check(code: u32) -> Result<()> {
    WIN32_ERROR(code).ok()
}

/// Waits before the next try: longer every time, and never the same for everybody.
pub fn pause(tries: u32) -> Duration {
    let spread = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.subsec_millis());
    Duration::from_millis((1000u64 << tries.min(6)).min(60_000) + spread as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_but_discord_is_asked() {
        let all = ["discord.com", "gateway-us-east1-b.discord.gg", "media.discordapp.net", "discord-attachments-uploads-prd.storage.googleapis.com"];
        assert!(all.into_iter().all(is_home));
        let others = ["example.com", "notdiscord.com", "discord.com.example.com", "storage.googleapis.com", "evil.storage.googleapis.com", ""];
        assert!(!others.into_iter().any(is_home));
        for address in ["https://example.com/a.png", "http://discord.com/", "http://127.0.0.2/", "https://discord.com:x/"] {
            assert!(ask("GET", address, "", Vec::new(), 1, &|_| ()).is_err_and(|problem| problem.code() == E_ACCESSDENIED), "{address}");
        }
    }
}
