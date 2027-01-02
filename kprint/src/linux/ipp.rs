//! Speaks with CUPS, which has the printers on Linux, in the language that printers speak themselves.
//! https://www.rfc-editor.org/rfc/rfc8010

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Number(i32),
    Yes(bool),
    Word(String),
    Other,
}

impl Value {
    pub fn word(&self) -> &str {
        if let Self::Word(word) = self { word } else { "" }
    }
}

/// What kind of word something is.
#[derive(Clone, Copy)]
pub enum Sort {
    Number = 0x21,
    Name = 0x42,
    Keyword = 0x44,
    Address = 0x45,
    Letters = 0x47,
    Language = 0x48,
    Format = 0x49,
}

pub type Wish<'a> = (Sort, &'a str, Vec<Value>);

pub fn word(sort: Sort, name: &str, value: impl Into<String>) -> Wish<'_> {
    (sort, name, vec![Value::Word(value.into())])
}

/// The names of something, and all that is said about it under each.
pub type About = Vec<(String, Vec<Value>)>;

pub fn of<'a>(about: &'a About, name: &str) -> &'a [Value] {
    about.iter().find(|(own, _)| own == name).map_or(&[], |(_, values)| values)
}

const OPERATION: u8 = 1;
const JOB: u8 = 2;
const END: u8 = 3;
pub const PRINTER: u8 = 4;

/// Sends a request and a document with it. Returns the groups of the answer, such as one for each printer.
pub fn ask(what: u16, path: &str, about: &[Wish], job: &[Wish], document: &[u8]) -> Result<Vec<(u8, About)>, String> {
    let user = user();
    let mut request = vec![2, 0];
    request.extend(what.to_be_bytes());
    request.extend([0, 0, 0, 1, OPERATION]);
    let first = [word(Sort::Letters, "attributes-charset", "utf-8"), word(Sort::Language, "attributes-natural-language", "en")];
    let who = [word(Sort::Name, "requesting-user-name", &user)];
    first.iter().chain(about).chain(&who).for_each(|wish| put(&mut request, wish));
    if !job.is_empty() {
        request.push(JOB);
        job.iter().for_each(|wish| put(&mut request, wish));
    }
    request.push(END);
    request.extend(document);
    // Whoever has to say who they are is known by the line that they come through.
    let (mut status, mut body) = send(path, &request, "")?;
    if status == 401 {
        (status, body) = send(path, &request, &format!("Authorization: PeerCred {user}\r\n"))?;
    }
    if status != 200 {
        return Err(if status == 401 { "This printer asks for a password".into() } else { format!("The print service answered with {status}") });
    }
    let (status, groups) = read(&body).ok_or("The print service gave no clear answer")?;
    if status < 0x100 {
        return Ok(groups);
    }
    let told = groups.iter().find_map(|(_, about)| of(about, "status-message").first());
    Err(told.map(|told| told.word().to_string()).filter(|told| !told.is_empty()).unwrap_or_else(|| format!("The printer said no ({status:#x})")))
}

fn user() -> String {
    std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_else(|_| "anonymous".into())
}

fn put(to: &mut Vec<u8>, (sort, name, values): &Wish) {
    for (i, value) in values.iter().enumerate() {
        let name = if i == 0 { name.as_bytes() } else { b"" };
        let bytes = match value {
            Value::Number(number) => number.to_be_bytes().to_vec(),
            Value::Yes(yes) => vec![*yes as u8],
            Value::Word(word) => word.as_bytes()[..word.floor_char_boundary(255)].to_vec(),
            Value::Other => continue,
        };
        to.push(*sort as u8);
        to.extend((name.len() as u16).to_be_bytes());
        to.extend(name);
        to.extend((bytes.len() as u16).to_be_bytes());
        to.extend(bytes);
    }
}

fn read(bytes: &[u8]) -> Option<(u16, Vec<(u8, About)>)> {
    let two = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let status = two(2)?;
    let (mut at, mut groups) = (8, Vec::<(u8, About)>::new());
    loop {
        let tag = *bytes.get(at)?;
        at += 1;
        match tag {
            END => return Some((status, groups)),
            ..0x10 => groups.push((tag, Vec::new())),
            _ => {
                let long = two(at)? as usize;
                let name = String::from_utf8_lossy(bytes.get(at + 2..at + 2 + long)?).into_owned();
                at += 2 + long;
                let long = two(at)? as usize;
                let value = bytes.get(at + 2..at + 2 + long)?;
                at += 2 + long;
                let value = match tag {
                    0x21 | 0x23 => Value::Number(i32::from_be_bytes(value.try_into().ok()?)),
                    0x22 => Value::Yes(value.first() == Some(&1)),
                    0x41..0x4A => Value::Word(String::from_utf8_lossy(value).into_owned()),
                    _ => Value::Other,
                };
                let about = &mut groups.last_mut()?.1;
                match about.last_mut() {
                    Some((_, values)) if name.is_empty() => values.push(value),
                    _ => about.push((name, vec![value])),
                }
            }
        }
    }
}

trait Line: Read + Write {}
impl<T: Read + Write> Line for T {}

fn connect() -> Result<Box<dyn Line>, String> {
    const PATIENCE: Option<Duration> = Some(Duration::from_secs(60));
    let told = std::env::var("CUPS_SERVER").unwrap_or_default();
    let places = [&*told, "/run/cups/cups.sock", "/var/run/cups/cups.sock"];
    let near = places.iter().filter(|place| place.starts_with('/')).find_map(|place| UnixStream::connect(place).ok());
    if let Some(near) = near {
        let _ = (near.set_read_timeout(PATIENCE), near.set_write_timeout(PATIENCE));
        return Ok(Box::new(near));
    }
    let host = if told.is_empty() || told.starts_with('/') { "localhost" } else { &told };
    let far = if host.contains(':') { TcpStream::connect(host) } else { TcpStream::connect((host, 631)) }.map_err(|_| "The print service (CUPS) does not run")?;
    let _ = (far.set_read_timeout(PATIENCE), far.set_write_timeout(PATIENCE));
    Ok(Box::new(far))
}

fn send(path: &str, request: &[u8], more: &str) -> Result<(u16, Vec<u8>), String> {
    let mut line = connect()?;
    let head = format!("POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\n{more}Connection: close\r\n\r\n", request.len());
    // It may answer before it has heard everything, such as when it wants to know who asks.
    let _ = line.write_all(head.as_bytes()).and_then(|()| line.write_all(request));
    heard(&mut BufReader::new(line)).map_err(|error| format!("The print service does not answer: {error}"))
}

fn heard(line: &mut dyn BufRead) -> std::io::Result<(u16, Vec<u8>)> {
    let broken = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    loop {
        let (mut first, mut long, mut is_cut) = (String::new(), None, false);
        line.read_line(&mut first)?;
        let status: u16 = first.split(' ').nth(1).and_then(|status| status.trim().parse().ok()).ok_or_else(broken)?;
        loop {
            let mut header = String::new();
            if line.read_line(&mut header)? == 0 || header.trim().is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap_or_default();
            match &*name.to_ascii_lowercase() {
                "content-length" => long = value.trim().parse::<u64>().ok(),
                "transfer-encoding" => is_cut = value.contains("chunked"),
                _ => {}
            }
        }
        if status == 100 {
            continue;
        }
        let mut body = Vec::new();
        if !is_cut {
            line.take(long.unwrap_or(u64::MAX)).read_to_end(&mut body)?;
            return Ok((status, body));
        }
        loop {
            let mut size = String::new();
            line.read_line(&mut size)?;
            let size = u64::from_str_radix(size.trim().split(';').next().unwrap_or_default(), 16).map_err(|_| broken())?;
            if size == 0 {
                return Ok((status, body));
            }
            line.take(size).read_to_end(&mut body)?;
            line.read_line(&mut String::new())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_answers_have_the_same_form() {
        let mut bytes = vec![2, 0, 0, 1, 0, 0, 0, 1, OPERATION];
        put(&mut bytes, &word(Sort::Keyword, "media", "iso_a4_210x297mm"));
        bytes.push(PRINTER);
        put(&mut bytes, &(Sort::Keyword, "sides", vec![Value::Word("one-sided".into()), Value::Word("two-sided-long-edge".into())]));
        put(&mut bytes, &(Sort::Number, "copies", vec![Value::Number(3)]));
        bytes.push(END);
        let (status, groups) = read(&bytes).unwrap();
        assert_eq!((status, groups.len(), groups[1].0), (1, 2, PRINTER));
        assert_eq!(of(&groups[0].1, "media")[0].word(), "iso_a4_210x297mm");
        assert_eq!((of(&groups[1].1, "sides").len(), of(&groups[1].1, "copies")), (2, &[Value::Number(3)][..]));
        assert!(read(&bytes[..bytes.len() - 3]).is_none() && of(&groups[1].1, "nothing").is_empty());
    }

    #[test]
    fn answers_come_in_every_way() {
        let hear = |text: &str| heard(&mut text.as_bytes()).unwrap();
        assert_eq!(hear("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef"), (200, b"abc".to_vec()));
        assert_eq!(hear("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), (200, b"abcde".to_vec()));
        assert_eq!(hear("HTTP/1.0 401 Unauthorized\r\n\r\n").0, 401);
        assert!(heard(&mut "nothing".as_bytes()).is_err());
    }
}
