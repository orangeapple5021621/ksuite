//! The browser that comes with Windows, and Copilot, which is made from it. Their own installer takes them off
//! again. What they know about their user stays on the disk, and so does the part of Edge that other programs show
//! their pages with.

use crate::bloat::{split, windows_folder};
use crate::change::{self, number, Change};
use crate::machine;
use kit::registry::{self, MACHINE};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

const UNINSTALL: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

pub struct Product {
    /// Among the installed programs.
    entry: &'static str,
    /// What the program that updates it calls it.
    id: &'static str,
    file: &'static str,
    shortcuts: &'static [(&'static str, &'static str)],
}

pub const EDGE: Product = Product {
    entry: "Microsoft Edge",
    id: "{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}",
    file: r"Edge\Application\msedge.exe",
    shortcuts: &[("ProgramData", r"Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk"), ("PUBLIC", r"Desktop\Microsoft Edge.lnk")],
};

pub const COPILOT: Product = Product { entry: "Microsoft Copilot", id: "{C50565E9-CCCF-44B4-BA15-5AC5C6569197}", file: r"Copilot\Application\copilotapp.exe", shortcuts: &[] };

fn microsoft() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap_or(r"C:\Program Files (x86)".into())).join("Microsoft")
}

/// Neither an update of Windows nor their updater puts them back.
pub fn stay_away() -> [Change; 3] {
    let policy = |product: Product| number(true, r"SOFTWARE\Policies\Microsoft\EdgeUpdate", &format!("Install{}", product.id), 0);
    [number(true, r"SOFTWARE\Microsoft\EdgeUpdate", "DoNotUpdateToEdgeWithChromium", 1), policy(EDGE), policy(COPILOT)]
}

impl Product {
    fn program(&self) -> PathBuf {
        microsoft().join(self.file)
    }

    pub fn is_here(&self) -> bool {
        self.program().exists()
    }

    pub fn folder(&self) -> PathBuf {
        self.program().parent().map(PathBuf::from).unwrap_or_default()
    }

    pub fn remove(&self) {
        const PATIENCE: usize = 120;
        let Some(command) = registry::string(MACHINE, &format!(r"{UNINSTALL}\{}", self.entry), "UninstallString") else { return };
        // Outside Europe they only go where this is set, and where the Edge before this one seems to be there still.
        let permit = [number(true, r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev", "AllowUninstall", 1)];
        let (note, older) = (machine::folder().join("edge.txt"), windows_folder().join(r"SystemApps\Microsoft.MicrosoftEdge_8wekyb3d8bbwe"));
        let _ = change::make(&permit, &note);
        let is_made_up = std::fs::create_dir(&older).is_ok() && std::fs::write(older.join("MicrosoftEdge.exe"), "").is_ok();
        let (program, options) = split(&command);
        let _ = Command::new(program).raw_arg(format!("{options} --force-uninstall")).creation_flags(CREATE_NO_WINDOW.0).status();
        // It hands the work to a copy of itself.
        for _ in 0..PATIENCE {
            if !self.is_here() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        if is_made_up {
            let _ = std::fs::remove_dir_all(older);
        }
        change::undo(&note);
        if !self.is_here() {
            self.shortcuts.iter().filter_map(|(folder, name)| Some(PathBuf::from(std::env::var_os(folder)?).join(name))).for_each(|shortcut| _ = std::fs::remove_file(shortcut));
        }
    }

    /// Lets the updater download it again, which takes its time.
    pub fn bring_back(&self) {
        let what = format!("appguid={}&appname={}&needsadmin=True", self.id, self.entry);
        let _ = Command::new(microsoft().join(r"EdgeUpdate\MicrosoftEdgeUpdate.exe")).args(["/silent", "/install", &what]).creation_flags(CREATE_NO_WINDOW.0).spawn();
    }
}
