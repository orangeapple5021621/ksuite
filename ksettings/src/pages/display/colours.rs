//! Colour profiles, instead of the Control Panel's "Color Management": a file from the maker of a screen, or from
//! measuring it, that has colours come out right.

use super::{Screen, MINE};
use crate::picker;
use crate::rows::Row;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
use windows::Win32::UI::ColorSystem::*;

pub fn rows(screen: &Screen) -> Vec<Row> {
    let (all, now) = (profiles(screen), chosen(screen));
    let mut rows = Vec::new();
    if !all.is_empty() {
        let mut names: Vec<String> = all.iter().map(|name| shown(name)).collect();
        let at = now.and_then(|now| all.iter().position(|name| name.eq_ignore_ascii_case(&now)));
        names.extend(at.is_none().then(|| "Windows' own".into()));
        let (screen, count) = (screen.clone(), all.len());
        rows.push(Row::pick("\u{E790}", "Colour profile", names, at.unwrap_or(count), move |i| if let Some(name) = all.get(i) {
            let _ = unsafe { ColorProfileSetDisplayDefaultAssociation(MINE, &HSTRING::from(name.as_str()), CPT_ICC, CPST_NONE, screen.source.0, screen.source.1) };
        }));
    }
    let screen = screen.clone();
    rows.push(Row::button("\u{E790}", "Add a colour profile", "Choose", move || {
        if let Some(file) = picker::ask(picker::PROFILES) {
            let _ = add(&screen, Path::new(&file));
        }
    }).note("An .icc or .icm file for this screen"));
    rows
}

/// Profiles go by the names of their files.
fn shown(name: &str) -> String {
    name.rsplit_once('.').map_or(name, |(name, _)| name).to_string()
}

pub fn profiles(screen: &Screen) -> Vec<String> {
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    unsafe {
        if ColorProfileGetDisplayList(MINE, screen.source.0, screen.source.1, &mut list, &mut count).is_err() || list.is_null() {
            return Vec::new();
        }
        let all = std::slice::from_raw_parts(list, count as usize).iter().filter_map(|name| name.to_string().ok()).collect();
        LocalFree(Some(HLOCAL(list.cast())));
        all
    }
}

fn chosen(screen: &Screen) -> Option<String> {
    unsafe {
        let name = ColorProfileGetDisplayDefault(MINE, screen.source.0, screen.source.1, CPT_ICC, CPST_NONE).ok()?;
        let text = name.to_string().ok();
        LocalFree(Some(HLOCAL(name.0.cast())));
        text
    }
}

pub fn add(screen: &Screen, file: &Path) -> Result<()> {
    unsafe {
        InstallColorProfileW(PCWSTR::null(), &HSTRING::from(file.as_os_str())).ok()?;
        let name = HSTRING::from(file.file_name().unwrap_or_default());
        ColorProfileAddDisplayAssociation(MINE, &name, screen.source.0, screen.source.1, true, false)?;
        choose_own(screen, true)
    }
}

/// Takes one away, and with the last one goes back to what holds for everybody.
pub fn remove(screen: &Screen, name: &str) {
    let name = HSTRING::from(name);
    unsafe {
        let _ = ColorProfileRemoveDisplayAssociation(MINE, &name, screen.source.0, screen.source.1, false);
        let _ = UninstallColorProfileW(PCWSTR::null(), &name, true);
    }
    if profiles(screen).is_empty() {
        let _ = choose_own(screen, false);
    }
}

/// Windows only looks at somebody's own profiles for a screen once it has been told so.
fn choose_own(screen: &Screen, own: bool) -> Result<()> {
    const SCREENS: u32 = u32::from_be_bytes(*b"mntr");
    let mut about = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    unsafe {
        EnumDisplayDevicesW(&HSTRING::from(screen.device.as_str()), 0, &mut about, 0).ok()?;
        WcsSetUsePerUserProfiles(PCWSTR(about.DeviceKey.as_ptr()), SCREENS, own).ok()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn profiles_are_named_without_their_kind() {
        assert_eq!((super::shown("AOC 24G2.icm"), super::shown("plain")), ("AOC 24G2".into(), "plain".into()));
    }
}
