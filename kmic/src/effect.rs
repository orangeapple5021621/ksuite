//! The plugin once more, as one of the sound effects that Windows itself puts into a microphone's way. This needs no
//! other program. Windows' sound engine makes one for every program that listens.

use crate::link::{Mapped, NAME};
use crate::plugin::Mic;
use crate::Frame;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::*};
use windows::core::*;
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, IClassFactory_Impl};

pub const CLASS: GUID = GUID::from_u128(0x3f0c8a52_6d1b_4e0e_9b53_6b7375697465);
pub const FLAGS: APO_FLAG = APO_FLAG(APO_FLAG_DEFAULT.0 | APO_FLAG_INPLACE.0);
const FRACTIONS: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const WRONG_FORMAT: HRESULT = HRESULT(0x887D_0003_u32 as i32);

/// The way the registry writes it.
pub fn class() -> String {
    format!("{{{CLASS:?}}}")
}

/// Windows builds effects into an object of its own, which `implement` cannot do. The tables come first, and the
/// number of each says how far it is from the start.
#[repr(C)]
struct Effect {
    own: &'static IUnknown_Vtbl,
    about: &'static IAudioProcessingObject_Vtbl,
    run: &'static IAudioProcessingObjectRT_Vtbl,
    setup: &'static IAudioProcessingObjectConfiguration_Vtbl,
    of_windows: &'static IAudioSystemEffects_Vtbl,
    /// The object that this one is part of, or this one itself. It answers for all but the first table.
    whole: *mut c_void,
    uses: AtomicU32,
    /// Windows never sets an effect up while sound runs through it.
    mic: UnsafeCell<Mic>,
    channels: UnsafeCell<usize>,
}

static OWN: IUnknown_Vtbl = IUnknown_Vtbl { QueryInterface: find, AddRef: hold, Release: let_go };
static ABOUT: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl::new::<Effect, -1>();
static RUN: IAudioProcessingObjectRT_Vtbl = IAudioProcessingObjectRT_Vtbl::new::<Effect, -2>();
static SETUP: IAudioProcessingObjectConfiguration_Vtbl = IAudioProcessingObjectConfiguration_Vtbl::new::<Effect, -3>();
static OF_WINDOWS: IAudioSystemEffects_Vtbl = IAudioSystemEffects_Vtbl::new::<Effect, -4>();
const TABLES: [GUID; 5] = [IUnknown::IID, IAudioProcessingObject::IID, IAudioProcessingObjectRT::IID, IAudioProcessingObjectConfiguration::IID, IAudioSystemEffects::IID];

unsafe extern "system" fn find(this: *mut c_void, kind: *const GUID, made: *mut *mut c_void) -> HRESULT {
    if kind.is_null() || made.is_null() {
        return E_POINTER;
    }
    *made = std::ptr::null_mut();
    let Some(table) = TABLES.iter().position(|table| *table == *kind) else { return E_NOINTERFACE };
    *made = this.cast::<*const c_void>().add(table).cast();
    if table == 0 { hold(this) } else { (*this.cast::<Effect>()).AddRef() };
    S_OK
}

unsafe extern "system" fn hold(this: *mut c_void) -> u32 {
    (*this.cast::<Effect>()).uses.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn let_go(this: *mut c_void) -> u32 {
    let left = (*this.cast::<Effect>()).uses.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this.cast::<Effect>()));
    }
    left
}

impl Effect {
    /// Returns the first table, for whoever keeps the effect.
    fn make(mic: Mic, whole: Option<&IUnknown>) -> IUnknown {
        let new = Box::into_raw(Box::new(Self {
            own: &OWN,
            about: &ABOUT,
            run: &RUN,
            setup: &SETUP,
            of_windows: &OF_WINDOWS,
            whole: whole.map_or(std::ptr::null_mut(), IUnknown::as_raw),
            uses: AtomicU32::new(1),
            mic: UnsafeCell::new(mic),
            channels: UnsafeCell::new(2),
        }));
        unsafe {
            if whole.is_none() {
                (*new).whole = new.cast();
            }
            IUnknown::from_raw(new.cast())
        }
    }

    fn whole(&self) -> &IUnknown {
        unsafe { IUnknown::from_raw_borrowed(&self.whole) }.expect("set when it was made")
    }
}

/// What the tables after the first one do with a question or a count: they pass it on.
impl IUnknownImpl for Effect {
    type Impl = Self;

    fn get_impl(&self) -> &Self {
        self
    }

    fn get_impl_mut(&mut self) -> &mut Self {
        self
    }

    fn into_inner(self) -> Self {
        self
    }

    unsafe fn QueryInterface(&self, kind: *const GUID, made: *mut *mut c_void) -> HRESULT {
        (self.whole().vtable().QueryInterface)(self.whole, kind, made)
    }

    fn AddRef(&self) -> u32 {
        unsafe { (self.whole().vtable().AddRef)(self.whole) }
    }

    unsafe fn Release(this: *mut Self) -> u32 {
        let whole = (*this).whole;
        ((*this).whole().vtable().Release)(whole)
    }

    fn is_reference_count_one(&self) -> bool {
        self.uses.load(Acquire) == 1
    }

    unsafe fn GetTrustLevel(&self, _: *mut i32) -> HRESULT {
        E_NOTIMPL
    }

    fn to_object(&self) -> ComObject<Self> {
        unreachable!("only for objects that the macro makes")
    }
}

impl ComObjectInner for Effect {
    type Outer = Self;

    fn into_object(self) -> ComObject<Self> {
        unreachable!("only for objects that the macro makes")
    }
}

fn format_of(kind: &IAudioMediaType) -> Result<UNCOMPRESSEDAUDIOFORMAT> {
    let mut format = UNCOMPRESSEDAUDIOFORMAT::default();
    unsafe { kind.GetUncompressedAudioFormat(&mut format)? };
    Ok(format)
}

/// Sound comes and goes in the same form, in fractions, as Windows' engine always has it.
fn agree(other: Ref<IAudioMediaType>, wanted: Ref<IAudioMediaType>) -> Result<IAudioMediaType> {
    let kind = wanted.ok()?;
    let format = format_of(kind)?;
    let fits = |other: &IAudioMediaType| format_of(other).is_ok_and(|other| other.dwSamplesPerFrame == format.dwSamplesPerFrame && other.fFramesPerSecond == format.fFramesPerSecond);
    let is_known = format.guidFormatType == FRACTIONS && format.dwBytesPerSampleContainer == 4 && format.dwSamplesPerFrame > 0;
    if is_known && other.as_ref().is_none_or(fits) { Ok(kind.clone()) } else { Err(WRONG_FORMAT.into()) }
}

impl IAudioProcessingObject_Impl for Effect {
    fn Reset(&self) -> Result<()> {
        Ok(())
    }

    fn GetLatency(&self) -> Result<i64> {
        Ok(0)
    }

    fn GetRegistrationProperties(&self) -> Result<*mut APO_REG_PROPERTIES> {
        let mut about = APO_REG_PROPERTIES {
            clsid: CLASS,
            Flags: FLAGS,
            u32MajorVersion: 1,
            u32MinInputConnections: 1,
            u32MaxInputConnections: 1,
            u32MinOutputConnections: 1,
            u32MaxOutputConnections: 1,
            u32MaxInstances: u32::MAX,
            u32NumAPOInterfaces: 1,
            iidAPOInterfaceList: [IAudioProcessingObject::IID],
            ..Default::default()
        };
        about.szFriendlyName.iter_mut().zip("K Suite Soundboard".encode_utf16()).for_each(|(to, letter)| *to = letter);
        unsafe {
            let place = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()).cast::<APO_REG_PROPERTIES>();
            if place.is_null() {
                return Err(E_POINTER.into());
            }
            place.write(about);
            Ok(place)
        }
    }

    fn Initialize(&self, _: u32, _: *const u8) -> Result<()> {
        Ok(())
    }

    fn IsInputFormatSupported(&self, other: Ref<IAudioMediaType>, wanted: Ref<IAudioMediaType>) -> Result<IAudioMediaType> {
        agree(other, wanted)
    }

    fn IsOutputFormatSupported(&self, other: Ref<IAudioMediaType>, wanted: Ref<IAudioMediaType>) -> Result<IAudioMediaType> {
        agree(other, wanted)
    }

    fn GetInputChannelCount(&self) -> Result<u32> {
        Ok(unsafe { *self.channels.get() } as u32)
    }
}

impl IAudioProcessingObjectConfiguration_Impl for Effect {
    fn LockForProcess(&self, count: u32, inputs: *const *const APO_CONNECTION_DESCRIPTOR, _: u32, _: *const *const APO_CONNECTION_DESCRIPTOR) -> Result<()> {
        unsafe {
            if count != 1 || inputs.is_null() || (*inputs).is_null() {
                return Err(E_INVALIDARG.into());
            }
            let format = format_of((**inputs).pFormat.as_ref().ok_or(E_INVALIDARG)?)?;
            *self.channels.get() = format.dwSamplesPerFrame as usize;
            (*self.mic.get()).set_rate(format.fFramesPerSecond);
        }
        Ok(())
    }

    fn UnlockForProcess(&self) -> Result<()> {
        Ok(())
    }
}

impl IAudioProcessingObjectRT_Impl for Effect {
    fn APOProcess(&self, count: u32, inputs: *const *const APO_CONNECTION_PROPERTY, _: u32, outputs: *mut *mut APO_CONNECTION_PROPERTY) {
        unsafe {
            if count != 1 || inputs.is_null() || outputs.is_null() {
                return;
            }
            let (from, to) = (&**inputs, &mut **outputs);
            let (read, write, channels, frames) = (from.pBuffer as *const f32, to.pBuffer as *mut f32, *self.channels.get(), from.u32ValidFrameCount as usize);
            to.u32ValidFrameCount = from.u32ValidFrameCount;
            to.u32BufferFlags = from.u32BufferFlags;
            if from.u32BufferFlags == BUFFER_INVALID || read.is_null() || write.is_null() || channels == 0 {
                return;
            }
            let is_silent = from.u32BufferFlags == BUFFER_SILENT;
            let mut is_heard = false;
            (*self.mic.get()).run(
                frames,
                |i| if is_silent { [0.0; 2] } else { heard(std::slice::from_raw_parts(read.add(i * channels), channels)) },
                |i, frame| {
                    is_heard |= frame != [0.0; 2];
                    // A silent block can hold anything. The other channels of a block are passed on as they are.
                    let place = write.add(i * channels);
                    (2..channels).for_each(|at| *place.add(at) = if is_silent { 0.0 } else { *read.add(i * channels + at) });
                    said(std::slice::from_raw_parts_mut(place, channels), frame);
                },
            );
            if is_silent && is_heard {
                to.u32BufferFlags = BUFFER_VALID;
            }
        }
    }

    fn CalcInputFrames(&self, frames: u32) -> u32 {
        frames
    }

    fn CalcOutputFrames(&self, frames: u32) -> u32 {
        frames
    }
}

impl IAudioSystemEffects_Impl for Effect {}

fn heard(moment: &[f32]) -> Frame {
    match moment {
        [only] => [*only; 2],
        [left, right, ..] => [*left, *right],
        [] => [0.0; 2],
    }
}

fn said(moment: &mut [f32], [left, right]: Frame) {
    match moment {
        [only] => *only = if left == right { left } else { (left + right) / 2.0 },
        [first, second, ..] => (*first, *second) = (left, right),
        [] => {}
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, kind: *const GUID, made: *mut *mut c_void) -> Result<()> {
        unsafe {
            // Whoever builds it in has to begin with the first table.
            if outer.is_some() && *kind != IUnknown::IID {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            Effect::make(Mic::new(Mapped::create(NAME).ok()), outer.as_ref()).query(kind, made).ok()
        }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// How Windows asks a library for what it can make. The library calls this `DllGetClassObject`.
///
/// # Safety
/// Only for Windows, which passes valid pointers.
#[no_mangle]
pub unsafe extern "system" fn kmic_class_object(class: *const GUID, kind: *const GUID, made: *mut *mut c_void) -> HRESULT {
    if class.is_null() || kind.is_null() || made.is_null() {
        return E_POINTER;
    }
    *made = std::ptr::null_mut();
    if *class != CLASS {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IUnknown = Factory.into();
    factory.query(kind, made)
}

/// Windows' sound engine ends when nobody listens, and the library goes with it.
#[no_mangle]
pub extern "system" fn kmic_can_unload() -> HRESULT {
    S_FALSE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RATE;
    use std::mem::ManuallyDrop;

    #[implement(IAudioMediaType)]
    struct Kind(u32, f32);

    impl IAudioMediaType_Impl for Kind_Impl {
        fn IsCompressedFormat(&self) -> Result<BOOL> {
            Ok(false.into())
        }

        fn IsEqual(&self, _: Ref<IAudioMediaType>) -> Result<u32> {
            Ok(0)
        }

        fn GetAudioFormat(&self) -> *mut windows::Win32::Media::Audio::WAVEFORMATEX {
            std::ptr::null_mut()
        }

        fn GetUncompressedAudioFormat(&self, format: *mut UNCOMPRESSEDAUDIOFORMAT) -> Result<()> {
            unsafe { *format = UNCOMPRESSEDAUDIOFORMAT { guidFormatType: FRACTIONS, dwSamplesPerFrame: self.0, dwBytesPerSampleContainer: 4, dwValidBitsPerSample: 32, fFramesPerSecond: self.1, dwChannelMask: 0 } };
            Ok(())
        }
    }

    fn make(name: &str, channels: u32) -> (IAudioProcessingObjectRT, Mapped) {
        let link = Mapped::create(name).unwrap();
        let effect: IAudioProcessingObjectConfiguration = Effect::make(Mic::new(Mapped::open(name).ok()), None).cast().unwrap();
        let kind: IAudioMediaType = Kind(channels, RATE as f32).into();
        let about = APO_CONNECTION_DESCRIPTOR { pFormat: ManuallyDrop::new(Some(kind)), ..Default::default() };
        unsafe { effect.LockForProcess(&[&about], &[&about]).unwrap() };
        (effect.cast().unwrap(), link)
    }

    fn pass(effect: &IAudioProcessingObjectRT, sound: &mut [f32], channels: usize, flags: APO_BUFFER_FLAGS) -> APO_BUFFER_FLAGS {
        let from = APO_CONNECTION_PROPERTY { pBuffer: sound.as_ptr() as usize, u32ValidFrameCount: (sound.len() / channels) as u32, u32BufferFlags: flags, u32Signature: 0 };
        let mut to = from;
        let (from, mut to_place) = (&raw const from, &raw mut to);
        unsafe { effect.APOProcess(1, &from, 1, &mut to_place) };
        to.u32BufferFlags
    }

    #[test]
    fn a_voice_passes_untouched_until_there_is_music() {
        for channels in [1usize, 2, 4] {
            let (effect, link) = make(&format!("kmic effect {channels} {}", std::process::id()), channels as u32);
            let voice: Vec<f32> = (0..480 * channels).map(|i| (i as f32 * 0.1).sin() * 0.2).collect();
            let mut sound = voice.clone();
            assert_eq!(pass(&effect, &mut sound, channels, BUFFER_VALID), BUFFER_VALID);
            assert_eq!(sound, voice, "{channels} channels");
            assert_eq!(pass(&effect, &mut sound, channels, BUFFER_SILENT), BUFFER_SILENT);

            link.set_voice(Some(1.0));
            link.ring.write((0..4800).map(|_| [0.25; 2]));
            let mut sound = vec![f32::NAN; 960 * channels];
            assert_eq!(pass(&effect, &mut sound, channels, BUFFER_SILENT), BUFFER_VALID);
            let last = &sound[959 * channels..];
            assert!((last[0] - 0.25).abs() < 0.01 && (last[channels.min(2) - 1] - 0.25).abs() < 0.01 && last[channels.min(2)..].iter().all(|sample| *sample == 0.0), "{channels}: {last:?}");
        }
    }

    /// Stands for the object that Windows builds effects into.
    #[implement(IAudioSystemEffects2)]
    struct Whole;

    impl IAudioSystemEffects_Impl for Whole_Impl {}

    impl IAudioSystemEffects2_Impl for Whole_Impl {
        fn GetEffectsList(&self, _: *mut *mut GUID, _: *mut u32, _: windows::Win32::Foundation::HANDLE) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn it_can_be_part_of_another_object() {
        let whole: IUnknown = Whole.into();
        let part = Effect::make(Mic::new(None), Some(&whole));
        let table: IAudioProcessingObjectRT = part.cast().unwrap();
        // Every table but the first belongs to the whole, and is counted there.
        assert!(table.cast::<IUnknown>().unwrap() == whole && table.cast::<IAudioSystemEffects2>().is_ok());
        assert!(part.cast::<IUnknown>().unwrap().as_raw() == part.as_raw() && part.cast::<IClassFactory>().is_err());
        drop(part.clone());
        drop(table);
        assert_eq!(unsafe { (*part.as_raw().cast::<Effect>()).uses.load(Relaxed) }, 1);
    }

    #[test]
    fn windows_gets_an_effect_and_only_that() {
        let mut made = std::ptr::null_mut();
        unsafe {
            assert_eq!(kmic_class_object(&GUID::zeroed(), &IClassFactory::IID, &mut made), CLASS_E_CLASSNOTAVAILABLE);
            kmic_class_object(&CLASS, &IClassFactory::IID, &mut made).ok().unwrap();
            let factory = IClassFactory::from_raw(made);
            let effect: IAudioProcessingObject = factory.CreateInstance(None).unwrap();
            let kind: IAudioMediaType = Kind(2, 48_000.0).into();
            assert!(effect.IsInputFormatSupported(None, &kind).is_ok());
            let other: IAudioMediaType = Kind(1, 48_000.0).into();
            assert!(effect.IsInputFormatSupported(&other, &kind).is_err());
            let about = effect.GetRegistrationProperties().unwrap();
            assert_eq!((*about).clsid, CLASS);
            windows::Win32::System::Com::CoTaskMemFree(Some(about.cast()));
            assert!(effect.cast::<IAudioSystemEffects>().is_ok() && effect.cast::<IAudioProcessingObjectRT>().is_ok());
        }
    }
}
