//! The main volume. Windows says when it changes, so nobody has to keep asking.

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const CHANGED: u32 = WM_APP + 14;

static TARGET: AtomicIsize = AtomicIsize::new(0);
/// Set as soon as Windows plays through another device.
static MOVED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Never released: when the program ends, Windows may already have unloaded what that needs.
    static SPEAKER: RefCell<ManuallyDrop<Option<Speaker>>> = const { RefCell::new(ManuallyDrop::new(None)) };
}

struct Speaker {
    devices: IMMDeviceEnumerator,
    notice: IAudioEndpointVolumeCallback,
    volume: Option<IAudioEndpointVolume>,
}

impl Speaker {
    fn new() -> Result<Self> {
        let notice = ComObject::new(Notice);
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            devices.RegisterEndpointNotificationCallback(&notice.to_interface::<IMMNotificationClient>())?;
            Ok(Self { devices, notice: notice.to_interface(), volume: None })
        }
    }

    fn open(&mut self, device: Result<IMMDevice>) -> Result<()> {
        unsafe {
            if let Some(old) = self.volume.take() {
                let _ = old.UnregisterControlChangeNotify(&self.notice);
            }
            let volume: IAudioEndpointVolume = device?.Activate(CLSCTX_ALL, None)?;
            volume.RegisterControlChangeNotify(&self.notice)?;
            self.volume = Some(volume);
        }
        Ok(())
    }
}

/// Posts `CHANGED` to `target` whenever the volume or the device changes, whoever does it.
pub fn watch(target: HWND) {
    TARGET.store(target.0 as isize, Relaxed);
}

/// How loud it is, 0 to 1, and whether it is muted.
pub fn read() -> (f32, bool) {
    ask(|volume| unsafe { Ok((volume.GetMasterVolumeLevelScalar()?, volume.GetMute()?.as_bool())) }).unwrap_or((0.0, true))
}

pub fn set(level: f32) {
    ask(|volume| unsafe {
        volume.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null())?;
        volume.SetMute(level <= 0.0, std::ptr::null())
    });
}

pub fn toggle_mute() {
    ask(|volume| unsafe { volume.SetMute(!volume.GetMute()?.as_bool(), std::ptr::null()) });
}

fn ask<T>(work: impl Fn(&IAudioEndpointVolume) -> Result<T>) -> Option<T> {
    SPEAKER.with_borrow_mut(|speaker| {
        if speaker.is_none() {
            **speaker = Speaker::new().ok();
        }
        let speaker = speaker.as_mut()?;
        if MOVED.swap(false, Relaxed) || speaker.volume.is_none() {
            speaker.open(unsafe { speaker.devices.GetDefaultAudioEndpoint(eRender, eConsole) }).ok()?;
        }
        let answer = work(speaker.volume.as_ref()?);
        if answer.is_err() {
            // The device was pulled out; the next question goes to the one that replaces it.
            MOVED.store(true, Relaxed);
        }
        answer.ok()
    })
}

#[implement(IMMNotificationClient, IAudioEndpointVolumeCallback)]
struct Notice;

fn tell() {
    let target = HWND(TARGET.load(Relaxed) as *mut _);
    if !target.is_invalid() {
        let _ = unsafe { PostMessageW(Some(target), CHANGED, WPARAM(0), LPARAM(0)) };
    }
}

impl IAudioEndpointVolumeCallback_Impl for Notice_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        tell();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Notice_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            MOVED.store(true, Relaxed);
            tell();
        }
        Ok(())
    }

    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// `cargo test -p kshell volume -- --ignored --nocapture`: changes the volume of a speaker
    /// that is connected but not in use, and puts it back.
    #[test]
    #[ignore = "talks to the real speakers"]
    fn a_change_is_reported_without_asking() {
        let window = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap()
        };
        let told = || {
            let (start, mut message) = (Instant::now(), MSG::default());
            while start.elapsed() < Duration::from_secs(1) {
                if unsafe { PeekMessageW(&mut message, Some(window), CHANGED, CHANGED, PM_REMOVE) }.as_bool() {
                    return Some(start.elapsed());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            None
        };
        watch(window);
        let mut speaker = Speaker::new().unwrap();
        let unused = unsafe {
            let used = speaker.devices.GetDefaultAudioEndpoint(eRender, eConsole).unwrap().GetId().unwrap().to_string().unwrap();
            let all = speaker.devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).unwrap();
            let mut others = (0..all.GetCount().unwrap()).filter_map(|i| all.Item(i).ok());
            others.find(|device| device.GetId().unwrap().to_string().unwrap() != used).expect("only one speaker")
        };
        speaker.open(Ok(unused)).unwrap();
        let volume = speaker.volume.clone().unwrap();
        let before = unsafe { volume.GetMasterVolumeLevelScalar().unwrap() };
        for level in [if before > 0.5 { before - 0.1 } else { before + 0.1 }, before] {
            unsafe { volume.SetMasterVolumeLevelScalar(level, std::ptr::null()).unwrap() };
            let after = told();
            println!("{level:.2}, reported after {after:.1?}");
            assert!(after.is_some());
        }
        assert!((unsafe { volume.GetMasterVolumeLevelScalar().unwrap() } - before).abs() < 0.001);
    }

    /// `ask` keeps one speaker open and moves on when Windows does.
    #[test]
    fn another_device_is_opened_with_the_next_question() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let opened = || SPEAKER.with_borrow(|speaker| speaker.as_ref().and_then(|speaker| speaker.volume.as_ref()).map(|volume| volume.as_raw()));
        let first = read();
        let kept = opened();
        assert_eq!((read(), opened()), (first, kept));
        MOVED.store(true, Relaxed);
        assert_eq!(read(), first);
        assert!(!MOVED.load(Relaxed));
        assert_eq!(opened().is_some(), kept.is_some());
    }
}
