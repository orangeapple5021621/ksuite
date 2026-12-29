//! What the account sees: servers, channels, people and messages. Keeps only what is shown.

use std::collections::{HashMap, HashSet, VecDeque};

/// Discord's number for anything. It also says when the thing was made.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Id(pub u64);

impl Id {
    pub const NONE: Self = Self(0);

    /// Milliseconds since 1970.
    pub fn time(self) -> u64 {
        (self.0 >> 22) + 1_420_070_400_000
    }

    /// The number something would have that is made at `time`.
    pub fn at(time: u64) -> Self {
        Self(time.saturating_sub(1_420_070_400_000) << 22)
    }

    pub fn or(self, other: Self) -> Self {
        if self == Self::NONE { other } else { self }
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Person {
    pub name: String,
    /// The name nobody else has.
    pub handle: String,
    pub picture: String,
    pub is_bot: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Presence {
    Online,
    Idle,
    Busy,
    #[default]
    Offline,
}

/// How somebody is there, and what they are doing.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Mood {
    pub presence: Presence,
    pub doing: String,
}

/// What somebody tells about themselves.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Profile {
    pub about: String,
    pub color: Option<u32>,
    pub banner: String,
    /// Servers that this account is in as well.
    pub servers: Vec<Id>,
    pub friends: u32,
}

/// Servers that lie together at the edge.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Folder {
    pub id: u64,
    pub name: String,
    pub color: Option<u32>,
    pub servers: Vec<Id>,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Kind {
    #[default]
    Text,
    News,
    Thread,
    Voice,
    /// A heading with channels below it.
    Heading,
    /// One other person.
    Direct,
    /// A few people without a server.
    Crowd,
    /// Something this program can't show yet.
    Other,
}

pub mod right {
    pub const INVITE: u64 = 1;
    pub const KICK: u64 = 1 << 1;
    pub const BAN: u64 = 1 << 2;
    pub const ADMIN: u64 = 1 << 3;
    pub const SERVER: u64 = 1 << 5;
    pub const LOG: u64 = 1 << 7;
    pub const SEE: u64 = 1 << 10;
    pub const WRITE: u64 = 1 << 11;
    pub const TIDY: u64 = 1 << 13;
    pub const ATTACH: u64 = 1 << 15;
    pub const JOIN: u64 = 1 << 20;
    pub const ROLES: u64 = 1 << 28;
    pub const EMOJI: u64 = 1 << 30;
    pub const THREADS: u64 = 1 << 34;
    pub const PIN: u64 = 1 << 51;
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Role {
    pub name: String,
    pub color: Option<u32>,
    /// The higher, the more it has to say.
    pub place: i32,
    pub rights: u64,
    /// It belongs to a program or to Discord, and nobody can give it to somebody.
    pub is_fixed: bool,
}

/// A small picture that a server has for its own.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Letter {
    pub id: Id,
    pub name: String,
    pub moves: bool,
}

/// An exception a channel makes for a role or a person.
#[derive(Clone, Copy, Debug)]
pub struct Exception {
    pub of: Id,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Channel {
    pub id: Id,
    pub server: Id,
    pub kind: Kind,
    pub name: String,
    pub topic: String,
    pub picture: String,
    pub parent: Id,
    pub place: i32,
    /// The newest message in it.
    pub last: Id,
    pub people: Vec<Id>,
    pub exceptions: Vec<Exception>,
    /// How much sound a call in it carries, in bits per second, and how many people fit in.
    pub bits: u32,
    pub limit: u32,
}

/// How somebody is in a call.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Guest {
    /// Nothing for somebody who left.
    pub channel: Id,
    pub is_muted: bool,
    pub is_deaf: bool,
    /// They show their screen or themselves.
    pub is_seen: bool,
}

impl Channel {
    pub fn is_talk(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::News | Kind::Thread | Kind::Direct | Kind::Crowd)
    }
}

#[derive(Clone, Default, Debug)]
pub struct Server {
    pub id: Id,
    pub name: String,
    pub picture: String,
    pub owner: Id,
    pub channels: Vec<Channel>,
    pub roles: HashMap<Id, Role>,
    pub letters: Vec<Letter>,
    /// The roles this account has there.
    pub mine: Vec<Id>,
}

impl Server {
    /// What `me` may do in the whole server.
    pub fn power(&self, me: Id) -> u64 {
        let of = |role: &Id| self.roles.get(role).map_or(0, |role| role.rights);
        let base = self.mine.iter().fold(of(&self.id), |all, role| all | of(role));
        if self.owner == me || base & right::ADMIN != 0 { u64::MAX } else { base }
    }

    /// How high somebody with these roles stands.
    pub fn rank(&self, who: Id, roles: &[Id]) -> i32 {
        if who == self.owner { i32::MAX } else { roles.iter().filter_map(|role| self.roles.get(role)).map(|role| role.place).max().unwrap_or(0) }
    }

    /// The colour in which the name of somebody with these roles stands.
    pub fn colour(&self, roles: &[Id]) -> Option<u32> {
        roles.iter().filter_map(|role| self.roles.get(role)).filter(|role| role.color.is_some()).max_by_key(|role| role.place)?.color
    }

    /// What `me` may do in `channel`, by the roles there and the exceptions of the channel.
    /// A thread goes by the channel it hangs on.
    pub fn rights(&self, channel: &Channel, me: Id) -> u64 {
        let parent = self.channels.iter().find(|c| channel.kind == Kind::Thread && c.id == channel.parent);
        let channel = parent.unwrap_or(channel);
        let base = self.power(me);
        if base == u64::MAX {
            return base;
        }
        let apply = |rights: u64, whose: &dyn Fn(Id) -> bool| {
            let (allow, deny) = channel.exceptions.iter().filter(|e| whose(e.of)).fold((0, 0), |(allow, deny), e| (allow | e.allow, deny | e.deny));
            rights & !deny | allow
        };
        let rights = apply(base, &|of| of == self.id);
        let rights = apply(rights, &|of| self.mine.contains(&of));
        apply(rights, &|of| of == me)
    }

    /// The channels in the order they are listed, without what `me` can't see and headings with nothing below them.
    pub fn listed(&self, me: Id) -> Vec<&Channel> {
        let seen = |c: &&Channel| !matches!(c.kind, Kind::Heading | Kind::Thread | Kind::Other) && self.rights(c, me) & right::SEE != 0;
        let below = |heading: Id| {
            let is_known = |id: Id| self.channels.iter().any(|c| c.id == id);
            let mut channels: Vec<_> = self.channels.iter().filter(seen).filter(|c| if is_known(c.parent) { c.parent == heading } else { heading == Id::NONE }).collect();
            channels.sort_by_key(|c| (c.kind == Kind::Voice, c.place, c.id));
            let threads = |of: Id| self.channels.iter().filter(move |c| c.kind == Kind::Thread && c.parent == of);
            channels.into_iter().flat_map(|c| std::iter::once(c).chain(threads(c.id))).collect::<Vec<_>>()
        };
        let mut headings: Vec<_> = self.channels.iter().filter(|c| c.kind == Kind::Heading).collect();
        headings.sort_by_key(|c| (c.place, c.id));
        let mut list = below(Id::NONE);
        for heading in headings {
            let channels = below(heading.id);
            if !channels.is_empty() {
                list.push(heading);
                list.extend(channels);
            }
        }
        list
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Attached {
    pub name: String,
    pub address: String,
    /// Where Discord makes smaller pictures of it.
    pub small: String,
    pub size: u64,
    /// Nothing for what is no picture.
    pub w: u32,
    pub h: u32,
    pub is_film: bool,
}

/// What a page behind an address looks like, or what a bot has to say.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Card {
    pub from: String,
    pub title: String,
    pub text: String,
    pub address: String,
    pub color: u32,
    pub picture: Option<Attached>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Mark {
    /// The letter itself, or the name of a server's own.
    pub emoji: String,
    pub id: Id,
    pub count: u32,
    pub is_mine: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum State {
    #[default]
    There,
    Leaving,
    Stuck,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Message {
    pub id: Id,
    pub channel: Id,
    pub from: Id,
    pub name: String,
    pub picture: String,
    pub text: String,
    /// Said by Discord, not by a person: somebody came, a call began.
    pub is_note: bool,
    pub is_edited: bool,
    /// Who and what this answers.
    pub answers: Option<(String, String)>,
    pub files: Vec<Attached>,
    pub cards: Vec<Card>,
    pub marks: Vec<Mark>,
    /// Names for the people that the text calls by their number.
    pub called: Vec<(Id, String)>,
    pub calls_me: bool,
    pub state: State,
    /// Finds the message again when it comes back from Discord.
    pub token: u64,
}

/// A conversation as far as it is loaded.
#[derive(Default)]
pub struct Talk {
    pub messages: VecDeque<Message>,
    /// There is nothing older.
    pub is_whole: bool,
    pub typing: Vec<(Id, u64)>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Read {
    pub last: Id,
    pub calls: u32,
}

/// One line in the list of a server's people.
#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    /// Not told yet.
    Unknown,
    /// People with the same role, and how many they are.
    Group(String, u32),
    /// `name` is the one they have in this server only.
    One { who: Id, name: String, mood: Mood, color: Option<u32> },
}

/// Who is in the server that is open, as far as it was asked for.
#[derive(Default, Debug)]
pub struct Crowd {
    pub server: Id,
    pub lines: Vec<Line>,
}

/// A change in that list.
#[derive(Debug)]
pub enum Shift {
    /// These lines begin at this place.
    All(usize, Vec<Told>),
    In(usize, Told),
    New(usize, Told),
    Out(usize),
    Lost(usize, usize),
}

/// A line as Discord tells it: colours and names of roles are only known here.
#[derive(Debug)]
pub enum Told {
    Group(String, u32),
    One(Id, String, Mood, Vec<Id>),
}

#[derive(Default)]
pub struct World {
    pub me: Id,
    pub people: HashMap<Id, Person>,
    pub servers: Vec<Server>,
    pub folders: Vec<Folder>,
    pub friends: HashSet<Id>,
    /// Only of friends and of people with a conversation.
    pub moods: HashMap<Id, Mood>,
    pub profiles: HashMap<Id, Profile>,
    /// Conversations without a server, the newest first.
    pub chats: Vec<Channel>,
    pub reads: HashMap<Id, Read>,
    pub quiet: HashSet<Id>,
    /// People this account doesn't want to hear from.
    pub blocked: HashSet<Id>,
    /// Requests to be friends: true for those that wait for an answer from here.
    pub waiting: HashMap<Id, bool>,
    pub crowd: Crowd,
    pub talks: HashMap<Id, Talk>,
    /// Who is in a call.
    pub guests: HashMap<Id, Guest>,
    /// Whom a call still waits for, by its conversation.
    pub rings: HashMap<Id, Vec<Id>>,
    /// Who can be heard right now.
    pub speaking: HashSet<Id>,
    /// Which conversations were looked at last; the others are let go.
    pub recent: Vec<Id>,
}

/// Conversations and messages that stay in memory.
const TALKS: usize = 6;
const MESSAGES: usize = 200;

/// What changed, as told by Discord.
pub enum News {
    World(Box<World>),
    Message(Message),
    Changed(Message),
    Gone(Id, Id),
    Marked { channel: Id, message: Id, mark: Mark, by_me: bool, more: bool },
    Typing(Id, Id, String),
    Read(Id, Read),
    Channel(Channel),
    ChannelGone(Id),
    Server(Server),
    ServerGone(Id),
    Person(Id, Person),
    Blocked(Id, bool),
    Friend(Id, bool),
    Waiting(Id, Option<bool>),
    /// Somebody came into a conversation of several people, or left it.
    Joined(Id, Id, bool),
    /// How long the list of a server's people is, and what changed in it.
    Crowd(Id, usize, Vec<Shift>),
    /// Whether this account hears about a channel or a server.
    Quiet(Id, bool),
    Role(Id, Id, Option<Role>),
    Letters(Id, Vec<Letter>),
    Mood(Id, Mood),
    Profile(Id, Profile),
    Guest(Id, Guest),
    Ring(Id, Vec<Id>),
}

impl World {
    pub fn name(&self, of: Id) -> &str {
        self.people.get(&of).map_or("Somebody", |person| &person.name)
    }

    /// Nobody knows how somebody is until Discord has said so.
    pub fn mood(&self, of: Id) -> Mood {
        self.moods.get(&of).cloned().unwrap_or_default()
    }

    /// Friends by name, those who are there first.
    pub fn friends(&self, only_there: bool) -> Vec<Id> {
        let mut friends: Vec<_> = self.friends.iter().map(|id| (self.mood(*id).presence == Presence::Offline, self.name(*id).to_lowercase(), *id)).filter(|(is_away, ..)| !is_away || !only_there).collect();
        friends.sort();
        friends.into_iter().map(|(.., id)| id).collect()
    }

    /// The conversation with one person alone.
    pub fn direct(&self, with: Id) -> Option<Id> {
        self.chats.iter().find(|chat| chat.kind == Kind::Direct && chat.people == [with]).map(|chat| chat.id)
    }

    pub fn is_new_mood(&self, of: Id, mood: &Mood) -> bool {
        self.is_near(of) && self.moods.get(&of) != Some(mood)
    }

    fn is_near(&self, id: Id) -> bool {
        self.friends.contains(&id) || self.chats.iter().any(|chat| chat.people.contains(&id))
    }

    pub fn server(&self, id: Id) -> Option<&Server> {
        self.servers.iter().find(|server| server.id == id)
    }

    pub fn channel(&self, id: Id) -> Option<&Channel> {
        self.chats.iter().chain(self.servers.iter().flat_map(|server| &server.channels)).find(|channel| channel.id == id)
    }

    fn channel_mut(&mut self, id: Id) -> Option<&mut Channel> {
        self.chats.iter_mut().chain(self.servers.iter_mut().flat_map(|server| &mut server.channels)).find(|channel| channel.id == id)
    }

    /// Everybody in the call of `channel`, by name.
    pub fn guests(&self, channel: Id) -> Vec<(Id, Guest)> {
        let mut guests: Vec<_> = self.guests.iter().filter(|(_, guest)| guest.channel == channel).map(|(who, guest)| (*who, *guest)).collect();
        guests.sort_by_cached_key(|(who, _)| (self.name(*who).to_lowercase(), *who));
        guests
    }

    /// The conversation from which somebody calls this account.
    pub fn caller(&self) -> Option<Id> {
        self.rings.iter().filter(|(_, whom)| whom.contains(&self.me)).map(|(channel, _)| *channel).min()
    }

    pub fn title(&self, channel: &Channel) -> String {
        if !channel.name.is_empty() {
            return channel.name.clone();
        }
        let names: Vec<&str> = channel.people.iter().map(|id| self.name(*id)).collect();
        if names.is_empty() { "Nobody else".into() } else { names.join(", ") }
    }

    pub fn may(&self, channel: &Channel, right: u64) -> bool {
        self.server(channel.server).is_none_or(|server| server.rights(channel, self.me) & right == right)
    }

    /// Whether there is something new, and how often this account is called by name.
    pub fn unread(&self, channel: &Channel) -> (bool, u32) {
        let read = self.reads.get(&channel.id).copied().unwrap_or_default();
        let is_quiet = self.quiet.contains(&channel.id) || self.quiet.contains(&channel.server) || self.quiet.contains(&channel.parent) && channel.parent != Id::NONE;
        // A conversation without any mark of what was read is an old one nobody opened here.
        let is_new = channel.is_talk() && channel.last > read.last && (read.last != Id::NONE || channel.server == Id::NONE && read.calls > 0);
        (is_new && !is_quiet, read.calls)
    }

    /// How much waits in a conversation that this account should hear about.
    pub fn unread_calls(&self, channel: Id) -> u32 {
        self.channel(channel).map_or(0, |channel| {
            let (is_new, calls) = self.unread(channel);
            calls.max(is_new as u32)
        })
    }

    pub fn server_unread(&self, server: &Server) -> (bool, u32) {
        let channels = server.channels.iter().filter(|c| c.is_talk() && server.rights(c, self.me) & right::SEE != 0);
        channels.map(|c| self.unread(c)).fold((false, 0), |(new, calls), (n, c)| (new || n, calls + c))
    }

    /// Keeps the talk of `channel` in memory and lets the oldest of the others go.
    pub fn look_at(&mut self, channel: Id) {
        self.recent.retain(|id| *id != channel);
        self.recent.push(channel);
        if self.recent.len() > TALKS {
            let old = self.recent.remove(0);
            self.talks.remove(&old);
        }
    }

    /// Everything in `channel` was seen. Returns the newest message if Discord doesn't know that yet.
    pub fn mark_read(&mut self, channel: Id) -> Option<Id> {
        let last = self.channel(channel)?.last;
        let read = self.reads.entry(channel).or_default();
        let is_new = last > read.last || read.calls > 0;
        *read = Read { last: last.max(read.last), calls: 0 };
        is_new.then_some(last).filter(|last| *last != Id::NONE)
    }

    /// Whether something of `channel` was loaded.
    pub fn is_loaded(&self, channel: Id) -> bool {
        self.talks.get(&channel).is_some_and(|talk| talk.is_whole || talk.messages.iter().any(|message| message.state == State::There))
    }

    pub fn older(&mut self, channel: Id, mut messages: Vec<Message>, is_whole: bool) {
        messages.sort_by_key(|message| message.id);
        let talk = self.talks.entry(channel).or_default();
        let first = talk.messages.iter().find(|m| m.state == State::There).map_or(Id(u64::MAX), |m| m.id);
        messages.into_iter().rev().filter(|m| m.id < first && !self.blocked.contains(&m.from)).for_each(|m| talk.messages.push_front(m));
        talk.is_whole = is_whole;
    }

    pub fn message_mut(&mut self, channel: Id, message: Id) -> Option<&mut Message> {
        self.talks.get_mut(&channel)?.messages.iter_mut().find(|m| m.id == message)
    }

    pub fn take(&mut self, news: News) {
        match news {
            News::World(world) => {
                let recent = std::mem::take(&mut self.recent);
                let mut talks = std::mem::take(&mut self.talks);
                // What hasn't left yet must not get lost.
                talks.values_mut().for_each(|talk| talk.messages.retain(|message| message.state != State::There));
                talks.retain(|_, talk| !talk.messages.is_empty());
                talks.values_mut().for_each(|talk| talk.is_whole = false);
                talks.extend(world.talks);
                let (mut moods, profiles) = (std::mem::take(&mut self.moods), std::mem::take(&mut self.profiles));
                moods.extend(world.moods);
                *self = Self { recent, talks, moods, profiles, ..*world };
            }
            News::Message(message) if self.blocked.contains(&message.from) => {}
            News::Message(message) => self.arrive(message),
            News::Changed(new) => {
                if let Some(old) = self.message_mut(new.channel, new.id) {
                    // Pages behind addresses are looked up later and come alone, without a writer.
                    if new.from == Id::NONE {
                        old.cards = new.cards;
                    } else {
                        *old = Message { marks: std::mem::take(&mut old.marks), ..new };
                    }
                }
            }
            News::Gone(channel, message) => {
                if let Some(talk) = self.talks.get_mut(&channel) {
                    talk.messages.retain(|m| m.id != message);
                }
            }
            News::Marked { channel, message, mark, by_me, more } => {
                if let Some(message) = self.message_mut(channel, message) {
                    message.mark(mark, by_me, more);
                }
            }
            News::Typing(channel, person, name) => {
                if person != self.me {
                    self.people.entry(person).or_insert_with(|| Person { name, ..Default::default() });
                    let talk = self.talks.entry(channel).or_default();
                    talk.typing.retain(|(id, _)| *id != person);
                    talk.typing.push((person, now() + 10_000));
                }
            }
            News::Read(channel, read) => _ = self.reads.insert(channel, read),
            News::Channel(channel) => self.put(channel),
            News::ChannelGone(id) => {
                self.chats.retain(|c| c.id != id);
                self.servers.iter_mut().for_each(|server| server.channels.retain(|c| c.id != id));
            }
            News::Server(server) => match self.servers.iter_mut().find(|s| s.id == server.id) {
                Some(old) => {
                    let known = std::mem::replace(old, server);
                    if old.channels.is_empty() {
                        (old.channels, old.mine) = (known.channels, known.mine);
                    }
                    if old.letters.is_empty() {
                        old.letters = known.letters;
                    }
                }
                None => self.servers.insert(0, server),
            },
            News::ServerGone(id) => self.servers.retain(|s| s.id != id),
            News::Person(id, person) => _ = self.people.insert(id, person),
            News::Blocked(id, true) => _ = self.blocked.insert(id),
            News::Blocked(id, false) => _ = self.blocked.remove(&id),
            News::Friend(id, true) => _ = self.friends.insert(id),
            News::Friend(id, false) => _ = self.friends.remove(&id),
            News::Waiting(id, Some(is_here)) => _ = self.waiting.insert(id, is_here),
            News::Waiting(id, None) => _ = self.waiting.remove(&id),
            News::Joined(channel, who, is_in) => {
                if let Some(channel) = self.channel_mut(channel) {
                    channel.people.retain(|id| *id != who);
                    channel.people.extend(is_in.then_some(who));
                }
            }
            News::Crowd(server, count, shifts) => self.shift(server, count, shifts),
            News::Quiet(id, true) => _ = self.quiet.insert(id),
            News::Quiet(id, false) => _ = self.quiet.remove(&id),
            News::Role(server, id, role) => {
                if let Some(server) = self.servers.iter_mut().find(|s| s.id == server) {
                    match role {
                        Some(role) => _ = server.roles.insert(id, role),
                        None => _ = server.roles.remove(&id),
                    }
                }
            }
            News::Letters(server, letters) => self.servers.iter_mut().filter(|s| s.id == server).for_each(|server| server.letters = letters.clone()),
            News::Mood(id, mood) if self.is_near(id) => _ = self.moods.insert(id, mood),
            News::Mood(..) => {}
            News::Profile(id, profile) => _ = self.profiles.insert(id, profile),
            News::Guest(who, guest) if guest.channel == Id::NONE => {
                self.guests.remove(&who);
                self.speaking.remove(&who);
            }
            News::Guest(who, guest) => _ = self.guests.insert(who, guest),
            News::Ring(channel, whom) if whom.is_empty() => _ = self.rings.remove(&channel),
            News::Ring(channel, whom) => _ = self.rings.insert(channel, whom),
        }
    }

    fn shift(&mut self, server: Id, count: usize, shifts: Vec<Shift>) {
        if self.crowd.server != server {
            self.crowd = Crowd { server, lines: Vec::new() };
        }
        let known = self.servers.iter().find(|s| s.id == server);
        let line = |told: Told| match told {
            Told::Group(id, count) => {
                let role = id.parse().ok().and_then(|id| known?.roles.get(&Id(id)));
                Line::Group(match (role, id.as_str()) {
                    (Some(role), _) => role.name.clone(),
                    (None, "online") => "Online".into(),
                    (None, "offline") => "Offline".into(),
                    _ => "Others".into(),
                }, count)
            }
            Told::One(who, name, mood, roles) => Line::One { who, name, mood, color: known.and_then(|server| server.colour(&roles)) },
        };
        let lines = &mut self.crowd.lines;
        for shift in shifts {
            match shift {
                Shift::All(from, told) => {
                    lines.resize(lines.len().max(from + told.len()), Line::Unknown);
                    told.into_iter().enumerate().for_each(|(i, told)| lines[from + i] = line(told));
                }
                Shift::In(at, told) if at < lines.len() => lines[at] = line(told),
                Shift::New(at, told) if at <= lines.len() => lines.insert(at, line(told)),
                Shift::Out(at) if at < lines.len() => _ = lines.remove(at),
                Shift::Lost(from, to) => lines.iter_mut().take(to + 1).skip(from).for_each(|line| *line = Line::Unknown),
                _ => {}
            }
        }
        // A list beyond this is never scrolled to its end.
        lines.resize(count.min(20_000), Line::Unknown);
    }

    fn put(&mut self, channel: Channel) {
        let list = match channel.server {
            Id::NONE => &mut self.chats,
            id => match self.servers.iter_mut().find(|s| s.id == id) {
                Some(server) => &mut server.channels,
                None => return,
            },
        };
        match list.iter_mut().find(|c| c.id == channel.id) {
            Some(old) => *old = Channel { last: old.last.max(channel.last), ..channel },
            None => list.insert(0, channel),
        }
    }

    fn arrive(&mut self, message: Message) {
        let (id, channel, mine) = (message.id, message.channel, message.from == self.me);
        if let Some(channel) = self.channel_mut(channel) {
            channel.last = channel.last.max(id);
        }
        if let Some(at) = self.chats.iter().position(|c| c.id == channel) {
            self.chats[..=at].rotate_right(1);
        }
        let read = self.reads.entry(channel).or_default();
        if mine {
            *read = Read { last: id, calls: 0 };
        } else if message.calls_me {
            read.calls += 1;
        }
        let Some(talk) = self.talks.get_mut(&channel) else { return };
        talk.typing.retain(|(person, _)| *person != message.from);
        let is_own = |m: &Message| message.token != 0 && m.token == message.token && m.state != State::There;
        match talk.messages.iter().position(|m| m.id == id || is_own(m)) {
            Some(at) => talk.messages[at] = message,
            None => talk.messages.push_back(message),
        }
        while talk.messages.len() > MESSAGES {
            talk.messages.pop_front();
            talk.is_whole = false;
        }
    }
}

impl Message {
    pub fn mark(&mut self, mark: Mark, by_me: bool, more: bool) {
        let at = self.marks.iter().position(|m| m.id == mark.id && (m.id != Id::NONE || m.emoji == mark.emoji));
        match (at, more) {
            (Some(at), true) => {
                let known = &mut self.marks[at];
                // The own mark is shown at once and comes back from Discord afterwards.
                if !(by_me && known.is_mine) {
                    known.count += 1;
                    known.is_mine |= by_me;
                }
            }
            (Some(at), false) => {
                let known = &mut self.marks[at];
                if !by_me || known.is_mine {
                    known.count = known.count.saturating_sub(1);
                    known.is_mine &= !by_me;
                }
                if known.count == 0 {
                    self.marks.remove(at);
                }
            }
            (None, true) => self.marks.push(Mark { count: 1, is_mine: by_me, ..mark }),
            (None, false) => {}
        }
    }
}

/// Milliseconds since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(id: u64, kind: Kind, parent: u64, place: i32) -> Channel {
        Channel { id: Id(id), server: Id(1), kind, name: format!("c{id}"), parent: Id(parent), place, ..Default::default() }
    }

    fn server() -> Server {
        let mut server = Server { id: Id(1), owner: Id(99), roles: HashMap::from([(Id(1), Role { rights: right::SEE | right::WRITE, ..Default::default() }), (Id(2), Role::default())]), mine: vec![Id(2)], ..Default::default() };
        server.channels = vec![channel(40, Kind::Thread, 12, 0), channel(41, Kind::Other, 0, 0), channel(10, Kind::Voice, 30, 0), channel(11, Kind::Text, 30, 5), channel(12, Kind::Text, 0, 1), channel(30, Kind::Heading, 0, 1), channel(31, Kind::Heading, 0, 0), channel(13, Kind::Text, 77, 0)];
        server
    }

    #[test]
    fn channels_are_listed_as_people_know_them() {
        let list: Vec<u64> = server().listed(Id(5)).iter().map(|c| c.id.0).collect();
        // Without a heading first, then the heading with text above voice; the empty heading is left out.
        assert_eq!(list, [13, 12, 40, 30, 11, 10]);
    }

    #[test]
    fn hidden_channels_stay_hidden() {
        let mut server = server();
        let (everyone, role, me) = (Id(1), Id(2), Id(5));
        server.channels.drain(..2);
        let mut hide = |of, allow, deny| server.channels[1].exceptions.push(Exception { of, allow, deny });
        hide(everyone, 0, right::SEE);
        assert_eq!(server.rights(&server.channels[1], me) & right::SEE, 0);
        server.channels[1].exceptions.push(Exception { of: role, allow: right::SEE, deny: 0 });
        assert_ne!(server.rights(&server.channels[1], me) & right::SEE, 0);
        server.channels[1].exceptions.push(Exception { of: me, allow: 0, deny: right::SEE });
        assert_eq!(server.rights(&server.channels[1], me) & right::SEE, 0);
        assert_eq!(server.rights(&server.channels[1], Id(99)), u64::MAX, "the owner sees everything");
    }

    #[test]
    fn an_own_message_is_there_once() {
        let mut world = World { me: Id(5), chats: vec![channel(1, Kind::Direct, 0, 0), channel(2, Kind::Direct, 0, 0)], ..Default::default() };
        world.chats.iter_mut().for_each(|c| c.server = Id::NONE);
        world.talks.insert(Id(2), Talk::default());
        world.talks.get_mut(&Id(2)).unwrap().messages.push_back(Message { channel: Id(2), from: Id(5), token: 7, state: State::Leaving, ..Default::default() });
        world.take(News::Message(Message { id: Id(100), channel: Id(2), from: Id(5), token: 7, ..Default::default() }));
        world.take(News::Message(Message { id: Id(100), channel: Id(2), from: Id(5), ..Default::default() }));
        assert_eq!(world.talks[&Id(2)].messages.len(), 1);
        assert_eq!(world.chats[0].id, Id(2), "the conversation moves up");
        assert_eq!(world.unread(&world.chats[0]), (false, 0));
        let own = Message { channel: Id(2), token: 8, state: State::Stuck, ..Default::default() };
        world.talks.get_mut(&Id(2)).unwrap().messages.push_back(own.clone());
        let again = World { me: Id(5), chats: world.chats.clone(), ..Default::default() };
        world.take(News::World(Box::new(again)));
        assert_eq!((world.talks[&Id(2)].messages.len(), world.is_loaded(Id(2))), (1, false), "only what hasn't left stays");
        assert_eq!(world.talks[&Id(2)].messages[0], own);
        world.take(News::Message(Message { id: Id(101), channel: Id(2), from: Id(6), calls_me: true, ..Default::default() }));
        assert_eq!(world.unread(&world.chats[0]), (true, 1));
        assert_eq!(world.mark_read(Id(2)), Some(Id(101)));
        assert_eq!(world.mark_read(Id(2)), None);
    }

    #[test]
    fn marks_are_counted_once() {
        let mut message = Message::default();
        let heart = || Mark { emoji: "\u{2764}".into(), ..Default::default() };
        message.mark(heart(), true, true);
        message.mark(heart(), true, true);
        message.mark(heart(), false, true);
        assert_eq!((message.marks[0].count, message.marks[0].is_mine), (2, true));
        message.mark(heart(), true, false);
        message.mark(heart(), true, false);
        assert_eq!((message.marks[0].count, message.marks[0].is_mine), (1, false));
        message.mark(heart(), false, false);
        assert!(message.marks.is_empty());
    }

    #[test]
    fn older_messages_go_in_front() {
        let mut world = World::default();
        let some = |ids: &[u64]| ids.iter().map(|id| Message { id: Id(*id), ..Default::default() }).collect::<Vec<_>>();
        world.older(Id(1), some(&[9, 8, 7]), false);
        world.blocked.insert(Id(4));
        world.older(Id(1), vec![Message { id: Id(4), from: Id(4), ..Default::default() }], false);
        world.older(Id(1), some(&[7, 6, 5]), true);
        let ids: Vec<u64> = world.talks[&Id(1)].messages.iter().map(|m| m.id.0).collect();
        assert_eq!(ids, [5, 6, 7, 8, 9]);
        assert!(world.talks[&Id(1)].is_whole);
    }
}
