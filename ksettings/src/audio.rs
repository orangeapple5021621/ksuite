//! Windows' speakers and microphones: which there are, how they are set, and how to change that. Much of it goes
//! through `IPolicyConfig`, which Windows' own sound window uses and Microsoft never wrote about.

use kit::policy::policy;
use windows::core::*;
use windows::Win32::Devices::FunctionDiscovery::{PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::SHStrDupW;

const WHOLE_NUMBERS: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const FRACTIONS: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const EXTENSIBLE: u16 = 0xFFFE;

const fn key(set: u128, pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid: GUID::from_u128(set), pid }
}

/// One thing that a device either does or doesn't.
pub struct Flag {
    key: PROPERTYKEY,
    of_effects: bool,
    /// Windows writes some of these as a number and others as yes or no.
    is_number: bool,
    /// What counts while nothing was ever chosen.
    usual: bool,
}

pub const NO_EFFECTS: Flag = Flag { key: key(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e, 5), of_effects: true, is_number: true, usual: false };
pub const ALONE: Flag = Flag { key: key(0xb3f8fa53_0004_438e_9003_51a46e139bfc, 3), of_effects: false, is_number: true, usual: true };
pub const FIRST: Flag = Flag { key: key(0xb3f8fa53_0004_438e_9003_51a46e139bfc, 4), of_effects: false, is_number: true, usual: true };
pub const LISTEN: Flag = Flag { key: key(0x24dbb0fc_9311_4b3d_9cf0_18ff155639d4, 1), of_effects: false, is_number: false, usual: false };
/// The speakers that a microphone is heard through. Empty means the ones in use.
const LISTEN_WITH: PROPERTYKEY = key(0x24dbb0fc_9311_4b3d_9cf0_18ff155639d4, 0);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Ready,
    Off,
    Unplugged,
}

pub struct Device {
    pub id: String,
    /// What it is called, and the part of the PC it belongs to.
    pub name: String,
    pub from: String,
    pub state: State,
    device: IMMDevice,
}

/// How finely sound is cut up.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Quality {
    pub rate: u32,
    pub bits: u16,
}

impl Quality {
    pub fn shown(self) -> String {
        format!("{} bit, {} kHz", self.bits, self.rate as f32 / 1000.0)
    }
}

pub fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Id and name of every device that can be used now.
pub fn ready(flow: EDataFlow) -> Result<Vec<(String, String)>> {
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..all.GetCount()?).map(|i| {
            let device = all.Item(i)?;
            Ok((id_of(&device)?, device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string()))
        }).collect()
    }
}

/// Every device that Windows knows, also those that are off or not plugged in.
pub fn all(flow: EDataFlow) -> Result<Vec<Device>> {
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0 | DEVICE_STATE_UNPLUGGED.0))?;
        let mut found: Vec<Device> = (0..all.GetCount()?).filter_map(|i| describe(all.Item(i).ok()?).ok()).collect();
        found.sort_by_key(|device| (device.state as u8, device.name.to_lowercase(), device.from.to_lowercase()));
        Ok(found)
    }
}

unsafe fn describe(device: IMMDevice) -> Result<Device> {
    let about = device.OpenPropertyStore(STGM_READ)?;
    let state = match device.GetState()? {
        DEVICE_STATE_ACTIVE => State::Ready,
        DEVICE_STATE_DISABLED => State::Off,
        _ => State::Unplugged,
    };
    Ok(Device { id: id_of(&device)?, name: about.GetValue(&PKEY_Device_DeviceDesc)?.to_string(), from: about.GetValue(&PKEY_DeviceInterface_FriendlyName)?.to_string(), state, device })
}

fn id_of(device: &IMMDevice) -> Result<String> {
    unsafe {
        let id = device.GetId()?;
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0 as *const _));
        Ok(text)
    }
}

pub fn default_id(flow: EDataFlow, role: ERole) -> Result<String> {
    id_of(&unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, role)? })
}

pub fn make_default(id: &str, roles: &[ERole]) -> Result<()> {
    let policy = policy()?;
    roles.iter().try_for_each(|role| unsafe { policy.set_default(PCWSTR(HSTRING::from(id).as_ptr()), *role).ok() })
}

pub fn set_on(id: &str, on: bool) -> Result<()> {
    unsafe { policy()?.set_visible(PCWSTR(HSTRING::from(id).as_ptr()), on as i32).ok() }
}

pub fn rename(id: &str, name: &str) -> Result<()> {
    set_text(id, &PKEY_Device_DeviceDesc, name)
}

pub fn flag(id: &str, flag: &Flag) -> bool {
    let mut value = PROPVARIANT::default();
    let answer = policy().and_then(|policy| unsafe { policy.property(PCWSTR(HSTRING::from(id).as_ptr()), flag.of_effects as i32, &flag.key, &mut value).ok() });
    if answer.is_err() || value.is_empty() {
        return flag.usual;
    }
    bool::try_from(&value).or_else(|_| u32::try_from(&value).map(|number| number != 0)).unwrap_or(flag.usual)
}

pub fn set_flag(id: &str, flag: &Flag, on: bool) -> Result<()> {
    let value = if flag.is_number { PROPVARIANT::from(on as u32) } else { PROPVARIANT::from(on) };
    unsafe { policy()?.set_property(PCWSTR(HSTRING::from(id).as_ptr()), flag.of_effects as i32, &flag.key, &value).ok() }
}

/// The speakers a microphone is heard through, or nothing for the ones in use.
pub fn listens_with(id: &str) -> String {
    let mut value = PROPVARIANT::default();
    let answer = policy().and_then(|policy| unsafe { policy.property(PCWSTR(HSTRING::from(id).as_ptr()), 0, &LISTEN_WITH, &mut value).ok() });
    if answer.is_ok() && !value.is_empty() { value.to_string() } else { String::new() }
}

pub fn listen_with(id: &str, speakers: &str) -> Result<()> {
    set_text(id, &LISTEN_WITH, speakers)
}

fn set_text(id: &str, key: &PROPERTYKEY, text: &str) -> Result<()> {
    let mut value = PROPVARIANT::default();
    unsafe {
        // The value owns its text from here on.
        let inner = &mut *value.Anonymous.Anonymous;
        inner.Anonymous.pwszVal = SHStrDupW(&HSTRING::from(text))?;
        inner.vt = VT_LPWSTR;
        policy()?.set_property(PCWSTR(HSTRING::from(id).as_ptr()), 0, key, &value).ok()
    }
}

/// Channels, which speakers those are, and how fine the sound is now.
fn shape(id: &str) -> Result<(u16, u32, Quality)> {
    unsafe {
        let mut format = std::ptr::null_mut();
        policy()?.device_format(PCWSTR(HSTRING::from(id).as_ptr()), 0, &mut format).ok()?;
        let plain = std::ptr::read_unaligned(format);
        let is_long = plain.wFormatTag == EXTENSIBLE && plain.cbSize >= 22;
        let (mask, bits) = if is_long {
            let long = std::ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>());
            (long.dwChannelMask, long.Samples.wValidBitsPerSample)
        } else {
            (if plain.nChannels == 1 { SPEAKER_FRONT_CENTER } else { SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT }, plain.wBitsPerSample)
        };
        CoTaskMemFree(Some(format.cast()));
        Ok((plain.nChannels, mask, Quality { rate: plain.nSamplesPerSec, bits }))
    }
}

const SPEAKER_FRONT_LEFT: u32 = 1;
const SPEAKER_FRONT_RIGHT: u32 = 2;
const SPEAKER_FRONT_CENTER: u32 = 4;

fn written(channels: u16, mask: u32, quality: Quality, room: u16, kind: GUID) -> WAVEFORMATEXTENSIBLE {
    let size = channels * room / 8;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX { wFormatTag: EXTENSIBLE, nChannels: channels, nSamplesPerSec: quality.rate, nAvgBytesPerSec: quality.rate * size as u32, nBlockAlign: size, wBitsPerSample: room, cbSize: 22 },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: quality.bits },
        dwChannelMask: mask,
        SubFormat: kind,
    }
}

/// How many bits a number of this size may take up. Some devices want 24 of them packed, others in 32.
fn rooms(bits: u16) -> &'static [u16] {
    match bits {
        16 => &[16],
        24 => &[32, 24],
        _ => &[32],
    }
}

impl Device {
    pub fn volume(&self) -> Result<IAudioEndpointVolume> {
        unsafe { self.device.Activate(CLSCTX_ALL, None) }
    }

    /// Everything the device can do, and what it does now.
    pub fn qualities(&self) -> Result<(Vec<Quality>, Quality)> {
        let (channels, mask, now) = shape(&self.id)?;
        let client: IAudioClient = unsafe { self.device.Activate(CLSCTX_ALL, None)? };
        let fits = |quality: Quality| rooms(quality.bits).iter().any(|room| {
            let format = written(channels, mask, quality, *room, WHOLE_NUMBERS);
            unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, (&raw const format).cast(), None) == S_OK }
        });
        let every = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000].into_iter().flat_map(|rate| [16, 24, 32].map(|bits| Quality { rate, bits }));
        let mut all: Vec<Quality> = every.filter(|quality| *quality == now || fits(*quality)).collect();
        if !all.contains(&now) {
            all.push(now);
            all.sort();
        }
        Ok((all, now))
    }

    /// The part of the sound card that makes a quiet microphone louder, and how much it can add, in decibels.
    pub fn boost(&self) -> Option<Boost> {
        unsafe {
            let ways: IDeviceTopology = self.device.Activate(CLSCTX_ALL, None).ok()?;
            let start: IPart = ways.GetConnector(0).ok()?.GetConnectedTo().ok()?.cast().ok()?;
            find_boost(&start, 0)
        }
    }
}

pub struct Boost {
    level: IAudioVolumeLevel,
    most: f32,
}

/// Follows the sound back towards the plug. A boost only ever adds, which tells it from the volume.
unsafe fn find_boost(part: &IPart, deep: u32) -> Option<Boost> {
    let mut level: Option<IAudioVolumeLevel> = None;
    let _ = part.Activate(CLSCTX_ALL.0, &IAudioVolumeLevel::IID, Some((&raw mut level).cast()));
    if let Some(level) = level {
        let (mut least, mut most, mut step) = (0.0, 0.0, 0.0);
        if level.GetLevelRange(0, &mut least, &mut most, &mut step).is_ok() && least >= 0.0 && most > 0.0 {
            return Some(Boost { level, most });
        }
    }
    let before = part.EnumPartsIncoming().ok().filter(|_| deep < 12)?;
    (0..before.GetCount().unwrap_or(0)).find_map(|i| find_boost(&before.GetPart(i).ok()?, deep + 1))
}

impl Boost {
    /// From nothing to the most it can add, as 0 to 1.
    pub fn at(&self) -> f32 {
        unsafe { self.level.GetLevel(0) }.unwrap_or(0.0) / self.most
    }

    pub fn set(&self, at: f32) {
        for channel in 0..unsafe { self.level.GetChannelCount() }.unwrap_or(0) {
            let _ = unsafe { self.level.SetLevel(channel, at * self.most, None) };
        }
    }

    pub fn most(&self) -> f32 {
        self.most
    }
}

pub fn set_quality(id: &str, quality: Quality) -> Result<()> {
    let (channels, mask, _) = shape(id)?;
    let mix = written(channels, mask, Quality { bits: 32, ..quality }, 32, FRACTIONS);
    let id = HSTRING::from(id);
    let policy = policy()?;
    let mut last = Ok(());
    for room in rooms(quality.bits) {
        let format = written(channels, mask, quality, *room, WHOLE_NUMBERS);
        last = unsafe { policy.set_device_format(PCWSTR(id.as_ptr()), (&raw const format).cast(), (&raw const mix).cast()).ok() };
        if last.is_ok() {
            break;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_say_how_much_room_they_take() {
        let format = written(2, 3, Quality { rate: 48_000, bits: 24 }, 32, WHOLE_NUMBERS);
        let (plain, bits) = (format.Format, unsafe { format.Samples.wValidBitsPerSample });
        assert_eq!(({ plain.nBlockAlign }, { plain.nAvgBytesPerSec }, bits, size_of::<WAVEFORMATEXTENSIBLE>()), (8, 384_000, 24, 40));
        assert_eq!(Quality { rate: 44_100, bits: 16 }.shown(), "16 bit, 44.1 kHz");
    }

    /// `cargo test -p ksettings every_sound_device -- --ignored --nocapture`: only reads.
    #[test]
    #[ignore = "depends on the PC"]
    fn every_sound_device() {
        crate::worker::prepare();
        for flow in [eRender, eCapture] {
            for device in all(flow).unwrap() {
                println!("{:?} {} / {}", device.state, device.name, device.from);
                println!("   effects {} alone {} first {} listen {} with {:?}", !flag(&device.id, &NO_EFFECTS), flag(&device.id, &ALONE), flag(&device.id, &FIRST), flag(&device.id, &LISTEN), listens_with(&device.id));
                if device.state == State::Ready {
                    let start = std::time::Instant::now();
                    println!("   {:?} boost {:?} in {:?}", device.qualities().map(|(all, now)| (all.iter().map(|q| q.shown()).collect::<Vec<_>>(), now.shown())), device.boost().map(|boost| (boost.at(), boost.most())), start.elapsed());
                }
            }
        }
    }
}
