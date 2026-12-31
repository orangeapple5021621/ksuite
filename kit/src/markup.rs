//! Reads single tags of simple XML files, for which a whole reader would be too much.

/// The value of an attribute in a tag such as `<Application Id="App">`.
pub fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let at = rest.find(name)?;
        let is_whole = rest[..at].ends_with(|before: char| before.is_whitespace() || before == ':');
        rest = &rest[at + name.len()..];
        let value = rest.trim_start().strip_prefix('=').map(str::trim_start).filter(|_| is_whole);
        let Some(mark) = value.and_then(|value| value.chars().next()).filter(|mark| ['"', '\''].contains(mark)) else { continue };
        let value = &value?[1..];
        return Some(plain(&value[..value.find(mark)?]));
    }
}

/// The last tag with this name, or the end of it, that begins before the byte `until`.
pub fn last<'a>(text: &'a str, name: &str, until: usize) -> Option<&'a str> {
    let is_whole = |at: usize| text[at + name.len()..].starts_with(|next: char| next.is_whitespace() || next == '>');
    let at = text[..until].rmatch_indices(name).map(|(at, _)| at).find(|at| is_whole(*at))?;
    Some(&text[at..at + text[at..].find('>')?])
}

fn plain(value: &str) -> String {
    value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_found_by_their_whole_name() {
        let tag = "<a:Task TaskId=\"T1\" Id = 'x &amp; y'\n uap10:Parameters=\"-q\"";
        assert_eq!(attribute(tag, "Id").as_deref(), Some("x & y"));
        assert_eq!((attribute(tag, "TaskId").as_deref(), attribute(tag, "Parameters").as_deref()), (Some("T1"), Some("-q")));
        assert_eq!((attribute(tag, "Name"), attribute("<a Id=", "Id")), (None, None));
    }

    #[test]
    fn the_tag_around_something_is_found() {
        let text = "<App Id='1'/><x:App\n Id='2'><Apps/><Task/></App><App Id='3'/>";
        assert_eq!(last(text, "App", text.find("<Task").unwrap()), Some("App\n Id='2'"));
        assert_eq!(last(text, "<Other", text.len()), None);
    }
}
