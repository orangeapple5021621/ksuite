//! Discord's own page for signing in, shown inside the window. The password, the question whether somebody is
//! human and the code from the phone stay between the person and Discord; this program only takes the key at the end.

use crate::door::Step;
use crate::key::Key;
use crate::post::{Post, Told};
use kit::Win;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_POINTER, RECT};

const MISSING: &str = "Windows' part for showing pages is missing. Sign in with your phone instead.";
const AWAY: &str = "Discord can't be reached. Is the internet on?";

const LOOKS: PCWSTR = w!("document.querySelector('input') != null && performance.getEntriesByName('first-contentful-paint').length > 0");
/// After this long the page is shown even if nothing can be typed there.
const PATIENCE: Duration = Duration::from_secs(5);
/// A key is longer than this; anything shorter is no key.
const SHORTEST: usize = 20;

#[derive(Default)]
struct Inside {
    controller: RefCell<Option<ICoreWebView2Controller>>,
    area: Cell<RECT>,
    is_shown: Cell<bool>,
    /// When the page itself had arrived.
    since: Cell<Option<Instant>>,
    is_over: Cell<bool>,
}

impl Inside {
    /// Windows holds a page back that is not visible, so until it can be used it stands below the window's edge.
    fn place(&self) {
        let (mut area, high) = (self.area.get(), self.area.get().bottom);
        if !self.is_shown.get() {
            (area.top, area.bottom) = (area.top + high, area.bottom + high);
        }
        if let Some(controller) = &*self.controller.borrow() {
            let _ = unsafe { controller.SetBounds(area) };
        }
    }
}

pub struct Page(Rc<Inside>);

fn folder() -> PathBuf {
    kit::settings::folder().join("sign in")
}

impl Page {
    /// Loads the page. It appears in `area` of the window once it is there.
    pub fn open(win: Win, area: RECT, post: Post) -> Self {
        let inside = Rc::new(Inside { area: Cell::new(area), ..Default::default() });
        if load(win, &inside, &post).is_err() {
            post.tell(Told::Door(Step::Failed(MISSING)));
        }
        Self(inside)
    }

    pub fn lay(&self, area: RECT) {
        self.0.area.set(area);
        self.0.place();
    }

    /// Shows the page as soon as something can be typed there. Asked again and again until then.
    pub fn look(&self, post: &Post) {
        let Some(since) = self.0.since.get().filter(|_| !self.0.is_shown.get()) else { return };
        let (own, post) = (self.0.clone(), post.clone());
        let seen = ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
            if (answer == "true" || since.elapsed() > PATIENCE) && !own.is_over.get() && !own.is_shown.replace(true) {
                own.place();
                if let Some(controller) = &*own.controller.borrow() {
                    unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)? };
                }
                post.tell(Told::Door(Step::Shown));
            }
            Ok(())
        }));
        if let Some(view) = self.0.controller.borrow().as_ref().and_then(|controller| unsafe { controller.CoreWebView2() }.ok()) {
            let _ = unsafe { view.ExecuteScript(LOOKS, &seen) };
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.0.is_over.set(true);
        if let Some(controller) = self.0.controller.take() {
            let _ = unsafe { controller.Close() };
        }
        clean();
    }
}

/// Removes what the page left behind, as soon as Windows lets go of it.
pub fn clean() {
    let folder = folder();
    if folder.exists() {
        std::thread::spawn(move || (0..20).any(|_| {
            std::thread::sleep(Duration::from_millis(500));
            std::fs::remove_dir_all(&folder).is_ok()
        }));
    }
}

fn load(win: Win, inside: &Rc<Inside>, post: &Post) -> Result<()> {
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments("--disable-background-networking --disable-component-update --disable-features=msSmartScreenProtection".into());
        // Without this, Windows would send reports about crashes to Microsoft.
        options.set_is_custom_crash_reporting_enabled(true);
    }
    let (inside, post) = (inside.clone(), post.clone());
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, around| {
        let work = || -> Result<()> {
            result?;
            let around: ICoreWebView2Environment10 = around.ok_or(E_POINTER)?.cast()?;
            unsafe {
                let how = around.CreateCoreWebView2ControllerOptions()?;
                // Nothing of it is written to the disk.
                how.SetIsInPrivateModeEnabled(true)?;
                let (inside, post) = (inside.clone(), post.clone());
                let made = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
                    let shown = result.and_then(|()| show(controller.ok_or(E_POINTER)?, &inside, &post));
                    fail(&inside, &post, shown, MISSING);
                    Ok(())
                }));
                around.CreateCoreWebView2ControllerWithOptions(win.hwnd, &how, &made)
            }
        };
        fail(&inside, &post, work(), MISSING);
        Ok(())
    }));
    let options: ICoreWebView2EnvironmentOptions = options.into();
    unsafe { CreateCoreWebView2EnvironmentWithOptions(None, &HSTRING::from(folder().as_path()), &options, &made) }
}

fn fail(inside: &Inside, post: &Post, result: Result<()>, why: &'static str) {
    if result.is_err() && !inside.is_over.get() {
        post.tell(Told::Door(Step::Failed(why)));
    }
}

fn show(controller: ICoreWebView2Controller, inside: &Rc<Inside>, post: &Post) -> Result<()> {
    unsafe {
        if inside.is_over.get() {
            return controller.Close();
        }
        let view = controller.CoreWebView2()?;
        let look = if kit::theme::is_dark() { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK } else { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT };
        view.cast::<ICoreWebView2_13>()?.Profile()?.SetPreferredColorScheme(look)?;
        *inside.controller.borrow_mut() = Some(controller);
        inside.place();
        let rules: ICoreWebView2Settings8 = view.Settings()?.cast()?;
        for (set, on) in [
            (ICoreWebView2Settings::SetAreDevToolsEnabled as unsafe fn(&ICoreWebView2Settings, bool) -> Result<()>, false),
            (ICoreWebView2Settings::SetAreHostObjectsAllowed, false),
            (ICoreWebView2Settings::SetIsWebMessageEnabled, false),
            (ICoreWebView2Settings::SetIsStatusBarEnabled, false),
        ] {
            set(&rules, on)?;
        }
        rules.SetAreBrowserAcceleratorKeysEnabled(false)?;
        rules.SetIsPasswordAutosaveEnabled(false)?;
        rules.SetIsGeneralAutofillEnabled(false)?;
        // It would tell Microsoft which page this is.
        rules.SetIsReputationCheckingRequired(false)?;

        let mut token = 0;
        // Only Discord's own pages may stand here; whatever else is clicked opens in the browser.
        let stays = NavigationStartingEventHandler::create(Box::new(|_, about| {
            let about = about.ok_or(E_POINTER)?;
            let mut address = PWSTR::null();
            about.Uri(&mut address)?;
            about.SetCancel(!take_pwstr(address).starts_with(&crate::home::pages()))
        }));
        view.add_NavigationStarting(&stays, &mut token)?;
        let elsewhere = NewWindowRequestedEventHandler::create(Box::new(|_, about| {
            let about = about.ok_or(E_POINTER)?;
            about.SetHandled(true)?;
            let mut address = PWSTR::null();
            about.Uri(&mut address)?;
            crate::native::open_link(&take_pwstr(address));
            Ok(())
        }));
        view.add_NewWindowRequested(&elsewhere, &mut token)?;

        let own = inside.clone();
        let there = DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
            own.since.set(Some(Instant::now()));
            Ok(())
        }));
        view.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(&there, &mut token)?;
        let (own, tell) = (inside.clone(), post.clone());
        let ended = NavigationCompletedEventHandler::create(Box::new(move |_, about| {
            let (mut is_there, mut why) = (false.into(), Default::default());
            let about = about.ok_or(E_POINTER)?;
            about.IsSuccess(&mut is_there)?;
            about.WebErrorStatus(&mut why)?;
            if !is_there.as_bool() && why != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED && !own.is_over.get() {
                tell.tell(Told::Door(Step::Failed(AWAY)));
            }
            Ok(())
        }));
        view.add_NavigationCompleted(&ended, &mut token)?;

        // Once somebody is in, the page shows the key with everything it asks of Discord.
        view.AddWebResourceRequestedFilter(&HSTRING::from(format!("{}api/*", crate::home::pages())), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        let (own, tell) = (inside.clone(), post.clone());
        let asked = WebResourceRequestedEventHandler::create(Box::new(move |_, about| {
            let mut key = PWSTR::null();
            if own.is_over.get() || about.ok_or(E_POINTER)?.Request()?.Headers()?.GetHeader(w!("Authorization"), &mut key).is_err() {
                return Ok(());
            }
            let key = take_pwstr(key);
            if key.len() > SHORTEST {
                own.is_over.set(true);
                tell.tell(Told::Door(Step::In(Key::new(key))));
            }
            Ok(())
        }));
        view.add_WebResourceRequested(&asked, &mut token)?;
        view.Navigate(&HSTRING::from(format!("{}login", crate::home::pages())))
    }
}
