//! Windows hands every script to this before it runs, in the program that wants to run it. It asks the guard
//! and passes the answer on. Without a guard everything may run.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Antimalware::*;
use windows::Win32::System::Com::*;

/// Also in `ksetup/src/protect.rs`, which tells Windows about it.
pub const CLASS: GUID = GUID::from_u128(0x3d1f8a64_7b0e_4c55_9a53_2f6f5f4b8c21);
const MOST: usize = 16 << 20;
/// How many of the objects below are in use.
static USED: AtomicU32 = AtomicU32::new(0);

struct Count;

impl Count {
    fn new() -> Self {
        USED.fetch_add(1, SeqCst);
        Self
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        USED.fetch_sub(1, SeqCst);
    }
}

#[implement(IAntimalwareProvider)]
struct Provider(#[allow(dead_code)] Count);

/// `wide` has to be exactly as many bytes as Windows keeps for it.
unsafe fn number(stream: &IAmsiStream, which: AMSI_ATTRIBUTE, wide: usize) -> usize {
    let (mut value, mut size) = ([0u8; 8], 0);
    match stream.GetAttribute(which, &mut value[..wide], &mut size) {
        Ok(()) => u64::from_le_bytes(value) as usize,
        Err(_) => 0,
    }
}

unsafe fn name(stream: &IAmsiStream) -> String {
    let (mut value, mut size) = (vec![0u8; 2048], 0);
    if stream.GetAttribute(AMSI_ATTRIBUTE_CONTENT_NAME, &mut value, &mut size).is_err() {
        return String::new();
    }
    let units: Vec<u16> = value[..(size as usize).min(2048)].chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).take_while(|unit| *unit != 0).collect();
    String::from_utf16_lossy(&units)
}

/// Either it lies in memory already, or it has to be asked for piece by piece.
unsafe fn content(stream: &IAmsiStream) -> Vec<u8> {
    let size = number(stream, AMSI_ATTRIBUTE_CONTENT_SIZE, 8).min(MOST);
    let address = number(stream, AMSI_ATTRIBUTE_CONTENT_ADDRESS, size_of::<usize>());
    if address != 0 {
        return std::slice::from_raw_parts(address as *const u8, size).to_vec();
    }
    let (mut all, mut part) = (Vec::with_capacity(size), vec![0; 1 << 16]);
    while all.len() < size {
        let mut read = 0;
        if stream.Read(all.len() as u64, &mut part, &mut read).is_err() || read == 0 {
            break;
        }
        all.extend_from_slice(&part[..read as usize]);
    }
    all
}

impl IAntimalwareProvider_Impl for Provider_Impl {
    fn Scan(&self, stream: Ref<'_, IAmsiStream>) -> Result<AMSI_RESULT> {
        let stream = stream.ok()?;
        let is_bad = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { kguard::talk::is_bad(&name(stream), &content(stream)) })).unwrap_or(false);
        Ok(if is_bad { AMSI_RESULT_DETECTED } else { AMSI_RESULT_NOT_DETECTED })
    }

    fn CloseSession(&self, _: u64) {}

    fn DisplayName(&self) -> Result<PWSTR> {
        let name: Vec<u16> = "K Suite Guard\0".encode_utf16().collect();
        unsafe {
            let copy = CoTaskMemAlloc(name.len() * 2).cast::<u16>();
            if copy.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            copy.copy_from_nonoverlapping(name.as_ptr(), name.len());
            Ok(PWSTR(copy))
        }
    }
}

#[implement(IClassFactory)]
struct Factory(#[allow(dead_code)] Count);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, which: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let provider: IAntimalwareProvider = Provider(Count::new()).into();
        unsafe { provider.query(which, object).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() { USED.fetch_add(1, SeqCst) } else { USED.fetch_sub(1, SeqCst) };
        Ok(())
    }
}

/// # Safety
/// Called by Windows with places it may be written to.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, which: *const GUID, object: *mut *mut c_void) -> HRESULT {
    if *class != CLASS {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory(Count::new()).into();
    factory.query(which, object)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if USED.load(SeqCst) == 0 { S_OK } else { S_FALSE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_be_made_and_goes_again() {
        unsafe {
            let mut object = std::ptr::null_mut();
            DllGetClassObject(&CLASS, &IClassFactory::IID, &mut object).ok().unwrap();
            let factory = IClassFactory::from_raw(object);
            let provider: IAntimalwareProvider = factory.CreateInstance(None::<&IUnknown>).unwrap();
            let name = provider.DisplayName().unwrap();
            assert_eq!(name.to_string().unwrap(), "K Suite Guard");
            CoTaskMemFree(Some(name.0.cast()));
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            drop((provider, factory));
            assert_eq!(DllCanUnloadNow(), S_OK);
            assert_eq!(DllGetClassObject(&GUID::zeroed(), &IClassFactory::IID, &mut object), CLASS_E_CLASSNOTAVAILABLE);
        }
    }
}
