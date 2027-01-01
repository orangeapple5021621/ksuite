//! The shells of this PC, and how each is started.

use crate::look::{Book, Values};
use kit::registry::{subkeys, text, MACHINE, USER};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, PartialEq, Debug)]
pub struct Shell {
    pub name: String,
    pub command: String,
    pub folder: String,
}

fn windows(rest: &str) -> String {
    let folder = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{folder}\System32\{rest}")
}

/// What is installed. The better ones come first.
fn found() -> Vec<(String, String)> {
    let programs = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let mut all: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, path: &str, rest: &str| {
        if Path::new(path).is_file() {
            all.push((name.to_string(), format!("\"{path}\"{rest}")));
        }
    };
    add("PowerShell", &format!(r"{programs}\PowerShell\7\pwsh.exe"), "");
    add("Windows PowerShell", &windows(r"WindowsPowerShell\v1.0\powershell.exe"), "");
    add("Command Prompt", &windows("cmd.exe"), "");
    if let Some(git) = text(MACHINE, r"SOFTWARE\GitForWindows", "InstallPath").or_else(|| text(USER, r"SOFTWARE\GitForWindows", "InstallPath")) {
        add("Git Bash", &format!(r"{git}\bin\bash.exe"), " -i -l");
    }
    const LINUX: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let names = subkeys(USER, LINUX).into_iter().filter_map(|key| text(USER, &format!(r"{LINUX}\{key}"), "DistributionName"));
    all.extend(names.filter(|name| !name.starts_with("docker-")).map(|name| (name.clone(), format!("\"{}\" -d \"{name}\"", windows("wsl.exe")))));
    if let Some(tools) = developer(Path::new(&programs)) {
        all.push(("Developer Command Prompt".into(), format!("\"{}\" /k \"{}\"", windows("cmd.exe"), tools.display())));
    }
    all
}

/// The script that makes the compiler of the newest Visual Studio known.
fn developer(programs: &Path) -> Option<PathBuf> {
    let inside = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let versions = inside(programs.join("Microsoft Visual Studio"));
    let scripts = versions.flat_map(inside).map(|edition| edition.join(r"Common7\Tools\VsDevCmd.bat"));
    scripts.filter(|script| script.is_file()).max()
}

/// Every shell that can be picked, with the user's own ones and without those they hid.
pub fn all(book: &Book) -> Vec<Shell> {
    join(found(), book)
}

fn join(found: Vec<(String, String)>, book: &Book) -> Vec<Shell> {
    let nothing = Values::new();
    let own = |name: &str| book.shells.iter().find(|(known, _)| known == name).map_or(&nothing, |(_, values)| values);
    let get = |values: &Values, name: &str| values.get(name).cloned().unwrap_or_default();
    let known: Vec<String> = found.iter().map(|(name, _)| name.clone()).collect();
    let mut all: Vec<Shell> = found.into_iter().map(|(name, command)| {
        let values = own(&name);
        Shell { command: Some(get(values, "command")).filter(|own| !own.is_empty()).unwrap_or(command), folder: get(values, "folder"), name }
    }).collect();
    let more = book.shells.iter().filter(|(name, values)| !known.contains(name) && values.contains_key("command"));
    all.extend(more.map(|(name, values)| Shell { name: name.clone(), command: get(values, "command"), folder: get(values, "folder") }));
    // Settings that came from elsewhere may name programs that are not here any more.
    let is_here = |command: &str| {
        let path = path_of(command);
        !path.contains('\\') || Path::new(path).is_file()
    };
    all.retain(|shell| get(own(&shell.name), "hidden") != "yes" && is_here(&expand(&shell.command)));
    all
}

/// The one that opens by itself.
pub fn usual(book: &Book, all: &[Shell]) -> usize {
    let wanted = book.value("", "shell");
    all.iter().position(|shell| shell.name == wanted).unwrap_or(0)
}

/// The command and the variables to start a shell with, so that it says where it is.
pub struct Call {
    pub command: String,
    pub more: Vec<(&'static str, String)>,
    pub folder: Option<String>,
}

const SAYS_FOLDER: &str = r#"printf '\033]7;file://%s%s\033\\' "$HOSTNAME" "$PWD""#;

pub fn call(shell: &Shell, folder: Option<&str>) -> Call {
    let command = expand(&shell.command);
    let (program, alone) = program_of(&command);
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let own = Some(expand(&shell.folder)).filter(|own| !own.is_empty());
    let wanted = folder.map(String::from).or(own);
    let mut call = Call { command: command.clone(), more: vec![("TERM_PROGRAM", "kterm".into()), ("COLORTERM", "truecolor".into())], folder: None };
    if program == "wsl.exe" {
        // Folders inside of Linux are not known to Windows.
        let inside = wanted.as_deref().unwrap_or("~");
        call.command = format!("{command} --cd \"{inside}\"");
        call.more.extend([("PROMPT_COMMAND", SAYS_FOLDER.into()), ("WSLENV", "PROMPT_COMMAND/u:COLORTERM/u:TERM_PROGRAM/u".into())]);
        call.folder = Some(home);
        return call;
    }
    let wanted = wanted.map(|folder| of_bash(&folder).unwrap_or(folder)).filter(|folder| kit::in_time(Duration::from_secs(2), [folder.clone()], |folder| Path::new(&folder).is_dir()).next().flatten() == Some(true));
    call.folder = Some(wanted.unwrap_or(home)).filter(|folder| !folder.is_empty());
    match program.as_str() {
        "powershell.exe" | "pwsh.exe" if alone => {
            call.command += " -NoLogo -NoExit -Command \"$ktermPrompt = $function:prompt; function global:prompt { $text = & $ktermPrompt; $at = $executionContext.SessionState.Path.CurrentLocation; $mark = if ($at.Provider.Name -eq 'FileSystem') { [char]27 + ']9;9;' + [char]34 + $at.ProviderPath + [char]34 + [char]27 + '\\' }; [string]::Concat($mark, ($text -join '')) }\"";
        }
        "cmd.exe" => call.more.push(("PROMPT", r"$e]9;9;$P$e\$P$G".into())),
        "bash.exe" => call.more.extend([("PROMPT_COMMAND", SAYS_FOLDER.into()), ("CHERE_INVOKING", "1".into())]),
        _ => {}
    }
    call
}

/// The path of a command's program, and what follows it.
fn parts_of(command: &str) -> (&str, &str) {
    let command = command.trim();
    match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => command.split_once(' ').unwrap_or((command, "")),
    }
}

fn path_of(command: &str) -> &str {
    parts_of(command).0
}

/// The file name of a command's program in small letters, and whether nothing follows it.
fn program_of(command: &str) -> (String, bool) {
    let (path, rest) = parts_of(command);
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase();
    (if name.contains('.') { name } else { format!("{name}.exe") }, rest.trim().is_empty())
}

/// `/c/Users` is what Git Bash calls `C:\Users`.
pub fn of_bash(folder: &str) -> Option<String> {
    let mut parts = folder.strip_prefix('/')?.splitn(2, '/');
    let drive = parts.next().filter(|drive| drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic())?;
    Some(format!(r"{}:\{}", drive.to_uppercase(), parts.next().unwrap_or_default().replace('/', r"\")))
}

/// Fills in `%NAME%`.
pub fn expand(text: &str) -> String {
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or_default().to_string();
    let rest: Vec<&str> = parts.collect();
    let mut is_name = true;
    for (i, part) in rest.iter().enumerate() {
        let value = std::env::var(part).ok().filter(|_| is_name && i + 1 < rest.len());
        match value {
            Some(value) => {
                out += &value;
                is_name = false;
            }
            None => {
                if is_name {
                    out.push('%');
                }
                out += part;
                is_name = true;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_of_the_file_join_the_installed_ones() {
        let found = vec![("A".to_string(), "a.exe".to_string()), ("B".into(), "b.exe".into())];
        let book = Book::parse("shell = Mine\n[shell A]\ncommand = other.exe\n[shell B]\nhidden = yes\n[shell Mine]\ncommand = mine.exe\nfolder = C:\\x\n[shell Lost]\ncommand = C:\\no\\such.exe\n[shell Gone]\nsolid = 50\n");
        let all = join(found, &book);
        assert_eq!(all.iter().map(|shell| shell.command.as_str()).collect::<Vec<_>>(), ["other.exe", "mine.exe"]);
        assert_eq!((usual(&book, &all), usual(&Book::default(), &all)), (1, 0));
    }

    #[test]
    fn commands_and_folders_are_understood() {
        assert_eq!(program_of(r#""C:\Program Files\x\PWSH.exe" -a"#), ("pwsh.exe".into(), false));
        assert_eq!(program_of("cmd"), ("cmd.exe".into(), true));
        assert_eq!((of_bash("/c/My Files/x"), of_bash("/c"), of_bash("/home/me")), (Some(r"C:\My Files\x".into()), Some(r"C:\".into()), None));
        std::env::set_var("KTERM_A", "one");
        assert_eq!((expand("%KTERM_A%\\b%20"), expand("100%"), expand("%no such%KTERM_A%")), ("one\\b%20".into(), "100%".into(), "%no suchone".into()));
        let wsl = Shell { name: "U".into(), command: "wsl.exe -d U".into(), folder: String::new() };
        assert_eq!((call(&wsl, Some("/home/me")).command.as_str(), call(&wsl, None).command.as_str()), ("wsl.exe -d U --cd \"/home/me\"", "wsl.exe -d U --cd \"~\""));
        let cmd = Shell { name: "C".into(), command: "cmd.exe".into(), folder: r"%SystemRoot%".into() };
        assert!(call(&cmd, None).folder.unwrap().to_lowercase().ends_with("windows") && call(&cmd, Some(r"C:\")).folder.unwrap() == r"C:\");
    }

    #[test]
    fn this_pc_has_shells() {
        let all = all(&Book::default());
        println!("{all:#?}");
        assert!(all.iter().any(|shell| shell.name == "Command Prompt"));
    }
}
