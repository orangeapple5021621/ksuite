//! Which program may speak with whom.

use super::*;
use crate::pages::tools::List;
use std::collections::BTreeMap;

static LIST: List = List::new();

const MODES: &[(&str, &str)] = &[("off", "Windows does"), ("open", "Nobody from outside"), ("ask", "Ask for new programs"), ("closed", "Only whom you allowed")];
const MAY: [(&str, &str); 5] = [("out", "Go online"), ("both", "Go online, be reached"), ("home", "Only in this house"), ("block", "Nothing"), ("none", "No rule")];

/// The row in which a program gets its rule.
pub fn may(program: String, now: &str, signer: &str) -> Row {
    let chosen = MAY.iter().position(|(word, _)| *word == now).unwrap_or(MAY.len() - 1);
    let note = if signer.is_empty() { program.clone() } else { format!("{signer}  \u{B7}  {program}") };
    Row::pick("", name(&program).to_string(), MAY.iter().map(|(_, shown)| shown.to_string()).collect(), chosen, {
        let program = program.clone();
        move |chosen| tell_as_admin(&["wall", "set", &program, MAY[chosen].0])
    }).note(note).icon(program)
}

pub fn read() -> Vec<Group> {
    let (state, walls) = (hear(&["state"]), hear(&["wall"]));
    let mode = option(&state, "wall");
    let mut first = vec![pick(&state, "\u{E774}", "Who decides", "wall", MODES).note(match mode {
        "open" => "Programs may go online. From outside nobody gets in, unless you say so",
        "ask" => "A program that nobody signed has to wait for your answer",
        "closed" => "Every other program stays offline without a word",
        _ => "K Suite's firewall is off",
    })];
    if mode != "off" {
        first.push(switch(&state, "\u{E80F}", "Devices in this house are always fine", "home").note("Printers, televisions, other PCs"));
        first.push(switch(&state, "\u{EB95}", "So are programs that somebody signed", "signed").note("Tools of Windows that malware likes to use still have to ask"));
        first.push(switch(&state, "\u{E9D9}", "Nobody reports to Microsoft", "reporters").note("The parts of Windows that tell how you use the PC stay offline"));
    }
    first.push(Row::switch("\u{E8CD}", "Cut every connection", field(&state, "cut", 1) == "1", |on| if on { tell(&["wall", "cut", "1"]) } else { tell_as_admin(&["wall", "cut", "0"]) }).note("For emergencies. Stays until you switch it off, also after a restart"));

    let rules: Vec<Row> = walls.iter().filter(|line| line[0] == "rule" && line.len() == 4 && LIST.fits(&line[2])).map(|line| may(line[2].clone(), &line[1], &line[3])).collect();
    let known: Vec<String> = walls.iter().filter(|line| line[0] == "rule").map(|line| line[2].to_lowercase()).collect();
    let mut programs = vec![
        LIST.search("A program"),
        Row::button("\u{E710}", "Another program", "Choose", || if let Some(program) = crate::picker::ask(crate::picker::PROGRAMS) { tell_as_admin(&["wall", "set", &program, "out"]) }),
        Row::button("\u{E8B5}", "What Windows' firewall already allows", "Take over", || tell_as_admin(&["wall", "take over"])),
    ];
    programs.extend(rules);
    let online = walls.iter().filter(|line| line[0] == "online" && line.len() == 4).flat_map(|line| LIST.entry(&line[1], "\u{E774}", name(&line[1]).to_string(), format!("{} connections", line[2]), || {
        let mut rows = vec![Row::value("", line[3].clone(), "")];
        if !known.contains(&line[1].to_lowercase()) {
            rows.push(may(line[1].clone(), "", ""));
        }
        rows
    })).collect();
    vec![Group::new("Firewall", first), Group::new("Programs", programs), Group::new("Online right now", online), Group::new("Turned away", dropped(&walls))]
}

/// The same program is often turned away hundreds of times.
fn dropped(walls: &Lines) -> Vec<Row> {
    const MOST: usize = 25;
    let mut all: BTreeMap<(&str, &str), (usize, &str, String)> = BTreeMap::new();
    for line in walls.iter().filter(|line| line[0] == "dropped" && line.len() == 6) {
        let entry = all.entry((&line[3], &line[2])).or_insert((0, &line[1], format!("{} port {}", line[4], line[5])));
        entry.0 += 1;
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by(|a, b| b.1.1.cmp(a.1.1));
    all.into_iter().take(MOST).map(|((program, way), (count, time, place))| {
        let way = if way == "in" { "from" } else { "to" };
        Row::value("\u{E8F8}", name(program).to_string(), format!("{count} times")).note(format!("{way} {place}  \u{B7}  {}", when(time)))
    }).collect()
}
