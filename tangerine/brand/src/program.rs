//! Gives the engine's starter our icon and name.

use crate::{encode, NAME};
use std::ffi::c_void;
use std::io::{Error, Result};
use std::path::Path;
use windows::core::{BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::*;

const ICON: usize = 3;
const GROUP: usize = 14;
const VERSION: usize = 16;
const ENGLISH: u16 = 1033;
const SIZES: [usize; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const NUMBER: [u16; 4] = [1, 0, 0, 0];

fn id(number: usize) -> PCWSTR {
    PCWSTR(number as *const u16)
}

type Found = Vec<(usize, usize, u16)>;

/// All icons and versions in the program: kind, number and language.
fn present(program: &Path) -> Result<Found> {
    unsafe extern "system" fn language(_: HMODULE, kind: PCWSTR, name: PCWSTR, language: u16, found: isize) -> BOOL {
        (*(found as *mut Found)).push((kind.0 as usize, name.0 as usize, language));
        true.into()
    }
    unsafe extern "system" fn name(module: HMODULE, kind: PCWSTR, name: PCWSTR, found: isize) -> BOOL {
        // Names that are words would need a copy, and there are none among these.
        if name.0 as usize >> 16 == 0 {
            let _ = EnumResourceLanguagesW(Some(module), kind, name, Some(language), found);
        }
        true.into()
    }
    let mut found = Found::new();
    unsafe {
        let module = LoadLibraryExW(&HSTRING::from(program.as_os_str()), None, LOAD_LIBRARY_AS_DATAFILE).map_err(Error::other)?;
        for kind in [ICON, GROUP, VERSION] {
            let _ = EnumResourceNamesW(Some(module), id(kind), Some(name), &mut found as *mut _ as isize);
        }
        let _ = windows::Win32::Foundation::FreeLibrary(module);
    }
    Ok(found)
}

pub fn make(from: &Path, to: &Path) -> Result<()> {
    let _ = std::fs::remove_file(to);
    std::fs::copy(from, to)?;
    let old = present(to)?;
    unsafe {
        let update = BeginUpdateResourceW(&HSTRING::from(to.as_os_str()), false).map_err(Error::other)?;
        let put = |kind: usize, name: usize, language: u16, data: Option<&[u8]>| {
            let (at, length) = data.map_or((std::ptr::null(), 0), |data| (data.as_ptr().cast::<c_void>(), data.len() as u32));
            UpdateResourceW(update, id(kind), id(name), language, Some(at), length).map_err(Error::other)
        };
        for (kind, name, language) in old {
            put(kind, name, language, None)?;
        }
        let mut group = [0u16, 1, SIZES.len() as u16].map(u16::to_le_bytes).concat();
        for (n, size) in SIZES.into_iter().enumerate() {
            let picture = encode(size, size, &fruit::draw(size));
            // A side of 256 is written as 0.
            group.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
            group.extend((picture.len() as u32).to_le_bytes());
            group.extend((n as u16 + 1).to_le_bytes());
            put(ICON, n + 1, ENGLISH, Some(&picture))?;
        }
        put(GROUP, 1, ENGLISH, Some(&group))?;
        put(VERSION, 1, ENGLISH, Some(&version()))?;
        EndUpdateResourceW(update, false).map_err(Error::other)
    }
}

/// A block of the version: its length, the length of its value, whether that is text, a name, the value
/// and the blocks inside, all in steps of four bytes.
fn block(name: &str, text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let pad = |block: &mut Vec<u8>| block.resize(block.len().next_multiple_of(4), 0);
    let length = if text { value.len() / 2 } else { value.len() };
    let mut block = [0u16, length as u16, text as u16].map(u16::to_le_bytes).concat();
    block.extend(wide(name));
    pad(&mut block);
    block.extend(value);
    for part in inside {
        pad(&mut block);
        block.extend(part);
    }
    let length = block.len() as u16;
    block[..2].copy_from_slice(&length.to_le_bytes());
    block
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn version() -> Vec<u8> {
    let number = NUMBER.map(|part| part.to_string()).join(".");
    let high = |a: u16, b: u16| (a as u32) << 16 | b as u32;
    let parts = [high(NUMBER[0], NUMBER[1]), high(NUMBER[2], NUMBER[3])];
    let fixed = [0xFEEF_04BD, 0x10000, parts[0], parts[1], parts[0], parts[1], 0x3F, 0, 0x40004, 1, 0, 0, 0].map(u32::to_le_bytes).concat();
    let texts = [("FileDescription", NAME), ("ProductName", NAME), ("InternalName", NAME), ("OriginalFilename", "Tangerine.exe"), ("CompanyName", "K Suite"), ("FileVersion", &number), ("ProductVersion", &number)];
    let texts: Vec<_> = texts.iter().map(|(name, text)| block(name, true, &wide(text), &[])).collect();
    let table = block("StringFileInfo", true, &[], &[block("040904b0", true, &[], &texts)]);
    let language = block("VarFileInfo", true, &[], &[block("Translation", false, &[9, 4, 0xB0, 4], &[])]);
    block("VS_VERSION_INFO", false, &fixed, &[table, language])
}
