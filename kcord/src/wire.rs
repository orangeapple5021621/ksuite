//! Turns what Discord sends into what the program knows. Everything not needed is skipped while reading.

use crate::model::*;
use serde::de::{DeserializeOwned, Deserializer, Error, Visitor};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::{HashMap, HashSet};

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Number;
        impl Visitor<'_> for Number {
            type Value = Id;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a number, or a text of digits")
            }
            fn visit_str<E: Error>(self, text: &str) -> Result<Id, E> {
                text.parse().map(Id).map_err(E::custom)
            }
            fn visit_u64<E: Error>(self, number: u64) -> Result<Id, E> {
                Ok(Id(number))
            }
            fn visit_i64<E: Error>(self, number: i64) -> Result<Id, E> {
                Ok(Id(number.max(0) as u64))
            }
            fn visit_unit<E: Error>(self) -> Result<Id, E> {
                Ok(Id::NONE)
            }
        }
        from.deserialize_any(Number)
    }
}

/// Discord writes `null` where there is nothing.
fn some<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(from: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

/// A list in which what can't be read is left out instead of spoiling the rest.
struct Loose<T>(Vec<T>);

impl<T> Default for Loose<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Loose<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let list = Option::<Vec<&'de RawValue>>::deserialize(from)?.unwrap_or_default();
        Ok(Self(list.into_iter().filter_map(|one| serde_json::from_str(one.get()).ok()).collect()))
    }
}

/// Some lists come alone, others in a box with a version on it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Boxed<T> {
    Alone(Vec<T>),
    Box { entries: Vec<T> },
}

impl<T> Default for Boxed<T> {
    fn default() -> Self {
        Self::Alone(Vec::new())
    }
}

impl<T> Boxed<T> {
    fn list(self) -> Vec<T> {
        match self {
            Self::Alone(list) | Self::Box { entries: list } => list,
        }
    }
}

#[derive(Deserialize, Default)]
struct User {
    id: Id,
    #[serde(default)]
    username: String,
    #[serde(default, deserialize_with = "some")]
    global_name: String,
    #[serde(default, deserialize_with = "some")]
    avatar: String,
    #[serde(default, deserialize_with = "some")]
    bot: bool,
}

impl User {
    fn person(self) -> (Id, Person) {
        let name = if self.global_name.is_empty() { self.username.clone() } else { self.global_name };
        (self.id, Person { name, handle: self.username, picture: self.avatar, is_bot: self.bot })
    }
}

#[derive(Deserialize, Default)]
struct Member {
    #[serde(default)]
    user: Option<User>,
    #[serde(default)]
    user_id: Id,
    #[serde(default, deserialize_with = "some")]
    nick: String,
    #[serde(default)]
    roles: Vec<Id>,
}

#[derive(Deserialize)]
struct Overwrite {
    id: Id,
    #[serde(default)]
    allow: Id,
    #[serde(default)]
    deny: Id,
}

#[derive(Deserialize)]
pub struct WireChannel {
    id: Id,
    #[serde(rename = "type")]
    kind: u8,
    #[serde(default)]
    guild_id: Id,
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default, deserialize_with = "some")]
    topic: String,
    #[serde(default, deserialize_with = "some")]
    icon: String,
    #[serde(default)]
    parent_id: Id,
    #[serde(default, deserialize_with = "some")]
    position: i32,
    #[serde(default)]
    last_message_id: Id,
    #[serde(default, deserialize_with = "some")]
    recipients: Vec<User>,
    #[serde(default, deserialize_with = "some")]
    recipient_ids: Vec<Id>,
    #[serde(default, deserialize_with = "some")]
    permission_overwrites: Vec<Overwrite>,
    #[serde(default, deserialize_with = "some")]
    bitrate: u32,
    #[serde(default, deserialize_with = "some")]
    user_limit: u32,
}

impl WireChannel {
    fn channel(self, server: Id, people: &mut HashMap<Id, Person>) -> Channel {
        let mut ids = self.recipient_ids;
        for user in self.recipients {
            let (id, person) = user.person();
            ids.push(id);
            people.insert(id, person);
        }
        Channel {
            id: self.id,
            server: self.guild_id.or(server),
            kind: match self.kind {
                0 => Kind::Text,
                1 => Kind::Direct,
                2 | 13 => Kind::Voice,
                3 => Kind::Crowd,
                4 => Kind::Heading,
                5 => Kind::News,
                10..=12 => Kind::Thread,
                _ => Kind::Other,
            },
            name: self.name,
            topic: self.topic,
            picture: self.icon,
            parent: self.parent_id,
            place: self.position,
            last: self.last_message_id,
            people: ids,
            exceptions: self.permission_overwrites.into_iter().map(|o| Exception { of: o.id, allow: o.allow.0, deny: o.deny.0 }).collect(),
            bits: self.bitrate,
            limit: self.user_limit,
        }
    }
}

#[derive(Deserialize)]
struct WireRole {
    id: Id,
    #[serde(default)]
    permissions: Id,
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default, deserialize_with = "some")]
    color: u32,
    #[serde(default, deserialize_with = "some")]
    position: i32,
    #[serde(default, deserialize_with = "some")]
    managed: bool,
}

impl WireRole {
    fn role(self) -> (Id, Role) {
        (self.id, Role { name: self.name, color: (self.color != 0).then_some(self.color), place: self.position, rights: self.permissions.0, is_fixed: self.managed })
    }
}

/// The name of a server stands on it or in a box inside, depending on how much Discord sends.
#[derive(Deserialize)]
struct Properties {
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default, deserialize_with = "some")]
    icon: String,
    #[serde(default)]
    owner_id: Id,
}

#[derive(Deserialize)]
struct Guild {
    id: Id,
    #[serde(default, deserialize_with = "some")]
    unavailable: bool,
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default, deserialize_with = "some")]
    icon: String,
    #[serde(default)]
    owner_id: Id,
    #[serde(default)]
    properties: Option<Properties>,
    #[serde(default)]
    channels: Loose<WireChannel>,
    #[serde(default)]
    threads: Loose<WireChannel>,
    #[serde(default)]
    roles: Loose<WireRole>,
    #[serde(default)]
    emojis: Loose<Emoji>,
    #[serde(default)]
    members: Loose<Member>,
    #[serde(default)]
    voice_states: Loose<WireGuest>,
}

/// Somebody in a call.
#[derive(Deserialize)]
struct WireGuest {
    user_id: Id,
    #[serde(default)]
    channel_id: Id,
    #[serde(default, deserialize_with = "some")]
    mute: bool,
    #[serde(default, deserialize_with = "some")]
    deaf: bool,
    #[serde(default, deserialize_with = "some")]
    self_mute: bool,
    #[serde(default, deserialize_with = "some")]
    self_deaf: bool,
    #[serde(default, deserialize_with = "some")]
    self_video: bool,
    #[serde(default, deserialize_with = "some")]
    self_stream: bool,
    /// On a stage: not allowed to speak.
    #[serde(default, deserialize_with = "some")]
    suppress: bool,
    #[serde(default)]
    member: Option<Member>,
}

impl WireGuest {
    fn guest(self, people: &mut HashMap<Id, Person>) -> (Id, Guest) {
        people.extend(self.member.and_then(|member| member.user).map(User::person));
        let guest = Guest { channel: self.channel_id, is_muted: self.mute || self.self_mute || self.suppress, is_deaf: self.deaf || self.self_deaf, is_seen: self.self_video || self.self_stream };
        (self.user_id, guest)
    }
}

/// What opens the door to a call.
#[derive(Deserialize, Clone, Default, PartialEq, Debug)]
pub struct Entrance {
    #[serde(default)]
    pub guild_id: Id,
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default, deserialize_with = "some")]
    pub token: String,
    /// Nothing while Discord looks for another place.
    #[serde(default, deserialize_with = "some")]
    pub endpoint: String,
}

pub fn entrance(text: &str) -> Option<Entrance> {
    serde_json::from_str(text).ok()
}

/// Where this account is in a call, if that was said about `session` and not about another PC.
pub fn own_place(text: &str, session: &str) -> Option<Id> {
    #[derive(Deserialize)]
    struct Own {
        #[serde(default)]
        channel_id: Id,
        #[serde(default, deserialize_with = "some")]
        session_id: String,
    }
    serde_json::from_str::<Own>(text).ok().filter(|own| own.session_id == session).map(|own| own.channel_id)
}

impl Guild {
    fn server(self, me: Id, people: &mut HashMap<Id, Person>) -> Server {
        let properties = self.properties.unwrap_or(Properties { name: self.name, icon: self.icon, owner_id: self.owner_id });
        let is_me = |m: &&Member| m.user_id == me || m.user.as_ref().is_some_and(|user| user.id == me);
        Server {
            id: self.id,
            name: properties.name,
            picture: properties.icon,
            owner: properties.owner_id,
            channels: self.channels.0.into_iter().chain(self.threads.0).map(|c| c.channel(self.id, people)).collect(),
            roles: self.roles.0.into_iter().map(WireRole::role).collect(),
            letters: self.emojis.0.into_iter().map(Emoji::letter).collect(),
            mine: self.members.0.iter().find(is_me).map(|m| m.roles.clone()).unwrap_or_default(),
        }
    }
}

#[derive(Deserialize)]
struct ReadMark {
    id: Id,
    #[serde(rename = "type", alias = "read_state_type", default)]
    kind: u8,
    #[serde(default)]
    last_message_id: Id,
    #[serde(default, deserialize_with = "some")]
    mention_count: u32,
}

#[derive(Deserialize)]
struct Loudness {
    #[serde(default)]
    guild_id: Id,
    #[serde(default, deserialize_with = "some")]
    muted: bool,
    #[serde(default, deserialize_with = "some")]
    channel_overrides: Vec<ChannelLoudness>,
}

#[derive(Deserialize)]
struct ChannelLoudness {
    channel_id: Id,
    #[serde(default, deserialize_with = "some")]
    muted: bool,
}

#[derive(Deserialize, Default)]
struct Order {
    #[serde(default)]
    guild_folders: Vec<WireFolder>,
}

/// A server that lies alone is a folder without a number.
#[derive(Deserialize)]
struct WireFolder {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default)]
    color: Option<u32>,
    #[serde(default)]
    guild_ids: Vec<Id>,
}

/// What somebody is to this account.
#[derive(Deserialize)]
struct Relation {
    id: Id,
    #[serde(rename = "type", default)]
    kind: u8,
    #[serde(default)]
    user: Option<User>,
}

const FRIEND: u8 = 1;
const BLOCKED: u8 = 2;
const ASKS: u8 = 3;
const ASKED: u8 = 4;

#[derive(Deserialize, Default)]
struct Activity {
    #[serde(rename = "type", default)]
    kind: u8,
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default, deserialize_with = "some")]
    details: String,
    #[serde(default, deserialize_with = "some")]
    state: String,
}

impl Activity {
    fn told(self) -> String {
        match self.kind {
            0 => format!("Playing {}", self.name),
            1 => format!("Streaming {}", self.details),
            2 if self.details.is_empty() => format!("Listening to {}", self.name),
            2 => format!("Listening to {}", self.details),
            3 => format!("Watching {}", self.name),
            4 => self.state,
            _ => format!("Competing in {}", self.name),
        }
    }
}

#[derive(Deserialize)]
struct WireMood {
    #[serde(default)]
    user: Option<Only>,
    #[serde(default)]
    user_id: Id,
    #[serde(default, deserialize_with = "some")]
    status: String,
    #[serde(default)]
    activities: Loose<Activity>,
}

#[derive(Deserialize)]
struct Only {
    id: Id,
    #[serde(default, deserialize_with = "some")]
    unavailable: bool,
}

impl WireMood {
    fn mood(self) -> (Id, Mood) {
        let presence = match self.status.as_str() {
            "online" => Presence::Online,
            "idle" => Presence::Idle,
            "dnd" => Presence::Busy,
            _ => Presence::Offline,
        };
        // Words of their own come before what a program tells about them.
        let doing = self.activities.0.into_iter().max_by_key(|one| one.kind == 4 && !one.state.is_empty()).map(Activity::told).unwrap_or_default();
        (self.user.map_or(self.user_id, |user| user.id), Mood { presence, doing })
    }
}

/// The list of the people in a server, and what changes in it.
#[derive(Deserialize)]
struct Crowded {
    guild_id: Id,
    #[serde(default)]
    groups: Loose<Group>,
    #[serde(default)]
    ops: Loose<Op>,
}

#[derive(Deserialize)]
struct Group {
    id: String,
    #[serde(default)]
    count: u32,
}

#[derive(Deserialize)]
struct Op {
    op: String,
    #[serde(default)]
    range: Option<(usize, usize)>,
    #[serde(default)]
    index: usize,
    #[serde(default)]
    items: Loose<Item>,
    #[serde(default)]
    item: Option<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    group: Option<Group>,
    #[serde(default)]
    member: Option<Seen>,
}

#[derive(Deserialize)]
struct Seen {
    #[serde(default)]
    user: Option<User>,
    #[serde(default, deserialize_with = "some")]
    nick: String,
    #[serde(default)]
    roles: Vec<Id>,
    #[serde(default)]
    presence: Option<WireMood>,
}

#[derive(Deserialize)]
struct Joined {
    channel_id: Id,
    user: User,
}

#[derive(Deserialize)]
struct Given {
    guild_id: Id,
    #[serde(default)]
    role: Option<WireRole>,
    #[serde(default)]
    role_id: Id,
}

#[derive(Deserialize)]
struct Lettered {
    guild_id: Id,
    #[serde(default)]
    emojis: Loose<Emoji>,
}

/// What comes after the hello: who is there.
#[derive(Deserialize, Default)]
struct Merged {
    #[serde(default)]
    friends: Loose<WireMood>,
    #[serde(default)]
    guilds: Vec<Loose<WireMood>>,
}

#[derive(Deserialize)]
struct Later {
    #[serde(default)]
    merged_presences: Merged,
    #[serde(default)]
    guilds: Loose<Called>,
}

/// The people who are in the calls of a server.
#[derive(Deserialize)]
struct Called {
    #[serde(default)]
    voice_states: Loose<WireGuest>,
}

#[derive(Deserialize)]
struct Ready {
    user: User,
    session_id: String,
    #[serde(default)]
    resume_gateway_url: String,
    #[serde(default)]
    users: Loose<User>,
    #[serde(default)]
    guilds: Loose<Guild>,
    #[serde(default)]
    merged_members: Vec<Vec<Member>>,
    #[serde(default)]
    private_channels: Loose<WireChannel>,
    #[serde(default)]
    read_state: Boxed<ReadMark>,
    #[serde(default)]
    user_guild_settings: Boxed<Loudness>,
    #[serde(default)]
    user_settings: Option<Order>,
    #[serde(default)]
    relationships: Loose<Relation>,
    #[serde(default)]
    presences: Loose<WireMood>,
}

/// Where to go on after the line was cut.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Session {
    pub id: String,
    pub address: String,
}

pub fn ready(text: &str) -> serde_json::Result<(World, Session)> {
    let ready: Ready = serde_json::from_str(text)?;
    let (me, person) = ready.user.person();
    let mut people: HashMap<Id, Person> = ready.users.0.into_iter().map(User::person).collect();
    people.insert(me, person);
    let mut members = ready.merged_members.into_iter();
    let (mut servers, mut guests) = (Vec::new(), HashMap::new());
    for mut guild in ready.guilds.0 {
        let merged = members.next().unwrap_or_default();
        if guild.unavailable {
            continue;
        }
        guests.extend(std::mem::take(&mut guild.voice_states.0).into_iter().map(|guest| guest.guest(&mut people)));
        let mut server = guild.server(me, &mut people);
        if server.mine.is_empty() {
            server.mine = merged.into_iter().find(|m| m.user_id == me).map(|m| m.roles).unwrap_or_default();
        }
        servers.push(server);
    }
    let laid = ready.user_settings.unwrap_or_default().guild_folders;
    let order: Vec<Id> = laid.iter().flat_map(|folder| folder.guild_ids.iter().copied()).collect();
    let folders = laid.into_iter().filter_map(|folder| Some(Folder { id: folder.id? as u64, name: folder.name, color: folder.color, servers: folder.guild_ids })).collect();
    // Servers without a place were joined last and come first.
    servers.sort_by_key(|server| order.iter().position(|id| *id == server.id).map_or(0, |at| at + 1));
    let mut chats: Vec<Channel> = ready.private_channels.0.into_iter().map(|c| c.channel(Id::NONE, &mut people)).collect();
    chats.sort_by_key(|chat| std::cmp::Reverse(chat.last.or(chat.id)));
    let mut quiet = HashSet::new();
    for loudness in ready.user_guild_settings.list() {
        quiet.extend(loudness.muted.then_some(loudness.guild_id).filter(|id| *id != Id::NONE));
        quiet.extend(loudness.channel_overrides.iter().filter(|c| c.muted).map(|c| c.channel_id));
    }
    let reads = ready.read_state.list().into_iter().filter(|read| read.kind == 0).map(|read| (read.id, Read { last: read.last_message_id, calls: read.mention_count })).collect();
    let related = |kind| ready.relationships.0.iter().filter(|relation| relation.kind == kind).map(|relation| relation.id).collect();
    let (friends, blocked) = (related(FRIEND), related(BLOCKED));
    let waiting = ready.relationships.0.iter().filter(|relation| [ASKS, ASKED].contains(&relation.kind)).map(|relation| (relation.id, relation.kind == ASKS)).collect();
    let moods = ready.presences.0.into_iter().map(WireMood::mood).collect();
    let world = World { me, people, servers, folders, friends, moods, chats, reads, quiet, blocked, waiting, guests, ..Default::default() };
    Ok((world, Session { id: ready.session_id, address: ready.resume_gateway_url }))
}

#[derive(Deserialize)]
struct WireFile {
    #[serde(default)]
    filename: String,
    #[serde(default, deserialize_with = "some")]
    title: String,
    #[serde(default)]
    size: u64,
    url: String,
    #[serde(default, deserialize_with = "some")]
    proxy_url: String,
    #[serde(default, deserialize_with = "some")]
    width: u32,
    #[serde(default, deserialize_with = "some")]
    height: u32,
    #[serde(default, deserialize_with = "some")]
    content_type: String,
}

impl WireFile {
    fn attached(self) -> Attached {
        let is_film = self.content_type.starts_with("video/");
        let is_picture = is_film || self.content_type.is_empty() || self.content_type.starts_with("image/") && !self.content_type.contains("svg");
        Attached {
            name: if self.title.is_empty() { self.filename } else { self.title },
            address: self.url,
            small: self.proxy_url,
            size: self.size,
            w: if is_picture { self.width } else { 0 },
            h: if is_picture { self.height } else { 0 },
            is_film,
        }
    }
}

#[derive(Deserialize, Default)]
struct Named {
    #[serde(default, deserialize_with = "some")]
    name: String,
}

#[derive(Deserialize)]
struct Field {
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
struct Embed {
    #[serde(default, deserialize_with = "some")]
    title: String,
    #[serde(default, deserialize_with = "some")]
    description: String,
    #[serde(default, deserialize_with = "some")]
    url: String,
    #[serde(default, deserialize_with = "some")]
    color: u32,
    #[serde(default)]
    provider: Option<Named>,
    #[serde(default)]
    author: Option<Named>,
    #[serde(default)]
    image: Option<WireFile>,
    #[serde(default)]
    thumbnail: Option<WireFile>,
    #[serde(default, deserialize_with = "some")]
    fields: Vec<Field>,
}

impl Embed {
    fn card(self) -> Card {
        let name = |of: Option<Named>| of.map(|of| of.name).unwrap_or_default();
        let (author, provider) = (name(self.author), name(self.provider));
        let fields = self.fields.iter().map(|field| format!("**{}**\n{}", field.name, field.value));
        let text = std::iter::once(self.description).filter(|text| !text.is_empty()).chain(fields).collect::<Vec<_>>().join("\n");
        let picture = self.image.or(self.thumbnail).map(WireFile::attached);
        Card { from: if author.is_empty() { provider } else { author }, title: self.title, text, address: self.url, color: self.color, picture }
    }
}

#[derive(Deserialize, Default)]
struct Emoji {
    #[serde(default)]
    id: Id,
    #[serde(default, deserialize_with = "some")]
    name: String,
    #[serde(default, deserialize_with = "some")]
    animated: bool,
}

impl Emoji {
    fn letter(self) -> Letter {
        Letter { id: self.id, name: self.name, moves: self.animated }
    }
}

#[derive(Deserialize)]
struct Reaction {
    #[serde(default)]
    count: u32,
    #[serde(default)]
    me: bool,
    emoji: Emoji,
}

#[derive(Deserialize)]
struct Sticker {
    id: Id,
    #[serde(default)]
    name: String,
    #[serde(default)]
    format_type: u8,
}

#[derive(Deserialize)]
pub struct WireMessage {
    id: Id,
    channel_id: Id,
    #[serde(default)]
    author: Option<User>,
    #[serde(default)]
    member: Option<Member>,
    #[serde(default, deserialize_with = "some")]
    content: String,
    #[serde(default, deserialize_with = "some")]
    edited_timestamp: String,
    #[serde(rename = "type", default)]
    kind: u8,
    #[serde(default)]
    attachments: Loose<WireFile>,
    #[serde(default)]
    embeds: Loose<Embed>,
    #[serde(default)]
    reactions: Loose<Reaction>,
    #[serde(default)]
    sticker_items: Loose<Sticker>,
    #[serde(default)]
    mentions: Loose<User>,
    #[serde(default, deserialize_with = "some")]
    mention_everyone: bool,
    #[serde(default)]
    referenced_message: Option<Box<WireMessage>>,
    #[serde(default)]
    message_snapshots: Loose<Snapshot>,
    #[serde(default)]
    nonce: Option<serde_json::Value>,
}

/// A message that somebody passed on.
#[derive(Deserialize)]
struct Snapshot {
    message: Passed,
}

#[derive(Deserialize)]
struct Passed {
    #[serde(default, deserialize_with = "some")]
    content: String,
    #[serde(default)]
    attachments: Loose<WireFile>,
    #[serde(default)]
    embeds: Loose<Embed>,
}

impl WireMessage {
    pub fn message(self, me: Id) -> Message {
        let calls_me = self.mention_everyone || self.mentions.0.iter().any(|user| user.id == me);
        let called: Vec<(Id, String)> = self.mentions.0.into_iter().map(User::person).map(|(id, person)| (id, person.name)).collect();
        let (from, person) = self.author.map(User::person).unwrap_or_default();
        let nick = self.member.map(|member| member.nick).unwrap_or_default();
        let name = if nick.is_empty() { person.name } else { nick };
        let note = note(self.kind, &name, called.first().map_or("somebody", |(_, name)| name), &self.content);
        let answers = self.referenced_message.filter(|_| self.kind == 19).map(|m| {
            let m = m.message(me);
            let text = if m.text.is_empty() { m.files.first().map_or("Attachment", |file| &file.name).to_string() } else { m.text };
            (m.name, text)
        });
        let mut files: Vec<Attached> = self.attachments.0.into_iter().map(WireFile::attached).collect();
        files.extend(self.sticker_items.0.into_iter().filter(|sticker| sticker.format_type != 3).map(|sticker| {
            let address = format!("https://media.discordapp.net/stickers/{}.{}?size=160", sticker.id, if sticker.format_type == 4 { "gif" } else { "png" });
            Attached { name: sticker.name, small: address.clone(), address, w: 160, h: 160, ..Default::default() }
        }));
        let mut cards: Vec<Card> = self.embeds.0.into_iter().map(Embed::card).collect();
        let (mut text, is_note) = (self.content, note.is_some());
        for passed in self.message_snapshots.0 {
            text += &passed.message.content.lines().map(|line| format!("> {line}\n")).collect::<String>();
            files.extend(passed.message.attachments.0.into_iter().map(WireFile::attached));
            cards.extend(passed.message.embeds.0.into_iter().map(Embed::card));
        }
        Message {
            id: self.id,
            channel: self.channel_id,
            from,
            name,
            picture: person.picture,
            text: note.unwrap_or(text),
            is_note,
            is_edited: !self.edited_timestamp.is_empty(),
            answers,
            files,
            cards,
            marks: self.reactions.0.into_iter().map(|r| Mark { emoji: r.emoji.name, id: r.emoji.id, count: r.count, is_mine: r.me }).collect(),
            called,
            calls_me: calls_me && from != me,
            state: State::There,
            token: self.nonce.and_then(|nonce| nonce.as_str().map_or(nonce.as_u64(), |text| text.parse().ok())).unwrap_or(0),
        }
    }
}

/// The words for a message that Discord writes itself.
fn note(kind: u8, name: &str, other: &str, text: &str) -> Option<String> {
    Some(match kind {
        0 | 19 | 20 | 23 => return None,
        1 => format!("{name} added {other}."),
        2 => format!("{other} left."),
        3 => format!("{name} started a call."),
        4 => format!("{name} changed the name to {text}."),
        5 => format!("{name} changed the picture."),
        6 => format!("{name} pinned a message."),
        7 => format!("{name} is here now."),
        8..=11 => format!("{name} boosted the server."),
        18 => format!("{name} started a thread: {text}"),
        _ if text.is_empty() => format!("{name} did something this program doesn't know yet."),
        _ => return None,
    })
}

pub fn messages(text: &[u8], me: Id) -> Option<Vec<Message>> {
    serde_json::from_slice::<Loose<WireMessage>>(text).ok().map(|list| list.0.into_iter().map(|m| m.message(me)).collect())
}

/// The conversation that Discord made.
pub fn chat(text: &[u8]) -> Option<(Channel, HashMap<Id, Person>)> {
    let mut people = HashMap::new();
    let chat = serde_json::from_slice::<WireChannel>(text).ok()?.channel(Id::NONE, &mut people);
    Some((chat, people))
}

pub fn profile(text: &[u8]) -> Option<Profile> {
    #[derive(Deserialize, Default)]
    struct Told {
        #[serde(default, deserialize_with = "some")]
        bio: String,
        #[serde(default)]
        accent_color: Option<u32>,
        #[serde(default, deserialize_with = "some")]
        banner: String,
    }
    #[derive(Deserialize)]
    struct Whole {
        #[serde(default)]
        user: Told,
        #[serde(default, deserialize_with = "some")]
        user_profile: Told,
        #[serde(default)]
        mutual_guilds: Loose<Only>,
        #[serde(default, deserialize_with = "some")]
        mutual_friends_count: u32,
    }
    let whole: Whole = serde_json::from_slice(text).ok()?;
    let or = |first: String, second: String| if first.is_empty() { second } else { first };
    Some(Profile {
        about: or(whole.user_profile.bio, whole.user.bio),
        color: whole.user_profile.accent_color.or(whole.user.accent_color),
        banner: or(whole.user_profile.banner, whole.user.banner),
        servers: whole.mutual_guilds.0.into_iter().map(|server| server.id).collect(),
        friends: whole.mutual_friends_count,
    })
}

/// What one event says, if it is one that matters here.
pub fn news(name: &str, text: &str, me: Id) -> Option<Vec<News>> {
    #[derive(Deserialize)]
    struct Gone {
        id: Id,
        channel_id: Id,
    }
    #[derive(Deserialize)]
    struct Many {
        ids: Vec<Id>,
        channel_id: Id,
    }
    #[derive(Deserialize)]
    struct Marked {
        channel_id: Id,
        message_id: Id,
        user_id: Id,
        emoji: Emoji,
    }
    #[derive(Deserialize)]
    struct Typing {
        channel_id: Id,
        user_id: Id,
        #[serde(default)]
        member: Option<Member>,
    }
    #[derive(Deserialize)]
    struct Ack {
        channel_id: Id,
        #[serde(default)]
        message_id: Id,
        #[serde(default, deserialize_with = "some")]
        mention_count: u32,
    }
    #[derive(Deserialize)]
    struct Ring {
        channel_id: Id,
        #[serde(default, deserialize_with = "some")]
        ringing: Vec<Id>,
        #[serde(default)]
        voice_states: Loose<WireGuest>,
    }
    #[derive(Deserialize)]
    struct Members {
        members: Loose<Member>,
    }
    fn read<'a, T: Deserialize<'a>>(text: &'a str) -> Option<T> {
        serde_json::from_str(text).ok()
    }
    let mut people = HashMap::new();
    let mut list = match name {
        "MESSAGE_CREATE" => vec![News::Message(read::<WireMessage>(text)?.message(me))],
        "MESSAGE_UPDATE" => vec![News::Changed(read::<WireMessage>(text)?.message(me))],
        "MESSAGE_DELETE" => read::<Gone>(text).map(|gone| vec![News::Gone(gone.channel_id, gone.id)])?,
        "MESSAGE_DELETE_BULK" => read::<Many>(text).map(|many| many.ids.iter().map(|id| News::Gone(many.channel_id, *id)).collect())?,
        "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => {
            let m: Marked = read(text)?;
            let mark = Mark { emoji: m.emoji.name, id: m.emoji.id, ..Default::default() };
            vec![News::Marked { channel: m.channel_id, message: m.message_id, mark, by_me: m.user_id == me, more: name.ends_with("ADD") }]
        }
        "TYPING_START" => {
            let typing: Typing = read(text)?;
            let member = typing.member.unwrap_or_default();
            let name = member.user.map(|user| user.person().1.name).unwrap_or_default();
            vec![News::Typing(typing.channel_id, typing.user_id, if member.nick.is_empty() { name } else { member.nick })]
        }
        "MESSAGE_ACK" => read::<Ack>(text).map(|ack| vec![News::Read(ack.channel_id, Read { last: ack.message_id, calls: ack.mention_count })])?,
        "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE" | "THREAD_UPDATE" => vec![News::Channel(read::<WireChannel>(text)?.channel(Id::NONE, &mut people))],
        "CHANNEL_DELETE" | "THREAD_DELETE" => vec![News::ChannelGone(read::<Only>(text)?.id)],
        "GUILD_CREATE" | "GUILD_UPDATE" => {
            let mut guild: Guild = read(text)?;
            let guests: Vec<_> = std::mem::take(&mut guild.voice_states.0).into_iter().map(|guest| guest.guest(&mut people)).collect();
            let server = (!guild.unavailable).then(|| News::Server(guild.server(me, &mut people)));
            server.into_iter().chain(guests.into_iter().map(|(who, guest)| News::Guest(who, guest))).collect()
        }
        "GUILD_DELETE" => read::<Only>(text).filter(|only| !only.unavailable).map(|only| vec![News::ServerGone(only.id)])?,
        "RELATIONSHIP_ADD" | "RELATIONSHIP_REMOVE" => {
            let relation: Relation = read(text)?;
            let is_now = |kind| relation.kind == kind && name.ends_with("ADD");
            let waits = if is_now(ASKS) { Some(true) } else { is_now(ASKED).then_some(false) };
            let news = vec![News::Blocked(relation.id, is_now(BLOCKED)), News::Friend(relation.id, is_now(FRIEND)), News::Waiting(relation.id, waits)];
            people.extend(relation.user.map(User::person));
            news
        }
        "READY_SUPPLEMENTAL" => {
            let later: Later = read(text)?;
            let merged = later.merged_presences;
            let moods = merged.guilds.into_iter().chain([merged.friends]).flat_map(|list| list.0).map(WireMood::mood).map(|(id, mood)| News::Mood(id, mood));
            let guests = later.guilds.0.into_iter().flat_map(|server| server.voice_states.0).map(|guest| guest.guest(&mut people)).map(|(who, guest)| News::Guest(who, guest));
            moods.chain(guests).collect()
        }
        "VOICE_STATE_UPDATE" => {
            let (who, guest) = read::<WireGuest>(text)?.guest(&mut people);
            vec![News::Guest(who, guest)]
        }
        "CALL_CREATE" | "CALL_UPDATE" => {
            let ring: Ring = read(text)?;
            let guests = ring.voice_states.0.into_iter().map(|guest| guest.guest(&mut people)).map(|(who, guest)| News::Guest(who, Guest { channel: ring.channel_id, ..guest }));
            std::iter::once(News::Ring(ring.channel_id, ring.ringing)).chain(guests).collect()
        }
        "CALL_DELETE" => vec![News::Ring(read::<Ring>(text)?.channel_id, Vec::new())],
        "GUILD_MEMBERS_CHUNK" => {
            people.extend(read::<Members>(text)?.members.0.into_iter().filter_map(|member| member.user).map(User::person));
            Vec::new()
        }
        "GUILD_MEMBER_LIST_UPDATE" => {
            let list: Crowded = read(text)?;
            let mut line = |item: Item| match (item.group, item.member) {
                (Some(group), _) => Some(Told::Group(group.id, group.count)),
                (None, Some(member)) => {
                    let (who, person) = member.user?.person();
                    let mood = member.presence.map(|presence| presence.mood().1).unwrap_or_default();
                    people.insert(who, person);
                    Some(Told::One(who, member.nick, mood, member.roles))
                }
                _ => None,
            };
            let shift = |op: Op| match (op.op.as_str(), op.range) {
                ("SYNC", Some((from, _))) => Some(Shift::All(from, op.items.0.into_iter().filter_map(&mut line).collect())),
                ("INVALIDATE", Some((from, to))) => Some(Shift::Lost(from, to)),
                ("INSERT", _) => Some(Shift::New(op.index, line(op.item?)?)),
                ("UPDATE", _) => Some(Shift::In(op.index, line(op.item?)?)),
                ("DELETE", _) => Some(Shift::Out(op.index)),
                _ => None,
            };
            let count = list.groups.0.iter().map(|group| group.count as usize + 1).sum();
            vec![News::Crowd(list.guild_id, count, list.ops.0.into_iter().filter_map(shift).collect())]
        }
        "CHANNEL_RECIPIENT_ADD" | "CHANNEL_RECIPIENT_REMOVE" => {
            let one: Joined = read(text)?;
            let (who, person) = one.user.person();
            people.insert(who, person);
            vec![News::Joined(one.channel_id, who, name.ends_with("ADD"))]
        }
        "USER_GUILD_SETTINGS_UPDATE" => {
            let loudness: Loudness = read(text)?;
            let server = (loudness.guild_id != Id::NONE).then_some(News::Quiet(loudness.guild_id, loudness.muted));
            server.into_iter().chain(loudness.channel_overrides.iter().map(|c| News::Quiet(c.channel_id, c.muted))).collect()
        }
        "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
            let given: Given = read(text)?;
            let (id, role) = given.role?.role();
            vec![News::Role(given.guild_id, id, Some(role))]
        }
        "GUILD_ROLE_DELETE" => read::<Given>(text).map(|given| vec![News::Role(given.guild_id, given.role_id, None)])?,
        "GUILD_EMOJIS_UPDATE" => read::<Lettered>(text).map(|own| vec![News::Letters(own.guild_id, own.emojis.0.into_iter().map(Emoji::letter).collect())])?,
        "PRESENCE_UPDATE" => vec![read::<WireMood>(text)?.mood()].into_iter().map(|(id, mood)| News::Mood(id, mood)).collect(),
        "USER_UPDATE" => vec![read::<User>(text)?.person()].into_iter().map(|(id, person)| News::Person(id, person)).collect(),
        _ => return None,
    };
    list.extend(people.into_iter().map(|(id, person)| News::Person(id, person)));
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: &str = r#"{"v":9,"user":{"id":"5","username":"me","global_name":"Mo","avatar":null},"session_id":"s","resume_gateway_url":"wss://g",
        "users":[{"id":"6","username":"ann","global_name":"Ann","avatar":"abc"}],
        "guilds":[{"id":"1","data_mode":"full","properties":{"name":"Club","icon":"i","owner_id":"9"},"roles":[{"id":"1","permissions":"3072"}],
            "channels":[{"id":"11","type":0,"name":"talk","position":1,"last_message_id":"300","permission_overwrites":[]},{"id":"12","type":"broken"}],"members":[]},
            {"id":"2","unavailable":true}],
        "merged_members":[[{"user_id":"5","roles":["1"]}],[]],
        "private_channels":[{"id":"20","type":1,"recipient_ids":["6"],"last_message_id":"200"},{"id":"21","type":3,"recipient_ids":["6"],"last_message_id":"900"}],
        "read_state":{"version":1,"partial":false,"entries":[{"id":"11","last_message_id":"250","mention_count":2},{"id":"1","read_state_type":1,"last_message_id":0}]},
        "user_guild_settings":{"entries":[{"guild_id":"1","muted":false,"channel_overrides":[{"channel_id":"20","muted":true}]}]},"user_settings":null,"relationships":[{"id":"8","type":2},{"id":"6","type":1}]}"#;

    const OLD: &str = r#"{"user":{"id":"5","username":"me"},"session_id":"s",
        "guilds":[{"id":"1","name":"Club","icon":null,"owner_id":"9","roles":[],"channels":[],"members":[{"user":{"id":"5","username":"me"},"roles":["7"]}]},{"id":"3","name":"First","owner_id":"5"}],
        "private_channels":[{"id":"20","type":1,"recipients":[{"id":"6","username":"ann","avatar":"abc"}],"last_message_id":null}],
        "read_state":[{"id":"11","last_message_id":"250","mention_count":2}],"user_guild_settings":[{"guild_id":null,"muted":true}],"user_settings":{"guild_folders":[{"guild_ids":["3"]},{"guild_ids":["1"]}]}}"#;

    #[test]
    fn both_ways_of_saying_hello_are_understood() {
        let (world, session) = ready(NEW).unwrap();
        assert_eq!((world.me, world.name(Id(5)), world.name(Id(6))), (Id(5), "Mo", "Ann"));
        assert_eq!((session.id.as_str(), session.address.as_str()), ("s", "wss://g"));
        assert_eq!((world.servers.len(), world.servers[0].name.as_str(), world.servers[0].channels.len()), (1, "Club", 1));
        assert_eq!(world.servers[0].mine, [Id(1)]);
        assert_eq!(world.chats[0].id, Id(21), "the newest conversation is first");
        assert_eq!(world.unread(&world.servers[0].channels[0]), (true, 2));
        assert!(world.quiet.contains(&Id(20)) && world.blocked.contains(&Id(8)) && !world.blocked.contains(&Id(6)));

        let (world, _) = ready(OLD).unwrap();
        assert_eq!(world.servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["First", "Club"]);
        assert_eq!((world.name(Id(6)), world.title(&world.chats[0]).as_str()), ("ann", "ann"));
        assert_eq!(world.servers[1].mine, [Id(7)]);
    }

    #[test]
    fn people_are_seen_as_they_are() {
        let text = r#"{"merged_presences":{"guilds":[[{"user_id":"7","status":"dnd","activities":[{"type":0,"name":"Quest"},{"type":4,"name":"Custom Status","state":"Busy bee"}]}],[]],
            "friends":[{"user_id":"6","status":"idle","activities":[{"type":2,"name":"Player","details":"A song"},{"type":"odd"}]},{"user_id":true}]}}"#;
        let list = news("READY_SUPPLEMENTAL", text, Id(5)).unwrap();
        let moods: Vec<_> = list.iter().filter_map(|news| if let News::Mood(id, mood) = news { Some((id.0, mood.presence, mood.doing.as_str())) } else { None }).collect();
        assert_eq!(moods, [(7, Presence::Busy, "Busy bee"), (6, Presence::Idle, "Listening to A song")]);

        let mut world = ready(NEW).unwrap().0;
        assert!(world.friends.contains(&Id(6)) && world.direct(Id(6)) == Some(Id(20)));
        list.into_iter().for_each(|news| world.take(news));
        assert_eq!((world.mood(Id(6)).presence, world.moods.contains_key(&Id(7))), (Presence::Idle, false), "only people who are seen here are kept");
        assert_eq!((world.friends(true), world.friends(false)), (vec![Id(6)], vec![Id(6)]));
        let same = Mood { presence: Presence::Idle, doing: "Listening to A song".into() };
        assert!(!world.is_new_mood(Id(6), &same) && world.is_new_mood(Id(6), &Mood::default()) && !world.is_new_mood(Id(7), &Mood::default()));

        let Some(News::Mood(who, mood)) = news("PRESENCE_UPDATE", r#"{"user":{"id":"6"},"status":"offline","activities":[],"guild_id":"1"}"#, Id(5)).and_then(|mut list| list.pop()) else { panic!() };
        world.take(News::Mood(who, mood));
        assert_eq!((world.friends(true), world.friends(false)), (vec![], vec![Id(6)]));
        for news in news("RELATIONSHIP_REMOVE", r#"{"id":"6","type":1}"#, Id(5)).unwrap() {
            world.take(news);
        }
        assert!(world.friends.is_empty() && !world.blocked.contains(&Id(6)));
    }

    #[test]
    fn folders_and_profiles_are_read() {
        let folders = r#""user_settings":{"guild_folders":[{"id":null,"name":null,"color":null,"guild_ids":["3"]},{"id":-5,"name":"Fun","color":255,"guild_ids":["1"]}]}"#;
        let (world, _) = ready(&NEW.replace(r#""user_settings":null"#, folders)).unwrap();
        assert_eq!(world.folders, [Folder { id: -5i64 as u64, name: "Fun".into(), color: Some(255), servers: vec![Id(1)] }]);
        let text = br#"{"user":{"id":"6","username":"ann","bio":"old","banner":null,"accent_color":7},"user_profile":{"bio":"Hello","accent_color":null,"banner":"b"},"mutual_guilds":[{"id":"1","nick":null}],"mutual_friends_count":2}"#;
        assert_eq!(profile(text), Some(Profile { about: "Hello".into(), color: Some(7), banner: "b".into(), servers: vec![Id(1)], friends: 2 }));
        assert_eq!(profile(br#"{"user":{"id":"6"},"user_profile":null}"#), Some(Profile::default()));
    }

    #[test]
    fn a_message_is_read_in_full() {
        let text = r#"{"id":"100","channel_id":"11","author":{"id":"6","username":"ann","global_name":"Ann","avatar":"abc"},"member":{"nick":"Annie","roles":[]},
            "content":"look <@5>","timestamp":"2026","edited_timestamp":null,"type":19,"mentions":[{"id":"5","username":"me"}],"nonce":"77",
            "attachments":[{"id":"1","filename":"a.png","size":5,"url":"https://a","proxy_url":"https://b","width":40,"height":30,"content_type":"image/png"},{"id":"2","filename":"b.zip","size":9,"url":"https://c","content_type":"application/zip"}],
            "embeds":[{"type":"link","title":"T","description":"D","provider":{"name":"P"},"thumbnail":{"url":"https://t","width":8,"height":8},"fields":[{"name":"F","value":"V"}]}],
            "reactions":[{"count":3,"me":true,"emoji":{"id":null,"name":"x"}}],
            "referenced_message":{"id":"99","channel_id":"11","author":{"id":"5","username":"me"},"content":"what?","type":0}}"#;
        let Some(News::Message(m)) = news("MESSAGE_CREATE", text, Id(5)).and_then(|mut list| list.pop()) else { panic!() };
        assert_eq!((m.name.as_str(), m.text.as_str(), m.calls_me, m.token), ("Annie", "look <@5>", true, 77));
        assert_eq!(m.answers, Some(("me".into(), "what?".into())));
        assert_eq!((m.files[0].w, m.files[1].w, m.files[1].name.as_str()), (40, 0, "b.zip"));
        assert_eq!((m.cards[0].from.as_str(), m.cards[0].text.as_str()), ("P", "D\n**F**\nV"));
        assert_eq!(m.marks[0], Mark { emoji: "x".into(), id: Id::NONE, count: 3, is_mine: true });
        assert_eq!(m.called, [(Id(5), "me".to_string())]);
    }

    #[test]
    fn the_people_of_a_server_are_followed() {
        let (mut world, _) = ready(&NEW.replace(r#""permissions":"3072"}]"#, r#""permissions":"3072"},{"id":"7","name":"Helpers","color":255,"position":3}]"#)).unwrap();
        let mut tell = |name: &str, text: &str| news(name, text, Id(5)).unwrap().into_iter().for_each(|news| world.take(news));
        let member = |id: u32, name: &str, roles: &str| format!(r#"{{"member":{{"user":{{"id":"{id}","username":"{name}"}},"nick":null,"roles":[{roles}],"presence":{{"status":"idle","user":{{"id":"{id}"}},"activities":[]}}}}}}"#);
        let group = |id: &str, count: u32| format!(r#"{{"group":{{"id":"{id}","count":{count}}}}}"#);
        tell("GUILD_MEMBER_LIST_UPDATE", &format!(r#"{{"guild_id":"1","id":"everyone","groups":[{{"id":"7","count":1}},{{"id":"online","count":1}}],"ops":[{{"op":"SYNC","range":[0,99],"items":[{},{},{},{}]}}]}}"#, group("7", 1), member(6, "ann", "\"7\""), group("online", 1), member(8, "zed", "")));
        tell("GUILD_MEMBER_LIST_UPDATE", &format!(r#"{{"guild_id":"1","id":"everyone","groups":[{{"id":"7","count":1}},{{"id":"online","count":2}}],"ops":[{{"op":"UPDATE","index":2,"item":{}}},{{"op":"INSERT","index":3,"item":{}}},{{"op":"DELETE","index":900}},{{"op":"ODD"}}]}}"#, group("online", 2), member(9, "cat", "")));
        let seen: Vec<String> = world.crowd.lines.iter().map(|line| match line {
            Line::Unknown => "?".into(),
            Line::Group(name, count) => format!("{name} {count}"),
            Line::One { who, color, .. } => format!("{}{}", world.name(*who), if color.is_some() { " in colour" } else { "" }),
        }).collect();
        assert_eq!(seen, ["Helpers 1", "ann in colour", "Online 2", "cat", "zed"]);
    }

    #[test]
    fn requests_groups_and_silence_are_followed() {
        let (mut world, _) = ready(NEW).unwrap();
        let mut tell = |name: &str, text: &str| news(name, text, Id(5)).unwrap().into_iter().for_each(|news| world.take(news));
        tell("RELATIONSHIP_ADD", r#"{"id":"30","type":3,"user":{"id":"30","username":"new"}}"#);
        tell("RELATIONSHIP_ADD", r#"{"id":"31","type":4,"user":{"id":"31","username":"other"}}"#);
        tell("USER_GUILD_SETTINGS_UPDATE", r#"{"guild_id":"1","muted":true,"channel_overrides":[{"channel_id":"20","muted":false}]}"#);
        tell("GUILD_EMOJIS_UPDATE", r#"{"guild_id":"1","emojis":[{"id":"50","name":"wave","animated":true}]}"#);
        assert_eq!((world.waiting.get(&Id(30)), world.waiting.get(&Id(31))), (Some(&true), Some(&false)));
        assert!(world.quiet.contains(&Id(1)) && !world.quiet.contains(&Id(20)));
        assert_eq!(world.server(Id(1)).unwrap().letters, [Letter { id: Id(50), name: "wave".into(), moves: true }]);
        let mut tell = |name: &str, text: &str| news(name, text, Id(5)).unwrap().into_iter().for_each(|news| world.take(news));
        tell("RELATIONSHIP_ADD", r#"{"id":"30","type":1}"#);
        assert!(world.friends.contains(&Id(30)) && !world.waiting.contains_key(&Id(30)));
    }

    #[test]
    fn calls_are_followed() {
        let guest = r#"{"user_id":"6","channel_id":"12","session_id":"x","self_mute":true,"self_deaf":false,"mute":false,"deaf":false,"suppress":false,"self_video":false}"#;
        let (mut world, _) = ready(&NEW.replace(r#""members":[]},"#, &format!(r#""members":[],"voice_states":[{guest},{{"user_id":null}}]}},"#))).unwrap();
        assert_eq!(world.guests(Id(12)), [(Id(6), Guest { channel: Id(12), is_muted: true, ..Default::default() })]);
        let mut tell = |name: &str, text: &str| news(name, text, Id(5)).unwrap().into_iter().for_each(|news| world.take(news));
        tell("READY_SUPPLEMENTAL", r#"{"guilds":[{"id":"1","voice_states":[{"user_id":"8","channel_id":"12"}]}],"merged_presences":{}}"#);
        tell("GUILD_MEMBERS_CHUNK", r#"{"guild_id":"1","members":[{"user":{"id":"8","username":"zed"},"roles":[]}]}"#);
        tell("VOICE_STATE_UPDATE", r#"{"user_id":"6","channel_id":"12","guild_id":"1","session_id":"x","self_stream":true,"member":{"user":{"id":"6","username":"ann"}}}"#);
        tell("CALL_CREATE", r#"{"channel_id":"20","message_id":"1","region":"x","ringing":["5"],"voice_states":[{"user_id":"9","session_id":"q"}]}"#);
        assert_eq!(world.guests(Id(12)).iter().map(|(who, guest)| (world.name(*who), guest.is_seen, guest.is_muted)).collect::<Vec<_>>(), [("ann", true, false), ("zed", false, false)]);
        assert_eq!((world.caller(), world.guests(Id(20)).len()), (Some(Id(20)), 1));
        let mut tell = |name: &str, text: &str| news(name, text, Id(5)).unwrap().into_iter().for_each(|news| world.take(news));
        tell("CALL_UPDATE", r#"{"channel_id":"20","ringing":[]}"#);
        tell("VOICE_STATE_UPDATE", r#"{"user_id":"6","channel_id":null,"session_id":"x"}"#);
        assert_eq!((world.caller(), world.guests(Id(12)).len()), (None, 1));

        assert_eq!(own_place(guest, "x"), Some(Id(12)));
        assert_eq!(own_place(guest, "another PC"), None);
        let known = Entrance { guild_id: Id(1), token: "t".into(), endpoint: "a.discord.media:443".into(), ..Default::default() };
        assert_eq!(entrance(r#"{"token":"t","guild_id":"1","endpoint":"a.discord.media:443"}"#), Some(known));
        assert_eq!(entrance(r#"{"token":"t","guild_id":null,"channel_id":"20","endpoint":null}"#).unwrap().endpoint, "");
    }

    #[test]
    fn what_is_unknown_is_ignored() {
        assert!(news("SOMETHING_NEW", "{}", Id(5)).is_none());
        assert!(news("MESSAGE_CREATE", "{\"id\":true}", Id(5)).is_none());
        let joined = r#"{"id":"1","channel_id":"2","type":7,"author":{"id":"6","username":"ann"},"content":""}"#;
        let Some(News::Message(m)) = news("MESSAGE_CREATE", joined, Id(5)).and_then(|mut list| list.pop()) else { panic!() };
        assert_eq!((m.text.as_str(), m.is_note), ("ann is here now.", true));
    }
}
