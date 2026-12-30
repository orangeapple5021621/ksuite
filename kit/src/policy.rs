//! `IPolicyConfig`, through which Windows' own sound window changes the devices. Microsoft never wrote about it.

use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{ERole, WAVEFORMATEX};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
pub unsafe trait IPolicyConfig: IUnknown {
    pub unsafe fn mix_format(&self, device: PCWSTR, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    pub unsafe fn device_format(&self, device: PCWSTR, original: i32, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    pub unsafe fn reset_device_format(&self, device: PCWSTR) -> HRESULT;
    pub unsafe fn set_device_format(&self, device: PCWSTR, format: *const WAVEFORMATEX, mix: *const WAVEFORMATEX) -> HRESULT;
    pub unsafe fn period(&self) -> HRESULT;
    pub unsafe fn set_period(&self) -> HRESULT;
    pub unsafe fn share_mode(&self) -> HRESULT;
    pub unsafe fn set_share_mode(&self) -> HRESULT;
    pub unsafe fn property(&self, device: PCWSTR, of_effects: i32, key: *const PROPERTYKEY, value: *mut PROPVARIANT) -> HRESULT;
    pub unsafe fn set_property(&self, device: PCWSTR, of_effects: i32, key: *const PROPERTYKEY, value: *const PROPVARIANT) -> HRESULT;
    pub unsafe fn set_default(&self, device: PCWSTR, role: ERole) -> HRESULT;
    pub unsafe fn set_visible(&self, device: PCWSTR, on: i32) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn policy() -> Result<IPolicyConfig> {
    unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }
}
