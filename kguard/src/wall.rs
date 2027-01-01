//! Decides which program may speak with whom.

use crate::filters::{is_home, Dropped, Engine, Filter, If, Way};
use crate::guard::Guard;
use kguard::options::Options;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Debug)]
pub struct Rule {
    pub program: PathBuf,
    /// `out`, `both`, `home` or `block`.
    pub may: String,
    pub signer: String,
}

pub const WORDS: [&str; 4] = ["out", "both", "home", "block"];
/// Any other word takes a rule away.
const NO_RULE: &str = "none";
/// Programs of Windows that others like to send ahead, so their signature says nothing.
const LURED: [&str; 26] = [
    "powershell.exe", "powershell_ise.exe", "pwsh.exe", "cmd.exe", "certutil.exe", "mshta.exe", "rundll32.exe", "regsvr32.exe", "wscript.exe", "cscript.exe", "bitsadmin.exe", "curl.exe", "msbuild.exe",
    "installutil.exe", "regasm.exe", "regsvcs.exe", "wmic.exe", "hh.exe", "ftp.exe", "certreq.exe", "msiexec.exe", "forfiles.exe", "control.exe", "schtasks.exe", "esentutl.exe", "dllhost.exe",
];
/// Programs of Windows that only tell Microsoft how the PC is used.
const REPORTERS: [&str; 6] = ["CompatTelRunner.exe", "DeviceCensus.exe", "wsqmcons.exe", "wermgr.exe", "WerFault.exe", "SIHClient.exe"];
const ASK_AGAIN: Duration = Duration::from_secs(600);

pub fn is_lured(program: &Path) -> bool {
    LURED.contains(&name(program).to_lowercase().as_str())
}

pub struct Wall {
    file: PathBuf,
    engine: Mutex<Option<Engine>>,
    rules: Mutex<Vec<Rule>>,
    /// The numbers of the filters that stop whoever has no rule.
    last: Mutex<HashSet<u64>>,
    asked: Mutex<HashMap<PathBuf, Instant>>,
    pub dropped: Mutex<VecDeque<(u64, Dropped)>>,
    is_cut: Mutex<bool>,
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl Wall {
    pub fn open(home: &Path) -> Self {
        let file = home.join("wall.txt");
        let rules = std::fs::read_to_string(&file).unwrap_or_default().lines().filter_map(|line| {
            let mut fields = line.split('\t');
            Some(Rule { may: fields.next().filter(|may| WORDS.contains(may))?.into(), program: fields.next()?.into(), signer: fields.next().unwrap_or_default().into() })
        }).collect();
        Self { file, engine: Mutex::new(None), rules: Mutex::new(rules), last: Default::default(), asked: Default::default(), dropped: Default::default(), is_cut: Mutex::new(home.join("cut").exists()) }
    }

    pub fn has_rule(&self, program: &Path) -> bool {
        self.rules.lock().unwrap().iter().any(|rule| same(&rule.program, program))
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.rules.lock().unwrap().clone()
    }

    pub fn is_cut(&self) -> bool {
        *self.is_cut.lock().unwrap()
    }

    /// Nothing leaves and nothing enters, until told otherwise and also after a restart.
    pub fn cut(&self, options: &Options, on: bool) -> std::io::Result<()> {
        let mark = self.file.with_file_name("cut");
        if on { std::fs::write(&mark, "")? } else { let _ = std::fs::remove_file(&mark); }
        *self.is_cut.lock().unwrap() = on;
        self.apply(options)
    }

    pub fn set(&self, options: &Options, program: &Path, may: &str, signer: &str) -> std::io::Result<()> {
        {
            let mut rules = self.rules.lock().unwrap();
            rules.retain(|rule| !same(&rule.program, program));
            if WORDS.contains(&may) {
                rules.push(Rule { program: program.into(), may: may.into(), signer: signer.into() });
            }
            let line = |rule: &Rule| format!("{}\t{}\t{}\n", rule.may, rule.program.display(), rule.signer);
            std::fs::write(&self.file, rules.iter().map(line).collect::<String>())?;
        }
        self.asked.lock().unwrap().retain(|asked, _| !same(asked, program));
        self.apply(options)
    }

    pub fn apply(&self, options: &Options) -> std::io::Result<()> {
        let filters = filters(options.get("wall"), options, self.is_cut(), &self.rules(), &suite());
        let mut engine = self.engine.lock().unwrap();
        if engine.is_none() {
            *engine = Some(Engine::open().map_err(Error::other)?);
        }
        let ids = engine.as_ref().unwrap().set(&filters).map_err(Error::other)?;
        let last = filters.iter().zip(ids).filter(|(filter, _)| filter.weight == LAST && filter.way == Way::Out).flat_map(|(_, ids)| ids).collect();
        *self.last.lock().unwrap() = last;
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.engine.lock().unwrap().as_ref().map_or(0, |engine| engine.count())
    }
}

const FIRST: u8 = 15;
const LAST: u8 = 1;

fn filters(mode: &str, options: &Options, is_cut: bool, rules: &[Rule], ours: &[PathBuf]) -> Vec<Filter> {
    if mode == "off" && !is_cut {
        return Vec::new();
    }
    let both = |weight: u8, allows: bool, all: &[If]| [Way::Out, Way::In].map(|way| Filter { weight, way, allows, all: all.to_vec() });
    let one = |weight: u8, way: Way, allows: bool, all: &[If]| Filter { weight, way, allows, all: all.to_vec() };
    let mut list: Vec<Filter> = both(FIRST, true, &[If::Inside]).into();
    if is_cut {
        list.extend(both(14, false, &[]));
        return list;
    }
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join("System32");
    for rule in rules {
        let program = If::Program(rule.program.clone());
        match rule.may.as_str() {
            "block" => list.extend(both(13, false, &[program])),
            "home" => {
                list.extend(both(12, true, &[program.clone(), If::Home]));
                list.extend(both(11, false, &[program]));
            }
            "both" => list.extend(both(10, true, &[program])),
            _ => list.push(one(10, Way::Out, true, &[program])),
        }
    }
    if options.is("reporters") {
        list.extend(REPORTERS.iter().map(|name| one(13, Way::Out, false, &[If::Program(windows.join(name))])));
    }
    // What a network needs to work at all: finding the way, and getting an address.
    list.extend([1, 58].iter().flat_map(|protocol| both(9, true, &[If::Protocol(*protocol)])));
    if let Ok(own) = std::env::current_exe() {
        list.push(one(9, Way::Out, true, &[If::Program(own.clone())]));
        // Whoever reads dangerous files has nobody to talk to.
        list.extend(both(13, false, &[If::Program(own.with_file_name("kscan.exe"))]));
    }
    let host = If::Program(windows.join("svchost.exe"));
    list.extend([68, 546].map(|port| one(9, Way::In, true, &[host.clone(), If::Protocol(17), If::Port(port)])));
    // Printers and televisions answer on these.
    list.extend([5353, 1900].map(|port| one(9, Way::In, true, &[If::Protocol(17), If::Port(port), If::Home])));
    list.push(one(LAST, Way::In, false, &[]));
    if mode != "open" {
        list.push(one(9, Way::Out, true, &[host]));
        // Nobody has to answer for the suite, but whoever has a rule for one of these keeps it.
        list.extend(ours.iter().map(|program| one(9, Way::Out, true, &[If::Program(program.clone())])));
        if options.is("home") {
            list.push(one(8, Way::Out, true, &[If::Home]));
        }
        list.push(one(LAST, Way::Out, false, &[]));
    }
    list
}

/// Hears about what was stopped, and asks if it has to.
pub fn watch(guard: &Arc<Guard>) {
    let (queue, jobs) = sync_channel::<Dropped>(256);
    let judge = guard.clone();
    std::thread::spawn(move || while let Ok(dropped) = jobs.recv() {
        stopped(&judge, dropped);
    });
    if let Err(problem) = guard.wall.apply(&guard.options()) {
        guard.events.add("off", "The firewall could not start", problem.to_string(), "wall");
    }
    listen(guard, queue);
}

fn listen(guard: &Arc<Guard>, queue: SyncSender<Dropped>) {
    let heard = guard.wall.engine.lock().unwrap().as_ref().map(|engine| engine.listen(Box::new(move |dropped| _ = queue.try_send(dropped))));
    if let Some(Err(problem)) = heard {
        guard.events.add("off", "The firewall cannot tell whom it turns away", problem.to_string(), "wall");
    }
}

fn stopped(guard: &Guard, dropped: Dropped) {
    const MOST: usize = 200;
    let wall = &guard.wall;
    let is_last = wall.last.lock().unwrap().contains(&dropped.filter);
    {
        let mut all = wall.dropped.lock().unwrap();
        all.truncate(MOST - 1);
        all.push_front((crate::events::now(), dropped.clone()));
    }
    let options = guard.options();
    if !is_last || options.get("wall") != "ask" || dropped.way == Way::In || wall.has_rule(&dropped.program) {
        return;
    }
    if wall.asked.lock().unwrap().get(&dropped.program).is_some_and(|asked| asked.elapsed() < ASK_AGAIN) {
        return;
    }
    wall.asked.lock().unwrap().insert(dropped.program.clone(), Instant::now());
    let signer = guard.scanner.signer(&dropped.program).unwrap_or_default();
    if let Some(may) = decide(&options, &wall.rules(), &dropped.program, &signer) {
        let _ = wall.set(&options, &dropped.program, &may, &signer);
        return;
    }
    let is_near = dropped.address.parse().is_ok_and(|address| is_home(&address));
    let who = if signer.is_empty() { "Nobody signed it.".into() } else { format!("Signed by {signer}.") };
    guard.events.add("ask", format!("{} wants to go online", name(&dropped.program)), format!("To {}{} port {}. {who}", dropped.address, if is_near { " in this house," } else { "" }, dropped.port), dropped.program.to_string_lossy());
}

/// A program starts, or its file has changed. Whoever may go online without a question does so from the first moment, and a file that has
/// taken the place of a signed one does not inherit its rule.
pub fn meet(guard: &Guard, program: &Path, is_new: bool) {
    let (options, rules) = (guard.options(), guard.wall.rules());
    let rule = rules.iter().find(|rule| same(&rule.program, program));
    if options.get("wall") != "ask" || rule.is_some_and(|rule| !is_new || rule.signer.is_empty()) {
        return;
    }
    let Ok(signer) = guard.scanner.signature(program).map(Option::unwrap_or_default) else { return };
    if rule.is_some_and(|rule| rule.signer == signer) {
        return;
    }
    let may = decide(&options, &rules, program, &signer);
    if may.is_some() || rule.is_some() {
        let _ = guard.wall.set(&options, program, may.as_deref().unwrap_or(NO_RULE), &signer);
    }
}

/// Without asking: a new version of a program with a rule, or one that somebody known signed.
fn decide(options: &Options, rules: &[Rule], program: &Path, signer: &str) -> Option<String> {
    if signer.is_empty() || is_lured(program) {
        return None;
    }
    let earlier = rules.iter().find(|rule| rule.signer == signer && name(&rule.program).eq_ignore_ascii_case(&name(program)));
    earlier.map(|rule| rule.may.clone()).or_else(|| options.is("signed").then(|| "out".into()))
}

/// Before strangers are stopped: whoever is online right now and signed may stay there.
pub fn learn(guard: &Guard) {
    let (options, rules) = (guard.options(), guard.wall.rules());
    let programs: HashSet<PathBuf> = crate::connections::all().into_iter().filter_map(|connection| crate::process::path(connection.process)).collect();
    for program in programs.iter().filter(|program| !rules.iter().any(|rule| same(&rule.program, program))) {
        let signer = guard.scanner.signer(program).unwrap_or_default();
        if let Some(may) = decide(&options, &rules, program, &signer) {
            let _ = guard.wall.set(&options, program, &may, &signer);
        }
    }
}

/// The suite's own programs, which nobody signed.
fn suite() -> Vec<PathBuf> {
    let folders = crate::hooks::homes().into_iter().map(|home| home.join(r"AppData\Local\ksuite")).flat_map(|own| [own.join("Tangerine"), own]);
    folders.flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten()).map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("exe"))).collect()
}

/// Takes over what was decided in Windows' own firewall. Returns how many programs that were.
pub fn take_over(guard: &Guard) -> usize {
    const PLACE: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
    let options = guard.options();
    let known = guard.wall.rules();
    let mut found: HashMap<String, &'static str> = HashMap::new();
    for line in crate::hooks::texts(PLACE) {
        if let Some((program, may)) = theirs(&line).filter(|(program, _)| !known.iter().any(|rule| same(&rule.program, Path::new(program)))) {
            let entry = found.entry(program).or_insert(may);
            if may == "block" {
                *entry = may;
            }
        }
    }
    found.iter().filter(|(program, may)| {
        let signer = guard.scanner.signer(Path::new(program)).unwrap_or_default();
        guard.wall.set(&options, Path::new(program), may, &signer).is_ok()
    }).count()
}

/// One rule of Windows' firewall, if it is about a program that somebody installed.
fn theirs(line: &str) -> Option<(String, &'static str)> {
    let field = |name: &str| line.split('|').find_map(|part| part.strip_prefix(name)?.strip_prefix('='));
    if field("Active") != Some("TRUE") || field("Svc").is_some() {
        return None;
    }
    let program = crate::hooks::expand(field("App")?);
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    if program.eq_ignore_ascii_case("System") || program.to_lowercase().starts_with(&windows) || !Path::new(&program).is_file() {
        return None;
    }
    match (field("Action")?, field("Dir")?) {
        ("Allow", "In") => Some((program, "both")),
        ("Block", "Out") => Some((program, "block")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(program: &str, may: &str, signer: &str) -> Rule {
        Rule { program: program.into(), may: may.into(), signer: signer.into() }
    }

    #[test]
    fn modes_stop_what_they_say() {
        let options = Options::default();
        let last = |mode: &str| filters(mode, &options, false, &[], &[]).iter().filter(|filter| filter.weight == LAST && !filter.allows).map(|filter| filter.way).collect::<Vec<_>>();
        assert!(filters("off", &options, false, &[], &[]).is_empty());
        assert_eq!(last("open"), [Way::In]);
        assert_eq!(last("ask"), [Way::In, Way::Out]);
        let cut = filters("off", &options, true, &[rule("a.exe", "both", "")], &[]);
        assert_eq!((cut.len(), cut.iter().filter(|filter| filter.allows).count()), (4, 2));
        let rules = [rule("a.exe", "home", ""), rule("b.exe", "block", "")];
        assert_eq!(filters("open", &options, false, &rules, &[]).len(), filters("open", &options, false, &[], &[]).len() + 6);
    }

    #[test]
    fn new_versions_keep_their_rule_and_tools_never_pass() {
        let mut options = Options::default();
        let rules = [rule(r"C:\app-1\Chat.exe", "block", "Chat Inc.")];
        assert_eq!(decide(&options, &rules, Path::new(r"C:\app-2\chat.exe"), "Chat Inc.").as_deref(), Some("block"));
        assert_eq!(decide(&options, &rules, Path::new(r"C:\app-2\chat.exe"), "Somebody").as_deref(), Some("out"));
        assert_eq!(decide(&options, &rules, Path::new(r"C:\Windows\System32\certutil.exe"), "Microsoft Windows"), None);
        assert_eq!(decide(&options, &rules, Path::new(r"C:\x.exe"), ""), None);
        options.set("signed", "off");
        assert_eq!(decide(&options, &rules, Path::new(r"C:\x.exe"), "Somebody"), None);
    }

    #[test]
    fn rules_of_windows_are_read() {
        let own = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let line = |action: &str, dir: &str, active: &str| format!("v2.31|Action={action}|Active={active}|Dir={dir}|Protocol=6|App={own}|Name=x|");
        assert_eq!(theirs(&line("Allow", "In", "TRUE")), Some((own.clone(), "both")));
        assert_eq!(theirs(&line("Block", "Out", "TRUE")), Some((own.clone(), "block")));
        assert_eq!(theirs(&line("Allow", "Out", "TRUE")), None);
        assert_eq!(theirs(&line("Allow", "In", "FALSE")), None);
        assert_eq!(theirs(r"v2.31|Action=Allow|Active=TRUE|Dir=In|App=%SystemRoot%\system32\svchost.exe|"), None);
    }
}
