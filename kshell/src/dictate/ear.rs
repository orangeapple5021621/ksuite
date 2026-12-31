//! Listens with the speech recognition that Windows brings along. It works on this PC alone: nothing that is said
//! leaves it.

use kit::registry::{string, subkeys, MACHINE, USER};
use kit::Win;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SLANGUAGE};
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const RECOGNIZERS: &str = r"SOFTWARE\Microsoft\Speech\Recognizers\Tokens";
const MICROPHONE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
/// How sure the recognition is of what was really said, at least. Breath, keys and humming become words as well.
const SURE: f32 = 0.35;
/// A single word needs more than that.
const SURE_OF_ONE: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Stop,
    TakeBack,
}

/// What is an order instead of text, said on its own, with what the recognition likes to make of it. As a list of
/// its own for the recognition they would cost it whole sentences.
const ORDERS: [(Order, &[&str]); 2] = [
    (Order::Stop, &["stop dictation", "stop listening", "stopped listening", "stop dictating"]),
    (Order::TakeBack, &["scratch that", "scratched that", "delete that"]),
];

fn order(text: &str) -> Option<Order> {
    let said = text.trim().to_lowercase();
    ORDERS.into_iter().find(|(_, sayings)| sayings.contains(&said.as_str())).map(|(order, _)| order)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trouble {
    NoLanguage,
    NoMicrophone,
    Shut,
    Other,
}

#[derive(PartialEq, Debug)]
pub enum Heard {
    /// It listens now, in this language.
    Ready(String),
    /// How loud it is, up to 1.
    Level(f32),
    /// What it could become.
    Guess(String),
    Phrase(String, u8),
    Order(Order),
    Unclear,
    /// A file has been heard to its end.
    Over,
    Failed(Trouble),
}

#[derive(Clone)]
pub enum Source {
    Microphone,
    File(PathBuf),
}

/// Stops listening once it is dropped.
pub struct Ear {
    pub news: Receiver<Heard>,
    is_on: Arc<AtomicBool>,
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.is_on.store(false, Relaxed);
    }
}

impl Ear {
    /// `win` gets `message` whenever there is news.
    pub fn open(source: Source, win: Win, message: u32) -> Self {
        let (tell, news) = channel();
        let is_on = Arc::new(AtomicBool::new(true));
        let (language, stays, window) = (language_in_front(), is_on.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let teller = Teller { to: tell, window, message };
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if let Err(trouble) = listen(&source, language, &stays, &teller) {
                teller.tell(Heard::Failed(trouble));
            }
        });
        Self { news, is_on }
    }
}

struct Teller {
    to: Sender<Heard>,
    window: isize,
    message: u32,
}

impl Teller {
    fn tell(&self, heard: Heard) {
        if self.to.send(heard).is_ok() && self.window != 0 {
            Win { hwnd: windows::Win32::Foundation::HWND(self.window as *mut _) }.post(self.message, 0, 0);
        }
    }
}

/// The language of the keyboard that the window in front writes with.
fn language_in_front() -> u16 {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)).0 as usize as u16 }
}

/// The recognizers of this PC with the languages they know.
fn recognizers() -> Vec<(String, Vec<u16>)> {
    subkeys(MACHINE, RECOGNIZERS).into_iter().map(|id| {
        let languages = string(MACHINE, &format!(r"{RECOGNIZERS}\{id}\Attributes"), "Language").unwrap_or_default();
        (id, languages.split(';').filter_map(|code| u16::from_str_radix(code.trim(), 16).ok()).collect())
    }).collect()
}

/// The one for exactly this language, or else for the same language of another country, or else any.
fn fitting(known: &[(String, Vec<u16>)], language: u16) -> Option<(&str, u16)> {
    const PRIMARY: u16 = 0x3FF;
    let find = |fits: &dyn Fn(u16) -> bool| known.iter().find(|(_, codes)| codes.iter().any(|code| fits(*code)));
    let found = find(&|code| code == language).or_else(|| find(&|code| code & PRIMARY == language & PRIMARY)).or(known.first())?;
    Some((&found.0, found.1.first().copied().unwrap_or(language)))
}

fn name_of(language: u16) -> String {
    let mut name = [0u16; 80];
    let long = unsafe { GetLocaleInfoW(language as u32, LOCALE_SLANGUAGE, Some(&mut name)) };
    String::from_utf16_lossy(&name[..(long.max(1) - 1) as usize])
}

/// Whether the settings keep the microphone from programs like this one.
fn is_shut() -> bool {
    [(MACHINE, ""), (USER, ""), (USER, r"\NonPackaged")].into_iter().any(|(root, part)| string(root, &format!("{MICROPHONE}{part}"), "Value").is_some_and(|value| value == "Deny"))
}

fn listen(source: &Source, language: u16, is_on: &AtomicBool, teller: &Teller) -> std::result::Result<(), Trouble> {
    let known = recognizers();
    let (id, language) = fitting(&known, language).ok_or(Trouble::NoLanguage)?;
    unsafe {
        let recognizer = recognizer(id).map_err(|_| Trouble::NoLanguage)?;
        match source {
            Source::File(path) => recognizer.SetInput(&film(path).map_err(|_| Trouble::Other)?, true).map_err(|_| Trouble::Other)?,
            Source::Microphone if is_shut() => return Err(Trouble::Shut),
            Source::Microphone => microphone().and_then(|token| recognizer.SetInput(&token, true)).map_err(|_| Trouble::NoMicrophone)?,
        }
        let (context, grammar) = prepare(&recognizer).map_err(|_| Trouble::Other)?;
        recognizer.SetRecoState(SPRST_ACTIVE_ALWAYS).map_err(|_| Trouble::NoMicrophone)?;
        teller.tell(Heard::Ready(name_of(language)));
        while is_on.load(Relaxed) {
            let _ = context.WaitForNotifyEvent(100);
            while let Some(heard) = next(&context) {
                heard.into_iter().for_each(|heard| teller.tell(heard));
            }
        }
        let _ = recognizer.SetRecoState(SPRST_INACTIVE_WITH_PURGE);
        drop(grammar);
    }
    Ok(())
}

unsafe fn recognizer(id: &str) -> Result<ISpRecognizer> {
    let recognizer: ISpRecognizer = CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_ALL)?;
    recognizer.SetRecognizer(&token(&HSTRING::from(format!(r"HKEY_LOCAL_MACHINE\{RECOGNIZERS}\{id}")))?)?;
    Ok(recognizer)
}

unsafe fn token(id: &HSTRING) -> Result<ISpObjectToken> {
    let token: ISpObjectToken = CoCreateInstance(&SpObjectToken, None, CLSCTX_ALL)?;
    token.SetId(PCWSTR::null(), id, false)?;
    Ok(token)
}

/// The one that is chosen under Sound.
unsafe fn microphone() -> Result<ISpObjectToken> {
    let all: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
    all.SetId(SPCAT_AUDIOIN, false)?;
    let id = all.GetDefaultTokenId()?;
    let name = id.to_hstring();
    CoTaskMemFree(Some(id.0 as *const c_void));
    token(&name)
}

unsafe fn film(path: &PathBuf) -> Result<ISpStream> {
    let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)?;
    stream.BindToFile(&HSTRING::from(path.as_path()), SPFM_OPEN_READONLY, None, None, 0)?;
    Ok(stream)
}

unsafe fn prepare(recognizer: &ISpRecognizer) -> Result<(ISpRecoContext, ISpRecoGrammar)> {
    /// Windows wants these two bits set as well, to be sure that they are events.
    const REAL: u64 = 1 << 30 | 1 << 33;
    let context = recognizer.CreateRecoContext()?;
    context.SetNotifyWin32Event()?;
    let interest = [SPEI_RECOGNITION, SPEI_HYPOTHESIS, SPEI_FALSE_RECOGNITION, SPEI_SR_AUDIO_LEVEL, SPEI_END_SR_STREAM].iter().fold(REAL, |all, kind| all | 1 << kind.0);
    context.SetInterest(interest, interest)?;
    let grammar = context.CreateGrammar(1)?;
    grammar.LoadDictation(PCWSTR::null(), SPLO_STATIC)?;
    grammar.SetDictationState(SPRS_ACTIVE)?;
    Ok((context, grammar))
}

/// The next event, with what it means for us if anything.
unsafe fn next(context: &ISpRecoContext) -> Option<Option<Heard>> {
    let (mut event, mut count) = (SPEVENT::default(), 0);
    context.GetEvents(1, &mut event, &mut count).ok()?;
    if count == 0 {
        return None;
    }
    let (kind, carries) = (SPEVENTENUM(event._bitfield & 0xFFFF), SPEVENTLPARAMTYPE(event._bitfield >> 16));
    let result = match carries {
        SPET_LPARAM_IS_OBJECT | SPET_LPARAM_IS_TOKEN if event.lParam.0 != 0 => IUnknown::from_raw(event.lParam.0 as *mut c_void).cast::<ISpRecoResult>().ok(),
        SPET_LPARAM_IS_POINTER | SPET_LPARAM_IS_STRING => {
            CoTaskMemFree(Some(event.lParam.0 as *const c_void));
            None
        }
        _ => None,
    };
    Some(match (kind, result) {
        (SPEI_SR_AUDIO_LEVEL, _) => Some(Heard::Level(event.wParam.0 as f32 / 100.0)),
        (SPEI_END_SR_STREAM, _) => Some(Heard::Over),
        (SPEI_FALSE_RECOGNITION, _) => Some(Heard::Unclear),
        (SPEI_HYPOTHESIS, Some(result)) => words(&result).ok().map(|(text, _)| Heard::Guess(text)),
        (SPEI_RECOGNITION, Some(result)) => understood(&result).ok(),
        _ => None,
    })
}

unsafe fn understood(result: &ISpRecoResult) -> Result<Heard> {
    let phrase = result.GetPhrase()?;
    let sure = (*phrase).Base.Rule.SREngineConfidence;
    CoTaskMemFree(Some(phrase as *const c_void));
    let (text, marks) = words(result)?;
    Ok(match order(&text) {
        Some(order) => Heard::Order(order),
        None if is_noise(&text, sure) => Heard::Unclear,
        None => Heard::Phrase(text, marks),
    })
}

fn is_noise(text: &str, sure: f32) -> bool {
    let needed = if text.trim().contains(' ') { SURE } else { SURE_OF_ONE };
    sure < needed && text.chars().any(char::is_alphabetic)
}

unsafe fn words(result: &ISpRecoResult) -> Result<(String, u8)> {
    const ALL: u32 = u32::MAX;
    let (mut text, mut marks) = (PWSTR::null(), 0);
    result.GetText(ALL, ALL, true, &mut text, Some(&mut marks))?;
    let words = if text.is_null() { String::new() } else { String::from_utf16_lossy(text.as_wide()) };
    CoTaskMemFree(Some(text.0 as *const c_void));
    Ok((words, marks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_nearest_language_is_taken() {
        let known = vec![("us".to_string(), vec![0x409, 9]), ("de".to_string(), vec![0x407]), ("gb".to_string(), vec![0x809])];
        assert_eq!(fitting(&known, 0x809), Some(("gb", 0x809)));
        assert_eq!(fitting(&known, 0xC07), Some(("de", 0x407)));
        assert_eq!(fitting(&known, 0x40C), Some(("us", 0x409)));
        assert_eq!(fitting(&[], 0x409), None);
    }

    #[test]
    fn unsure_sounds_are_no_words() {
        assert!(is_noise("the", 0.4));
        assert!(!is_noise("the", 0.6));
        assert!(!is_noise("the old house", 0.4));
        assert!(is_noise("picked up her", 0.29));
        assert!(!is_noise(",", 0.06));
    }

    #[test]
    fn orders_stand_alone() {
        assert_eq!(order("Stop dictation "), Some(Order::Stop));
        assert_eq!(order("scratch that"), Some(Order::TakeBack));
        assert_eq!(order("please stop dictation"), None);
    }

    #[test]
    fn languages_have_names() {
        assert!(name_of(0x409).starts_with("English"));
    }

    fn say(text: &str, name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("kshell ear {name}.wav"));
        unsafe {
            let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).unwrap();
            let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL).unwrap();
            let sound = windows::Win32::Media::Audio::WAVEFORMATEX { wFormatTag: 1, nChannels: 1, nSamplesPerSec: 16000, nAvgBytesPerSec: 32000, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
            const WAVE: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);
            stream.BindToFile(&HSTRING::from(path.as_path()), SPFM_CREATE_ALWAYS, Some(&WAVE), Some(&sound), 0).unwrap();
            voice.SetOutput(&stream, true).unwrap();
            voice.Speak(&HSTRING::from(text), SPF_IS_XML.0 as u32, None).unwrap();
            stream.Close().unwrap();
        }
        path
    }

    /// Windows' own voice speaks into a file, and we listen to that.
    #[test]
    fn what_a_voice_says_is_written_down() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if recognizers().is_empty() || subkeys(MACHINE, r"SOFTWARE\Microsoft\Speech\Voices\Tokens").is_empty() {
            return;
        }
        const GAP: &str = "<silence msec='900'/>";
        let spoken = ["The new version of the program is ready", "comma", "and it works better than the old one", "period", "new line", "scratch that", "stop dictation"].join(GAP);
        let ear = Ear::open(Source::File(say(&format!("{spoken}{GAP}"), "one")), Win { hwnd: Default::default() }, 0);
        let mut heard = Vec::new();
        while let Ok(news) = ear.news.recv_timeout(Duration::from_secs(20)) {
            if matches!(news, Heard::Over | Heard::Failed(_)) {
                break;
            }
            heard.push(news);
        }
        let mut flow = crate::dictate::words::Flow::default();
        let written: String = heard.iter().filter_map(|heard| if let Heard::Phrase(text, marks) = heard { Some(flow.next(text, *marks)) } else { None }).collect();
        assert!(written.starts_with("The new version of the program is ready, and it works better than the old one.") && written.contains('\n'), "{written}");
        assert!(heard.contains(&Heard::Order(Order::TakeBack)) && heard.contains(&Heard::Order(Order::Stop)));
    }
}
