//! Runs inside the process of a page: hides what the rules say and runs their scripts before the page's own.

use crate::text::*;
use crate::program_folder;
use cef::*;
use shield::{Pauses, Shield, SCRIPT};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

/// Marks Kcord's page, where the shield has nothing to do: Discord shows no advertising, and Kcord keeps its
/// reports in by itself.
pub const GUEST: &str = "kcord";
/// A list of passkeys under the field for the name is a small window of its own, and the engine falls over when
/// the page under it goes away. Discord's sign-in asks for that list by itself. Its button for passkeys stays.
/// What it changes only exists once a page begins to load, not yet when its context is made.
const NO_LIST: &str = "(() => {
    const get = CredentialsContainer.prototype.get;
    CredentialsContainer.prototype.get = function (how) {
        return how?.mediation === 'conditional' ? Promise.reject(new DOMException('No list here.', 'NotAllowedError')) : get.call(this, how);
    };
    if (window.PublicKeyCredential) PublicKeyCredential.isConditionalMediationAvailable = () => Promise.resolve(false);
})()";
/// Asks a page's process to take what it doesn't use right now out of memory.
pub const REST: &str = "rest";

static SHIELD: OnceLock<Option<(Shield, Option<Pauses>)>> = OnceLock::new();

thread_local! {
    static GUESTS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

/// Has to happen before the page's process gives up its right to open files.
pub fn prepare(folder: &Path) {
    let _ = SHIELD.set(Shield::open(folder, &program_folder()).map(|shield| (shield, Pauses::open(folder, false))));
}

pub fn handler() -> RenderProcessHandler {
    Pages::new()
}

/// Frames without an address of their own belong to the page around them.
fn address_of(frame: &Frame) -> Option<String> {
    let mut frame = Some(frame.clone());
    while let Some(now) = frame {
        let address = plain(&now.url());
        if address.starts_with("http") {
            return Some(address);
        }
        if !address.is_empty() && !address.starts_with("about:") {
            return None;
        }
        frame = now.parent();
    }
    None
}

wrap_render_process_handler! {
    struct Pages;

    impl RenderProcessHandler {
        fn on_browser_created(&self, browser: Option<&mut Browser>, about: Option<&mut DictionaryValue>) {
            if let (Some(browser), true) = (browser, about.is_some_and(|about| about.has_key(Some(&string(GUEST))) == 1)) {
                GUESTS.with_borrow_mut(|guests| guests.push(browser.identifier()));
            }
        }

        fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                GUESTS.with_borrow_mut(|guests| guests.retain(|guest| *guest != browser.identifier()));
            }
        }

        /// What is still needed comes straight back.
        fn on_process_message_received(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _from: ProcessId, message: Option<&mut ProcessMessage>) -> i32 {
            let rests = message.is_some_and(|message| plain(&message.name()) == REST);
            if rests {
                let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
            }
            rests as i32
        }

        /// Frames without an address of their own never tell that they load, so this is the moment for them.
        fn on_context_created(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
            let (Some(frame), Some(context)) = (frame, context) else { return };
            if is_guest(&browser) {
                return;
            }
            // Extensions have contexts of their own in the same page.
            if !has_address(frame) && frame.v8_context().is_some_and(|mut own| context.is_same(Some(&mut own)) == 1) {
                protect(browser, frame, context, true);
            }
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Loads::new())
        }
    }
}

wrap_load_handler! {
    struct Loads;

    impl LoadHandler {
        /// Here the engine has everything in place that belongs to a page, and nothing of the page has run.
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition: TransitionType) {
            let Some(frame) = frame.filter(|frame| has_address(frame)) else { return };
            let Some(mut context) = frame.v8_context() else { return };
            if !is_guest(&browser) {
                return protect(browser, frame, &mut context, false);
            }
            if context.enter() == 1 {
                run(&context, NO_LIST);
                context.exit();
            }
        }
    }
}

/// While a context is being made, the engine still puts things into its window, and ends the page if one of
/// them has been locked before.
fn without_locks(script: &str) -> String {
    format!(
        "(() => {{ const define = Object.defineProperty; Object.defineProperty = (of, name, how) => define(of, name, of === window ? {{ ...how, configurable: true }} : how);
        try {{ {script} }} finally {{ Object.defineProperty = define; }} }})()"
    )
}

fn has_address(frame: &Frame) -> bool {
    plain(&frame.url()).starts_with("http")
}

fn is_guest(browser: &Option<&mut Browser>) -> bool {
    browser.as_ref().is_some_and(|browser| GUESTS.with_borrow(|guests| guests.contains(&browser.identifier())))
}

fn protect(browser: Option<&mut Browser>, frame: &Frame, context: &mut V8Context, is_early: bool) {
    let (Some(Some((shield, pauses))), Some(address)) = (SHIELD.get(), address_of(frame)) else { return };
    let top = browser.and_then(|browser| browser.main_frame()).map(|frame| plain(&frame.url())).unwrap_or_default();
    if pauses.as_ref().is_some_and(|pauses| pauses.rests_on(&top) || pauses.rests_on(&address)) {
        return;
    }
    let page = shield.page(&address);
    if context.enter() == 0 {
        return;
    }
    match page.script.as_str() {
        "" => {}
        script if is_early => _ = run(context, &without_locks(script)),
        script => _ = run(context, script),
    }
    let more = page.asks;
    if more || !page.style.is_empty() || page.searches.len() > 2 {
        if let (Some(apply), Some(searches)) = (run(context, SCRIPT), run(context, &format!("({})", page.searches))) {
            let style = v8_value_create_string(Some(&string(&page.style)));
            let ask = more.then(|| v8_value_create_function(Some(&string("more")), Some(&mut More::new(Rc::new(page))))).flatten();
            apply.execute_function(None, Some(&[style, Some(searches), ask.or_else(v8_value_create_null)]));
        }
    }
    context.exit();
}

fn run(context: &V8Context, script: &str) -> Option<V8Value> {
    let (mut result, mut wrong) = (None, None);
    context.eval(Some(&string(script)), None, 0, Some(&mut result), Some(&mut wrong));
    if let (Some(wrong), true) = (wrong, cfg!(debug_assertions)) {
        eprintln!("shield: {}", plain(&wrong.message()));
    }
    result
}

fn list(value: Option<&Option<V8Value>>) -> Vec<String> {
    let Some(Some(list)) = value else { return Vec::new() };
    (0..list.array_length()).filter_map(|at| Some(plain(&list.value_byindex(at)?.string_value()))).collect()
}

wrap_v8_handler! {
    struct More {
        page: Rc<shield::Page>,
    }

    impl V8Handler {
        fn execute(&self, _name: Option<&CefString>, _object: Option<&mut V8Value>, arguments: Option<&[Option<V8Value>]>, result: Option<&mut Option<V8Value>>, _exception: Option<&mut CefString>) -> i32 {
            let (Some(Some((shield, _))), Some(arguments), Some(result)) = (SHIELD.get(), arguments, result) else { return 0 };
            let hidden = shield.hides(&self.page, &list(arguments.first()), &list(arguments.get(1)));
            let style: String = hidden.iter().map(|selector| shield::hide(selector)).collect();
            *result = v8_value_create_string(Some(&string(style)));
            1
        }
    }
}
