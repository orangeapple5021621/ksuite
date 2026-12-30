//! Fetches files from the place the versions lie in, slowly enough that nobody notices.

use std::fs::{File, OpenOptions};
use std::io::{Error, Result, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Bytes per second. More would be felt in the games and calls of others in the house.
const PACE: u64 = 6 << 20;

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn handle(from: *mut core::ffi::c_void) -> Result<Handle> {
    if from.is_null() { Err(Error::last_os_error()) } else { Ok(Handle(from)) }
}

struct Answer {
    status: u32,
    request: Handle,
    /// Closed after the request, which needs them.
    _line: [Handle; 2],
}

/// Asks for a file from byte `from` on. It says nothing about who asks.
fn ask(address: &str, from: u64) -> Result<Answer> {
    let is_plain = cfg!(feature = "rehearse") && address.starts_with("http://");
    let rest = address.strip_prefix(if is_plain { "http://" } else { "https://" }).ok_or(Error::other("no address"))?;
    let (host, path) = rest.split_at(rest.find('/').ok_or(Error::other("no address"))?);
    let (host, port) = host.split_once(':').map_or((host, 443), |(host, port)| (host, port.parse().unwrap_or(443)));
    unsafe {
        let session = handle(WinHttpOpen(w!("K Suite"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 30_000)?;
        let server = handle(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
        let kind = if is_plain { WINHTTP_OPEN_REQUEST_FLAGS(0) } else { WINHTTP_FLAG_SECURE };
        let request = handle(WinHttpOpenRequest(server.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), kind))?;
        let rest: Vec<u16> = format!("Range: bytes={from}-").encode_utf16().collect();
        WinHttpSendRequest(request.0, (from > 0).then_some(&rest[..]), None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let (mut status, mut size) = (0u32, 4);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, std::ptr::null_mut())?;
        Ok(Answer { status, request, _line: [server, session] })
    }
}

impl Answer {
    fn read(&self, part: &mut [u8]) -> Result<usize> {
        let mut read = 0;
        unsafe { WinHttpReadData(self.request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read)? };
        Ok(read as usize)
    }
}

/// A few lines of text, or None where there is no such file.
pub fn text(address: &str) -> Result<Option<String>> {
    Ok(whole(address, 4096)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

/// A file of unknown size, or its beginning if there is more than `most` of it.
pub fn whole(address: &str, most: usize) -> Result<Option<Vec<u8>>> {
    let answer = ask(address, 0)?;
    match answer.status {
        200 => {}
        404 => return Ok(None),
        status => return Err(Error::other(format!("the answer was {status}"))),
    }
    let (mut all, mut part) = (Vec::new(), vec![0; 1 << 14]);
    while all.len() < most {
        match answer.read(&mut part)? {
            0 => break,
            read => all.extend_from_slice(&part[..read.min(most - all.len())]),
        }
    }
    Ok(Some(all))
}

/// Goes on where an earlier try has stopped. `may_go_on` is asked all the time with how many bytes are there,
/// and stops everything by saying no; what has arrived stays.
pub fn file(address: &str, to: &Path, size: u64, may_go_on: &mut dyn FnMut(u64) -> bool) -> Result<()> {
    let mut file = OpenOptions::new().create(true).write(true).truncate(false).open(to)?;
    let mut there = file.seek(SeekFrom::End(0))?;
    if there > size {
        there = empty(&mut file)?;
    }
    if there == size {
        return Ok(());
    }
    let answer = ask(address, there)?;
    match answer.status {
        206 => {}
        // It starts from the beginning all the same.
        200 => there = empty(&mut file)?,
        status => return Err(Error::other(format!("the answer was {status}"))),
    }
    let (begin, first) = (Instant::now(), there);
    let mut part = vec![0; 1 << 16];
    while there < size {
        if !may_go_on(there) {
            return Err(Error::other("stopped"));
        }
        match answer.read(&mut part)? {
            0 => return Err(Error::other("the connection ended")),
            read => {
                file.write_all(&part[..read])?;
                there += read as u64;
            }
        }
        let due = Duration::from_secs_f64((there - first) as f64 / PACE as f64);
        std::thread::sleep(due.saturating_sub(begin.elapsed()));
    }
    Ok(())
}

fn empty(file: &mut File) -> Result<u64> {
    file.set_len(0)?;
    file.rewind()?;
    Ok(0)
}
