//! What has to happen on one page before anything of it runs.

use adblock::cosmetic_filter_cache::{ProceduralOrActionFilter, UrlSpecificResources};
use std::collections::HashSet;

/// Runs in the page. It gets the four things that `Page` holds and a way to ask for more to hide.
pub const SCRIPT: &str = include_str!("page.js");

pub struct Page {
    /// What to hide or restyle.
    pub style: String,
    /// Scripts of the rules, to run as they are.
    pub script: String,
    /// Rules that a style cannot express, as a list in JSON.
    pub searches: String,
    /// Whether the classes and ids of the page may be asked about.
    pub asks: bool,
    pub(crate) exceptions: HashSet<String>,
}

impl Page {
    pub(crate) fn new(found: UrlSpecificResources) -> Self {
        let mut style = String::new();
        // One wrong selector would take all others in the same rule along.
        found.hide_selectors.iter().for_each(|hidden| style += &hide(hidden));
        let mut searches = Vec::new();
        for rule in &found.procedural_actions {
            match serde_json::from_str::<ProceduralOrActionFilter>(rule).ok().and_then(|rule| rule.as_css()) {
                Some((selector, look)) => style += &format!("{selector}{{{look}}}\n"),
                None => searches.push(rule.as_str()),
            }
        }
        let script = if found.injected_script.is_empty() { String::new() } else { format!("(()=>{{const scriptletGlobals={{}};\n{}}})()", found.injected_script) };
        Self { style, script, searches: format!("[{}]", searches.join(",")), asks: !found.generichide, exceptions: found.exceptions }
    }
}

pub fn hide(selector: &str) -> String {
    format!("{selector}{{display:none!important}}\n")
}
