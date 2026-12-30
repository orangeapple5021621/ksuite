//! Windows' sound devices: playing to one, listening to a microphone, or to a single program.

use std::mem::ManuallyDrop;
use std::sync::mpsc;
use std::time::Duration;
use windows::core::{implement, w, Interface, Ref, Result, HRESULT, HSTRING, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VT_BLOB;

/// Left and right at one moment.
pub type Frame = [f32; 2];
/// Moments per second.
pub const RATE: u32 = 48_000;

/// Prepares a thread for sound: Windows runs it before ordinary work.
pub fn join_audio() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut task = 0;
        let _ = AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task);
    }
}

pub fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Everything that can play sound right now, as (id, name).
pub fn speakers() -> Vec<(String, String)> {
    list(eRender)
}

/// The same for everything that can hear.
pub fn microphones() -> Vec<(String, String)> {
    list(eCapture)
}

fn list(flow: EDataFlow) -> Vec<(String, String)> {
    let list = || unsafe {
        let all = devices()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..all.GetCount()?).map(|i| all.Item(i).and_then(|device| Ok((id(&device)?, name(&device)?)))).collect::<Result<Vec<_>>>()
    };
    list().unwrap_or_default()
}

/// The id of the speakers Windows uses, or of the microphone.
pub fn default_id(microphone: bool) -> Option<String> {
    let flow = if microphone { eCapture } else { eRender };
    unsafe { id(&devices().ok()?.GetDefaultAudioEndpoint(flow, eConsole).ok()?).ok() }
}

/// The microphone that Windows gives to programs, and the one for calls if that is another.
pub fn microphones_in_use() -> Vec<String> {
    let default = |role| unsafe { id(&devices()?.GetDefaultAudioEndpoint(eCapture, role)?) };
    let mut all: Vec<String> = [eConsole, eCommunications].into_iter().filter_map(|role| default(role).ok()).collect();
    all.dedup();
    all
}

/// # Safety
/// The device has to be one that Windows gave.
pub unsafe fn id(device: &IMMDevice) -> Result<String> {
    Ok(owned(device.GetId()?))
}

unsafe fn name(device: &IMMDevice) -> Result<String> {
    let value = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?;
    Ok(owned(PropVariantToStringAlloc(&value)?))
}

unsafe fn owned(text: PWSTR) -> String {
    let copy = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0.cast()));
    copy
}

/// 32-bit stereo at the suite's rate. Windows converts to and from whatever the device wants.
const FORMAT: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: 3,
    nChannels: 2,
    nSamplesPerSec: RATE,
    nAvgBytesPerSec: RATE * 8,
    nBlockAlign: 8,
    wBitsPerSample: 32,
    cbSize: 0,
};

/// A running connection that wakes its thread whenever there is sound to move.
struct Stream {
    client: IAudioClient,
    ready: HANDLE,
}

impl Stream {
    fn start(client: IAudioClient, flags: u32) -> Result<Self> {
        unsafe {
            let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            let flags = flags | convert | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &FORMAT, None)?;
            let stream = Self { client, ready: CreateEventW(None, false, false, None)? };
            stream.client.SetEventHandle(stream.ready)?;
            Ok(stream)
        }
    }

    /// False if nothing happened for a fifth of a second.
    fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.ready, 200) == WAIT_OBJECT_0 }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.ready);
        }
    }
}

pub struct Speaker {
    stream: Stream,
    buffer: IAudioRenderClient,
    size: u32,
}

impl Speaker {
    pub fn open(id: &str) -> Result<Self> {
        unsafe {
            let device = devices()?.GetDevice(&HSTRING::from(id))?;
            let stream = Stream::start(device.Activate(CLSCTX_ALL, None)?, 0)?;
            let speaker = Self { size: stream.client.GetBufferSize()?, buffer: stream.client.GetService()?, stream };
            speaker.stream.client.Start()?;
            Ok(speaker)
        }
    }

    /// Waits until there is room, then has `fill` make that much sound.
    pub fn play(&self, fill: impl FnOnce(&mut [Frame])) -> Result<()> {
        if !self.stream.wait() {
            // Asking for the state reports a device that was unplugged.
            return unsafe { self.stream.client.GetCurrentPadding() }.map(|_| ());
        }
        unsafe {
            let room = self.size.saturating_sub(self.stream.client.GetCurrentPadding()?);
            if room > 0 {
                let data = self.buffer.GetBuffer(room)?;
                fill(std::slice::from_raw_parts_mut(data.cast(), room as usize));
                self.buffer.ReleaseBuffer(room, 0)?;
            }
            Ok(())
        }
    }
}

/// Hears a microphone, or one program and the processes it started, whichever device they play on.
pub struct Listener {
    stream: Stream,
    buffer: IAudioCaptureClient,
}

impl Listener {
    pub fn open(process: u32) -> Result<Self> {
        Self::programs(process, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE)
    }

    /// Hears all other programs at once.
    pub fn others() -> Result<Self> {
        Self::programs(std::process::id(), PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE)
    }

    fn programs(process: u32, which: PROCESS_LOOPBACK_MODE) -> Result<Self> {
        unsafe {
            let stream = Stream::start(activate(process, which)?, AUDCLNT_STREAMFLAGS_LOOPBACK)?;
            let listener = Self { buffer: stream.client.GetService()?, stream };
            listener.stream.client.Start()?;
            Ok(listener)
        }
    }

    pub fn microphone(id: &str) -> Result<Self> {
        Self::microphone_for(id, false)
    }

    /// Windows may clean up the sound of a microphone for a call.
    pub fn microphone_for(id: &str, is_call: bool) -> Result<Self> {
        unsafe {
            let client: IAudioClient2 = devices()?.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None)?;
            if is_call {
                client.SetClientProperties(&AudioClientProperties { cbSize: size_of::<AudioClientProperties>() as u32, eCategory: AudioCategory_Communications, ..Default::default() })?;
            }
            let stream = Stream::start(client.into(), 0)?;
            let listener = Self { buffer: stream.client.GetService()?, stream };
            listener.stream.client.Start()?;
            Ok(listener)
        }
    }

    /// Waits for sound and hands over all there is; nothing while the program is quiet.
    pub fn hear(&self, mut take: impl FnMut(&[Frame])) -> Result<()> {
        self.stream.wait();
        unsafe {
            while self.buffer.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.buffer.GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
                    take(std::slice::from_raw_parts(data.cast(), count as usize));
                }
                self.buffer.ReleaseBuffer(count)?;
            }
        }
        Ok(())
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Asks Windows for a recording of just one program, or of all but that one.
fn activate(process: u32, which: PROCESS_LOOPBACK_MODE) -> Result<IAudioClient> {
    let mut wanted = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: which,
            },
        },
    };
    let blob = BLOB { cbSize: size_of_val(&wanted) as u32, pBlobData: (&raw mut wanted).cast() };
    let value = PROPVARIANT_0_0 { vt: VT_BLOB, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { blob } };
    // The value only borrows `wanted`, so it must not free it.
    let value = ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(value) } });
    let (send, done) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Done(send).into();
    unsafe {
        let work = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*value), &handler)?;
        done.recv_timeout(Duration::from_secs(3)).map_err(|_| E_FAIL)?;
        let (mut result, mut client) = (HRESULT(0), None);
        work.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client.ok_or(E_FAIL)?.cast()
    }
}
