//! The line on which a Linux desktop and its services talk (D-Bus).

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::{Duration, Instant};
use windows::core::Result;

const PATIENCE: Duration = Duration::from_secs(10);
/// Lists in lists, deeper than anybody sensible goes.
const DEEPEST: usize = 24;
const BUS: &str = "org.freedesktop.DBus";

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Byte(u8),
    Flag(bool),
    Short(i16),
    Word(u16),
    Int(i32),
    Number(u32),
    Long(i64),
    Huge(u64),
    Real(f64),
    Text(String),
    Path(String),
    Kind(String),
    File(u32),
    /// What its items are, and the items.
    List(String, Vec<Value>),
    Group(Vec<Value>),
    Pair(Box<(Value, Value)>),
    Any(Box<Value>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Call,
    Answer,
    Refusal,
    Signal,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub sort: Sort,
    pub number: u32,
    /// The message that this one answers.
    pub answers: u32,
    pub from: String,
    pub path: String,
    pub interface: String,
    pub name: String,
    pub values: Vec<Value>,
}

pub struct Bus {
    stream: UnixStream,
    read: Vec<u8>,
    early: VecDeque<Message>,
    count: u32,
    /// What the bus calls this program.
    pub name: String,
    /// Services may ask the user for a password before they do what this program wants.
    pub may_ask: bool,
    /// An open file that goes along with the next message.
    file: Option<OwnedFd>,
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

impl From<bool> for Value {
    fn from(on: bool) -> Self {
        Self::Flag(on)
    }
}

impl From<u32> for Value {
    fn from(number: u32) -> Self {
        Self::Number(number)
    }
}

impl From<i32> for Value {
    fn from(number: i32) -> Self {
        Self::Int(number)
    }
}

impl From<f64> for Value {
    fn from(number: f64) -> Self {
        Self::Real(number)
    }
}

impl Value {
    pub fn any(value: impl Into<Value>) -> Self {
        Self::Any(Box::new(value.into()))
    }

    pub fn bytes(bytes: &[u8]) -> Self {
        Self::List("y".into(), bytes.iter().map(|byte| Self::Byte(*byte)).collect())
    }

    pub fn texts<'a>(all: impl IntoIterator<Item = &'a str>) -> Self {
        Self::List("s".into(), all.into_iter().map(Self::from).collect())
    }

    /// Named values, as most services take them.
    pub fn options<'a>(all: impl IntoIterator<Item = (&'a str, Value)>) -> Self {
        Self::List("{sv}".into(), all.into_iter().map(|(name, value)| Self::Pair(Box::new((name.into(), Self::any(value))))).collect())
    }

    /// Looks through the wrapping that says what something is.
    pub fn inner(&self) -> &Self {
        if let Self::Any(inner) = self { inner.inner() } else { self }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self.inner() {
            Self::Text(text) | Self::Path(text) | Self::Kind(text) => Some(text),
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        self.as_text().unwrap_or_default().into()
    }

    pub fn as_int(&self) -> Option<i64> {
        Some(match self.inner() {
            Self::Byte(number) => *number as i64,
            Self::Short(number) => *number as i64,
            Self::Word(number) => *number as i64,
            Self::Int(number) => *number as i64,
            Self::Number(number) | Self::File(number) => *number as i64,
            Self::Long(number) => *number,
            Self::Huge(number) => i64::try_from(*number).ok()?,
            _ => return None,
        })
    }

    pub fn as_real(&self) -> Option<f64> {
        if let Self::Real(number) = self.inner() { Some(*number) } else { self.as_int().map(|number| number as f64) }
    }

    pub fn is_on(&self) -> bool {
        matches!(self.inner(), Self::Flag(true))
    }

    pub fn items(&self) -> &[Value] {
        match self.inner() {
            Self::List(_, items) | Self::Group(items) => items,
            _ => &[],
        }
    }

    /// The names and values of a list that has them.
    pub fn pairs(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.items().iter().filter_map(|item| if let Self::Pair(pair) = item { Some((&pair.0, pair.1.inner())) } else { None })
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.pairs().find(|(own, _)| own.as_text() == Some(name)).map(|(_, value)| value)
    }

    pub fn as_bytes(&self) -> Option<Vec<u8>> {
        let Self::List(of, items) = self.inner() else { return None };
        (of == "y").then(|| items.iter().filter_map(|item| if let Self::Byte(byte) = item { Some(*byte) } else { None }).collect())
    }

    pub fn kind(&self) -> String {
        match self {
            Self::Byte(_) => "y".into(),
            Self::Flag(_) => "b".into(),
            Self::Short(_) => "n".into(),
            Self::Word(_) => "q".into(),
            Self::Int(_) => "i".into(),
            Self::Number(_) => "u".into(),
            Self::Long(_) => "x".into(),
            Self::Huge(_) => "t".into(),
            Self::Real(_) => "d".into(),
            Self::Text(_) => "s".into(),
            Self::Path(_) => "o".into(),
            Self::Kind(_) => "g".into(),
            Self::File(_) => "h".into(),
            Self::List(of, _) => format!("a{of}"),
            Self::Group(items) => format!("({})", kinds(items)),
            Self::Pair(pair) => format!("{{{}{}}}", pair.0.kind(), pair.1.kind()),
            Self::Any(_) => "v".into(),
        }
    }

    fn write(&self, to: &mut Vec<u8>) {
        align(to, step(&self.kind()));
        match self {
            Self::Byte(byte) => to.push(*byte),
            Self::Flag(on) => to.extend((*on as u32).to_le_bytes()),
            Self::Short(number) => to.extend(number.to_le_bytes()),
            Self::Word(number) => to.extend(number.to_le_bytes()),
            Self::Int(number) => to.extend(number.to_le_bytes()),
            Self::Number(number) | Self::File(number) => to.extend(number.to_le_bytes()),
            Self::Long(number) => to.extend(number.to_le_bytes()),
            Self::Huge(number) => to.extend(number.to_le_bytes()),
            Self::Real(number) => to.extend(number.to_le_bytes()),
            Self::Text(text) | Self::Path(text) => {
                let text = text.replace('\0', "");
                to.extend((text.len() as u32).to_le_bytes());
                to.extend(text.bytes().chain([0]));
            }
            Self::Kind(text) => {
                to.push(text.len() as u8);
                to.extend(text.bytes().chain([0]));
            }
            Self::List(of, items) => {
                let at = to.len();
                to.extend([0; 4]);
                align(to, step(of));
                let start = to.len();
                debug_assert!(items.iter().all(|item| item.kind() == *of), "{of} {items:?}");
                items.iter().for_each(|item| item.write(to));
                let long = (to.len() - start) as u32;
                to[at..at + 4].copy_from_slice(&long.to_le_bytes());
            }
            Self::Group(items) => items.iter().for_each(|item| item.write(to)),
            Self::Pair(pair) => {
                pair.0.write(to);
                pair.1.write(to);
            }
            Self::Any(inner) => {
                Self::Kind(inner.kind()).write(to);
                inner.write(to);
            }
        }
    }
}

fn kinds(all: &[Value]) -> String {
    all.iter().map(Value::kind).collect()
}

fn align(to: &mut Vec<u8>, step: usize) {
    to.resize(to.len().next_multiple_of(step), 0);
}

/// At multiples of how many bytes something of this kind starts.
fn step(kind: &str) -> usize {
    match kind.as_bytes().first() {
        Some(b'y' | b'g' | b'v') | None => 1,
        Some(b'n' | b'q') => 2,
        Some(b'x' | b't' | b'd' | b'(' | b'{') => 8,
        Some(_) => 4,
    }
}

/// How long the first complete kind is.
fn first(kinds: &str) -> Option<usize> {
    let bytes = kinds.as_bytes();
    match bytes.first()? {
        b'a' => Some(1 + first(&kinds[1..])?),
        b'(' | b'{' => {
            let mut depth = 0;
            bytes.iter().position(|byte| {
                depth += matches!(byte, b'(' | b'{') as i32 - matches!(byte, b')' | b'}') as i32;
                depth == 0
            }).map(|end| end + 1)
        }
        _ => Some(1),
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.at = self.at.next_multiple_of(N);
        let part = self.bytes.get(self.at..self.at + N)?.try_into().ok()?;
        self.at += N;
        Some(part)
    }

    fn text(&mut self, long: usize) -> Option<String> {
        let text = String::from_utf8_lossy(self.bytes.get(self.at..self.at.checked_add(long)?)?).into_owned();
        self.at += long + 1;
        Some(text)
    }

    fn all(&mut self, kinds: &str, depth: usize) -> Option<Vec<Value>> {
        let (mut rest, mut all) = (kinds, Vec::new());
        while !rest.is_empty() {
            let (one, more) = rest.split_at_checked(first(rest)?)?;
            all.push(self.value(one, depth)?);
            rest = more;
        }
        Some(all)
    }

    fn value(&mut self, kind: &str, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        Some(match kind.as_bytes().first()? {
            b'y' => Value::Byte(self.take::<1>()?[0]),
            b'b' => Value::Flag(u32::from_le_bytes(self.take()?) != 0),
            b'n' => Value::Short(i16::from_le_bytes(self.take()?)),
            b'q' => Value::Word(u16::from_le_bytes(self.take()?)),
            b'i' => Value::Int(i32::from_le_bytes(self.take()?)),
            b'u' => Value::Number(u32::from_le_bytes(self.take()?)),
            b'h' => Value::File(u32::from_le_bytes(self.take()?)),
            b'x' => Value::Long(i64::from_le_bytes(self.take()?)),
            b't' => Value::Huge(u64::from_le_bytes(self.take()?)),
            b'd' => Value::Real(f64::from_le_bytes(self.take()?)),
            b's' | b'o' => {
                let long = u32::from_le_bytes(self.take()?) as usize;
                let text = self.text(long)?;
                if kind == "s" { Value::Text(text) } else { Value::Path(text) }
            }
            b'g' => {
                let long = self.take::<1>()?[0] as usize;
                Value::Kind(self.text(long)?)
            }
            b'a' => {
                let of = kind.get(1..)?;
                let long = u32::from_le_bytes(self.take()?) as usize;
                self.at = self.at.next_multiple_of(step(of));
                let end = self.at.checked_add(long).filter(|end| *end <= self.bytes.len())?;
                let mut items = Vec::new();
                while self.at < end {
                    items.push(self.value(of, depth + 1)?);
                }
                Value::List(of.into(), items)
            }
            b'(' => {
                self.at = self.at.next_multiple_of(8);
                Value::Group(self.all(kind.get(1..kind.len() - 1)?, depth + 1)?)
            }
            b'{' => {
                self.at = self.at.next_multiple_of(8);
                let mut two = self.all(kind.get(1..kind.len() - 1)?, depth + 1)?.into_iter();
                Value::Pair(Box::new((two.next()?, two.next()?)))
            }
            b'v' => {
                let long = self.take::<1>()?[0] as usize;
                let kind = self.text(long)?;
                let whole = first(&kind) == Some(kind.len());
                Value::Any(Box::new(self.value(Some(&*kind).filter(|_| whole)?, depth + 1)?))
            }
            _ => return None,
        })
    }
}

/// Where a bus can be reached, as "unix:path=/run/user/1000/bus,guid=...".
fn reach(address: &str) -> Option<UnixStream> {
    address.split(';').find_map(|one| {
        let parts = one.strip_prefix("unix:")?;
        parts.split(',').find_map(|part| match part.split_once('=')? {
            ("path", path) => UnixStream::connect(path).ok(),
            ("abstract", name) => UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).ok()?).ok(),
            _ => None,
        })
    })
}

impl Bus {
    /// The bus of the person who is signed in.
    pub fn session() -> Result<Self> {
        let usual = std::env::var("XDG_RUNTIME_DIR").map(|folder| format!("unix:path={folder}/bus"));
        Self::connect([std::env::var("DBUS_SESSION_BUS_ADDRESS").ok(), usual.ok()])
    }

    /// The bus of the services that run for everybody.
    pub fn system() -> Result<Self> {
        Self::connect([std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok(), Some("unix:path=/run/dbus/system_bus_socket;unix:path=/var/run/dbus/system_bus_socket".into())])
    }

    fn connect(addresses: [Option<String>; 2]) -> Result<Self> {
        let stream = addresses.into_iter().flatten().find_map(|address| reach(&address)).ok_or("the bus of the desktop cannot be reached")?;
        let mut bus = Self { stream, read: Vec::new(), early: VecDeque::new(), count: 0, name: String::new(), may_ask: false, file: None };
        bus.enter().map_err(|_| "the bus of the desktop does not let this program in")?;
        bus.name = bus.ask(BUS, "/org/freedesktop/DBus", BUS, "Hello", &[])?.first().map(Value::text).unwrap_or_default();
        Ok(bus)
    }

    fn enter(&mut self) -> std::io::Result<()> {
        let person: String = rustix::process::getuid().as_raw().to_string().bytes().map(|digit| format!("{digit:02x}")).collect();
        self.stream.set_read_timeout(Some(PATIENCE))?;
        self.stream.write_all(format!("\0AUTH EXTERNAL {person}\r\n").as_bytes())?;
        if !self.line()?.starts_with(b"OK ") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        // A bus that cannot carry files says so, and goes on without.
        self.stream.write_all(b"NEGOTIATE_UNIX_FD\r\n")?;
        self.line()?;
        self.stream.write_all(b"BEGIN\r\n")
    }

    fn line(&mut self) -> std::io::Result<Vec<u8>> {
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut byte = [0];
            self.stream.read_exact(&mut byte)?;
            line.push(byte[0]);
        }
        Ok(line)
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }

    /// Calls something and waits for its answer.
    pub fn ask(&mut self, to: &str, path: &str, interface: &str, name: &str, with: &[Value]) -> Result<Vec<Value>> {
        self.ask_for(PATIENCE, to, path, interface, name, with)
    }

    /// The same for what takes its time, such as a question to the user.
    pub fn ask_for(&mut self, patience: Duration, to: &str, path: &str, interface: &str, name: &str, with: &[Value]) -> Result<Vec<Value>> {
        let own = self.send(Sort::Call, [(1, Value::Path(path.into())), (2, interface.into()), (3, name.into()), (6, to.into())], with)?;
        let end = Instant::now() + patience;
        while let Some(message) = self.receive(end.saturating_duration_since(Instant::now()))? {
            match message {
                Message { sort: Sort::Answer, answers, values, .. } if answers == own => return Ok(values),
                Message { sort: Sort::Refusal, answers, values, name, .. } if answers == own => {
                    return Err(values.first().and_then(Value::as_text).unwrap_or(&name).into());
                }
                Message { sort: Sort::Answer | Sort::Refusal, .. } => {}
                other => self.early.push_back(other),
            }
        }
        Err("there was no answer".into())
    }

    /// Calls something and gives it an open file, which is `Value::File(0)` among the values.
    pub fn ask_with(&mut self, file: OwnedFd, to: &str, path: &str, interface: &str, name: &str, with: &[Value]) -> Result<Vec<Value>> {
        self.file = Some(file);
        self.ask(to, path, interface, name, with)
    }

    /// Calls something without caring for its answer.
    pub fn tell(&mut self, to: &str, path: &str, interface: &str, name: &str, with: &[Value]) -> Result<()> {
        self.send(Sort::Call, [(1, Value::Path(path.into())), (2, interface.into()), (3, name.into()), (6, to.into())], with).map(|_| ())
    }

    pub fn get(&mut self, to: &str, path: &str, interface: &str, property: &str) -> Result<Value> {
        let mut values = self.ask(to, path, "org.freedesktop.DBus.Properties", "Get", &[interface.into(), property.into()])?;
        Ok(values.pop().ok_or("there was no value")?.inner().clone())
    }

    pub fn get_all(&mut self, to: &str, path: &str, interface: &str) -> Result<Value> {
        let mut values = self.ask(to, path, "org.freedesktop.DBus.Properties", "GetAll", &[interface.into()])?;
        Ok(values.pop().ok_or("there was no value")?)
    }

    pub fn set(&mut self, to: &str, path: &str, interface: &str, property: &str, value: Value) -> Result<()> {
        self.ask(to, path, "org.freedesktop.DBus.Properties", "Set", &[interface.into(), property.into(), Value::any(value)]).map(|_| ())
    }

    /// Has signals sent here, as "type='signal',member='...'".
    pub fn watch(&mut self, rule: &str) -> Result<()> {
        self.ask(BUS, "/org/freedesktop/DBus", BUS, "AddMatch", &[rule.into()]).map(|_| ())
    }

    /// Takes a name under which others find this program. False if somebody else has it.
    pub fn own(&mut self, name: &str) -> Result<bool> {
        const DO_NOT_QUEUE: u32 = 4;
        let answer = self.ask(BUS, "/org/freedesktop/DBus", BUS, "RequestName", &[name.into(), DO_NOT_QUEUE.into()])?;
        Ok(matches!(answer.first().and_then(Value::as_int), Some(1 | 4)))
    }

    /// Whether somebody goes by this name now.
    pub fn has(&mut self, name: &str) -> bool {
        self.ask(BUS, "/org/freedesktop/DBus", BUS, "NameHasOwner", &[name.into()]).is_ok_and(|answer| answer.first().is_some_and(Value::is_on))
    }

    pub fn answer(&mut self, call: &Message, with: &[Value]) -> Result<()> {
        self.send(Sort::Answer, [(5, call.number.into()), (6, (&*call.from).into())], with).map(|_| ())
    }

    pub fn refuse(&mut self, call: &Message, why: &str) -> Result<()> {
        self.send(Sort::Refusal, [(4, "org.freedesktop.DBus.Error.Failed".into()), (5, call.number.into()), (6, (&*call.from).into())], &[why.into()]).map(|_| ())
    }

    pub fn signal(&mut self, path: &str, interface: &str, name: &str, with: &[Value]) -> Result<()> {
        self.send(Sort::Signal, [(1, Value::Path(path.into())), (2, interface.into()), (3, name.into())], with).map(|_| ())
    }

    fn send<const N: usize>(&mut self, sort: Sort, about: [(u8, Value); N], with: &[Value]) -> Result<u32> {
        const SHORTEST: u8 = 1;
        const ALLOW_QUESTIONS: u8 = 4;
        self.count += 1;
        let mut body = Vec::new();
        with.iter().for_each(|value| value.write(&mut body));
        let mut fields: Vec<Value> = about.into_iter().map(|(code, value)| Value::Group(vec![Value::Byte(code), Value::any(value)])).collect();
        if !with.is_empty() {
            fields.push(Value::Group(vec![Value::Byte(8), Value::any(Value::Kind(kinds(with)))]));
        }
        let file = self.file.take();
        if file.is_some() {
            fields.push(Value::Group(vec![Value::Byte(9), Value::any(1u32)]));
        }
        let sort = [Sort::Call, Sort::Answer, Sort::Refusal, Sort::Signal].iter().position(|one| *one == sort).map_or(0, |at| at as u8 + 1);
        let mut whole = vec![b'l', sort, if self.may_ask { ALLOW_QUESTIONS } else { 0 }, SHORTEST];
        whole.extend((body.len() as u32).to_le_bytes());
        whole.extend(self.count.to_le_bytes());
        Value::List("(yv)".into(), fields).write(&mut whole);
        align(&mut whole, 8);
        whole.extend(body);
        let sent = match &file {
            Some(file) => self.hand_over(&whole, file.as_fd()),
            None => self.stream.write_all(&whole),
        };
        sent.map_err(|_| "the bus of the desktop is gone")?;
        Ok(self.count)
    }

    fn hand_over(&mut self, whole: &[u8], file: BorrowedFd) -> std::io::Result<()> {
        use rustix::net::{sendmsg, SendAncillaryBuffer, SendAncillaryMessage, SendFlags};
        let mut room = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let (mut along, files) = (SendAncillaryBuffer::new(&mut room), [file]);
        along.push(SendAncillaryMessage::ScmRights(&files));
        let sent = sendmsg(&self.stream, &[std::io::IoSlice::new(whole)], &mut along, SendFlags::NOSIGNAL)?;
        self.stream.write_all(&whole[sent..])
    }

    /// The next call or signal, or nothing as soon as there is something to read on this line.
    pub fn next_or(&mut self, line: BorrowedFd) -> Result<Option<Message>> {
        use rustix::event::{poll, PollFd, PollFlags};
        loop {
            if let Some(message) = self.next(Duration::ZERO)? {
                return Ok(Some(message));
            }
            let mut both = [PollFd::from_borrowed_fd(self.fd(), PollFlags::IN), PollFd::from_borrowed_fd(line, PollFlags::IN)];
            let _ = poll(&mut both, None);
            if !both[1].revents().is_empty() {
                return Ok(None);
            }
        }
    }

    /// The next call or signal, if one comes soon enough.
    pub fn next(&mut self, patience: Duration) -> Result<Option<Message>> {
        match self.early.pop_front() {
            Some(message) => Ok(Some(message)),
            None => self.receive(patience),
        }
    }

    fn receive(&mut self, patience: Duration) -> Result<Option<Message>> {
        const MOST: usize = 1 << 27;
        let end = Instant::now() + patience;
        loop {
            while let Some(long) = length(&self.read) {
                if long > MOST {
                    return Err("the bus of the desktop talks nonsense".into());
                }
                if self.read.len() < long {
                    break;
                }
                let message = understand(&self.read[..long]);
                self.read.drain(..long);
                if message.is_some() {
                    return Ok(message);
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            let _ = self.stream.set_nonblocking(left.is_zero());
            if !left.is_zero() {
                let _ = self.stream.set_read_timeout(Some(left.max(Duration::from_millis(1))));
            }
            let mut more = [0; 1 << 14];
            let read = self.stream.read(&mut more);
            let _ = self.stream.set_nonblocking(false);
            match read {
                Ok(0) => return Err("the bus of the desktop is gone".into()),
                Ok(count) => self.read.extend(&more[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if left.is_zero() || Instant::now() >= end {
                        return Ok(None);
                    }
                }
                Err(_) => return Err("the bus of the desktop is gone".into()),
            }
        }
    }
}

/// How long the message is that starts here, as soon as that can be told.
fn length(bytes: &[u8]) -> Option<usize> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    Some((16 + number(12)?).next_multiple_of(8) + number(4)?)
}

fn understand(bytes: &[u8]) -> Option<Message> {
    let sort = [Sort::Call, Sort::Answer, Sort::Refusal, Sort::Signal].into_iter().nth((*bytes.get(1)? as usize).checked_sub(1)?)?;
    let mut head = Reader { bytes, at: 4 };
    let body = u32::from_le_bytes(head.take()?) as usize;
    let number = u32::from_le_bytes(head.take()?);
    let fields = head.value("a(yv)", 0)?;
    let field = |code: u8| fields.items().iter().find(|field| field.items().first() == Some(&Value::Byte(code))).and_then(|field| field.items().get(1));
    let text = |code: u8| field(code).map(Value::text).unwrap_or_default();
    let rest = bytes.get(bytes.len().checked_sub(body)?..)?;
    Some(Message {
        sort,
        number,
        answers: field(5).and_then(Value::as_int).unwrap_or(0) as u32,
        from: text(7),
        path: text(1),
        interface: text(2),
        name: if sort == Sort::Refusal { text(4) } else { text(3) },
        values: Reader { bytes: rest, at: 0 }.all(&text(8), 0)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Value> {
        vec![
            Value::Byte(7), Value::from(true), Value::Short(-3), Value::Word(65_000), Value::from(-5), Value::from(9), Value::Long(-1 << 40), Value::Huge(1 << 60), Value::from(0.25),
            Value::from("K\u{FC}che"), Value::Path("/a/b".into()), Value::Kind("a{sv}".into()), Value::texts(["a", "bc"]), Value::List("t".into(), Vec::new()), Value::bytes(b"xyz"),
            Value::options([("one", Value::from(1)), ("two", Value::Group(vec![Value::from("x"), Value::List("(us)".into(), vec![Value::Group(vec![Value::from(0u32), Value::from("*.txt")])])]))]),
        ]
    }

    #[test]
    fn what_is_written_is_read_again() {
        let (all, mut bytes) = (all(), Vec::new());
        all.iter().for_each(|value| value.write(&mut bytes));
        assert_eq!(Reader { bytes: &bytes, at: 0 }.all(&kinds(&all), 0), Some(all.clone()));
        for cut in 0..bytes.len() {
            assert_eq!(Reader { bytes: &bytes[..cut], at: 0 }.all(&kinds(&all), 0), None, "{cut}");
        }
    }

    #[test]
    fn kinds_are_split() {
        assert_eq!(first("a{s(iv)}as"), Some(8));
        assert_eq!(first("aai"), Some(3));
        assert_eq!((first("a"), first("(s"), first("")), (None, None, None));
    }

    #[test]
    fn values_are_found_by_name() {
        let options = Value::options([("name", Value::from("x")), ("loud", Value::from(0.5)), ("bytes", Value::bytes(b"ab"))]);
        assert_eq!(options.get("name").and_then(Value::as_text), Some("x"));
        assert_eq!(options.get("loud").and_then(Value::as_real), Some(0.5));
        assert_eq!(options.get("bytes").and_then(Value::as_bytes), Some(b"ab".to_vec()));
        assert!(options.get("more").is_none());
    }

    /// Needs the bus of a desktop.
    #[test]
    #[ignore]
    fn the_bus_answers() {
        let mut bus = Bus::session().unwrap();
        assert!(bus.name.starts_with(':'));
        let names = bus.ask(BUS, "/org/freedesktop/DBus", BUS, "ListNames", &[]).unwrap();
        assert!(names[0].items().iter().any(|name| name.as_text() == Some(BUS)));
        assert!(bus.ask(BUS, "/", "no.such", "Thing", &[]).is_err());
        assert!(bus.own("org.ksuite.Test").unwrap() && bus.has("org.ksuite.Test"));
        bus.watch("type='signal',interface='org.ksuite.Test'").unwrap();
        bus.signal("/org/ksuite/Test", "org.ksuite.Test", "Rang", &all()).unwrap();
        let heard = std::iter::from_fn(|| bus.next(Duration::from_secs(1)).unwrap()).find(|message| message.name == "Rang").unwrap();
        assert_eq!(heard.values, all());
        assert!(Bus::system().unwrap().has("org.freedesktop.login1"));
    }
}
