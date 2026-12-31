//! What the installed programs look like. Most get the picture that this PC has for the same thing, in the highlight colour, so
//! none of Windows' pictures ships with the suite. Icons of one's own come first: `kcord.ico` in the suite's folder `icons` takes
//! the place of Kcord's icon, and so on for every other program. They stay through updates.

use kit::Sprite;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;

const ICON: PCWSTR = PCWSTR(3 as _);
const GROUP: PCWSTR = PCWSTR(14 as _);
/// What `icons/resources.py` writes: the programs show the group with this number, in this language.
const FIRST: PCWSTR = PCWSTR(1 as _);
const LANGUAGE: u16 = 0x409;

/// The sizes that Windows asks for.
const SIZES: [i32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// Gives the programs in `folder` the icons that lie in `own`. The others look like what Windows has for the same thing.
pub fn dress(folder: &Path, own: &Path) {
    let programs: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    // The installer has to stay the way it was signed.
    let programs: Vec<&PathBuf> = programs.iter().filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("exe")) && !path.ends_with("ksetup.exe")).collect();
    const AT_ONCE: usize = 4;
    std::thread::scope(|scope| {
        for part in programs.chunks(programs.len().div_ceil(AT_ONCE).max(1)) {
            scope.spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                for program in part {
                    let name = program.file_stem().unwrap_or_default().to_string_lossy();
                    let icon = std::fs::read(own.join(format!("{name}.ico"))).ok().or_else(|| drawn(&name));
                    let _ = icon.map(|icon| change(program, &icon));
                }
            });
        }
    });
}

/// An icon file with the picture of this program in all sizes.
fn drawn(name: &str) -> Option<Vec<u8>> {
    let pictures: Vec<(i32, Vec<u8>)> = SIZES.iter().filter_map(|size| Some((*size, packed(&kit::dress::named(name, *size)?).ok()?))).collect();
    let mut place = 6 + 16 * pictures.len() as u32;
    let mut file = [0u16, 1, pictures.len() as u16].iter().flat_map(|part| part.to_le_bytes()).collect::<Vec<u8>>();
    for (size, picture) in &pictures {
        file.extend([(size % 256) as u8, (size % 256) as u8, 0, 0, 1, 0, 32, 0]);
        file.extend((picture.len() as u32).to_le_bytes());
        file.extend(place.to_le_bytes());
        place += picture.len() as u32;
    }
    file.extend(pictures.iter().flat_map(|(_, picture)| picture));
    (!pictures.is_empty()).then_some(file)
}

/// A picture as it lies in an icon: small ones plainly, and the large one as a PNG.
fn packed(picture: &Sprite) -> windows::core::Result<Vec<u8>> {
    let side = picture.size;
    let straight = |p: &u32| match *p >> 24 {
        0 => 0,
        a => [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((*p >> shift & 255) * 255 / a).min(255)),
    };
    if side < 256 {
        let head = [40, side as u32, side as u32 * 2, 1 | 32 << 16, 0, (side * side * 4) as u32, 0, 0, 0, 0];
        let rows = picture.px.chunks_exact(side).rev().flatten().map(straight);
        let mask = vec![0; side.div_ceil(32) * 4 * side];
        return Ok(head.into_iter().chain(rows).flat_map(u32::to_le_bytes).chain(mask).collect());
    }
    let bytes: Vec<u8> = picture.px.iter().map(straight).flat_map(u32::to_le_bytes).collect();
    unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let memory = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = tools.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&memory, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(side as u32, side as u32)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        frame.WritePixels(side as u32, side as u32 * 4, &bytes)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut about = STATSTG::default();
        memory.Stat(&mut about, STATFLAG_NONAME)?;
        memory.Seek(0, STREAM_SEEK_SET, None)?;
        let mut packed = vec![0; about.cbSize as usize];
        memory.Read(packed.as_mut_ptr().cast(), packed.len() as u32, None).ok()?;
        Ok(packed)
    }
}

/// Works on a copy, so that the program stays whole whatever happens.
fn change(program: &Path, icon: &[u8]) -> Result<()> {
    let (group, pictures) = parts(icon).ok_or(Error::other("this is no icon"))?;
    let copy = program.with_extension("dressed");
    std::fs::copy(program, &copy)?;
    let changed = unsafe {
        BeginUpdateResourceW(&HSTRING::from(copy.as_os_str()), false).and_then(|update| {
            let put = |kind, name, data: &[u8]| UpdateResourceW(update, kind, name, LANGUAGE, Some(data.as_ptr().cast()), data.len() as u32);
            let all = pictures.iter().enumerate().try_for_each(|(i, picture)| put(ICON, PCWSTR((i + 1) as _), picture)).and_then(|_| put(GROUP, FIRST, &group));
            EndUpdateResourceW(update, all.is_err()).and(all)
        })
    };
    let done = changed.map_err(Error::from).and_then(|_| std::fs::rename(&copy, program));
    let _ = std::fs::remove_file(copy);
    done
}

/// Splits an icon file into the list that programs have of their pictures, and the pictures.
fn parts(icon: &[u8]) -> Option<(Vec<u8>, Vec<&[u8]>)> {
    const HEAD: usize = 6;
    const ENTRY: usize = 16;
    let count = u16::from_le_bytes(icon.get(4..HEAD)?.try_into().ok()?);
    let (mut group, mut pictures) = (icon[..HEAD].to_vec(), Vec::new());
    for i in 0..count {
        let entry = icon.get(HEAD + i as usize * ENTRY..)?.get(..ENTRY)?;
        let number = |at: usize| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]) as usize;
        pictures.push(icon.get(number(12)..)?.get(..number(8))?);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&(i + 1).to_le_bytes());
    }
    (icon.starts_with(&[0, 0, 1, 0]) && count > 0).then_some((group, pictures))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_shows_another_icon_and_still_runs() {
        let folder = std::env::temp_dir().join(format!("ksetup icons {}", std::process::id()));
        std::fs::create_dir_all(folder.join("own")).unwrap();
        let program = folder.join("hostname.exe");
        std::fs::copy(r"C:\Windows\System32\hostname.exe", &program).unwrap();
        let picture = [7u8; 40];
        let icon = [&[0, 0, 1, 0, 1, 0][..], &[16, 16, 0, 0, 1, 0, 32, 0], &40u32.to_le_bytes(), &22u32.to_le_bytes(), &picture].concat();
        std::fs::write(folder.join(r"own\hostname.ico"), icon).unwrap();
        std::fs::write(folder.join(r"own\other.ico"), "no icon").unwrap();
        let before = std::fs::read(&program).unwrap();
        dress(&folder, &folder.join("own"));
        let after = std::fs::read(&program).unwrap();
        assert!(before != after && after.windows(40).any(|bytes| bytes == picture));
        assert!(std::process::Command::new(&program).output().unwrap().status.success());
        assert_eq!(parts(b"no icon"), None);
        let program = folder.join("ktask.exe");
        std::fs::copy(r"C:\Windows\System32\hostname.exe", &program).unwrap();
        dress(&folder, &folder.join("own"));
        for size in [16, 48, 256] {
            let shown = kit::icon::first_in(&program.to_string_lossy(), size).unwrap();
            let wanted = kit::dress::named("ktask", size).unwrap();
            let is_near = |(a, b): (&u32, &u32)| [24, 16, 8, 0].iter().all(|shift| (a >> shift & 255).abs_diff(b >> shift & 255) < 6);
            assert!(shown.size == wanted.size && shown.px.iter().zip(&wanted.px).all(is_near), "{size}");
        }
        assert!(std::process::Command::new(&program).output().unwrap().status.success());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
