//! Windows' own player: it unpacks films on the graphics card and tells the bar and the media keys what is playing.

use crate::feed;
use crate::tags::Tags;
use kit::Win;
use std::path::Path;
use std::time::Duration;
use windows::core::*;
use windows::Foundation::{Size, TimeSpan, TypedEventHandler, Uri};
use windows::Globalization::Language;
use windows::Media::Core::{MediaSource, TimedMetadataKind, TimedMetadataTrack, TimedTextCue};
use windows::Media::MediaPlaybackType;
use windows::Media::Playback::*;
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionStretch, Compositor};

/// Something about what is playing has changed. Its first number is a `News`, its second one says which file it is about.
pub const NEWS: u32 = WM_APP + 31;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(usize)]
pub enum News {
    Opened,
    State,
    Size,
    Ended,
    Failed,
    /// It is where it was sent to.
    There,
    /// Somebody says something else now.
    Said,
    /// Asked for with the keys of the keyboard or a headset.
    Next,
    Back,
}

impl News {
    pub fn of(number: usize) -> Option<Self> {
        use News::*;
        [Opened, State, Size, Ended, Failed, There, Said, Next, Back].into_iter().find(|news| *news as usize == number)
    }
}

pub struct Engine {
    win: Win,
    player: MediaPlayer,
    session: MediaPlaybackSession,
    item: Option<MediaPlaybackItem>,
    /// Only for films.
    screen: Option<Screen>,
    /// Which words are shown, and which ones already tell when they change.
    said: Option<u32>,
    heard: Vec<u32>,
}

/// The part of the window that the graphics card paints.
struct Screen {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    _compositor: Compositor,
    _queue: DispatcherQueueController,
}

fn tells(win: Win) -> impl Fn(News) + Clone + Send + 'static {
    let window = win.hwnd.0 as isize;
    move |news| Win { hwnd: HWND(window as *mut _) }.post(NEWS, news as usize, 0)
}

impl Engine {
    pub fn new(win: Win) -> Result<Self> {
        let player = MediaPlayer::new()?;
        let session = player.PlaybackSession()?;
        let tell = tells(win);
        let news = |news: News| {
            let tell = tell.clone();
            move || tell(news)
        };
        let (opened, ended, failed) = (news(News::Opened), news(News::Ended), news(News::Failed));
        player.MediaOpened(&TypedEventHandler::new(move |_, _| Ok(opened())))?;
        player.MediaEnded(&TypedEventHandler::new(move |_, _| Ok(ended())))?;
        player.MediaFailed(&TypedEventHandler::new(move |_, _| Ok(failed())))?;
        let (state, size, there) = (news(News::State), news(News::Size), news(News::There));
        session.PlaybackStateChanged(&TypedEventHandler::new(move |_, _| Ok(state())))?;
        session.NaturalVideoSizeChanged(&TypedEventHandler::new(move |_, _| Ok(size())))?;
        session.SeekCompleted(&TypedEventHandler::new(move |_, _| Ok(there())))?;
        let keys = player.CommandManager()?;
        let (next, back) = (news(News::Next), news(News::Back));
        keys.NextReceived(&TypedEventHandler::new(move |_, wish: Ref<MediaPlaybackCommandManagerNextReceivedEventArgs>| {
            next();
            wish.ok()?.SetHandled(true)
        }))?;
        keys.PreviousReceived(&TypedEventHandler::new(move |_, wish: Ref<MediaPlaybackCommandManagerPreviousReceivedEventArgs>| {
            back();
            wish.ok()?.SetHandled(true)
        }))?;
        Ok(Self { win, player, session, item: None, screen: None, said: None, heard: Vec::new() })
    }

    pub fn open(&mut self, path: &Path) -> Result<()> {
        let source = match feed::sound_of(path) {
            Some(sound) => feed::source(sound?)?,
            None => MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(link(path)))?)?,
        };
        let item = MediaPlaybackItem::Create(&source)?;
        (self.said, self.heard) = (None, Vec::new());
        self.player.SetSource(&item)?;
        self.item = Some(item);
        Ok(())
    }

    /// Lets go of the file.
    pub fn close(&mut self) {
        self.place(None);
        self.item = None;
        let _ = self.player.SetSource(None);
        stay_awake(false, false);
    }

    /// What the bar and the lock screen show, and whether their buttons lead anywhere.
    pub fn introduce(&self, tags: &Tags, is_film: bool, goes_on: bool) {
        let tell = || -> Result<()> {
            let about = self.item.as_ref().ok_or(Error::empty())?.GetDisplayProperties()?;
            about.SetType(if is_film { MediaPlaybackType::Video } else { MediaPlaybackType::Music })?;
            if is_film {
                about.VideoProperties()?.SetTitle(&HSTRING::from(&tags.title))?;
            } else {
                let song = about.MusicProperties()?;
                song.SetTitle(&HSTRING::from(&tags.title))?;
                song.SetArtist(&HSTRING::from(&tags.artist))?;
                song.SetAlbumTitle(&HSTRING::from(&tags.album))?;
            }
            self.item.as_ref().ok_or(Error::empty())?.ApplyDisplayProperties(&about)?;
            let keys = self.player.CommandManager()?;
            let rule = if goes_on { MediaCommandEnablingRule::Always } else { MediaCommandEnablingRule::Never };
            keys.NextBehavior()?.SetEnablingRule(rule)?;
            keys.PreviousBehavior()?.SetEnablingRule(rule)
        };
        let _ = tell();
    }

    pub fn play(&self) {
        let _ = self.player.Play();
    }

    pub fn pause(&self) {
        let _ = self.player.Pause();
    }

    pub fn is_playing(&self) -> bool {
        self.session.PlaybackState().is_ok_and(|state| [MediaPlaybackState::Playing, MediaPlaybackState::Buffering, MediaPlaybackState::Opening].contains(&state))
    }

    pub fn at(&self) -> Duration {
        self.session.Position().map(from_span).unwrap_or_default()
    }

    /// Nothing for what never ends.
    pub fn length(&self) -> Duration {
        self.session.NaturalDuration().ok().filter(|span| span.Duration < i64::MAX / 2).map(from_span).unwrap_or_default()
    }

    pub fn go(&self, at: Duration) {
        let _ = self.session.SetPosition(TimeSpan { Duration: (at.min(self.length()).as_nanos() / 100) as i64 });
    }

    /// One picture further, or back.
    pub fn step(&self, further: bool) {
        let _ = if further { self.player.StepForwardOneFrame() } else { self.player.StepBackwardOneFrame() };
    }

    /// Nothing for music.
    pub fn size(&self) -> Option<(u32, u32)> {
        let size = (self.session.NaturalVideoWidth().ok()?, self.session.NaturalVideoHeight().ok()?);
        (size.0 > 0 && size.1 > 0).then_some(size)
    }

    /// Ears hear steps that the numbers don't show.
    pub fn set_volume(&self, volume: f32) {
        let _ = self.player.SetVolume((volume * volume) as f64);
    }

    pub fn set_speed(&self, speed: f32) {
        let _ = self.session.SetPlaybackRate(speed as f64);
    }

    pub fn sounds(&self) -> Vec<String> {
        let names = || -> Result<Vec<String>> {
            let tracks = self.item.as_ref().ok_or(Error::empty())?.AudioTracks()?;
            (0..tracks.Size()?).map(|at| tracks.GetAt(at).map(|track| track_name(at, track.Label(), track.Language()))).collect()
        };
        names().unwrap_or_default()
    }

    pub fn sound(&self) -> usize {
        self.item.as_ref().and_then(|item| item.AudioTracks().ok()?.SelectedIndex().ok()).map_or(0, |at| at.max(0) as usize)
    }

    pub fn set_sound(&self, at: usize) {
        if let Some(Ok(tracks)) = self.item.as_ref().map(MediaPlaybackItem::AudioTracks) {
            let _ = tracks.SetSelectedIndex(at as i32);
        }
    }

    fn track(&self, at: u32) -> Result<TimedMetadataTrack> {
        self.item.as_ref().ok_or(Error::empty())?.TimedMetadataTracks()?.GetAt(at)
    }

    /// The words that lie in the film itself.
    pub fn words(&self) -> Vec<(u32, String)> {
        let count = self.item.as_ref().and_then(|item| item.TimedMetadataTracks().ok()?.Size().ok()).unwrap_or(0);
        let is_words = |track: &TimedMetadataTrack| track.TimedMetadataKind().is_ok_and(|kind| [TimedMetadataKind::Subtitle, TimedMetadataKind::Caption, TimedMetadataKind::Speech].contains(&kind));
        (0..count).filter_map(|at| Some((at, self.track(at).ok().filter(is_words)?))).map(|(at, track)| (at, track_name(at, track.Label(), track.Language()))).collect()
    }

    pub fn show_words(&mut self, which: Option<u32>) {
        let Some(Ok(tracks)) = self.item.as_ref().map(MediaPlaybackItem::TimedMetadataTracks) else { return };
        if let Some(before) = self.said.take() {
            let _ = tracks.SetPresentationMode(before, TimedMetadataTrackPresentationMode::Disabled);
        }
        let Some(at) = which else { return };
        let hear = |track: TimedMetadataTrack| -> Result<()> {
            let (begins, ends) = (tells(self.win), tells(self.win));
            track.CueEntered(&TypedEventHandler::new(move |_, _| Ok(begins(News::Said))))?;
            track.CueExited(&TypedEventHandler::new(move |_, _| Ok(ends(News::Said))))?;
            Ok(())
        };
        if !self.heard.contains(&at) && self.track(at).and_then(hear).is_ok() {
            self.heard.push(at);
        }
        if tracks.SetPresentationMode(at, TimedMetadataTrackPresentationMode::ApplicationPresented).is_ok() {
            self.said = Some(at);
        }
    }

    pub fn said(&self) -> String {
        let said = |at: u32| -> Result<String> {
            let mut rows = Vec::new();
            for cue in self.track(at)?.ActiveCues()? {
                let Ok(cue) = cue.cast::<TimedTextCue>() else { continue };
                for line in cue.Lines()? {
                    rows.push(line.Text()?.to_string());
                }
            }
            Ok(rows.join("\n"))
        };
        self.said.and_then(|at| said(at).ok()).unwrap_or_default()
    }

    /// Where the film is to be seen, in real pixels of the window, or nowhere.
    pub fn place(&mut self, area: Option<(i32, i32, i32, i32)>) {
        let Some((x, y, w, h)) = area.filter(|area| area.2 > 0 && area.3 > 0) else {
            self.screen.iter().for_each(|screen| _ = unsafe { ShowWindow(screen.hwnd, SW_HIDE) });
            return;
        };
        if self.screen.is_none() {
            self.screen = Screen::new(self.win, &self.player).ok();
        }
        let Some(screen) = &self.screen else { return };
        let _ = unsafe { SetWindowPos(screen.hwnd, Some(HWND_BOTTOM), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        let _ = self.player.SetSurfaceSize(Size { Width: w as f32, Height: h as f32 });
    }
}

/// Keeps the PC from falling asleep while something plays, and the screen from going dark over a film.
pub fn stay_awake(plays: bool, is_film: bool) {
    let mut state = ES_CONTINUOUS;
    if plays {
        state |= ES_SYSTEM_REQUIRED;
    }
    if plays && is_film {
        state |= ES_DISPLAY_REQUIRED;
    }
    unsafe { SetThreadExecutionState(state) };
}

fn track_name(at: u32, label: Result<HSTRING>, language: Result<HSTRING>) -> String {
    let label = label.unwrap_or_default().to_string();
    let language = language.ok().filter(|language| !language.is_empty() && *language != "und").and_then(|language| Language::CreateLanguage(&language).ok()?.DisplayName().ok()).unwrap_or_default().to_string();
    match (label.is_empty(), language.is_empty()) {
        (true, true) => format!("Track {}", at + 1),
        (false, false) if !label.to_lowercase().contains(&language.to_lowercase()) => format!("{language}, {label}"),
        (false, _) => label,
        (true, false) => language,
    }
}

impl Screen {
    fn new(win: Win, player: &MediaPlayer) -> Result<Self> {
        unsafe {
            let options = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
            let queue = CreateDispatcherQueueController(options)?;
            let hwnd = kit::veil::child(win, WS_EX_NOREDIRECTIONBITMAP)?;
            let compositor = Compositor::new()?;
            let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
            let picture = compositor.CreateSpriteVisual()?;
            picture.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1.0, Y: 1.0 })?;
            let brush = compositor.CreateSurfaceBrushWithSurface(&player.GetSurface(&compositor)?.CompositionSurface()?)?;
            brush.SetStretch(CompositionStretch::Uniform)?;
            picture.SetBrush(&brush)?;
            target.SetRoot(&picture)?;
            Ok(Self { hwnd, _target: target, _compositor: compositor, _queue: queue })
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.player.Close();
    }
}

fn from_span(span: TimeSpan) -> Duration {
    Duration::from_nanos(span.Duration.max(0) as u64 * 100)
}

/// A path as a link, with every odd letter written as its number.
fn link(path: &Path) -> String {
    let text = path.to_string_lossy();
    if crate::files::is_far(path) {
        return text.into_owned();
    }
    let (start, rest) = match text.strip_prefix(r"\\") {
        Some(share) => ("file://", share),
        None => ("file:///", &*text),
    };
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~/:".contains(&byte);
    let rest = rest.replace('\\', "/");
    start.to_string() + &rest.bytes().map(|byte| if plain(byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_links() {
        assert_eq!(link(Path::new(r"C:\My films\50% ä#1.mp4")), "file:///C:/My%20films/50%25%20%C3%A4%231.mp4");
        assert_eq!(link(Path::new(r"\\nas\films\a.mkv")), "file://nas/films/a.mkv");
        assert_eq!(link(Path::new("http://radio.example/a?b=1")), "http://radio.example/a?b=1");
    }
}
