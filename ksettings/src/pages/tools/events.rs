//! What Windows and the programs wrote down about themselves, instead of `eventvwr.msc`. What happened again and
//! again stands there once, with how often it was.

use super::{ask, List};
use crate::dates;
use crate::rows::{Group, Row};
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::System::EventLog::*;

/// The name to choose, Windows' name, and the one within a sentence.
const LOGS: [(&str, &str, &str); 3] = [("Windows", "System", "Windows"), ("Programs", "Application", "programs"), ("Installing", "Setup", "the installer")];
/// Which of them are shown, and how Windows is asked for them.
const KINDS: [(&str, &str); 3] = [("Errors", "*[System[(Level=1 or Level=2)]]"), ("Errors and warnings", "*[System[(Level=1 or Level=2 or Level=3)]]"), ("Everything", "*")];
/// So many of the newest are looked at.
const MOST: usize = 400;

static LIST: List = List::new();
static CHOSEN: Mutex<(usize, usize)> = Mutex::new((0, 0));

/// Ends with its last use.
struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { EvtClose(self.0) };
    }
}

struct Event {
    source: String,
    number: u16,
    level: u8,
    /// The newest one, and how often it was.
    at: u64,
    count: usize,
    words: String,
}

pub fn read() -> Vec<Group> {
    let (log, kind) = *CHOSEN.lock().unwrap();
    let all = events(LOGS[log].1, KINDS[kind].1).unwrap_or_default();
    let rows: Vec<Row> = all.iter().filter(|event| LIST.fits(&format!("{} {} {}", event.source, event.number, event.words))).flat_map(rows).collect();
    let title = if rows.is_empty() { "Nothing to tell".into() } else { format!("The newest {} from {}", KINDS[kind].0.to_lowercase(), LOGS[log].2) };
    let name = LOGS[log].1;
    vec![
        Group::new("", vec![
            Row::pick("\u{E8A5}", "From", LOGS.map(|(name, ..)| name.into()).to_vec(), log, |i| CHOSEN.lock().unwrap().0 = i),
            Row::pick("\u{E71C}", "Show", KINDS.map(|(name, _)| name.into()).to_vec(), kind, |i| CHOSEN.lock().unwrap().1 = i),
            LIST.search("A program, a number or a word"),
        ]),
        Group::new(title, rows),
        Group::new("Tidy up", vec![Row::careful("\u{E74D}", format!("Empty what {} wrote down", LOGS[log].2), "Empty", move || ask(&["empty log", name])).note("Nothing else changes")]),
    ]
}

fn rows(event: &Event) -> Vec<Row> {
    let glyph = match event.level {
        1 | 2 => "\u{EA39}",
        3 => "\u{E7BA}",
        _ => "\u{E946}",
    };
    let often = if event.count > 1 { format!("  \u{B7}  {} times", event.count) } else { String::new() };
    let first = event.words.lines().next().unwrap_or_default().to_string();
    let title = event.source.trim_start_matches("Microsoft-Windows-").to_string();
    LIST.entry(&format!("{} {}", event.source, event.number), glyph, title, format!("{}{often}", dates::moment(event.at)), || {
        vec![
            Row::value("", "What happened", "").note(if event.words.is_empty() { "The program left no words for it".to_string() } else { event.words.clone() }),
            Row::value("", "Number", event.number.to_string()),
            Row::value("", "Written by", event.source.clone()),
        ]
    }).into_iter().enumerate().map(|(i, row)| if i == 0 && !first.is_empty() { let time = row.note.clone(); row.note(format!("{time}  \u{B7}  {first}")) } else { row }).collect()
}

/// What a part of Windows said last, and when.
pub fn last_words(source: &str) -> Option<String> {
    let last = events("System", &format!("*[System[Provider[@Name='{source}']]]")).ok()?.into_iter().next()?;
    Some(format!("{}: {}", dates::moment(last.at), last.words.lines().next()?))
}

/// When something was written down last, and how often it was.
pub fn last(log: &str, question: &str) -> Option<(u64, usize)> {
    let all = events(log, question).ok()?;
    Some((all.first()?.at, all.iter().map(|event| event.count).sum()))
}

/// What the events are about, which is the first thing that they name: each once, with its last time and how often it was.
pub fn named(log: &str, question: &str) -> Result<Vec<(String, u64, usize)>> {
    let mut all: Vec<(String, u64, usize)> = Vec::new();
    unsafe {
        let (words, shape) = (Handle(EvtCreateRenderContext(None, EvtRenderContextUser.0)?), Handle(EvtCreateRenderContext(None, EvtRenderContextSystem.0)?));
        each(log, question, |event| {
            let (Some(name), Some(Event { at, .. })) = (first_word(event, &words), about(event, &shape)) else { return };
            match all.iter_mut().find(|known| known.0.eq_ignore_ascii_case(&name)) {
                Some(known) => (known.1, known.2) = (known.1.max(at), known.2 + 1),
                None => all.push((name, at, 1)),
            }
        })?;
    }
    all.sort_by_key(|(_, at, _)| std::cmp::Reverse(*at));
    Ok(all)
}

unsafe fn first_word(event: &Handle, words: &Handle) -> Option<String> {
    // Some programs add what was in their memory, so the values have no largest size.
    let (mut used, mut count) = (0, 0);
    let _ = EvtRender(Some(words.0), event.0, EvtRenderEventValues.0, 0, None, &mut used, &mut count);
    let mut buffer = vec![0u64; used as usize / 8 + 1];
    EvtRender(Some(words.0), event.0, EvtRenderEventValues.0, size_of_val(buffer.as_slice()) as u32, Some(buffer.as_mut_ptr().cast()), &mut used, &mut count).ok()?;
    let values = std::slice::from_raw_parts(buffer.as_ptr().cast::<EVT_VARIANT>(), count as usize);
    let name = values.first().filter(|name| name.Type == EvtVarTypeString.0 as u32)?;
    name.Anonymous.StringVal.to_string().ok().filter(|name| !name.is_empty())
}

/// Goes through the newest events.
unsafe fn each(log: &str, question: &str, mut act: impl FnMut(&Handle)) -> Result<()> {
    let answer = Handle(EvtQuery(None, &HSTRING::from(log), &HSTRING::from(question), EvtQueryChannelPath.0 | EvtQueryReverseDirection.0)?);
    let mut looked = 0;
    loop {
        let (mut some, mut count) = ([0isize; 64], 0);
        if looked >= MOST || EvtNext(answer.0, &mut some, 2000, 0, &mut count).is_err() {
            return Ok(());
        }
        looked += count as usize;
        some[..count as usize].iter().for_each(|event| act(&Handle(EVT_HANDLE(*event))));
    }
}

/// The newest events, those of the same kind as one.
fn events(log: &str, question: &str) -> Result<Vec<Event>> {
    unsafe {
        let shape = Handle(EvtCreateRenderContext(None, EvtRenderContextSystem.0)?);
        let (mut all, mut places, mut sources) = (Vec::<Event>::new(), HashMap::new(), HashMap::new());
        each(log, question, |event| {
            let Some(mut new) = about(event, &shape) else { return };
            match places.get(&(new.source.clone(), new.number)) {
                Some(place) => {
                    let known: &mut Event = &mut all[*place];
                    (known.count, known.at) = (known.count + 1, known.at.max(new.at));
                }
                None => {
                    let source = sources.entry(new.source.clone()).or_insert_with(|| EvtOpenPublisherMetadata(None, &HSTRING::from(&new.source), None, 0, 0).ok().map(Handle));
                    new.words = source.as_ref().and_then(|source| words(source, event)).unwrap_or_default();
                    places.insert((new.source.clone(), new.number), all.len());
                    all.push(new);
                }
            }
        })?;
        // Windows hands them out as they were written down, which can be long after they happened.
        all.sort_by_key(|event| std::cmp::Reverse(event.at));
        Ok(all)
    }
}

unsafe fn about(event: &Handle, shape: &Handle) -> Option<Event> {
    // Windows puts the texts behind the values, which need their alignment.
    let mut buffer = [0u64; 1024];
    let (mut used, mut count) = (0, 0);
    EvtRender(Some(shape.0), event.0, EvtRenderEventValues.0, size_of_val(&buffer) as u32, Some(buffer.as_mut_ptr().cast()), &mut used, &mut count).ok()?;
    let values = std::slice::from_raw_parts(buffer.as_ptr().cast::<EVT_VARIANT>(), count as usize);
    let value = |which: EVT_SYSTEM_PROPERTY_ID| values.get(which.0 as usize).filter(|value| value.Type != 0);
    Some(Event {
        source: value(EvtSystemProviderName)?.Anonymous.StringVal.to_string().ok()?,
        number: value(EvtSystemEventID)?.Anonymous.UInt16Val,
        level: value(EvtSystemLevel).map_or(4, |value| value.Anonymous.ByteVal),
        at: value(EvtSystemTimeCreated)?.Anonymous.FileTimeVal,
        count: 1,
        words: String::new(),
    })
}

unsafe fn words(source: &Handle, event: &Handle) -> Option<String> {
    let mut used = 0;
    let _ = EvtFormatMessage(Some(source.0), Some(event.0), 0, None, EvtFormatMessageEvent.0, None, &mut used);
    let mut buffer = vec![0u16; used as usize];
    EvtFormatMessage(Some(source.0), Some(event.0), 0, None, EvtFormatMessageEvent.0, Some(&mut buffer), &mut used).ok()?;
    let text = String::from_utf16_lossy(&buffer);
    Some(text.trim_end_matches('\0').lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n"))
}

/// This runs with administrator rights.
pub fn empty(log: &str) -> bool {
    LOGS.iter().any(|(_, known, _)| *known == log) && unsafe { EvtClearLog(None, &HSTRING::from(log), None, 0) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_found_once_each() {
        let all = events("System", "*").unwrap();
        let kinds: std::collections::HashSet<_> = all.iter().map(|event| (&event.source, event.number)).collect();
        assert!(!all.is_empty() && kinds.len() == all.len() && all.iter().map(|event| event.count).sum::<usize>() >= all.len());
        assert!(all.iter().any(|event| !event.words.is_empty()) && all.windows(2).all(|two| two[0].at >= two[1].at));
        let source = &all.iter().find(|event| !event.words.is_empty()).unwrap().source;
        assert!(last_words(source).is_some() && last_words("no such source").is_none());
        assert_eq!(last("System", "*").map(|(at, _)| at), Some(all[0].at));
        assert!(events("no such log", "*").is_err() && named("no such log", "*").is_err() && !empty("no such log"));
    }
}
