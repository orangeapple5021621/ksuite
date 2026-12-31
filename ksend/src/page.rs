//! What the phone shows: a page of its own that needs nothing from anywhere else.

use std::path::Path;

/// Nothing may come from outside, and what is on the page may not go there.
pub const POLICY: &str = "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'";

const START: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex"><title>Quick Send</title><style>
:root{color-scheme:light dark;--page:#f3f3f6;--card:#fff;--ink:#1b1b1f;--soft:#6c6c74;--accent:#ff7a1a}
@media(prefers-color-scheme:dark){:root{--page:#000;--card:#161618;--ink:#f5f5f7;--soft:#9a9aa2}}
*{box-sizing:border-box}body{margin:0;background:var(--page);color:var(--ink);font:16px/1.4 system-ui,sans-serif}
main{max-width:560px;margin:auto;padding:24px 16px 48px}h1{font-size:22px;margin:0 4px 4px}p{color:var(--soft);margin:0 4px 18px}
.file{display:block;background:var(--card);border-radius:18px;padding:14px 16px;margin:0 0 10px;color:inherit;text-decoration:none;overflow-wrap:anywhere}
.file small{display:block;color:var(--soft)}.file img{display:block;width:100%;border-radius:10px;margin:0 0 10px}
h2{font-size:17px;margin:28px 4px 10px}.up{display:block;text-align:center;background:var(--accent);color:#fff;font-weight:600;border-radius:18px;padding:16px}
.up input{position:absolute;opacity:0;width:1px;height:1px}.up:focus-within{outline:3px solid var(--ink)}
progress{width:100%;height:6px;accent-color:var(--accent)}
</style><main>"#;

const END: &str = r#"<h2>Send something to the PC</h2><label class="up">Choose photos or files<input type="file" multiple></label><div id="sent" style="margin-top:12px"></div></main><script>
const list=document.getElementById('sent'),input=document.querySelector('input');
const send=file=>new Promise(done=>{const card=document.createElement('div'),note=document.createElement('small'),bar=document.createElement('progress');
card.className='file';card.append(file.name,note,bar);bar.max=1;bar.value=0;list.append(card);
const way=new XMLHttpRequest();way.open('PUT','in/'+encodeURIComponent(file.name));
way.upload.onprogress=e=>{bar.value=e.loaded/e.total};
const end=text=>{bar.remove();note.textContent=text;done()};
way.onload=()=>end(way.status==200?'It is on the PC now':way.responseText);
way.onerror=()=>end('It did not get through. Is the window on the PC still open?');way.send(file)});
input.onchange=async()=>{for(const file of [...input.files])await send(file);input.value=''};
</script></html>"#;

pub fn of(files: &[impl AsRef<Path>]) -> String {
    let mut page = String::from(START);
    page += match files.len() {
        0 => "<h1>Hello</h1><p>There is nothing for you on the PC right now.</p>",
        1 => "<h1>A file for you</h1><p>Tap it to save it.</p>",
        _ => "<h1>Files for you</h1><p>Tap one to save it.</p>",
    };
    for (i, file) in files.iter().map(AsRef::as_ref).enumerate() {
        let (name, size) = (name(file), std::fs::metadata(file).map_or(String::new(), |about| kit::amount(about.len())));
        let (picture, save) = if picture_kind(file).is_some() { (format!("<img src=\"{i}\" alt=\"\" loading=\"lazy\">"), format!(" download=\"{}\"", tamed(&name))) } else { Default::default() };
        page += &format!("<a class=\"file\" href=\"{i}\"{save}>{picture}{}<small>{size}</small></a>", tamed(&name));
    }
    page + END
}

pub fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// What a phone may show right in the page. Everything else is only saved, since a page or a drawing could do more
/// than be looked at.
pub fn picture_kind(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "heic" => Some("image/heic"),
        _ => None,
    }
}

fn tamed(text: &str) -> String {
    text.chars().map(|letter| match letter {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '"' => "&quot;".into(),
        _ => letter.to_string(),
    }).collect()
}

/// As letters that an address may have.
pub fn escaped(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_become_a_part_of_the_page() {
        let page = of(&["a\"<script>alert(1)<b>&.png"]);
        assert!(!page.contains("<script>alert") && page.contains("a&quot;&lt;script&gt;alert(1)&lt;b&gt;&amp;.png"));
    }

    #[test]
    fn only_pictures_are_shown() {
        assert_eq!(picture_kind(Path::new("a.JPG")), Some("image/jpeg"));
        assert!(["a.svg", "a.html", "a", "a.pdf"].iter().all(|name| picture_kind(Path::new(name)).is_none()));
    }

    #[test]
    fn letters_of_names_get_through() {
        assert_eq!(escaped("ä b's.txt"), "%C3%A4%20b%27s.txt");
    }
}
