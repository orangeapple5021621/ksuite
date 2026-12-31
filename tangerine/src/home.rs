//! Tangerine's own pages: the one in new tabs, and the one that stands where a harmful page would be.

use crate::guard::{self, Piece};
use crate::text::*;
use crate::{bring, webgl};
use cef::*;
use std::hash::BuildHasher;
use std::sync::{OnceLock, RwLock};

const SCHEME: &str = "tangerine";
pub const ADDRESS: &str = "tangerine://home/";
/// How the pages look that ask for something.
pub const STYLE: &str = include_str!("own.css");
const ENGINE: &str = "default_search_provider_data.template_url_data";
const GOOGLE: &str = "https://www.google.com/search?q={searchTerms}";

/// Where the page in new tabs searches: the engine that is chosen in the settings.
static SEARCH: RwLock<String> = RwLock::new(String::new());

pub fn register(registrar: Option<&mut SchemeRegistrar>) {
    let options = sys::cef_scheme_options_t::CEF_SCHEME_OPTION_STANDARD as i32 | sys::cef_scheme_options_t::CEF_SCHEME_OPTION_SECURE as i32;
    if let Some(registrar) = registrar {
        registrar.add_custom_scheme(Some(&string(SCHEME)), options);
    }
}

pub fn open(profile: &RequestContext) {
    register_scheme_handler_factory(Some(&string(SCHEME)), None, Some(&mut Own::new()));
    learn_search();
    // Lives as long as the program.
    std::mem::forget(profile.add_preference_observer(Some(&string(ENGINE)), Some(&mut Watch::new())));
}

fn learn_search() {
    let chosen = request_context_get_global_context().and_then(|profile| profile.preference(Some(&string(ENGINE)))).and_then(|engine| engine.dictionary());
    let address = chosen.map(|engine| plain(&engine.string(Some(&string("url"))))).filter(|address| address.starts_with("http")).unwrap_or(GOOGLE.into());
    if let Ok(mut search) = SEARCH.write() {
        *search = address;
    }
}

wrap_preference_observer! {
    struct Watch;

    impl PreferenceObserver {
        fn on_preference_changed(&self, _name: Option<&CefString>) {
            learn_search();
        }
    }
}

/// `text` as it may stand between quotes in a script of a page.
pub fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('<', "\\x3c").replace(['\n', '\r'], "")
}

pub fn fruit() -> String {
    format!("data:image/svg+xml,{}", fruit::SVG.trim().replace('%', "%25").replace('#', "%23").replace('"', "'"))
}

/// Only our own warning knows this number, so that no site can wave its visitors past it.
fn pass() -> &'static str {
    static PASS: OnceLock<String> = OnceLock::new();
    PASS.get_or_init(|| format!("{:x}", std::hash::RandomState::new().hash_one(std::process::id())))
}

wrap_scheme_handler_factory! {
    struct Own;

    impl SchemeHandlerFactory {
        fn create(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _scheme: Option<&CefString>, request: Option<&mut Request>) -> Option<ResourceHandler> {
            let request = request?;
            // The pages carry everything they need. Were there more, other sites could ask for it to find out
            // that this is Tangerine.
            if request.resource_type() != ResourceType::MAIN_FRAME {
                return None;
            }
            let address = plain(&request.url());
            let harmful = address.strip_prefix(ADDRESS)?.strip_prefix("anyway?").and_then(|asked| asked.strip_prefix(pass())).and_then(|asked| asked.strip_prefix('&'));
            let own = address.strip_prefix(ADDRESS).and_then(|own| bring::page(own, pass()).or_else(|| webgl::page(own, pass())));
            let page = match (harmful, own) {
                (_, Some(own)) => own,
                (Some(harmful), _) => {
                    guard::allow(harmful);
                    format!("<script>location.replace(\"{}\")</script>", quoted(harmful))
                }
                _ => include_str!("home.html").replace("{bring}", &bring::is_worth_a_word().to_string()).replace("{fruit}", &fruit()).replace("{count}", &guard::total().to_string()).replace("{search}", &quoted(SEARCH.read().ok()?.as_str())),
            };
            Some(guard::serve(Piece::new("text/html", page)))
        }
    }
}

/// `address` is known for doing harm.
pub fn warning(address: &str) -> Piece {
    let safe = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    let page = include_str!("warning.html").replace("{site}", &safe(shield::site(address).unwrap_or(address))).replace("{address}", &safe(&format!("{}&{address}", pass())));
    Piece::new("text/html", page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_breaks_out_of_a_script() {
        assert_eq!(quoted(r#"https://a.example/"</script>\"#), r#"https://a.example/\"\x3c/script>\\"#);
    }

    #[test]
    fn the_warning_names_the_site_and_carries_the_pass() {
        let page = String::from_utf8(warning("https://bad.example/a?b=\"c").content().to_vec()).unwrap();
        assert!(page.contains("<b>bad.example</b>") && page.contains(&format!("anyway?{}&amp;https://bad.example/a?b=&quot;c", pass())));
    }
}
