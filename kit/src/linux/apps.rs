//! The programs of this computer, as they describe themselves to every desktop.

use super::{ini, looks, places, uri};
use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct App {
    /// The name of its description without the ending, such as `org.kde.konsole`.
    pub id: String,
    pub name: String,
    /// What kind of program it is, and what it does.
    pub about: String,
    pub words: String,
    pub icon: String,
    command: String,
    folder: String,
    in_terminal: bool,
    /// It wants to be offered to people.
    pub is_shown: bool,
    /// The kinds of file that it opens, as the web calls them.
    pub kinds: Vec<String>,
    /// What its windows say they belong to, where that is not its id.
    pub class: String,
    pub groups: Vec<String>,
    /// Further things it can be started for, with their names and commands.
    pub more: Vec<(String, String)>,
    pub file: PathBuf,
}

/// The words of a command, as a shell takes them apart.
pub fn words(command: &str) -> Vec<String> {
    let (mut all, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut rest = command.chars();
    while let Some(c) = rest.next() {
        match (quote, c) {
            (Some(mark), c) if c == mark => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => word.get_or_insert_default().extend(rest.next()),
            (None, c) if c.is_whitespace() => all.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    all.extend(word);
    all
}

/// Where a program is that is called by its name alone.
pub fn find(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Some(PathBuf::from(program)).filter(|path| path.is_file());
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    std::env::split_paths(&path).map(|folder| folder.join(program)).find(|path| path.is_file())
}

/// Values of descriptions have some signs written as two.
fn plain(value: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(value.len()), value.chars());
    while let Some(c) = rest.next() {
        match (c, if c == '\\' { rest.next() } else { None }) {
            ('\\', Some('s')) => out.push(' '),
            ('\\', Some('n' | 'r')) => out.push('\n'),
            ('\\', Some('t')) => out.push('\t'),
            ('\\', Some(other)) => out.push(other),
            _ => out.push(c),
        }
    }
    out
}

fn list(value: &str) -> Vec<String> {
    value.split(';').map(str::trim).filter(|one| !one.is_empty()).map(String::from).collect()
}

/// Whether what a description says about desktops fits the one that runs.
pub fn is_for_here(about: &HashMap<&str, &str>) -> bool {
    let names = |name: &str| about.get(name).is_some_and(|all| list(all).iter().any(|one| looks::is_desktop(one)));
    !names("NotShowIn") && (!about.contains_key("OnlyShowIn") || names("OnlyShowIn"))
}

/// Reads one description.
pub fn read(id: &str, file: &Path) -> Option<App> {
    let text = std::fs::read_to_string(file).ok()?;
    let parts = ini::parts(&text);
    let about = parts.get("Desktop Entry")?;
    let get = |name: &str| about.get(name).map(|value| plain(value)).unwrap_or_default();
    let is = |name: &str| about.get(name) == Some(&"true");
    if about.get("Type").is_some_and(|kind| *kind != "Application") || get("Name").is_empty() {
        return None;
    }
    let is_there = about.get("TryExec").is_none_or(|program| find(&plain(program)).is_some());
    let more = list(&get("Actions")).iter().filter_map(|id| {
        let action = parts.get(format!("Desktop Action {id}").as_str())?;
        Some((plain(action.get("Name")?), action.get("Exec")?.to_string()))
    }).collect();
    Some(App {
        id: id.into(),
        name: get("Name"),
        about: Some(get("GenericName")).filter(|about| !about.is_empty()).unwrap_or_else(|| get("Comment")),
        words: format!("{} {}", get("Keywords"), get("Comment")).replace(';', " "),
        icon: get("Icon"),
        command: about.get("Exec").map(|command| command.replace("\\\\", "\\")).unwrap_or_default(),
        folder: get("Path"),
        in_terminal: is("Terminal"),
        is_shown: !is("NoDisplay") && !is("Hidden") && is_there && is_for_here(about),
        kinds: list(&get("MimeType")),
        class: get("StartupWMClass"),
        groups: list(&get("Categories")),
        more,
        file: file.into(),
    })
}

/// Every description below a folder, with the name that it is known by.
fn below(folder: &Path, before: &str, found: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        if let Some(id) = name.strip_suffix(".desktop") {
            found.push((format!("{before}{id}"), path));
        } else if path.is_dir() {
            below(&path, &format!("{before}{name}-"), found);
        }
    }
}

fn folders() -> Vec<PathBuf> {
    let more = ["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from);
    let mut all = places::data();
    all.push(places::own_data().join("flatpak/exports/share"));
    all.extend(more);
    let mut all: Vec<PathBuf> = all.into_iter().map(|folder| folder.join("applications")).filter(|folder| folder.is_dir()).collect();
    let mut known = Vec::new();
    all.retain(|folder| !known.contains(folder) && { known.push(folder.clone()); true });
    all
}

type Shelf = (Instant, Vec<Option<SystemTime>>, Arc<Vec<App>>);

static KNOWN: Mutex<Option<Shelf>> = Mutex::new(None);

/// Has the folders looked at once more, for whoever knows that something was installed.
pub fn forget() {
    *KNOWN.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// All programs by their names, also those that do not want to be offered.
pub fn all() -> Arc<Vec<App>> {
    const STAYS: Duration = Duration::from_secs(3);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, _, apps)) = known.as_ref().filter(|(since, ..)| since.elapsed() < STAYS) {
        return apps.clone();
    }
    let folders = folders();
    let times: Vec<Option<SystemTime>> = folders.iter().map(|folder| folder.metadata().ok()?.modified().ok()).collect();
    if let Some((since, before, apps)) = known.as_mut().filter(|(_, before, _)| *before == times) {
        let _ = before;
        *since = Instant::now();
        return apps.clone();
    }
    let mut found = Vec::new();
    folders.iter().for_each(|folder| below(folder, "", &mut found));
    let (mut seen, mut apps) = (std::collections::HashSet::new(), Vec::new());
    for (id, file) in found {
        // The first folder that has one wins, so that people can have their own.
        if seen.insert(id.clone()) {
            apps.extend(read(&id, &file));
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    let apps = Arc::new(apps);
    *known = Some((Instant::now(), times, apps.clone()));
    apps
}

pub fn by_id(id: &str) -> Option<App> {
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    all().iter().find(|app| app.id == id).cloned()
}

/// The program that a window belongs to, by what the window calls itself.
pub fn of_window(class: &str) -> Option<App> {
    let all = all();
    let same = |one: &str| one.eq_ignore_ascii_case(class);
    let last = |id: &str| id.rsplit('.').next().is_some_and(same);
    let by = |fits: &dyn Fn(&App) -> bool| all.iter().filter(|app| fits(app)).max_by_key(|app| app.is_shown).cloned();
    if class.is_empty() {
        return None;
    }
    by(&|app| same(&app.id)).or_else(|| by(&|app| same(&app.class))).or_else(|| by(&|app| last(&app.id))).or_else(|| of_program(class)).or_else(|| by(&|app| same(&app.name)))
}

/// The app whose command starts this program.
pub fn of_program(path: &str) -> Option<App> {
    let name = path.rsplit('/').next().filter(|name| !name.is_empty())?;
    let all = all();
    let fits = |app: &&App| app.program().rsplit('/').next() == Some(name);
    // Of several with the same program the plainest command is the one that opens it.
    all.iter().filter(fits).max_by_key(|app| (app.is_shown, std::cmp::Reverse(app.command.len()))).cloned()
}

impl App {
    /// The program that runs, without what comes before it, such as `env A=b`.
    pub fn program(&self) -> String {
        let words = words(&self.command);
        let is_before = |word: &String| word.rsplit('/').next() == Some("env") || word.contains('=') && !word.contains('/');
        words.into_iter().find(|word| !is_before(word)).unwrap_or_default()
    }

    /// What its icon can be found by.
    pub fn picture(&self) -> String {
        if self.icon.is_empty() { self.id.clone() } else { self.icon.clone() }
    }

    fn filled(&self, command: &str, files: &[PathBuf]) -> Vec<Vec<String>> {
        let (words, one) = (words(command), |file: Option<&PathBuf>, as_link: bool| file.map(|file| if as_link && file.is_absolute() { uri::of_path(file) } else { file.to_string_lossy().into_owned() }));
        let takes_all = words.iter().any(|word| matches!(word.as_str(), "%F" | "%U"));
        let fill = |files: &[PathBuf]| -> Vec<String> {
            words.iter().flat_map(|word| match word.as_str() {
                "%f" => one(files.first(), false).into_iter().collect::<Vec<_>>(),
                "%u" => one(files.first(), true).into_iter().collect(),
                "%F" => files.iter().filter_map(|file| one(Some(file), false)).collect(),
                "%U" => files.iter().filter_map(|file| one(Some(file), true)).collect(),
                "%i" if self.icon.is_empty() => Vec::new(),
                "%i" => vec!["--icon".into(), self.icon.clone()],
                "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => Vec::new(),
                word => vec![word.replace("%c", &self.name).replace("%k", &self.file.to_string_lossy()).replace("%f", &one(files.first(), false).unwrap_or_default()).replace("%u", &one(files.first(), true).unwrap_or_default()).replace("%%", "%")],
            }).collect()
        };
        if takes_all || files.len() < 2 { vec![fill(files)] } else { files.iter().map(|file| fill(std::slice::from_ref(file))).collect() }
    }

    /// Whether it does anything with a file that it is given.
    pub fn takes_files(&self) -> bool {
        words(&self.command).iter().any(|word| ["%f", "%F", "%u", "%U"].iter().any(|sign| word.contains(sign)))
    }

    /// Starts it, with files or addresses to open if there are any. `pass` is the display's word that it may come to the
    /// front.
    pub fn start(&self, files: &[PathBuf], pass: Option<&str>) -> std::io::Result<()> {
        self.run(&self.command, files, pass)
    }

    /// Starts one of the further things in `more`.
    pub fn start_for(&self, command: &str, pass: Option<&str>) -> std::io::Result<()> {
        self.run(command, &[], pass)
    }

    fn run(&self, command: &str, files: &[PathBuf], pass: Option<&str>) -> std::io::Result<()> {
        for mut words in self.filled(command, files) {
            if self.in_terminal {
                words.splice(0..0, terminal());
            }
            let folder = Some(Path::new(&self.folder)).filter(|folder| folder.is_dir());
            launch(&words, folder, pass)?;
        }
        Ok(())
    }
}

/// The command that runs another one in a terminal.
fn terminal() -> Vec<String> {
    if let Some(own) = crate::sibling("kterm.exe") {
        return vec![own, "-e".into()];
    }
    const OTHERS: [(&str, &str); 9] = [("xdg-terminal-exec", ""), ("konsole", "-e"), ("gnome-terminal", "--"), ("kitty", ""), ("foot", ""), ("alacritty", "-e"), ("xfce4-terminal", "-x"), ("x-terminal-emulator", "-e"), ("xterm", "-e")];
    let found = OTHERS.iter().find(|(program, _)| find(program).is_some());
    found.map(|(program, word)| [*program, *word].iter().filter(|word| !word.is_empty()).map(|word| word.to_string()).collect()).unwrap_or_default()
}

/// Starts a program that lives on without the one that started it.
pub fn launch(words: &[String], folder: Option<&Path>, pass: Option<&str>) -> std::io::Result<()> {
    let (program, rest) = words.split_first().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut command = Command::new(program);
    command.args(rest).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID");
    if let Some(pass) = pass {
        command.env("XDG_ACTIVATION_TOKEN", pass).env("DESKTOP_STARTUP_ID", pass);
    }
    if let Some(folder) = folder.map(Path::to_path_buf).or_else(|| std::env::var_os("HOME").map(PathBuf::from)).filter(|folder| folder.is_dir()) {
        command.current_dir(folder);
    }
    // SAFETY: a single call to the system, which neither takes memory nor a lock.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    // Somebody has to take note of its end.
    std::thread::Builder::new().stack_size(64 << 10).spawn(move || child.wait()).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(command: &str) -> App {
        App { name: "It".into(), icon: "it".into(), command: command.into(), ..Default::default() }
    }

    #[test]
    fn commands_fall_into_words() {
        assert_eq!(words(r#"  a "b c"  'd "e' f\ g "" "h\"i" "#), ["a", "b c", "d \"e", "f g", "", "h\"i"]);
        assert!(words("   ").is_empty());
    }

    #[test]
    fn files_go_where_a_command_wants_them() {
        let files = ["/a b".into(), "/c".into()];
        assert_eq!(app("it %F -x").filled("it %F -x", &files), [["it", "/a b", "/c", "-x"]]);
        assert_eq!(app("").filled("it --open=%f", &files), [["it", "--open=/a b"], ["it", "--open=/c"]]);
        assert_eq!(app("").filled("it %i %u 100%%", &files[..1]), [["it", "--icon", "it", "file:///a%20b", "100%"]]);
        assert_eq!(app("").filled("it %U", &[]), [["it"]]);
        assert_eq!((app("env A=b /usr/bin/it -n").program(), app("\"/opt/My App/it\" %U").program()), ("/usr/bin/it".into(), "/opt/My App/it".into()));
    }

    #[test]
    fn a_description_is_read() {
        let file = std::env::temp_dir().join(format!("kit app {}.desktop", std::process::id()));
        std::fs::write(&file, "[Desktop Entry]\nType=Application\nName=It\nName[de]=Es\nGenericName=Thing\\sfor all\nExec=it %f\nTerminal=true\nMimeType=text/plain;image/png;\nActions=new;gone;\nTryExec=no such program\n[Desktop Action new]\nName=New one\nExec=it --new\n").unwrap();
        let app = read("it", &file).unwrap();
        assert_eq!((app.name.as_str(), app.about.as_str(), app.kinds.len(), app.in_terminal, app.is_shown), ("It", "Thing for all", 2, true, false));
        assert_eq!(app.more, [("New one".to_string(), "it --new".to_string())]);
        std::fs::remove_file(&file).unwrap();
        all().iter().take(5).for_each(|app| println!("{} {} {}", app.id, app.name, app.program()));
    }
}
