//! The shells of this computer, and how each is started.

use crate::shells::{Call, Shell};
use std::path::Path;
use std::time::Duration;

/// What is installed, the one of the user first.
pub fn found() -> Vec<(String, String)> {
    let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    join(std::env::var("SHELL").ok(), &listed, |path| Path::new(path).is_file())
}

fn join(own: Option<String>, listed: &str, is_here: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    /// These do not talk to anybody.
    const SILENT: [&str; 6] = ["nologin", "false", "git-shell", "rbash", "screen", "tmux"];
    let mut all: Vec<(String, String)> = Vec::new();
    for path in own.iter().map(String::as_str).chain(listed.lines().map(str::trim)).filter(|path| path.starts_with('/')) {
        let program = path.rsplit('/').next().unwrap_or_default();
        let name = name_of(program);
        if !SILENT.contains(&program) && is_here(path) && all.iter().all(|(known, _)| *known != name) {
            all.push((name, if path.contains(' ') { format!("\"{path}\"") } else { path.into() }));
        }
    }
    if all.is_empty() {
        all.push((name_of("sh"), "/bin/sh".into()));
    }
    all
}

fn name_of(program: &str) -> String {
    match program {
        "sh" => "Plain shell".into(),
        "pwsh" => "PowerShell".into(),
        "nu" => "Nushell".into(),
        "ksh" => "KornShell".into(),
        _ => program[..1].to_uppercase() + &program[1..],
    }
}

pub fn is_here(command: &str) -> bool {
    let program = crate::native::pty::words(command).into_iter().next().unwrap_or_default();
    !program.contains('/') || Path::new(&program).is_file()
}

pub fn call(shell: &Shell, folder: Option<&str>) -> Call {
    let own = Some(expand(&shell.folder)).filter(|own| !own.is_empty());
    let wanted = folder.map(String::from).or(own);
    let is_there = |folder: &String| kit::in_time(Duration::from_secs(2), [folder.clone()], |folder| Path::new(&folder).is_dir()).next().flatten() == Some(true);
    let folder = wanted.filter(is_there).or_else(|| std::env::var("HOME").ok()).filter(|folder| !folder.is_empty());
    let more = vec![("TERM", "xterm-256color".into()), ("TERM_PROGRAM", "kterm".into()), ("COLORTERM", "truecolor".into())];
    Call { command: expand(&shell.command), more, folder }
}

/// The folder that a shell says it is in, which is right as it is.
pub fn said(folder: String, _: &Shell) -> String {
    folder
}

/// Fills in `$NAME` and the home folder for `~`.
pub fn expand(text: &str) -> String {
    let text = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => std::env::var("HOME").unwrap_or_default() + rest,
        _ => text.into(),
    };
    let mut parts = text.split('$');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(part.len());
        match std::env::var(&part[..end]) {
            Ok(value) => out += &(value + &part[end..]),
            Err(_) => out += &format!("${part}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_are_listed_once_and_the_own_one_first() {
        let listed = "# /etc/shells\n/bin/sh\n/usr/bin/sh\n/bin/bash\n/bin/rbash\n/usr/bin/zsh\n/usr/bin/fish\n/gone/ksh\n";
        let all = join(Some("/usr/bin/zsh".into()), listed, |path| !path.starts_with("/gone"));
        assert_eq!(all.iter().map(|(name, path)| (name.as_str(), path.as_str())).collect::<Vec<_>>(), [("Zsh", "/usr/bin/zsh"), ("Plain shell", "/bin/sh"), ("Bash", "/bin/bash"), ("Fish", "/usr/bin/fish")]);
        assert_eq!(join(None, "", |_| true), [("Plain shell".to_string(), "/bin/sh".to_string())]);
    }

    #[test]
    fn names_are_filled_in() {
        std::env::set_var("KTERM_A", "one");
        let home = std::env::var("HOME").unwrap_or_default();
        assert_eq!((expand("$KTERM_A/b$"), expand("$no_such/x"), expand("~/c"), expand("~me")), ("one/b$".into(), "$no_such/x".into(), format!("{home}/c"), "~me".into()));
        let shell = Shell { name: "S".into(), command: "/bin/sh".into(), folder: "/tmp".into() };
        assert_eq!((call(&shell, None).folder, call(&shell, Some("/")).folder, call(&shell, Some("/no such")).folder), (Some("/tmp".into()), Some("/".into()), Some(home)));
    }
}
