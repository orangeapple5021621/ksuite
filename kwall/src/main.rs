#![windows_subsystem = "windows"]

mod desktop;
mod draw;
mod engine;
mod map;
mod news;
mod package;
mod ready;
mod scene;
mod stage;
mod store;

use package::Result;
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use store::Kept;
use windows::core::w;
use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let done = match arguments[..] {
        ["--use", folder] => Kept::choose(Path::new(folder)).map(|_| {
            kit::slides::stop();
            if !news::tell(news::AGAIN) {
                // A fresh copy, without the memory that unpacking took.
                let _ = std::env::current_exe().and_then(|me| std::process::Command::new(me).arg("--run").spawn());
            }
        }),
        ["--list"] => {
            let lines: String = engine::wallpapers().iter().map(|(folder, title)| format!("{}\t{title}\n", folder.display())).collect();
            std::io::stdout().write_all(lines.as_bytes()).map_err(|e| e.to_string())
        }
        ["--prepare"] => Kept::chosen().map_or(Ok(()), |kept| kept.prepare()),
        ["--stop"] => {
            store::turn_off();
            news::tell(news::STOP);
            Ok(())
        }
        // Closes it without turning it off, so it can be replaced.
        ["--quit"] => {
            news::tell(news::STOP);
            Ok(())
        }
        ["--shot", package, seconds, width, height, path] => shot(package, seconds, width, height, path),
        ["--run"] => {
            run();
            Ok(())
        }
        // Whoever opens it from Start wants to choose one.
        _ => {
            let page = kit::sibling("ksettings.exe").map(|settings| std::process::Command::new(settings).arg("Wallpaper").spawn());
            page.transpose().map(drop).map_err(|e| e.to_string())
        }
    };
    if let Err(problem) = done {
        let _ = std::fs::write(kit::settings::folder().join("wallpaper problem.txt"), problem);
        std::process::exit(1);
    }
}

/// Saves what a package looks like after some seconds, without keeping it.
fn shot(package: &str, seconds: &str, width: &str, height: &str, path: &str) -> Result<()> {
    let number = |text: &str| text.parse::<f64>().map_err(|_| format!("{text} is not a number"));
    let (seconds, size) = (number(seconds)?, (number(width)? as u32, number(height)? as u32));
    let (path, made) = (Path::new(path), Path::new(path).with_extension("bin"));
    let screen = store::largest(&desktop::screens());
    ready::prepare(Path::new(package), &made, screen.0, screen.1)?;
    let ready = ready::Ready::open(&made).ok_or("the prepared wallpaper cannot be read")?;
    store::picture(&ready, seconds, size, path)
}

/// Shows the chosen wallpaper until it is turned off.
fn run() {
    let first = unsafe { CreateMutexW(None, false, w!("Local\\kwall")).is_ok_and(|turn| WaitForSingleObject(turn, 0) != WAIT_TIMEOUT) };
    if !first || Kept::chosen().is_none() || news::listen().is_err() {
        return;
    }
    kit::crash::recover(&["--run"]);
    be_modest();
    let mut clock = 0.0;
    while let Some(kept) = Kept::chosen().filter(|_| !news::is_stopping()) {
        let ready = kept.ready().or_else(|| {
            // In a process of its own, so the memory for unpacking goes back.
            let made = std::env::current_exe().and_then(|me| std::process::Command::new(me).arg("--prepare").status());
            made.ok().filter(|status| status.success()).and_then(|_| kept.ready())
        });
        let played = ready.is_some_and(|ready| {
            stage::Stage::set(ready, clock).and_then(|mut stage| {
                kit::window::trim_memory();
                stage.play(&mut clock)
            }).is_ok()
        });
        if !played {
            // The desktop is still starting, or the graphics card is.
            std::thread::sleep(Duration::from_secs(1));
            news::read();
        }
    }
}

/// Lets Windows run this at the processor's lowest power.
fn be_modest() {
    let how = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    };
    let _ = unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const how).cast(), size_of_val(&how) as u32) };
}
