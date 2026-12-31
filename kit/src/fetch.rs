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

/// Windows has no text for these where people usually ask for one.
fn plain<T>(result: windows::core::Result<T>) -> Result<T> {
    result.map_err(|error| match error.code().0 as u32 {
        code @ 0x8007_2EE0..=0x8007_2FFF => Error::other(match code & 0xFFFF {
            ERROR_WINHTTP_NAME_NOT_RESOLVED => "There is no connection to the internet right now".into(),
            ERROR_WINHTTP_TIMEOUT | ERROR_WINHTTP_CANNOT_CONNECT => "It cannot be reached right now".into(),
            ERROR_WINHTTP_CONNECTION_ERROR | ERROR_WINHTTP_INVALID_SERVER_RESPONSE => "The connection ended".into(),
            ERROR_WINHTTP_SECURE_FAILURE => "The connection was not safe, so it was not used".into(),
            other => format!("The connection failed ({other})"),
        }),
        _ => error.into(),
    })
}

/// A question that is ready to be sent.
struct Line {
    request: Handle,
    /// Closed after the request, which needs them.
    _rest: [Handle; 2],
}

fn line(address: &str, verb: PCWSTR) -> Result<Line> {
    open_line(address, verb, cfg!(feature = "rehearse"))
}

fn open_line(address: &str, verb: PCWSTR, may_be_plain: bool) -> Result<Line> {
    let is_plain = may_be_plain && address.starts_with("http://");
    let rest = address.strip_prefix(if is_plain { "http://" } else { "https://" }).ok_or(Error::other("no address"))?;
    let (host, path) = rest.split_at(rest.find('/').ok_or(Error::other("no address"))?);
    let usual = if is_plain { 80 } else { 443 };
    let (host, port) = host.split_once(':').map_or((host, usual), |(host, port)| (host, port.parse().unwrap_or(usual)));
    unsafe {
        let session = handle(WinHttpOpen(w!("K Suite"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 30_000)?;
        let server = handle(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
        let kind = if is_plain { WINHTTP_OPEN_REQUEST_FLAGS(0) } else { WINHTTP_FLAG_SECURE };
        let request = handle(WinHttpOpenRequest(server.0, verb, &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), kind))?;
        Ok(Line { request, _rest: [server, session] })
    }
}

struct Answer {
    status: u32,
    line: Line,
}

/// Asks for a file from byte `from` on. It says nothing about who asks.
fn ask(address: &str, from: u64) -> Result<Answer> {
    let line = line(address, w!("GET"))?;
    let rest: Vec<u16> = format!("Range: bytes={from}-").encode_utf16().collect();
    unsafe { plain(WinHttpSendRequest(line.request.0, (from > 0).then_some(&rest[..]), None, 0, 0, 0))? };
    line.answer()
}

impl Line {
    fn answer(self) -> Result<Answer> {
        let (mut status, mut size) = (0u32, 4);
        unsafe {
            plain(WinHttpReceiveResponse(self.request.0, std::ptr::null_mut()))?;
            WinHttpQueryHeaders(self.request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, std::ptr::null_mut())?;
        }
        Ok(Answer { status, line: self })
    }
}

impl Answer {
    fn size(&self) -> Option<u64> {
        let (mut size, mut long) = (0u64, 8);
        let how = WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64;
        unsafe { WinHttpQueryHeaders(self.line.request.0, how, PCWSTR::null(), Some((&raw mut size).cast()), &mut long, std::ptr::null_mut()) }.ok()?;
        Some(size)
    }

    fn read(&self, part: &mut [u8]) -> Result<usize> {
        let mut read = 0;
        unsafe { plain(WinHttpReadData(self.line.request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read))? };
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

/// Hands on a file of any size as it comes. `on` hears each part and how large all of it will be, if that is known,
/// and says whether to go on. The line may be a plain one, so whoever asks has to know what the file must be.
pub fn stream(address: &str, on: &mut dyn FnMut(&[u8], Option<u64>) -> Result<bool>) -> Result<()> {
    let line = open_line(address, w!("GET"), true)?;
    unsafe { plain(WinHttpSendRequest(line.request.0, None, None, 0, 0, 0))? };
    let answer = line.answer()?;
    match answer.status {
        200 => {}
        404 | 410 => return Err(Error::other("It is no longer where the list says")),
        status => return Err(Error::other(format!("The website answered with {status}"))),
    }
    let size = answer.size();
    let (mut there, mut part) = (0, vec![0; 1 << 17]);
    while let read @ 1.. = answer.read(&mut part)? {
        there += read as u64;
        if !on(&part[..read], size)? {
            return Ok(());
        }
    }
    if size.is_some_and(|size| there < size) { Err(Error::other("The connection ended")) } else { Ok(()) }
}

/// Takes in what comes and forgets it, to fill the line. `on` hears how much came and says whether to go on.
pub fn drink(address: &str, on: &dyn Fn(usize) -> bool) -> Result<()> {
    let answer = ask(address, 0)?;
    if answer.status != 200 {
        return Err(Error::other(format!("the answer was {}", answer.status)));
    }
    let mut part = vec![0; 1 << 16];
    while let read @ 1.. = answer.read(&mut part)? {
        if !on(read) {
            break;
        }
    }
    Ok(())
}

/// Sends `size` empty bytes, to fill the line in the other direction.
pub fn pour(address: &str, size: u32, on: &dyn Fn(usize) -> bool) -> Result<()> {
    let line = line(address, w!("POST"))?;
    let part = vec![0u8; 1 << 16];
    let mut left = size;
    unsafe { plain(WinHttpSendRequest(line.request.0, None, None, 0, size, 0))? };
    while left > 0 {
        let mut written = 0;
        unsafe { plain(WinHttpWriteData(line.request.0, Some(part.as_ptr().cast()), left.min(part.len() as u32), &mut written))? };
        left -= written;
        if !on(written as usize) {
            return Ok(());
        }
    }
    match line.answer()?.status {
        200 => Ok(()),
        status => Err(Error::other(format!("the answer was {status}"))),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_have_words() {
        let nobody = stream("http://127.0.0.1:1/file", &mut |_, _| Ok(true));
        assert_eq!(nobody.unwrap_err().to_string(), "It cannot be reached right now");
    }
}
