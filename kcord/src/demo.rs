//! People and messages that don't exist, for pictures and tests.

use crate::model::*;
use std::collections::HashMap;

const MINUTE: u64 = 60_000;

fn person(name: &str) -> Person {
    Person { name: name.into(), handle: name.to_lowercase().replace(' ', ""), ..Default::default() }
}

fn channel(id: u64, server: u64, kind: Kind, name: &str, parent: u64, place: i32) -> Channel {
    Channel { id: Id(id), server: Id(server), kind, name: name.into(), parent: Id(parent), place, last: Id(500 + id), ..Default::default() }
}

const ME: Id = Id(1 << 22);
pub const MIRA: Id = Id(2 << 22);
const JONAS: Id = Id(3 << 22);
const LEE: Id = Id(4 << 22);
const HELPER: Id = Id(6 << 22);
const SAM: Id = Id(7 << 22);
pub const TALK: Id = Id(101);
pub const CHAT: Id = Id(201);

pub fn world() -> World {
    let mut people = HashMap::from([(ME, person("Robin")), (MIRA, person("Mira Holt")), (JONAS, person("Jonas")), (LEE, person("Lee Park")), (HELPER, Person { is_bot: true, ..person("Helper") })]);
    people.insert(SAM, person("Sam"));
    let club = vec![
        channel(100, 10, Kind::Heading, "Everyday", 0, 0),
        Channel { topic: "Everything that fits nowhere else".into(), ..channel(TALK.0, 10, Kind::Text, "general", 100, 0) },
        channel(102, 10, Kind::Text, "pictures", 100, 1),
        channel(103, 10, Kind::News, "news", 100, 2),
        channel(110, 10, Kind::Heading, "Games", 0, 1),
        channel(111, 10, Kind::Text, "looking-for-group", 110, 0),
        channel(112, 10, Kind::Text, "clips", 110, 1),
        channel(113, 10, Kind::Voice, "Lounge", 110, 2),
        channel(114, 10, Kind::Voice, "Quiet corner", 110, 3),
    ];
    let server = |id: u64, name: &str, channels| Server { id: Id(id), name: name.into(), channels, roles: HashMap::from([(Id(id), Role { rights: right::SEE | right::WRITE, ..Default::default() })]), ..Default::default() };
    let direct = |id: u64, who: &[Id], last: u64| Channel { people: who.to_vec(), last: Id(last), kind: if who.len() == 1 { Kind::Direct } else { Kind::Crowd }, ..channel(id, 0, Kind::Direct, "", 0, 0) };
    let mut reads: HashMap<Id, Read> = club.iter().map(|c| (c.id, Read { last: c.last, calls: 0 })).collect();
    reads.insert(Id(103), Read { last: Id(1), calls: 0 });
    reads.insert(Id(112), Read { last: Id(1), calls: 2 });
    let chats = vec![direct(CHAT.0, &[MIRA], 900), direct(202, &[JONAS, LEE], 800), direct(203, &[LEE], 700), direct(204, &[SAM], 600)];
    reads.extend(chats.iter().map(|c| (c.id, Read { last: c.last, calls: 0 })));
    reads.insert(Id(204), Read { last: Id(1), calls: 1 });
    let mut world = World {
        me: ME,
        people,
        servers: vec![server(10 << 22 | 10, "The Club", Vec::new()), server(11 << 22, "Pixel Workshop", vec![channel(301, 11 << 22, Kind::Text, "ideas", 0, 0)]), server(13 << 22, "Night Owls", Vec::new()), server(15 << 22, "Garden", Vec::new()), server(17 << 22, "Moon Base", Vec::new())],
        chats,
        reads,
        folders: vec![Folder { id: 1, name: "Evening".into(), color: Some(0x3DB48A), servers: vec![Id(13 << 22), Id(15 << 22), Id(17 << 22)] }],
        friends: [MIRA, JONAS, LEE, SAM].into(),
        moods: [(MIRA, Presence::Online, "Playing Example Quest"), (JONAS, Presence::Busy, "Not before eight"), (LEE, Presence::Idle, ""), (SAM, Presence::Offline, "")].into_iter().map(|(who, presence, doing)| (who, Mood { presence, doing: doing.into() })).collect(),
        profiles: [(MIRA, Profile { about: "Draws maps and drinks too much tea.\nAsk me about **frame times**.".into(), color: Some(0x8FB8DE), servers: vec![Id(11 << 22), Id(13 << 22)], friends: 3, ..Default::default() })].into(),
        ..Default::default()
    };
    world.servers[0].channels = club;
    let id = world.servers[0].id;
    world.servers[0].channels.iter_mut().for_each(|channel| channel.server = id);
    let talk = Talk { messages: messages(&world, TALK).into(), is_whole: true, typing: vec![(MIRA, u64::MAX)] };
    world.talks.insert(TALK, talk);
    let talk = Talk { messages: messages(&world, CHAT).into(), is_whole: true, typing: Vec::new() };
    world.talks.insert(CHAT, talk);
    world
}

/// Lets a few of them be in a call. Returns where.
#[cfg(feature = "rehearse")]
pub fn call(world: &mut World) -> (Id, Id) {
    let (server, channel) = (world.servers[0].id, Id(113));
    let guest = |is_muted, is_seen| Guest { channel, is_muted, is_seen, is_deaf: false };
    world.guests = [(ME, guest(false, false)), (JONAS, guest(true, false)), (LEE, guest(false, true))].into();
    world.speaking = [LEE].into();
    world.servers[0].channels.iter_mut().filter(|one| one.id == Id(114)).for_each(|one| one.limit = 4);
    (server, channel)
}

#[cfg(feature = "rehearse")]
pub fn chat_call(world: &mut World) {
    let guest = |is_muted| Guest { channel: CHAT, is_muted, ..Default::default() };
    world.guests = [(ME, guest(true)), (MIRA, guest(false))].into();
    world.speaking = [MIRA].into();
}

fn messages(world: &World, channel: Id) -> Vec<Message> {
    let now = now();
    let mut count = 0;
    let mut say = |ago: u64, from: Id, text: &str| {
        count += 1;
        Message { id: Id(Id::at(now - ago * MINUTE).0 | count), channel, from, name: world.name(from).into(), text: text.into(), ..Default::default() }
    };
    let mark = |emoji: &str, count, is_mine| Mark { emoji: emoji.into(), id: Id::NONE, count, is_mine };
    vec![
        say(1500, JONAS, "Anyone up for a round tonight?"),
        Message { marks: vec![mark("\u{1F44D}", 3, true), mark("\u{1F525}", 1, false)], ..say(1498, LEE, "Yes! **After eight** works for me. I still have to finish the map though, so don't wait if I'm late \u{1F605}") },
        say(1497, LEE, "Bring snacks"),
        Message { is_note: true, ..say(80, MIRA, "Mira Holt is here now.") },
        Message { answers: Some(("Lee Park".into(), "Yes! **After eight** works for me.".into())), ..say(52, MIRA, "Same. I fixed the thing with the *frame times* by the way:\n```rs\nfn frame(&mut self, dt: f32) -> bool {\n    self.spring.step(dt, 0.3, 0.9)\n}\n```\nNow it only draws while something moves.") },
        say(50, MIRA, "> does it use less power?\nMuch less. Details are at https://example.com/notes and in <#102>"),
        Message { files: vec![Attached { name: "map-draft-3.zip".into(), size: 18_400_000, ..Default::default() }], ..say(31, JONAS, "Here is the current state, ||the ending is a surprise||") },
        Message { calls_me: true, called: vec![(ME, "Robin".into())], ..say(12, JONAS, "<@4194304> can you have a look at the `lighting` before eight?") },
        Message { is_edited: true, ..say(9, ME, "On it") },
        Message {
            cards: vec![Card { from: "Example Notes".into(), title: "How springs make a window feel alive".into(), text: "A short piece about motion that starts fast and ends softly.".into(), address: "https://example.com/springs".into(), color: 0xFF7A1A, picture: None }],
            ..say(2, ME, "This helped me: https://example.com/springs")
        },
        say(1, LEE, "\u{1F60D}\u{1F525}"),
    ]
}
/// The people of the server that is open.
pub fn crowd(world: &mut World) {
    let one = |who: Id, name: &str, presence, doing: &str, color: Option<u32>| Line::One { who, name: name.into(), mood: Mood { presence, doing: doing.into() }, color };
    world.crowd = Crowd {
        server: world.servers[0].id,
        lines: vec![
            Line::Group("Hosts".into(), 1),
            one(MIRA, "", Presence::Online, "Playing Example Quest", Some(0xE67E22)),
            Line::Group("Online".into(), 2),
            one(JONAS, "Jonas the Builder", Presence::Busy, "Not before eight", Some(0x2ECC71)),
            one(LEE, "", Presence::Idle, "", None),
            Line::Group("Offline".into(), 3),
            one(SAM, "", Presence::Offline, "", None),
            Line::Unknown,
            Line::Unknown,
        ],
    };
}

