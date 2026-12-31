//! An installer that installs nothing, for checks in a virtual machine: it only says that it is there. What it is and which version
//! is in its own name, "Some.Name 1.2.exe". `setup [/S] [/fail NUMBER] | /remove NAME`

#![windows_subsystem = "windows"]

use kit::registry::set_text;
use std::time::Duration;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let own = std::env::current_exe().unwrap();
    let place = |name: &str| format!(r"{}\{name}", kit::installed::LIST);
    std::thread::sleep(Duration::from_secs(2));
    if let Some(at) = words.iter().position(|word| word == "/fail") {
        std::process::exit(words[at + 1].parse().unwrap());
    }
    if let Some(at) = words.iter().position(|word| word == "/remove") {
        let _ = std::process::Command::new("reg.exe").args(["delete", &format!(r"HKCU\{}", place(&words[at + 1])), "/f"]).status();
        return;
    }
    let name = own.file_stem().unwrap().to_string_lossy().into_owned();
    let (id, version) = name.rsplit_once(' ').unwrap();
    let last = id.rsplit('.').next().unwrap();
    let home = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Pretend").join(id);
    std::fs::create_dir_all(&home).unwrap();
    let program = home.join("pretend.exe");
    std::fs::copy(&own, &program).unwrap();
    std::fs::write(home.join("words.txt"), words.join(" ")).unwrap();
    for (key, value) in [
        ("DisplayName", format!("Pretend {last}")),
        ("DisplayVersion", version.into()),
        ("Publisher", "Pretend Makers".into()),
        ("DisplayIcon", r"C:\Windows\regedit.exe".into()),
        ("UninstallString", format!("\"{}\" /remove {id}", program.display())),
    ] {
        set_text(&place(id), key, &value);
    }
}
