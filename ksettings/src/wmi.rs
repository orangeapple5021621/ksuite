//! Asks Windows' own directory of everything inside the PC, and has it carry out changes.

use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::*;
use windows::Win32::System::Wmi::*;

const PATIENCE: i32 = 15_000;

pub struct Directory(IWbemServices);

/// Something in the directory, such as a drive.
pub struct Thing(IWbemClassObject);

impl Directory {
    pub fn open(place: &str) -> Result<Self> {
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let nothing = BSTR::new();
            let services = locator.ConnectServer(&BSTR::from(place), &nothing, &nothing, &nothing, 0, &nothing, None)?;
            CoSetProxyBlanket(&services, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
            Ok(Self(services))
        }
    }

    pub fn find(&self, question: &str) -> Result<Vec<Thing>> {
        unsafe {
            let answer = self.0.ExecQuery(&BSTR::from("WQL"), &BSTR::from(question), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
            let mut all = Vec::new();
            loop {
                let (mut next, mut count) = ([None], 0);
                answer.Next(PATIENCE, &mut next, &mut count).ok()?;
                match next[0].take() {
                    Some(thing) => all.push(Thing(thing)),
                    None => return Ok(all),
                }
            }
        }
    }

    /// A kind of thing, for what can be done without having one.
    pub fn kind(&self, name: &str) -> Result<Thing> {
        let mut kind = None;
        unsafe { self.0.GetObject(&BSTR::from(name), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut kind), None)? };
        kind.map(Thing).ok_or_else(Error::empty)
    }

    pub fn remove(&self, thing: &Thing) -> Result<()> {
        unsafe { self.0.DeleteInstance(&BSTR::from(thing.text("__PATH")), WBEM_GENERIC_FLAG_TYPE(0), None, None) }
    }

    /// Has a thing do something. Fails if Windows says that it did not work.
    pub fn have(&self, thing: &Thing, does: &str, with: &[(&str, VARIANT)]) -> Result<Thing> {
        unsafe {
            let (kind, does) = (BSTR::from(thing.text("__CLASS")), BSTR::from(does));
            let mut class = None;
            self.0.GetObject(&kind, WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None)?;
            let mut form = None;
            class.ok_or_else(Error::empty)?.GetMethod(&does, 0, &mut form, std::ptr::null_mut())?;
            let form = form.map(|form| form.SpawnInstance(0)).transpose()?;
            for (name, value) in with {
                form.as_ref().ok_or_else(Error::empty)?.Put(&HSTRING::from(*name), 0, value, 0)?;
            }
            let mut answer = None;
            self.0.ExecMethod(&BSTR::from(thing.text("__PATH")), &does, WBEM_GENERIC_FLAG_TYPE(0), None, form.as_ref(), Some(&mut answer), None)?;
            let answer = Thing(answer.ok_or_else(Error::empty)?);
            match answer.number("ReturnValue") {
                DONE | STARTED => Ok(answer),
                code => Err(HRESULT(code as i32).into()),
            }
        }
    }
}

/// What Windows answers when something is done, and when it goes on by itself.
const DONE: u64 = 0;
const STARTED: u64 = 4096;

impl Thing {
    fn value(&self, name: &str) -> VARIANT {
        let mut value = VARIANT::default();
        let _ = unsafe { self.0.Get(&HSTRING::from(name), 0, &mut value, None, None) };
        value
    }

    pub fn text(&self, name: &str) -> String {
        BSTR::try_from(&self.value(name)).map(|text| text.to_string()).unwrap_or_default()
    }

    /// A list of texts.
    pub fn texts(&self, name: &str) -> Vec<String> {
        let list = self.value(name);
        (0..unsafe { VariantGetElementCount(&list) }).filter_map(|at| unsafe {
            let text = VariantGetStringElem(&list, at).ok()?;
            let words = text.to_string().ok();
            CoTaskMemFree(Some(text.0.cast()));
            words
        }).collect()
    }

    /// A thing that belongs to this one.
    pub fn inside(&self, name: &str) -> Option<Thing> {
        IUnknown::try_from(&self.value(name)).ok()?.cast().ok().map(Thing)
    }

    pub fn number(&self, name: &str) -> u64 {
        whole(&self.value(name)).unwrap_or(0)
    }

    pub fn is(&self, name: &str) -> bool {
        bool::try_from(&self.value(name)).unwrap_or(false)
    }

    /// A drive letter, which comes as a number.
    pub fn letter(&self, name: &str) -> Option<char> {
        char::from_u32(self.number(name) as u32).filter(char::is_ascii_alphabetic)
    }
}

/// Several things for a method that takes a list of them.
pub fn several(things: &[&Thing]) -> Result<VARIANT> {
    let list = unsafe { SafeArrayCreateVector(VT_UNKNOWN, 0, things.len() as u32) };
    if list.is_null() {
        return Err(Error::from_thread());
    }
    let mut value = VARIANT::default();
    unsafe {
        let inside = &mut value.Anonymous.Anonymous;
        inside.vt = VARENUM(VT_ARRAY.0 | VT_UNKNOWN.0);
        inside.Anonymous.parray = list;
        for (i, thing) in things.iter().enumerate() {
            SafeArrayPutElement(list, &(i as i32), thing.0.as_raw())?;
        }
    }
    Ok(value)
}

/// Several texts for a method that takes a list of them.
pub fn words(all: &[&str]) -> Result<VARIANT> {
    let list = unsafe { SafeArrayCreateVector(VT_BSTR, 0, all.len() as u32) };
    if list.is_null() {
        return Err(Error::from_thread());
    }
    let mut value = VARIANT::default();
    unsafe {
        let inside = &mut value.Anonymous.Anonymous;
        inside.vt = VARENUM(VT_ARRAY.0 | VT_BSTR.0);
        inside.Anonymous.parray = list;
        for (i, words) in all.iter().enumerate() {
            // Windows takes a copy.
            let words = BSTR::from(*words);
            SafeArrayPutElement(list, &(i as i32), words.as_ptr().cast())?;
        }
    }
    Ok(value)
}

/// Large numbers go there as text, too.
pub fn large(number: u64) -> VARIANT {
    VARIANT::from(number.to_string().as_str())
}

/// Large numbers come as text, and those of 32 bits with a sign that they do not mean, such as the codes of errors.
fn whole(value: &VARIANT) -> Option<u64> {
    let signed = || i32::try_from(value).ok().map(|number| number as u32 as u64);
    let text = || BSTR::try_from(value).ok()?.to_string().parse().ok();
    u64::try_from(value).ok().or_else(signed).or_else(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directory_answers() {
        crate::worker::prepare();
        let system = Directory::open(r"root\cimv2").unwrap().find("SELECT * FROM Win32_OperatingSystem").unwrap();
        assert!(system[0].text("Caption").contains("Windows") && system[0].number("TotalVisibleMemorySize") > 1_000_000 && system[0].is("Primary"));
        assert!(system[0].text("no such thing").is_empty() && system[0].number("no such thing") == 0);
    }

    #[test]
    fn a_list_of_texts_arrives_whole() {
        let list = words(&["one", "two words"]).unwrap();
        assert_eq!(unsafe { VariantGetElementCount(&list) }, 2);
        let second = unsafe { VariantGetStringElem(&list, 1).unwrap() };
        assert_eq!(unsafe { second.to_string() }.unwrap(), "two words");
        unsafe { CoTaskMemFree(Some(second.0.cast())) };
    }

    #[test]
    fn an_error_is_never_taken_for_nothing() {
        assert_eq!(whole(&VARIANT::from(0x8031_0027_u32 as i32)), Some(0x8031_0027));
        assert_eq!(whole(&VARIANT::from(0i32)), Some(0));
        assert_eq!(whole(&large(5_000_000_000)), Some(5_000_000_000));
        assert_eq!(whole(&VARIANT::from("words")), None);
    }
}
