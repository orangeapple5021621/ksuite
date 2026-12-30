//! Everything the program asks Discord to do or to hand over.

use crate::book::{Ask, Page};
use crate::home;
use crate::key::Key;
use crate::model::{Id, Mark, Message, News, State};
use crate::net::{ask, Answer, Piece};
use crate::post::{Lane, Post, Told};
use crate::veil::Veil;
use crate::wire;
use serde::Deserialize;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Messages that are loaded at once.
pub const PAGE: usize = 50;
/// What an answer may be long.
const LONGEST: usize = 8 << 20;
const NO_LINE: &str = "Discord can't be reached.";

#[derive(Clone)]
pub struct Hand {
    key: Key,
    me: Id,
    post: Post,
    /// Messages go out in their order; files don't hold them up.
    words: Lane,
    files: Lane,
    looks: Lane,
}

/// A message on its way.
#[derive(Clone, Default)]
pub struct Letter {
    pub channel: Id,
    pub text: String,
    pub answers: Id,
    pub files: Vec<PathBuf>,
    pub token: u64,
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A text as it has to stand in an address.
fn escaped(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Why Discord said no, in words.
fn refusal(answer: &Answer) -> String {
    #[derive(Deserialize, Default)]
    struct No {
        #[serde(default)]
        code: u32,
        #[serde(default)]
        message: String,
    }
    let no: No = serde_json::from_slice(&answer.body).unwrap_or_default();
    match (answer.status, no.code) {
        (_, 40002) => "Discord wants you to confirm your account first. Open Discord's own app for that.".into(),
        (_, 50007) => "This person doesn't take messages from you.".into(),
        (_, 50013 | 50001) => "You are not allowed to do that here.".into(),
        (_, 40005) | (413, _) => "This file is too large for Discord.".into(),
        (429, _) => "Too fast for Discord. Wait a moment.".into(),
        (401, _) => "Discord has ended this sign-in. Sign in again to go on.".into(),
        _ if String::from_utf8_lossy(&answer.body).contains("captcha") => "Discord wants to see that you are human. Do this once in Discord's own app.".into(),
        _ if !no.message.is_empty() => format!("Discord says: {}", no.message),
        (status, _) => format!("Discord refused this ({status})."),
    }
}

impl Hand {
    pub fn new(key: Key, me: Id, post: Post) -> Self {
        Self { key, me, post, words: Lane::new(1), files: Lane::new(1), looks: Lane::new(2) }
    }

    /// Asks once, and again after the time that Discord wants to be left alone.
    fn ask(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<Answer, String> {
        let headers = format!("Authorization: {}{}", self.key.show(), if body.is_some() { "\r\nContent-Type: application/json" } else { "" });
        let body = body.map(|body| body.to_string().into_bytes()).unwrap_or_default();
        for _ in 0..3 {
            let pieces = if body.is_empty() { Vec::new() } else { vec![Piece::Bytes(body.clone())] };
            let answer = ask(method, &home::ask(path), &headers, pieces, LONGEST, &|_| ()).map_err(|_| NO_LINE)?;
            #[derive(Deserialize)]
            struct Wait {
                retry_after: f32,
            }
            match (answer.status, serde_json::from_slice::<Wait>(&answer.body)) {
                (429, Ok(wait)) if wait.retry_after < 30.0 => std::thread::sleep(Duration::from_secs_f32(wait.retry_after.max(0.0) + 0.1)),
                (200..=299, _) => return Ok(answer),
                _ => return Err(refusal(&answer)),
            }
        }
        Err("Too fast for Discord. Wait a moment.".into())
    }

    /// Asks for something small whose answer only matters if it is a no.
    fn wish(&self, lane: &Lane, method: &'static str, path: String, body: Option<serde_json::Value>, tells: bool) {
        let own = self.clone();
        lane.add(move || {
            if let (Err(problem), true) = (own.ask(method, &path, body), tells) {
                own.post.tell(Told::Problem(problem));
            }
        });
    }

    /// The newest messages of a channel, or those before `before`.
    pub fn history(&self, channel: Id, before: Id) {
        let own = self.clone();
        self.looks.add(move || {
            let from = if before == Id::NONE { String::new() } else { format!("&before={before}") };
            let answer = own.ask("GET", &format!("/channels/{channel}/messages?limit={PAGE}{from}"), None);
            let messages = answer.and_then(|answer| wire::messages(&answer.body, own.me).ok_or_else(|| "Discord answered something unreadable.".into()));
            own.post.tell(Told::History { channel, before, messages });
        });
    }

    /// What `who` tells about themselves.
    pub fn profile(&self, who: Id) {
        let own = self.clone();
        self.looks.add(move || {
            let answer = own.ask("GET", &format!("/users/{who}/profile?with_mutual_guilds=true&with_mutual_friends_count=true"), None);
            let profile = answer.ok().and_then(|answer| wire::profile(&answer.body)).unwrap_or_default();
            own.post.tell(Told::News(News::Profile(who, profile)));
        });
    }

    /// Opens a conversation with somebody there is none with yet.
    pub fn meet(&self, who: Id) {
        let own = self.clone();
        self.words.add(move || {
            let answer = own.ask("POST", "/users/@me/channels", Some(serde_json::json!({ "recipients": [who.to_string()] })));
            match answer.and_then(|answer| wire::chat(&answer.body).ok_or_else(|| "Discord answered something unreadable.".into())) {
                Ok((chat, people)) => {
                    let id = chat.id;
                    people.into_iter().for_each(|(id, person)| own.post.tell(Told::News(News::Person(id, person))));
                    own.post.tell(Told::News(News::Channel(chat)));
                    own.post.tell(Told::Met(id));
                }
                Err(problem) => own.post.tell(Told::Problem(problem)),
            }
        });
    }

    pub fn send(&self, letter: Letter) {
        let own = self.clone();
        let lane = if letter.files.is_empty() { &self.words } else { &self.files };
        lane.add(move || {
            let (channel, token) = (letter.channel, letter.token);
            let message = own.deliver(letter).map(Box::new);
            own.post.tell(Told::Sent { channel, token, message });
        });
    }

    fn deliver(&self, letter: Letter) -> Result<Message, String> {
        let mut body = serde_json::json!({ "content": letter.text, "nonce": letter.token.to_string(), "tts": false });
        if letter.answers != Id::NONE {
            body["message_reference"] = serde_json::json!({ "channel_id": letter.channel.to_string(), "message_id": letter.answers.to_string() });
        }
        if !letter.files.is_empty() {
            body["attachments"] = self.bring(&letter)?;
        }
        let answer = self.ask("POST", &format!("/channels/{}/messages", letter.channel), Some(body))?;
        let message: wire::WireMessage = serde_json::from_slice(&answer.body).map_err(|_| "Discord answered something unreadable.")?;
        Ok(Message { token: letter.token, state: State::There, ..message.message(self.me) })
    }

    /// Brings the files to where Discord wants them, without holding any of them in memory.
    fn bring(&self, letter: &Letter) -> Result<serde_json::Value, String> {
        #[derive(Deserialize)]
        struct Place {
            upload_url: String,
            upload_filename: String,
        }
        #[derive(Deserialize)]
        struct Places {
            attachments: Vec<Place>,
        }
        let open = |path: &PathBuf| File::open(path).and_then(|mut file| Veil::of(&mut file).map(|veil| (file, veil))).map_err(|_| format!("{} can't be read.", name_of(path)));
        let files: Vec<(File, Veil)> = letter.files.iter().map(open).collect::<Result<_, _>>()?;
        let asked: Vec<_> = letter.files.iter().zip(&files).enumerate().map(|(id, (path, (_, veil)))| serde_json::json!({ "id": id.to_string(), "filename": name_of(path), "file_size": veil.len })).collect();
        let answer = self.ask("POST", &format!("/channels/{}/attachments", letter.channel), Some(serde_json::json!({ "files": asked })))?;
        let places: Places = serde_json::from_slice(&answer.body).map_err(|_| "Discord answered something unreadable.")?;
        let whole = files.iter().map(|(_, veil)| veil.len).sum::<u64>().max(1);
        let (mut before, mut brought) = (0, Vec::new());
        for (id, ((file, veil), place)) in files.into_iter().zip(places.attachments).enumerate() {
            let (last, size) = (std::cell::Cell::new(0), veil.len);
            let tell = |gone: u64| {
                let part = (before + gone) * 100 / whole;
                if last.replace(part) != part {
                    self.post.tell(Told::Sending { token: letter.token, part: part as f32 / 100.0 });
                }
            };
            // The key stays here: the place is not Discord's own.
            let answer = ask("PUT", &place.upload_url, "Content-Type: application/octet-stream", vec![Piece::File(file, veil)], LONGEST, &tell).map_err(|_| NO_LINE)?;
            if !(200..300).contains(&answer.status) {
                return Err(refusal(&answer));
            }
            before += size;
            brought.push(serde_json::json!({ "id": id.to_string(), "filename": name_of(&letter.files[id]), "uploaded_filename": place.upload_filename }));
        }
        Ok(brought.into())
    }

    pub fn edit(&self, channel: Id, message: Id, text: &str) {
        self.wish(&self.words, "PATCH", format!("/channels/{channel}/messages/{message}"), Some(serde_json::json!({ "content": text })), true);
    }

    pub fn delete(&self, channel: Id, message: Id) {
        self.wish(&self.words, "DELETE", format!("/channels/{channel}/messages/{message}"), None, true);
    }

    pub fn mark(&self, channel: Id, message: Id, mark: &Mark, on: bool) {
        let emoji = if mark.id == Id::NONE { escaped(&mark.emoji) } else { format!("{}:{}", escaped(&mark.emoji), mark.id) };
        self.wish(&self.words, if on { "PUT" } else { "DELETE" }, format!("/channels/{channel}/messages/{message}/reactions/{emoji}/@me"), None, true);
    }

    /// Fetches what a page shows.
    pub fn look(&self, page: Page) {
        let own = self.clone();
        self.looks.add(move || {
            let papers = page.paths().iter().map(|path| own.ask("GET", path, None).and_then(|answer| serde_json::from_slice(&answer.body).map_err(|_| "Discord answered something unreadable.".into()))).collect();
            own.post.tell(Told::Papers(page, papers));
        });
    }

    /// Does what was asked for on a page.
    pub fn act(&self, page: Page, asked: Ask) {
        let own = self.clone();
        self.words.add(move || {
            let answer = own.ask(asked.method, &asked.path, asked.body).map(|answer| serde_json::from_slice(&answer.body).unwrap_or_default());
            own.post.tell(Told::Acted(page, asked.then, answer));
        });
    }

    /// Answers somebody who wants to be friends. A no also takes back what was asked from here, and unblocks.
    pub fn answer(&self, who: Id, is_yes: bool) {
        let body = is_yes.then(|| serde_json::json!({}));
        self.wish(&self.words, if is_yes { "PUT" } else { "DELETE" }, format!("/users/@me/relationships/{who}"), body, true);
    }

    pub fn pin(&self, channel: Id, message: Id) {
        self.wish(&self.words, "PUT", format!("/channels/{channel}/messages/pins/{message}"), None, true);
    }

    /// Discord doesn't tell anymore what is new in a channel or a server.
    pub fn quiet(&self, server: Id, channel: Id, on: bool) {
        let body = if channel == Id::NONE { serde_json::json!({ "muted": on }) } else { serde_json::json!({ "channel_overrides": { channel.to_string(): { "muted": on } } }) };
        let server = if server == Id::NONE { "@me".into() } else { server.to_string() };
        self.wish(&self.words, "PATCH", format!("/users/@me/guilds/{server}/settings"), Some(body), true);
    }

    /// Takes a conversation out of the list, or leaves it if it is one of several people.
    pub fn close(&self, channel: Id) {
        self.wish(&self.words, "DELETE", format!("/channels/{channel}"), None, true);
    }

    pub fn typing(&self, channel: Id) {
        self.wish(&self.looks, "POST", format!("/channels/{channel}/typing"), None, false);
    }

    /// Lets the others in a conversation hear that somebody calls.
    pub fn ring(&self, channel: Id) {
        self.wish(&self.words, "POST", format!("/channels/{channel}/call/ring"), Some(serde_json::json!({ "recipients": null })), true);
    }

    /// Doesn't take a call.
    pub fn decline(&self, channel: Id) {
        self.wish(&self.words, "POST", format!("/channels/{channel}/call/stop-ringing"), Some(serde_json::json!({})), true);
    }

    pub fn read(&self, channel: Id, message: Id) {
        self.wish(&self.looks, "POST", format!("/channels/{channel}/messages/{message}/ack"), Some(serde_json::json!({ "token": null })), false);
    }

    /// Discord forgets the key.
    pub fn sign_out(&self) {
        self.wish(&self.words, "POST", "/auth/logout".into(), Some(serde_json::json!({ "provider": null, "voip_provider": null })), false);
    }

    /// Saves a file from a message into the folder for downloads.
    pub fn save(&self, address: String, name: String) {
        let post = self.post.clone();
        self.files.add(move || {
            post.tell(match crate::picture::save(&address, &name) {
                Some(path) => Told::Saved(path),
                None => Told::Problem(format!("{name} could not be saved.")),
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_said_in_words() {
        let say = |status, body: &str| refusal(&Answer { status, body: body.as_bytes().to_vec() });
        assert_eq!(say(403, r#"{"code":50007,"message":"Cannot send messages to this user"}"#), "This person doesn't take messages from you.");
        assert_eq!(say(400, r#"{"code":1,"message":"Odd."}"#), "Discord says: Odd.");
        assert_eq!(say(500, "<html>"), "Discord refused this (500).");
        assert_eq!(say(401, r#"{"code":0,"message":"401: Unauthorized"}"#), "Discord has ended this sign-in. Sign in again to go on.");
        assert!(say(400, r#"{"captcha_key":["captcha-required"]}"#).contains("human"));
    }

    #[test]
    fn emoji_fit_into_addresses() {
        assert_eq!(escaped("\u{2764}\u{fe0f}"), "%E2%9D%A4%EF%B8%8F");
        assert_eq!(escaped("party_time"), "party_time");
    }
}
