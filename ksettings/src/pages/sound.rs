//! Which speakers and microphone Windows uses, and how loud they and the programs are.

use crate::rows::{percent, Group, Row};
use kit::program::{description, path_of};
use kit::registry::{number, set_number, USER};
use windows::core::*;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

/// Windows' own Settings chooses the default device with this; it was never documented.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn unused_0(&self) -> HRESULT;
    unsafe fn unused_1(&self) -> HRESULT;
    unsafe fn unused_2(&self) -> HRESULT;
    unsafe fn unused_3(&self) -> HRESULT;
    unsafe fn unused_4(&self) -> HRESULT;
    unsafe fn unused_5(&self) -> HRESULT;
    unsafe fn unused_6(&self) -> HRESULT;
    unsafe fn unused_7(&self) -> HRESULT;
    unsafe fn unused_8(&self) -> HRESULT;
    unsafe fn unused_9(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}

const AUDIO: &str = r"Software\Microsoft\Multimedia\Audio";
const CALLS: [&str; 4] = ["Silent", "Much quieter", "A bit quieter", "As loud as before"];
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn read() -> Vec<Group> {
    vec![
        Group::new("What you hear", side(eRender, "\u{E7F5}", "Speakers", "Volume")),
        Group::new("What you say", side(eCapture, "\u{E720}", "Microphone", "Microphone volume")),
        Group::new("Programs that make sound", programs().unwrap_or_default()),
        Group::new("More", vec![
            Row::pick("\u{E717}", "During a call, other sounds are", CALLS.map(String::from).to_vec(), number(USER, AUDIO, "UserDuckingPreference").unwrap_or(1).min(3) as usize, |i| {
                set_number(AUDIO, "UserDuckingPreference", i as u32);
            }),
            Row::button("\u{E767}", "Every detail of a device", "Open", || crate::open("control.exe", "mmsys.cpl")).note("Format, enhancements and listening to a microphone"),
        ]),
    ]
}

/// One row for each program, however many sounds it plays at once.
fn programs() -> Result<Vec<Row>> {
    let mut found: Vec<(String, f32)> = Vec::new();
    each_program(|path, volume| {
        if !found.iter().any(|(known, _)| *known == path) {
            found.push((path, unsafe { volume.GetMasterVolume() }.unwrap_or(1.0)));
        }
    })?;
    let mut rows: Vec<Row> = found.into_iter().map(|(path, level)| {
        let name = match path.as_str() {
            "" => "Windows sounds".into(),
            path => description(path).unwrap_or_else(|| std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        };
        let key = path.clone();
        let row = Row::level("\u{E767}", name, level, percent, move |at| {
            let _ = each_program(|path, volume| if path == key {
                let _ = unsafe { volume.SetMasterVolume(at, std::ptr::null()) };
            });
        });
        if path.is_empty() { row } else { row.icon(path) }
    }).collect();
    rows.sort_by_key(|row| row.title.to_lowercase());
    Ok(rows)
}

/// Calls `with` for every sound of a program that is open. Windows' own sounds have no path.
fn each_program(mut with: impl FnMut(String, &ISimpleAudioVolume)) -> Result<()> {
    unsafe {
        let device = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let sounds = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
        for i in 0..sounds.GetCount()? {
            let sound: IAudioSessionControl2 = sounds.GetSession(i)?.cast()?;
            let path = if sound.IsSystemSoundsSession() == S_OK { String::new() } else { path_of(sound.GetProcessId().unwrap_or(0)) };
            if sound.GetState()? != AudioSessionStateExpired && (sound.IsSystemSoundsSession() == S_OK || !path.is_empty()) {
                with(path, &sound.cast()?);
            }
        }
        Ok(())
    }
}

fn side(flow: EDataFlow, glyph: &'static str, device: &str, volume: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let found = devices(flow).unwrap_or_default();
    let (ids, names): (Vec<String>, Vec<String>) = found.into_iter().unzip();
    let chosen = default_id(flow).ok().and_then(|now| ids.iter().position(|id| *id == now));
    if let Some(chosen) = chosen {
        rows.push(Row::pick(glyph, device, names, chosen, move |i| {
            let _ = make_default(&ids[i]);
        }));
    }
    if let Ok((level, muted)) = control(flow).and_then(|c| unsafe { Ok((c.GetMasterVolumeLevelScalar()?, c.GetMute()?.as_bool())) }) {
        rows.push(Row::level("\u{E995}", volume, level, percent, move |at| {
            if let Ok(control) = control(flow) {
                let _ = unsafe { control.SetMasterVolumeLevelScalar(at, std::ptr::null()) };
            }
        }));
        rows.push(Row::switch("\u{E74F}", "Muted", muted, move |on| {
            if let Ok(control) = control(flow) {
                let _ = unsafe { control.SetMute(on, std::ptr::null()) };
            }
        }));
    }
    rows
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Id and name of every device that is plugged in.
fn devices(flow: EDataFlow) -> Result<Vec<(String, String)>> {
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..all.GetCount()?).map(|i| {
            let device = all.Item(i)?;
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?;
            Ok((id_of(&device)?, name.to_string()))
        }).collect()
    }
}

fn id_of(device: &IMMDevice) -> Result<String> {
    unsafe {
        let id = device.GetId()?;
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0 as *const _));
        Ok(text)
    }
}

fn default_id(flow: EDataFlow) -> Result<String> {
    id_of(&unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, eConsole)? })
}

fn control(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, eConsole)?.Activate(CLSCTX_ALL, None) }
}

fn make_default(id: &str) -> Result<()> {
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        let id = HSTRING::from(id);
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok()?;
        }
        Ok(())
    }
}
