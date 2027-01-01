//! What a program says about itself, and what its parts say about it.

use crate::report::Report;
use yara_x::mods::{invoke, PE};

/// Functions that together do something few honest programs do. One of each line is needed.
const TOGETHER: &[(u32, &str, &[&[&str]])] = &[
    (30, "Can put code into other programs", &[&["VirtualAllocEx", "NtAllocateVirtualMemory"], &["WriteProcessMemory", "NtWriteVirtualMemory"], &["CreateRemoteThread", "CreateRemoteThreadEx", "QueueUserAPC", "SetThreadContext", "NtCreateThreadEx", "RtlCreateUserThread"]]),
    (20, "Can swap what another program is made of", &[&["CreateProcessA", "CreateProcessW"], &["NtUnmapViewOfSection", "ZwUnmapViewOfSection"], &["WriteProcessMemory", "NtWriteVirtualMemory"]]),
    (15, "Can read every key you press", &[&["SetWindowsHookExA", "SetWindowsHookExW"], &["GetAsyncKeyState", "GetKeyState", "GetKeyboardState"], &["InternetOpenA", "InternetOpenW", "WinHttpOpen", "send", "WSAStartup", "HttpSendRequestA", "HttpSendRequestW"]]),
    (15, "Reads what other programs keep in memory", &[&["ReadProcessMemory"], &["OpenProcess"], &["MiniDumpWriteDump"]]),
];

const ABLE: &[(&str, &[&str])] = &[
    ("the internet", &["InternetOpenA", "InternetOpenW", "WinHttpOpen", "WSAStartup", "URLDownloadToFileA", "URLDownloadToFileW", "connect"]),
    ("other programs' memory", &["ReadProcessMemory", "WriteProcessMemory"]),
    ("your keys", &["GetAsyncKeyState", "SetWindowsHookExW", "SetWindowsHookExA", "RegisterRawInputDevices"]),
    ("your screen", &["BitBlt", "PrintWindow"]),
    ("the clipboard", &["GetClipboardData"]),
    ("services", &["CreateServiceA", "CreateServiceW"]),
    ("starting programs", &["CreateProcessA", "CreateProcessW", "ShellExecuteA", "ShellExecuteW", "ShellExecuteExW"]),
];

/// Names of parts that packers leave behind.
const PACKERS: [(&str, &str); 9] = [("UPX", "UPX"), (".vmp", "VMProtect"), (".themida", "Themida"), (".enigma", "Enigma"), (".aspack", "ASPack"), (".MPRESS", "MPRESS"), (".petite", "Petite"), (".nsp", "NsPack"), (".winlice", "WinLicense")];

const A_LIBRARY: u32 = 0x2000;

pub fn look(data: &[u8], report: &mut Report) {
    let Some(pe) = invoke::<PE>(data).filter(|pe| !pe.sections.is_empty()) else {
        // Old programs for MS-DOS, or a broken file. Windows does not start either.
        return;
    };
    let about = |name: &str| pe.version_info.get(name).map(|text| text.trim_matches(['\0', ' ']).to_string()).unwrap_or_default();
    let maker = about("CompanyName");
    report.fact("Says it is", [about("FileDescription"), about("ProductName")].into_iter().find(|text| !text.is_empty()).unwrap_or_default());
    report.fact("Says it is from", maker.clone());
    report.fact("Version", about("FileVersion"));
    let is_net = pe.data_directories.get(14).is_some_and(|entry| entry.size() > 0);
    if report.signer.is_none() && maker.to_lowercase().contains("microsoft") {
        // Many parts that Microsoft gives away for other programs are not signed.
        let is_part = pe.characteristics() & A_LIBRARY != 0 || is_net;
        report.suspect(if is_part { 10 } else { 40 }, "Says it is from Microsoft, but Microsoft did not sign it");
    }

    let functions: Vec<&str> = pe.import_details.iter().chain(&pe.delayed_import_details).flat_map(|library| library.functions.iter().map(|function| function.name())).collect();
    let has = |names: &[&str]| names.iter().any(|name| functions.contains(name));
    for (points, text, lines) in TOGETHER {
        if lines.iter().all(|line| has(line)) {
            report.suspect(*points, *text);
        }
    }
    report.fact("Can use", ABLE.iter().filter(|(_, names)| has(names)).map(|(what, _)| *what).collect::<Vec<_>>().join(", "));

    let name_of = |section: &yara_x::mods::pe::Section| String::from_utf8_lossy(section.name()).into_owned();
    if let Some((_, packer)) = PACKERS.iter().find(|(start, _)| pe.sections.iter().any(|section| name_of(section).to_lowercase().starts_with(&start.to_lowercase()))) {
        report.suspect(15, format!("Packed with {packer}, so its code only shows while it runs"));
    }
    const RUNS_AND_CHANGES: u32 = 0x2000_0000 | 0x8000_0000;
    if !is_net && pe.sections.iter().any(|section| section.characteristics() & RUNS_AND_CHANGES == RUNS_AND_CHANGES) {
        report.suspect(10, "Can change its own code while it runs");
    }
    for section in &pe.sections {
        let part = part(data, section.raw_data_offset(), section.raw_data_size());
        if section.characteristics() & 0x2000_0000 != 0 && part.len() > 4096 && disorder(part) > 7.3 {
            report.suspect(20, "Its code is scrambled");
        }
    }
    let hidden = pe.resources.iter().filter(|resource| part(data, resource.offset(), resource.length()).starts_with(b"MZ")).count();
    if hidden > 0 {
        report.suspect(10, "Carries another program inside");
    }
    if functions.len() < 4 && !is_net && data.len() > 40_000 && pe.dll_name().is_empty() {
        report.suspect(15, "Hides which functions of Windows it uses");
    }
    if report.is_long {
        report.fact("Made with", made_with(data, is_net).unwrap_or_default());
    }
    if let Some(bytes) = pe.pdb_path.as_ref() {
        report.fact("Was built in", String::from_utf8_lossy(bytes));
    }
}

fn part(data: &[u8], from: u32, size: u32) -> &[u8] {
    let from = (from as usize).min(data.len());
    &data[from..from.saturating_add(size as usize).min(data.len())]
}

/// From 0 for one letter repeated to 8 for pure chance, which is what packed and encrypted data looks like.
pub fn disorder(data: &[u8]) -> f64 {
    let mut counts = [0u32; 256];
    data.iter().for_each(|byte| counts[*byte as usize] += 1);
    let all = data.len() as f64;
    counts.iter().filter(|count| **count > 0).map(|count| *count as f64 / all).map(|share| -share * share.log2()).sum()
}

fn made_with(data: &[u8], is_net: bool) -> Option<&'static str> {
    let has = |text: &[u8]| find(data, text).is_some();
    match () {
        _ if crate::python::is_one(data) => Some("Python, packed with PyInstaller"),
        _ if is_net => Some(".NET"),
        _ if has(b"Go build ID: \"") || has(b"\xff Go buildinf:") => Some("Go"),
        _ if has(b"Nullsoft.NSIS") || has(b"NullsoftInst") => Some("NSIS, an installer"),
        _ if has(b"Inno Setup Setup Data") => Some("Inno Setup, an installer"),
        _ if has(b"AU3!EA06") => Some("AutoIt"),
        _ if has(b"/rustc/") || has(b"library\\std\\src") => Some("Rust"),
        _ if has(b"node_modules") && has(b"electron") => Some("Electron"),
        _ => None,
    }
}

pub fn find(data: &[u8], text: &[u8]) -> Option<usize> {
    let (first, step) = (*text.first()?, text.len());
    let mut at = 0;
    while let Some(next) = data[at..].iter().position(|byte| *byte == first) {
        at += next;
        if data.len() - at < step {
            return None;
        }
        if &data[at..at + step] == text {
            return Some(at);
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disorder_goes_from_nothing_to_chance() {
        assert_eq!(disorder(&[7; 1000]), 0.0);
        let all: Vec<u8> = (0..=255).cycle().take(25600).collect();
        assert!((disorder(&all) - 8.0).abs() < 0.001);
    }

    #[test]
    fn parts_never_reach_past_the_end() {
        assert_eq!(part(b"abc", 2, 100), b"c");
        assert_eq!(part(b"abc", 200, u32::MAX), b"");
        assert_eq!((find(b"xxabx", b"ab"), find(b"xa", b"ab"), find(b"", b"a")), (Some(2), None, None));
    }

    #[test]
    fn a_program_of_windows_looks_fine() {
        let mut report = Report { signer: Some("Microsoft Windows".into()), ..Report::default() };
        look(&std::fs::read(r"C:\Windows\System32\hostname.exe").unwrap(), &mut report);
        assert!(report.reasons.is_empty(), "{:?}", report.reasons);
        assert!(report.facts.iter().any(|(title, value)| *title == "Says it is from" && value.contains("Microsoft")));
    }
}
