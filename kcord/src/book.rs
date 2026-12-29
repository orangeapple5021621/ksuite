//! Pages about people, servers and what was pinned. Discord is only asked for them when they are opened.

use crate::model::{now, right, Id, Kind as Channels, Presence, Server, World};
use crate::panel::{Act, Kind, Panel, Piece};
use crate::plugins::OWN;
use kit::Input;
use serde_json::{json, Value};

/// The first number of what stands on a page. Plugins and the program's own choices use others.
const FIRST: u32 = 1000;

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    /// Asks to be friends with somebody.
    Friend,
    /// Goes into a server.
    Join,
    Status,
    Pins(Id),
    Threads(Id),
    /// Everybody in a conversation of several people, or those who could come into it.
    People(Id),
    /// Somebody, as they are in a server.
    Person(Id, Id),
    Server(Id),
    Invites(Id),
    Bans(Id),
    Roles(Id),
    Role(Id, Id),
    Letters(Id),
    Log(Id),
    /// Asks before something that can't be undone.
    Sure { what: String, yes: &'static str, ask: Box<Ask> },
}

/// What happens after Discord said yes.
#[derive(Clone, PartialEq, Debug)]
pub enum Then {
    /// The page is asked for again.
    Again,
    Leave,
    Turn(Page),
    /// The invitation that Discord answered with is copied.
    Invite,
}

/// Something that Discord is asked to do. `with` puts what is written in some field into it.
#[derive(Clone, PartialEq, Debug)]
pub struct Ask {
    pub method: &'static str,
    pub path: String,
    pub body: Option<Value>,
    pub with: Vec<(&'static str, usize)>,
    pub then: Then,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Deed {
    Turn(Page),
    Ask(Ask),
    Open(Id),
    Meet(Id),
    Copy(String),
    Appear(Presence),
    /// How this account is described, as the first field says.
    Say,
}

pub struct Book {
    pub page: Page,
    papers: Option<Vec<Result<Value, String>>>,
    pub panel: Panel,
    deeds: Vec<Deed>,
}

fn ask(method: &'static str, path: String, body: Option<Value>, then: Then) -> Ask {
    Ask { method, path, body, with: Vec::new(), then }
}

/// Makes an invitation into `channel` that works for a week.
pub fn invite(channel: Id) -> Ask {
    ask("POST", format!("/channels/{channel}/invites"), Some(json!({ "max_age": 604_800, "max_uses": 0 })), Then::Invite)
}

fn text<'a>(of: &'a Value, name: &str) -> &'a str {
    of[name].as_str().unwrap_or_default()
}

fn id(of: &Value, name: &str) -> Id {
    text(of, name).parse().map(Id).unwrap_or_default()
}

/// The name somebody goes by, out of what Discord tells about them.
fn called(user: &Value) -> &str {
    [text(user, "global_name"), text(user, "username")].into_iter().find(|name| !name.is_empty()).unwrap_or("Somebody")
}

/// The newest things in `list` of an answer that is a list itself or has one.
fn listed<'a>(paper: &'a Value, name: &str) -> &'a [Value] {
    paper.as_array().or_else(|| paper[name].as_array()).map_or(&[], Vec::as_slice)
}

pub const PRESENCES: [(Presence, &str); 4] = [(Presence::Online, "Online"), (Presence::Idle, "Idle"), (Presence::Busy, "Do not disturb"), (Presence::Offline, "Offline to others")];

const RIGHTS: [(&str, u64); 24] = [
    ("Everything", right::ADMIN),
    ("Change the server", right::SERVER),
    ("Change roles", right::ROLES),
    ("Change channels", 1 << 4),
    ("Send people out", right::KICK),
    ("Ban people", right::BAN),
    ("Send people on a break", 1 << 40),
    ("Read the audit log", right::LOG),
    ("Change emoji and stickers", right::EMOJI),
    ("Invite people", right::INVITE),
    ("See channels", right::SEE),
    ("Write messages", right::WRITE),
    ("Remove messages of others", right::TIDY),
    ("Pin messages", right::PIN),
    ("Send files", right::ATTACH),
    ("React", 1 << 6),
    ("Mention everyone", 1 << 17),
    ("Open threads", 1 << 35),
    ("Manage threads", right::THREADS),
    ("Join calls", right::JOIN),
    ("Speak in calls", 1 << 21),
    ("Mute others in calls", 1 << 22),
    ("Deafen others in calls", 1 << 23),
    ("Move people between calls", 1 << 24),
];

/// What was done, by the number in the audit log.
fn done(kind: u64) -> &'static str {
    match kind {
        1 => "changed the server",
        10 => "made a channel",
        11 => "changed a channel",
        12 => "deleted a channel",
        13..=15 => "changed who may use a channel",
        20 => "sent somebody out",
        21 => "removed people who were away for long",
        22 => "banned somebody",
        23 => "lifted a ban",
        24 => "changed somebody",
        25 => "changed somebody's roles",
        26 => "moved somebody to another call",
        27 => "sent somebody out of a call",
        28 => "added a bot",
        30 => "made a role",
        31 => "changed a role",
        32 => "deleted a role",
        40 => "made an invitation",
        41 | 42 => "changed an invitation",
        50..=52 => "changed a webhook",
        60 => "made an emoji",
        61 => "changed an emoji",
        62 => "deleted an emoji",
        72 | 73 => "deleted messages",
        74 => "pinned a message",
        75 => "unpinned a message",
        80..=82 => "changed an integration",
        90..=92 => "changed a sticker",
        110..=112 => "changed a thread",
        140..=145 => "changed or used an automatic rule",
        _ => "changed something",
    }
}

impl Page {
    pub fn title(&self, world: &World) -> String {
        let server = |id: Id| world.server(id).map_or("Server", |server| &server.name).to_string();
        match self {
            Page::Friend => "Add a friend".into(),
            Page::Join => "Join a server".into(),
            Page::Status => "How others see you".into(),
            Page::Pins(_) => "Pinned messages".into(),
            Page::Threads(_) => "Threads".into(),
            Page::People(_) => "People".into(),
            Page::Person(_, who) => world.name(*who).into(),
            Page::Server(of) => server(*of),
            Page::Invites(_) => "Invitations".into(),
            Page::Bans(_) => "Banned people".into(),
            Page::Roles(_) => "Roles".into(),
            Page::Role(of, role) => world.server(*of).and_then(|server| server.roles.get(role)).map_or("Role".into(), |role| role.name.clone()),
            Page::Letters(_) => "Emoji".into(),
            Page::Log(_) => "Audit log".into(),
            Page::Sure { .. } => "Are you sure?".into(),
        }
    }

    /// What has to be asked of Discord to show it.
    pub fn paths(&self) -> Vec<String> {
        match self {
            Page::Pins(channel) => vec![format!("/channels/{channel}/messages/pins?limit=50")],
            Page::Threads(channel) => vec![format!("/channels/{channel}/threads/archived/public?limit=50")],
            Page::Person(Id::NONE, who) => vec![format!("/users/@me/notes/{who}")],
            Page::Person(server, who) => vec![format!("/users/@me/notes/{who}"), format!("/guilds/{server}/members/{who}")],
            Page::Invites(server) => vec![format!("/guilds/{server}/invites")],
            Page::Bans(server) => vec![format!("/guilds/{server}/bans?limit=200")],
            Page::Letters(server) => vec![format!("/guilds/{server}/emojis")],
            Page::Log(server) => vec![format!("/guilds/{server}/audit-logs?limit=50")],
            _ => Vec::new(),
        }
    }

    /// Where the arrow beside the title leads.
    pub fn above(&self) -> Option<Page> {
        match self {
            Page::Invites(server) | Page::Bans(server) | Page::Roles(server) | Page::Letters(server) | Page::Log(server) => Some(Page::Server(*server)),
            Page::Role(server, _) => Some(Page::Roles(*server)),
            _ => None,
        }
    }
}

/// Puts a page together.
struct Pen<'a> {
    world: &'a World,
    panel: Panel,
    deeds: Vec<Deed>,
    fields: Vec<Input>,
}

impl Pen<'_> {
    fn put(&mut self, kind: Kind, deed: Option<Deed>) {
        let id = if deed.is_some() { FIRST + self.deeds.len() as u32 } else { 0 };
        self.deeds.extend(deed);
        self.panel.add(id, kind, Act::None);
    }

    fn say(&mut self, text: &str) {
        self.put(Kind::Label(text.into()), None);
    }

    fn head(&mut self, title: &str, below: &str) {
        self.put(Kind::Header { title: title.into(), below: below.into() }, None);
    }

    fn button(&mut self, label: &str, deed: Deed) {
        self.put(Kind::Button(label.into()), Some(deed));
    }

    fn switch(&mut self, label: &str, below: &str, is_on: bool, deed: Deed) {
        self.put(Kind::Switch { label: label.into(), below: below.into(), is_on }, Some(deed));
    }

    /// A field keeps what was written while the page is put together again.
    fn field(&mut self, hint: &str, begin: &str) {
        let input = if self.fields.is_empty() { Input::new(begin, begin.len()) } else { self.fields.remove(0) };
        let id = FIRST * 2 + self.panel.pieces.len() as u32;
        self.panel.add(id, Kind::Field { place: hint.into(), input }, Act::None);
    }

    /// A line with somebody or something, and what can be done with it at its end.
    fn row(&mut self, face: Option<Id>, title: &str, below: &str, deed: Option<Deed>, more: Option<(&'static str, Deed)>) {
        let face = face.map(|who| (who, self.world.people.get(&who).cloned().unwrap_or_else(|| crate::model::Person { name: title.into(), ..Default::default() })));
        let more = more.map(|(glyph, deed)| {
            self.deeds.push(deed);
            (glyph, FIRST + self.deeds.len() as u32 - 1)
        });
        self.put(Kind::Row { face, title: title.into(), below: below.into(), more, opens: deed.is_some() }, deed);
    }

    fn person(&mut self, who: Id, below: &str, more: Option<(&'static str, Deed)>) {
        let name = self.world.name(who).to_string();
        self.row(Some(who), &name, below, None, more);
    }
}

const TAKE_AWAY: &str = "\u{E74D}";
const ADD: &str = "\u{E710}";

impl Book {
    pub fn new(page: Page, world: &World) -> Self {
        let papers = page.paths().is_empty().then(Vec::new);
        let mut book = Self { page, papers, panel: Panel::default(), deeds: Vec::new() };
        book.write(world);
        book
    }

    pub fn is_waiting(&self) -> bool {
        self.papers.is_none()
    }

    pub fn take(&mut self, papers: Vec<Result<Value, String>>, world: &World) {
        self.papers = Some(papers);
        self.write(world);
    }

    /// The page as it is with what is known now.
    pub fn write(&mut self, world: &World) {
        let fields = std::mem::take(&mut self.panel.pieces).into_iter().filter_map(|piece| if let Kind::Field { input, .. } = piece.kind { Some(input) } else { None }).collect();
        let mut pen = Pen { world, panel: Panel::new(12.0, 22.0), deeds: Vec::new(), fields };
        match &self.papers {
            None => pen.say("One moment\u{2026}"),
            Some(papers) => put(&mut pen, &self.page, papers),
        }
        (self.panel, self.deeds) = (pen.panel, pen.deeds);
    }

    pub fn has(&self, piece: u32) -> bool {
        (FIRST..OWN).contains(&piece)
    }

    pub fn is_field(&self, piece: u32) -> bool {
        piece >= FIRST * 2
    }

    pub fn first_field(&self) -> u32 {
        self.panel.pieces.iter().find(|piece| matches!(piece.kind, Kind::Field { .. })).map_or(0, |piece| piece.id)
    }

    pub fn field(&mut self, piece: u32) -> Option<&mut Input> {
        self.panel.pieces.iter_mut().find(|known| known.id == piece).and_then(|piece| if let Kind::Field { input, .. } = &mut piece.kind { Some(input) } else { None })
    }

    /// What is written in the fields.
    pub fn written(&self) -> Vec<String> {
        self.panel.pieces.iter().filter_map(|piece| if let Kind::Field { input, .. } = &piece.kind { Some(input.text().trim().to_string()) } else { None }).collect()
    }

    pub fn deed(&self, piece: u32) -> Option<Deed> {
        let deed = self.deeds.get(piece.checked_sub(FIRST)? as usize)?.clone();
        let Deed::Ask(mut ask) = deed else { return Some(deed) };
        let written = self.written();
        for (name, at) in std::mem::take(&mut ask.with) {
            let word = written.get(at).cloned().unwrap_or_default();
            match name {
                "" => ask.path.push_str(&invitation(&word)),
                _ => ask.body.get_or_insert_with(|| json!({}))[name] = word.into(),
            }
        }
        Some(Deed::Ask(ask))
    }

    /// What the enter key stands for in a field: the button below it.
    pub fn usual(&self, field: u32) -> Option<Deed> {
        self.panel.pieces.iter().skip_while(|piece| piece.id != field).find(|piece: &&Piece| matches!(piece.kind, Kind::Button(_))).and_then(|piece| self.deed(piece.id))
    }
}

/// The word that is left of an invitation's address.
fn invitation(given: &str) -> String {
    given.trim_end_matches('/').rsplit('/').next().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
}

fn put(pen: &mut Pen, page: &Page, papers: &[Result<Value, String>]) {
    if let (Some(Err(problem)), false) = (papers.first(), matches!(page, Page::Person(..))) {
        return pen.say(problem);
    }
    let nothing = Value::Null;
    let paper = papers.first().and_then(|paper| paper.as_ref().ok()).unwrap_or(&nothing);
    let world = pen.world;
    let power = |server: Id| world.server(server).map_or(0, |server| server.power(world.me));
    match page {
        Page::Friend => {
            pen.say("They get a request, and you are friends once they accept it.");
            pen.field("Their name on Discord, like jonas.w", "");
            pen.button("Ask", Deed::Ask(Ask { with: vec![("username", 0)], ..ask("POST", "/users/@me/relationships".into(), Some(json!({ "discriminator": null })), Then::Leave) }));
        }
        Page::Join => {
            pen.field("An invitation, like discord.gg/abc123", "");
            pen.button("Join", Deed::Ask(Ask { with: vec![("", 0)], ..ask("POST", "/invites/".into(), Some(json!({})), Then::Leave) }));
        }
        Page::Status => {
            let now = crate::native::presence();
            for (presence, name) in PRESENCES {
                pen.switch(name, "", now == presence, Deed::Appear(presence));
            }
            pen.put(Kind::Line, None);
            pen.field("What are you doing?", &crate::native::words());
            pen.button("Tell others", Deed::Say);
        }
        Page::Pins(channel) => {
            let may = world.channel(*channel).is_some_and(|known| known.server == Id::NONE || world.may(known, right::PIN) || world.may(known, right::TIDY));
            let pins = listed(paper, "items");
            if pins.is_empty() {
                pen.say("Nothing is pinned here.");
            }
            for pin in pins {
                let message = if pin["message"].is_object() { &pin["message"] } else { pin };
                let (from, number) = (&message["author"], id(message, "id"));
                let words = if text(message, "content").is_empty() { "A picture or a file" } else { text(message, "content") };
                let words = crate::markup::plain(words, &crate::beside::Known(world));
                let below = format!("{}  \u{2022}  {words}", crate::time::full(number.time()));
                pen.row(Some(id(from, "id")), called(from), &below, None, may.then(|| ("\u{E77A}", Deed::Ask(ask("DELETE", format!("/channels/{channel}/messages/pins/{number}"), None, Then::Again)))));
            }
        }
        Page::Threads(channel) => {
            let Some((known, server)) = world.channel(*channel).and_then(|known| Some((known, world.server(known.server)?))) else { return };
            let open: Vec<_> = server.channels.iter().filter(|c| c.kind == Channels::Thread && c.parent == *channel).collect();
            let old = listed(paper, "threads");
            if open.is_empty() && old.is_empty() {
                pen.say("There are no threads here.");
            }
            let may = world.may(known, right::THREADS);
            for thread in open {
                let close = may.then(|| ("\u{E7B8}", Deed::Ask(ask("PATCH", format!("/channels/{}", thread.id), Some(json!({ "archived": true })), Then::Again))));
                pen.row(None, &thread.name, "Open", Some(Deed::Open(thread.id)), close);
            }
            for thread in old {
                let number = id(thread, "id");
                let back = Deed::Ask(ask("PATCH", format!("/channels/{number}"), Some(json!({ "archived": false })), Then::Again));
                pen.row(None, text(thread, "name"), &format!("Put away, begun {}", crate::time::full(number.time())), None, Some(("\u{E7A7}", back)));
            }
        }
        Page::People(channel) => {
            let Some(known) = world.channel(*channel) else { return };
            if known.kind == Channels::Crowd {
                pen.head("In here", "");
                for who in &known.people {
                    let out = Page::Sure { what: format!("{} will no longer see this conversation.", world.name(*who)), yes: "Take out", ask: Box::new(ask("DELETE", format!("/channels/{channel}/recipients/{who}"), None, Then::Turn(page.clone()))) };
                    pen.person(*who, "", Some((TAKE_AWAY, Deed::Turn(out))));
                }
                pen.put(Kind::Line, None);
            }
            pen.head("Add friends", if known.kind == Channels::Direct { "A new conversation begins. This one stays between the two of you." } else { "" });
            for who in world.friends(false).into_iter().filter(|who| !known.people.contains(who)) {
                let add = match known.kind {
                    Channels::Crowd => ask("PUT", format!("/channels/{channel}/recipients/{who}"), None, Then::Again),
                    _ => ask("POST", "/users/@me/channels".into(), Some(json!({ "recipients": known.people.iter().chain([&who]).map(Id::to_string).collect::<Vec<_>>() })), Then::Leave),
                };
                pen.person(who, "", Some((ADD, Deed::Ask(add))));
            }
        }
        Page::Person(server, who) => {
            pen.button("Write to them", Deed::Meet(*who));
            let relation = format!("/users/@me/relationships/{who}");
            let again = |method, body| Deed::Ask(ask(method, relation.clone(), body, Then::Again));
            let sure = |what: String, yes, method, body| Deed::Turn(Page::Sure { what, yes, ask: Box::new(ask(method, relation.clone(), body, Then::Turn(page.clone()))) });
            let name = world.name(*who);
            match (world.friends.contains(who), world.waiting.get(who), world.blocked.contains(who)) {
                _ if *who == world.me => {}
                (_, _, true) => pen.button("Unblock", again("DELETE", None)),
                (true, ..) => pen.button("End friendship", sure(format!("You and {name} will no longer be friends."), "End it", "DELETE", None)),
                (_, Some(true), _) => pen.button("Accept as friend", again("PUT", Some(json!({})))),
                (_, Some(false), _) => pen.button("Take request back", again("DELETE", None)),
                _ => pen.button("Add as friend", again("PUT", Some(json!({})))),
            }
            if *who != world.me && !world.blocked.contains(who) {
                pen.button("Block", sure(format!("{name} can no longer write to you, and you don't see what they write."), "Block", "PUT", Some(json!({ "type": 2 }))));
            }
            pen.button("Copy their number", Deed::Copy(who.to_string()));
            pen.head("Note", "Only you can see it.");
            pen.field("Something to remember about them", text(paper, "note"));
            pen.button("Save", Deed::Ask(Ask { with: vec![("note", 0)], ..ask("PUT", format!("/users/@me/notes/{who}"), None, Then::Leave) }));
            if let (Some(server), Some(Ok(member))) = (world.server(*server), papers.get(1)) {
                member_of(pen, page, server, *who, member);
            }
        }
        Page::Server(of) => {
            let Some(server) = world.server(*of) else { return };
            let has = |right: u64| server.power(world.me) & right != 0;
            if let (true, Some(first)) = (has(right::INVITE), server.listed(world.me).into_iter().find(|channel| channel.is_talk())) {
                pen.button("Copy a new invitation", Deed::Ask(invite(first.id)));
            }
            for (label, right, page) in [("Invitations", right::SERVER, Page::Invites(*of)), ("Roles", right::ROLES, Page::Roles(*of)), ("Emoji", right::EMOJI, Page::Letters(*of)), ("Banned people", right::BAN, Page::Bans(*of)), ("Audit log", right::LOG, Page::Log(*of))] {
                if has(right) {
                    pen.button(label, Deed::Turn(page));
                }
            }
            if has(right::SERVER) {
                pen.head("Name", "");
                pen.field("The name of the server", &server.name);
                pen.button("Change", Deed::Ask(Ask { with: vec![("name", 0)], ..ask("PATCH", format!("/guilds/{of}"), None, Then::Leave) }));
            }
            pen.put(Kind::Line, None);
            if server.owner == world.me {
                pen.say("This is your server. It can be deleted or given away in Discord's own app.");
            } else {
                let leave = ask("DELETE", format!("/users/@me/guilds/{of}"), Some(json!({ "lurking": false })), Then::Leave);
                pen.button("Leave the server", Deed::Turn(Page::Sure { what: format!("You can only come back to {} with a new invitation.", server.name), yes: "Leave", ask: Box::new(leave) }));
            }
        }
        Page::Invites(of) => {
            let invites = listed(paper, "invites");
            if invites.is_empty() {
                pen.say("There are no invitations.");
            }
            for invite in invites {
                let (code, uses) = (text(invite, "code"), invite["uses"].as_u64().unwrap_or(0));
                let below = format!("By {}, to #{}, used {uses} time{}", called(&invite["inviter"]), text(&invite["channel"], "name"), if uses == 1 { "" } else { "s" });
                let end = (power(*of) & right::SERVER != 0).then(|| (TAKE_AWAY, Deed::Ask(ask("DELETE", format!("/invites/{}", invitation(code)), None, Then::Again))));
                pen.row(None, &format!("discord.gg/{code}"), &below, Some(Deed::Copy(format!("https://discord.gg/{code}"))), end);
            }
        }
        Page::Bans(of) => {
            let bans = listed(paper, "bans");
            if bans.is_empty() {
                pen.say("Nobody is banned.");
            }
            for ban in bans {
                let user = &ban["user"];
                let lift = Deed::Turn(Page::Sure { what: format!("{} can come back with an invitation.", called(user)), yes: "Lift the ban", ask: Box::new(ask("DELETE", format!("/guilds/{of}/bans/{}", id(user, "id")), None, Then::Turn(page.clone()))) });
                let why = if text(ban, "reason").is_empty() { "Without a reason" } else { text(ban, "reason") };
                pen.row(Some(id(user, "id")), called(user), why, None, Some((TAKE_AWAY, lift)));
            }
        }
        Page::Roles(of) => {
            let Some(server) = world.server(*of) else { return };
            for (id, role) in ranked(server) {
                let name = if *id == *of { "Everyone" } else { &role.name };
                pen.row(None, name, if role.is_fixed { "Belongs to a program" } else { "" }, Some(Deed::Turn(Page::Role(*of, *id))), None);
            }
        }
        Page::Role(of, number) => {
            let Some((server, role)) = world.server(*of).and_then(|server| Some((server, server.roles.get(number)?))) else { return };
            let path = format!("/guilds/{of}/roles/{number}");
            let own = server.power(world.me);
            if own & right::ROLES == 0 || role.place >= server.rank(world.me, &server.mine) {
                pen.say("This role stands above yours, so you can only look at it.");
            }
            if number != of {
                pen.field("The name of the role", &role.name);
                pen.button("Change", Deed::Ask(Ask { with: vec![("name", 0)], ..ask("PATCH", path.clone(), None, Then::Again) }));
                pen.button("Delete", Deed::Turn(Page::Sure { what: format!("Everybody loses the role {}.", role.name), yes: "Delete", ask: Box::new(ask("DELETE", path.clone(), None, Then::Turn(Page::Roles(*of)))) }));
            }
            pen.head("May", "");
            for (name, right) in RIGHTS {
                let is_on = role.rights & right != 0;
                let rights = (role.rights ^ right).to_string();
                // Nobody can give away what they don't have.
                let below = if own & right == 0 { "You don't have this yourself." } else { "" };
                pen.switch(name, below, is_on, Deed::Ask(ask("PATCH", path.clone(), Some(json!({ "permissions": rights })), Then::Again)));
            }
        }
        Page::Letters(of) => {
            let letters = listed(paper, "emojis");
            if letters.is_empty() {
                pen.say("This server has no emoji of its own.");
            }
            for letter in letters {
                let below = if text(&letter["user"], "id").is_empty() { String::new() } else { format!("By {}", called(&letter["user"])) };
                let gone = Page::Sure { what: format!("The emoji {} disappears from every message.", text(letter, "name")), yes: "Delete", ask: Box::new(ask("DELETE", format!("/guilds/{of}/emojis/{}", id(letter, "id")), None, Then::Turn(page.clone()))) };
                pen.row(None, &format!(":{}:", text(letter, "name")), &below, None, Some((TAKE_AWAY, Deed::Turn(gone))));
            }
        }
        Page::Log(_) => {
            let people = listed(&paper["users"], "");
            for entry in listed(&paper["audit_log_entries"], "") {
                let who = id(entry, "user_id");
                let name = people.iter().find(|user| id(user, "id") == who).map_or("Somebody", called);
                let why = text(entry, "reason");
                let below = format!("{}{}{why}", crate::time::full(id(entry, "id").time().min(now())), if why.is_empty() { "" } else { "  \u{2022}  " });
                pen.row(Some(who), &format!("{name} {}", done(entry["action_type"].as_u64().unwrap_or(0))), &below, None, None);
            }
        }
        Page::Sure { what, yes, ask } => {
            pen.say(what);
            pen.button(yes, Deed::Ask(*ask.clone()));
            if let Then::Turn(back) = &ask.then {
                pen.button("Better not", Deed::Turn(back.clone()));
            }
        }
    }
}

/// The highest first, and what everybody has at the end.
fn ranked(server: &Server) -> Vec<(&Id, &crate::model::Role)> {
    let mut roles: Vec<_> = server.roles.iter().collect();
    roles.sort_by_key(|(id, role)| (std::cmp::Reverse(role.place), **id));
    roles
}

fn member_of(pen: &mut Pen, page: &Page, server: &Server, who: Id, member: &Value) {
    let (me, own) = (pen.world.me, server.power(pen.world.me));
    let has: Vec<Id> = listed(&member["roles"], "").iter().filter_map(|role| role.as_str()?.parse().ok().map(Id)).collect();
    let mine = server.rank(me, &server.mine);
    let name = pen.world.name(who).to_string();
    let path = format!("/guilds/{}/members/{who}", server.id);
    if own & right::ROLES != 0 {
        pen.head(&format!("Roles in {}", server.name), "");
        for (id, role) in ranked(server).into_iter().filter(|(id, role)| **id != server.id && !role.is_fixed && role.place < mine) {
            let is_on = has.contains(id);
            let roles: Vec<String> = has.iter().filter(|known| *known != id).chain((!is_on).then_some(id)).map(Id::to_string).collect();
            pen.switch(&role.name, "", is_on, Deed::Ask(ask("PATCH", path.clone(), Some(json!({ "roles": roles })), Then::Again)));
        }
    }
    if who == me || server.rank(who, &has) >= mine {
        return;
    }
    let sure = |what: String, yes, ask| Deed::Turn(Page::Sure { what, yes, ask: Box::new(ask) });
    if own & (right::KICK | right::BAN) != 0 {
        pen.put(Kind::Line, None);
    }
    if own & right::KICK != 0 {
        pen.button("Send out", sure(format!("{name} leaves {}, and can come back with an invitation.", server.name), "Send out", ask("DELETE", path, None, Then::Turn(page.clone()))));
    }
    if own & right::BAN != 0 {
        pen.button("Ban", sure(format!("{name} leaves {} and can't come back.", server.name), "Ban", ask("PUT", format!("/guilds/{}/bans/{who}", server.id), Some(json!({ "delete_message_seconds": 0 })), Then::Turn(page.clone()))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Role};

    fn world() -> World {
        let role = |name: &str, place, rights| Role { name: name.into(), place, rights, ..Default::default() };
        let server = Server {
            id: Id(1),
            name: "Club".into(),
            owner: Id(9),
            roles: [(Id(1), role("@everyone", 0, right::SEE | right::WRITE)), (Id(2), role("Helper", 5, right::ROLES | right::KICK | right::PIN)), (Id(3), role("Member", 2, 0)), (Id(4), role("Boss", 8, right::ADMIN))].into(),
            mine: vec![Id(2)],
            channels: vec![Channel { id: Id(10), server: Id(1), name: "general".into(), ..Default::default() }],
            ..Default::default()
        };
        World { me: Id(5), servers: vec![server], ..Default::default() }
    }

    fn labels(book: &Book) -> Vec<String> {
        let of = |piece: &Piece| match &piece.kind {
            Kind::Button(label) | Kind::Label(label) => Some(label.clone()),
            Kind::Switch { label, is_on, .. } => Some(format!("{label}: {is_on}")),
            Kind::Row { title, .. } => Some(title.clone()),
            _ => None,
        };
        book.panel.pieces.iter().filter_map(of).collect()
    }

    fn press(book: &Book, name: &str) -> Deed {
        let is_it = |piece: &&Piece| matches!(&piece.kind, Kind::Button(label) | Kind::Switch { label, .. } if label == name);
        book.deed(book.panel.pieces.iter().find(is_it).unwrap_or_else(|| panic!("{name} is not in {:?}", labels(book))).id).unwrap()
    }

    #[test]
    fn only_what_somebody_may_do_is_offered() {
        let world = world();
        let member = |roles: Value| vec![Err("nothing noted".into()), Ok(json!({ "roles": roles }))];
        let mut book = Book::new(Page::Person(Id(1), Id(7)), &world);
        assert_eq!((book.is_waiting(), labels(&book)), (true, vec!["One moment\u{2026}".to_string()]));
        book.take(member(json!(["3"])), &world);
        assert!(labels(&book).ends_with(&["Member: true".into(), "Send out".into()]), "{:?}", labels(&book));
        let Deed::Ask(asked) = press(&book, "Member") else { panic!() };
        assert_eq!((asked.path.as_str(), asked.body), ("/guilds/1/members/7", Some(json!({ "roles": [] }))));
        book.take(member(json!(["4"])), &world);
        assert!(!labels(&book).contains(&"Send out".to_string()), "nobody sends out who stands above them");
        assert_eq!(labels(&Book::new(Page::Server(Id(1)), &world)), ["Roles", "Leave the server"]);
        let note = book.first_field();
        book.field(note).unwrap().insert("kind");
        assert!(matches!(book.usual(note), Some(Deed::Ask(asked)) if asked.path == "/users/@me/notes/7" && asked.body == Some(json!({ "note": "kind" }))));
    }

    #[test]
    fn what_is_written_goes_along() {
        let world = world();
        let mut book = Book::new(Page::Join, &world);
        let field = book.first_field();
        assert!(book.is_field(field));
        book.field(field).unwrap().insert("https://discord.gg/abc-123/ ");
        let Some(Deed::Ask(asked)) = book.usual(field) else { panic!() };
        assert_eq!(asked.path, "/invites/abc-123");
        book.write(&world);
        assert_eq!(book.written(), ["https://discord.gg/abc-123/"], "writing the page again keeps it");
        let mut friend = Book::new(Page::Friend, &world);
        let field = friend.first_field();
        friend.field(field).unwrap().insert("jonas.w");
        let Some(Deed::Ask(asked)) = friend.usual(field) else { panic!() };
        assert_eq!(asked.body, Some(json!({ "discriminator": null, "username": "jonas.w" })));
        assert_eq!(invitation("../../users/@me"), "me", "nothing leads elsewhere");
    }

    #[test]
    fn a_right_is_switched_alone() {
        let world = world();
        let book = Book::new(Page::Role(Id(1), Id(3)), &world);
        let Deed::Ask(asked) = press(&book, "Write messages") else { panic!() };
        assert_eq!(asked.body, Some(json!({ "permissions": "2048" })));
        assert_eq!(labels(&Book::new(Page::Roles(Id(1)), &world)), ["Boss", "Helper", "Member", "Everyone"]);
    }

    #[test]
    fn answers_of_all_kinds_are_shown() {
        let world = world();
        let show = |page: Page, paper: Value| {
            let mut book = Book::new(page, &world);
            book.take(vec![Ok(paper)], &world);
            labels(&book)
        };
        let message = json!({ "id": "1", "content": "Rules", "author": { "id": "7", "username": "ann" } });
        assert_eq!(show(Page::Pins(Id(10)), json!({ "items": [{ "message": message }], "has_more": false })), ["ann"]);
        assert_eq!(show(Page::Pins(Id(10)), json!([message])), ["ann"]);
        assert_eq!(show(Page::Bans(Id(1)), json!([])), ["Nobody is banned."]);
        assert_eq!(show(Page::Log(Id(1)), json!({ "audit_log_entries": [{ "id": "1", "user_id": "7", "action_type": 22 }], "users": [{ "id": "7", "username": "ann" }] })), ["ann banned somebody"]);
        for page in [Page::Pins(Id(10)), Page::Threads(Id(10)), Page::Invites(Id(1)), Page::Letters(Id(1)), Page::Log(Id(1)), Page::Bans(Id(1))] {
            [json!(null), json!({}), json!([null, 5, {}]), json!("odd")].into_iter().for_each(|odd| _ = show(page.clone(), odd));
        }
    }
}
