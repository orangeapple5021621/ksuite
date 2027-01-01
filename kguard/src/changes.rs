//! Tells when a program hangs itself in to be started by Windows.

use crate::guard::Guard;
use crate::hooks::{self, Hook};
use crate::process::is_ours;
use crate::wall::is_lured;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

pub fn watch(guard: &Guard) {
    let file = guard.home.join("starts.txt");
    let mut before = std::fs::read_to_string(&file).ok().map(|text| hooks::read(&text));
    while !guard.is_ending.load(Relaxed) {
        let now = hooks::all();
        let seen = hooks::seen(&now);
        if before.as_ref() != Some(&seen) {
            let _ = std::fs::write(&file, hooks::write(&seen));
            if let Some(before) = before.filter(|_| guard.options().is("changes")) {
                now.iter().filter(|hook| before.get(&hook.place) != seen.get(&hook.place)).for_each(|hook| tell(guard, hook));
            }
            before = Some(seen);
        }
        hooks::wait();
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn tell(guard: &Guard, hook: &Hook) {
    let target = hook.target();
    let signer = target.as_ref().and_then(|target| guard.scanner.signer(target));
    let is_ours = target.as_ref().is_some_and(|target| is_ours(target));
    let is_deep = ["Runs inside Windows' sign-in", hooks::INSTEAD_OF, "Runs before Windows starts"].contains(&hook.how);
    let is_quiet = is_ours || signer.is_some() && !is_deep && !target.as_ref().is_some_and(|target| is_lured(target));
    let who = signer.map_or("Nobody signed it.".into(), |who| format!("Signed by {who}."));
    if let Some(target) = &target {
        guard.check(target, &guard.scanner);
    }
    // Deep inside Windows the entries are named after what they belong to, not after what is new there.
    let program = target.as_ref().filter(|_| is_deep).and_then(|target| target.file_name()).map(|name| name.to_string_lossy());
    let how = if hook.how == hooks::INSTEAD_OF { format!("Starts instead of {}", hook.name) } else { hook.how.into() };
    guard.events.add(if is_quiet { "noted" } else { "change" }, format!("{} is new", program.unwrap_or((&hook.name).into())), format!("{how}. {who}"), hook.place.clone());
}
