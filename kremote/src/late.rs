//! Objects that are asked by the names of what they can do.

use windows::core::{implement, Error, interface, IUnknown, IUnknown_Vtbl, Interface, Result, BSTR, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_NOTIMPL, VARIANT_TRUE};
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BYREF, VT_I4};

pub struct Late(pub IDispatch);

impl Late {
    /// Which part said no is worth more than Windows' own words for it.
    fn ask(&self, name: &str, how: DISPATCH_FLAGS, words: &[VARIANT]) -> Result<VARIANT> {
        self.asked(name, how, words).map_err(|error| Error::new(error.code(), format!("{name}: {error}")))
    }

    fn asked(&self, name: &str, how: DISPATCH_FLAGS, words: &[VARIANT]) -> Result<VARIANT> {
        // The last one comes first.
        let mut words: Vec<VARIANT> = words.iter().rev().cloned().collect();
        let (name, mut id, mut put, mut answer) = (HSTRING::from(name), 0, DISPID_PROPERTYPUT, VARIANT::default());
        let is_change = how == DISPATCH_PROPERTYPUT;
        unsafe {
            self.0.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(name.as_ptr()), 1, 0, &mut id)?;
            let told = DISPPARAMS { rgvarg: words.as_mut_ptr(), rgdispidNamedArgs: if is_change { &mut put } else { std::ptr::null_mut() }, cArgs: words.len() as u32, cNamedArgs: is_change as u32 };
            self.0.Invoke(id, &GUID::zeroed(), 0, how, &told, Some(&mut answer), None, None)?;
        }
        Ok(answer)
    }

    pub fn get(&self, name: &str) -> Result<VARIANT> {
        self.ask(name, DISPATCH_PROPERTYGET, &[])
    }

    pub fn part(&self, name: &str) -> Result<Late> {
        IDispatch::try_from(&self.get(name)?).map(Late)
    }

    pub fn set(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        self.ask(name, DISPATCH_PROPERTYPUT, &[value.into()]).map(|_| ())
    }

    pub fn call(&self, name: &str, words: &[VARIANT]) -> Result<VARIANT> {
        self.ask(name, DISPATCH_METHOD, words)
    }
}

/// `IMsRdpExtendedSettings`, for what has no name in the object itself.
#[interface("302D8188-0052-4807-806A-362B628F9AC5")]
pub unsafe trait IMore: IUnknown {
    fn set(&self, name: PCWSTR, value: *const VARIANT) -> HRESULT;
    fn get(&self, name: PCWSTR, value: *mut VARIANT) -> HRESULT;
}

pub fn set_more(of: &IDispatch, name: &str, value: u32) -> Result<()> {
    let (name, value) = (BSTR::from(name), VARIANT::from(value));
    unsafe { of.cast::<IMore>()?.set(PCWSTR(name.as_ptr()), &value).ok() }
}

/// `IMsTscAxEvents`. The library only talks to those who answer to this name.
#[interface("336D5562-EFA8-482E-8CB3-C5C0FC7A7DB6")]
unsafe trait IEvents: IDispatch {}

/// What the other PC, or the way to it, has to say.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum News {
    Connected,
    SignedIn,
    /// Why it is over.
    Over(i32),
    /// It fills the screen now, or does not anymore.
    Full(bool),
    Minimise,
}

#[implement(IEvents)]
struct Listener {
    hear: Box<dyn Fn(News)>,
}

impl IEvents_Impl for Listener_Impl {}

impl IDispatch_Impl for Listener_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }

    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }

    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(&self, id: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, told: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> Result<()> {
        let first = unsafe { told.as_ref().filter(|told| told.cArgs > 0).and_then(|told| told.rgvarg.as_ref()) }.map(|first| unsafe { &first.Anonymous.Anonymous });
        match id {
            2 => (self.hear)(News::Connected),
            3 => (self.hear)(News::SignedIn),
            4 => (self.hear)(News::Over(first.filter(|first| first.vt == VT_I4).map_or(0, |first| unsafe { first.Anonymous.lVal }))),
            5 | 6 => (self.hear)(News::Full(id == 5)),
            14 => (self.hear)(News::Minimise),
            // It asks whether the window may close.
            15 => if let Some(first) = first.filter(|first| first.vt.0 == VT_BYREF.0 | VT_BOOL.0) {
                let may_close = unsafe { first.Anonymous.pboolVal };
                unsafe { *may_close = VARIANT_TRUE };
            },
            _ => {}
        }
        Ok(())
    }
}

/// Passes on what happens with `of`, for as long as it lives.
pub fn listen(of: &IDispatch, hear: impl Fn(News) + 'static) -> Result<()> {
    let listener: IEvents = Listener { hear: Box::new(hear) }.into();
    unsafe { of.cast::<IConnectionPointContainer>()?.FindConnectionPoint(&IEvents::IID)?.Advise(&listener.cast::<IUnknown>()?)? };
    Ok(())
}

