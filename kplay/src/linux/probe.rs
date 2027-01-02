//! What `ffprobe` says about a file.

use crate::tags::Tags;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// How large a film is shown, and how many pictures it has in a second.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Film {
    pub w: u32,
    pub h: u32,
    pub rate: f32,
}

#[derive(Clone, Default, Debug)]
pub struct About {
    pub length: Duration,
    pub film: Option<Film>,
    pub sounds: Vec<String>,
    /// Words that lie in the file as text, by their number among all words in there.
    pub words: Vec<(u32, String)>,
    pub tags: Tags,
}

pub fn command(path: &Path) -> Option<Command> {
    let mut command = kit::ffmpeg::command("ffprobe")?;
    command.args(["-show_format", "-show_streams", "-of", "default"]).arg(path);
    Some(command)
}

impl About {
    pub fn read(text: &str) -> Option<Self> {
        let (mut streams, mut whole) = (Vec::new(), HashMap::new());
        let mut part: HashMap<&str, &str> = HashMap::new();
        for line in text.lines() {
            match line {
                "[STREAM]" | "[FORMAT]" => part.clear(),
                "[/STREAM]" => streams.push(std::mem::take(&mut part)),
                "[/FORMAT]" => whole = std::mem::take(&mut part),
                _ => part.extend(line.split_once('=')),
            }
        }
        let all = |kind: &'static str| streams.iter().filter(move |stream| stream.get("codec_type") == Some(&kind));
        let named = |at: usize, stream: &HashMap<&str, &str>| name(at, tag(stream, "title"), tag(stream, "language"));
        let is_text = |stream: &HashMap<&str, &str>| ["subrip", "srt", "ass", "ssa", "mov_text", "webvtt", "text"].contains(&stream.get("codec_name").copied().unwrap_or_default());
        let about = Self {
            length: whole.get("duration").and_then(|length| length.parse().ok()).and_then(|length| Duration::try_from_secs_f64(length).ok()).unwrap_or_default(),
            film: all("video").find(|stream| stream.get("DISPOSITION:attached_pic") != Some(&"1")).and_then(film),
            sounds: all("audio").enumerate().map(|(at, stream)| named(at, stream)).collect(),
            words: all("subtitle").enumerate().filter(|(_, stream)| is_text(stream)).map(|(at, stream)| (at as u32, named(at, stream))).collect(),
            tags: tags(&[&whole]),
        };
        // Some kinds of files keep what a song is called with its sound.
        let about = Self { tags: if about.tags == Tags::default() { tags(&streams.iter().collect::<Vec<_>>()) } else { about.tags }, ..about };
        (about.film.is_some() || !about.sounds.is_empty()).then_some(about)
    }
}

fn tag<'a>(part: &HashMap<&str, &'a str>, name: &str) -> &'a str {
    part.iter().find(|(own, _)| own.strip_prefix("TAG:").is_some_and(|own| own.eq_ignore_ascii_case(name))).map_or("", |(_, value)| value.trim())
}

fn tags(parts: &[&HashMap<&str, &str>]) -> Tags {
    let text = |name: &str| parts.iter().map(|part| tag(part, name)).find(|text| !text.is_empty()).unwrap_or_default().replace('\t', " ");
    let artist = Some(text("artist")).filter(|artist| !artist.is_empty()).unwrap_or_else(|| text("album_artist"));
    Tags { title: text("title"), artist, album: text("album"), number: text("track").split('/').next().and_then(|number| number.parse().ok()).unwrap_or(0), ..Tags::default() }
}

fn film(about: &HashMap<&str, &str>) -> Option<Film> {
    /// More than that is not seen.
    const MOST: f32 = 60.0;
    let number = |name: &str| about.get(name)?.parse::<f32>().ok();
    let part = |name: &str, between: char| about.get(name)?.split_once(between).and_then(|(a, b)| Some(a.parse::<f32>().ok()? / b.parse::<f32>().ok()?)).filter(|part| part.is_finite() && *part > 0.0);
    let (w, h) = (number("width")? * part("sample_aspect_ratio", ':').unwrap_or(1.0), number("height")?);
    let is_on_its_side = number("rotation").is_some_and(|turn| turn.abs() % 180.0 == 90.0);
    let (w, h) = if is_on_its_side { (h, w) } else { (w, h) };
    let rate = part("avg_frame_rate", '/').or_else(|| part("r_frame_rate", '/')).unwrap_or(25.0).clamp(1.0, MOST);
    (w >= 1.0 && h >= 1.0).then_some(Film { w: w.round() as u32, h: h.round() as u32, rate })
}

fn name(at: usize, label: &str, language: &str) -> String {
    let language = language_of(language);
    match (label.is_empty(), language.is_empty()) {
        (true, true) => format!("Track {}", at + 1),
        (false, false) if !label.to_lowercase().contains(&language.to_lowercase()) => format!("{language}, {label}"),
        (false, _) => label.into(),
        (true, false) => language.into(),
    }
}

/// Films name languages with three letters, and some of them in two ways.
fn language_of(short: &str) -> &str {
    const ALL: [(&str, &str); 37] = [
        ("ara", "Arabic"), ("bul", "Bulgarian"), ("cat", "Catalan"), ("ces cze", "Czech"), ("dan", "Danish"), ("deu ger", "German"), ("ell gre", "Greek"), ("eng", "English"), ("est", "Estonian"),
        ("fas per", "Persian"), ("fil", "Filipino"), ("fin", "Finnish"), ("fra fre", "French"), ("heb", "Hebrew"), ("hin", "Hindi"), ("hrv", "Croatian"), ("hun", "Hungarian"), ("ind", "Indonesian"),
        ("isl ice", "Icelandic"), ("ita", "Italian"), ("jpn", "Japanese"), ("kor", "Korean"), ("lit", "Lithuanian"), ("msa may", "Malay"), ("nld dut", "Dutch"), ("nor nob nno", "Norwegian"), ("pol", "Polish"),
        ("por", "Portuguese"), ("ron rum", "Romanian"), ("rus", "Russian"), ("slk slo", "Slovak"), ("spa", "Spanish"), ("swe", "Swedish"), ("tha", "Thai"), ("tur", "Turkish"), ("ukr", "Ukrainian"), ("zho chi", "Chinese"),
    ];
    if short == "und" {
        return "";
    }
    ALL.iter().find(|(letters, _)| letters.split(' ').any(|one| one == short)).map_or(short, |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: &str = "[STREAM]\nindex=0\ncodec_name=h264\ncodec_type=video\nwidth=1440\nheight=1080\nsample_aspect_ratio=4:3\nr_frame_rate=24000/1001\navg_frame_rate=24000/1001\nDISPOSITION:attached_pic=0\n[/STREAM]\n\
        [STREAM]\ncodec_name=aac\ncodec_type=audio\nTAG:language=ger\n[/STREAM]\n[STREAM]\ncodec_name=ac3\ncodec_type=audio\nTAG:language=eng\nTAG:title=Comments\n[/STREAM]\n\
        [STREAM]\ncodec_name=hdmv_pgs_subtitle\ncodec_type=subtitle\nTAG:language=eng\n[/STREAM]\n[STREAM]\ncodec_name=subrip\ncodec_type=subtitle\nTAG:language=und\n[/STREAM]\n[FORMAT]\nduration=5400.250000\nTAG:title=A = B\n[/FORMAT]\n";

    #[test]
    fn what_a_film_has_is_read() {
        let about = About::read(FILM).unwrap();
        let film = about.film.unwrap();
        assert_eq!((film.w, film.h, (film.rate * 1000.0).round()), (1920, 1080, 23976.0));
        assert_eq!(about.sounds, ["German", "English, Comments"]);
        assert_eq!(about.words, [(1, "Track 2".to_string())]);
        assert_eq!((about.length, &*about.tags.title), (Duration::from_millis(5_400_250), "A = B"));
    }

    #[test]
    fn a_cover_is_no_film() {
        let song = "[STREAM]\ncodec_type=audio\nTAG:ARTIST=One\nTAG:track=3/9\n[/STREAM]\n[STREAM]\ncodec_type=video\nwidth=600\nheight=600\nDISPOSITION:attached_pic=1\n[/STREAM]\n[FORMAT]\nduration=N/A\n[/FORMAT]";
        let about = About::read(song).unwrap();
        assert!(about.film.is_none() && about.length.is_zero());
        assert_eq!((&*about.tags.artist, about.tags.number), ("One", 3));
        assert!(About::read("nonsense").is_none());
    }

    #[test]
    fn a_film_from_a_phone_stands_upright() {
        let about = About::read("[STREAM]\ncodec_type=video\nwidth=1920\nheight=1080\nsample_aspect_ratio=N/A\navg_frame_rate=0/0\nr_frame_rate=120/1\n[SIDE_DATA]\nrotation=-90\n[/SIDE_DATA]\n[/STREAM]").unwrap();
        assert_eq!(about.film, Some(Film { w: 1080, h: 1920, rate: 60.0 }));
    }
}
