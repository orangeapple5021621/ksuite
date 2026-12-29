//! Runs inside the process of a page: hides what the rules say and runs their scripts before the page's own.

use crate::text::*;
use crate::program_folder;
use cef::*;
use shield::{Pauses, Shield, SCRIPT};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

static SHIELD: OnceLock<Option<(Shield, Option<Pauses>)>> = OnceLock::new();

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
        /// Frames without an address of their own never tell that they load, so this is the moment for them.
        fn on_context_created(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
            let (Some(frame), Some(context)) = (frame, context) else { return };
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
            if let Some(mut context) = frame.v8_context() {
                protect(browser, frame, &mut context, false);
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
