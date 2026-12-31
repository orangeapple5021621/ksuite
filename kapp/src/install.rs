//! Has Windows install a package, and tells how far it is.

use crate::pack::{self, Pack};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Foundation::Uri;
use windows::Management::Deployment::*;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows_future::AsyncOperationProgressHandler;

pub enum News {
    /// In percent.
    Going(u32),
    Done,
    Failed(String),
}

/// The version of it that is there already.
pub fn installed(pack: &Pack) -> Option<[u16; 4]> {
    let own = PackageManager::new().ok()?.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(&pack.family)).ok()?;
    let version = own.into_iter().next()?.Id().ok()?.Version().ok()?;
    Some([version.Major, version.Minor, version.Build, version.Revision])
}

/// Starts to install it, on a thread of its own.
pub fn start(file: PathBuf, tell: impl Fn(News) + Send + Clone + 'static) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let news = match install(&file, tell.clone()) {
            Ok(None) => News::Done,
            Ok(Some(problem)) => News::Failed(problem),
            Err(error) => News::Failed(reason(error.code(), &error.message())),
        };
        tell(news);
    });
}

fn install(file: &Path, tell: impl Fn(News) + Send + 'static) -> Result<Option<String>> {
    let (manager, own) = (PackageManager::new()?, link(file)?);
    let work = if pack::ending(file) == "appinstaller" {
        manager.AddPackageByAppInstallerFileAsync(&own, AddPackageByAppInstallerOptions::ForceTargetAppShutdown, None)?
    } else {
        let needed: Vec<Option<Uri>> = beside(file).iter().filter_map(|file| link(file).ok()).map(Some).collect();
        let needed: windows_collections::IIterable<Uri> = needed.into();
        manager.AddPackageAsync(&own, &needed, DeploymentOptions::ForceTargetApplicationShutdown)?
    };
    work.SetProgress(&AsyncOperationProgressHandler::new(move |_, progress: Ref<DeploymentProgress>| {
        tell(News::Going(progress.percentage));
        Ok(())
    }))?;
    let answer = work.join()?;
    let error = answer.ExtendedErrorCode()?;
    Ok(error.is_err().then(|| reason(error, &answer.ErrorText().unwrap_or_default().to_string())))
}

fn link(file: &Path) -> Result<Uri> {
    let file = std::path::absolute(file).map_err(|_| Error::from(E_FAIL))?;
    Uri::CreateUri(&HSTRING::from(file.as_os_str()))
}

/// Developers hand out what an app is built on in a folder next to it.
fn beside(file: &Path) -> Vec<PathBuf> {
    let own = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let Some(folder) = file.parent().map(|folder| folder.join("Dependencies")) else { return Vec::new() };
    let all = [folder.clone(), folder.join(own)].into_iter().filter_map(|folder| std::fs::read_dir(folder).ok()).flatten().flatten().map(|entry| entry.path());
    all.filter(|file| ["appx", "msix"].contains(&pack::ending(file).as_str())).collect()
}

/// Windows' own words go on for lines and mostly repeat the name of the package.
fn reason(code: HRESULT, words: &str) -> String {
    let own = match code.0 as u32 {
        0x800B0109 | 0x800B010A => "This PC does not know who made it. If you do, open the certificate that came with it and allow its apps.",
        0x800B0100 | 0x80073D2C => "Nobody has signed it, so nobody can say who made it. Windows does not install such apps.",
        0x80073CF3 => "It needs another package that is not here, or one for another processor",
        0x80073CFB => "The same version is there already, but with other content. Remove it first.",
        0x80073D06 => "A newer version is there already",
        0x80073CF9 | 0x80073CF6 => "Windows could not install it",
        0x80073CFF => "Windows only installs apps like this in developer mode, which is in Settings under This PC",
        0x80073D02 => "It is open. Close it and try again.",
        0x80070005 => "You need the rights of an administrator for this",
        0x80080204 | 0x80080206 | 0x80073CF0 => "The file is damaged",
        0x80070070 | 0x80073CFC => "There is not enough space left",
        _ => "",
    };
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if !own.is_empty() { own.into() } else if words.is_empty() { format!("Windows could not install it (0x{:08X})", code.0) } else { words }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_are_short() {
        assert!(reason(HRESULT(0x800B0109_u32 as i32), "error 0x800B0109: ...").starts_with("This PC"));
        assert_eq!(reason(HRESULT(0x80004005_u32 as i32), " No \r\n way "), "No way");
        assert!(reason(HRESULT(0x80004005_u32 as i32), "").contains("0x80004005"));
    }

    #[test]
    fn what_it_needs_is_found_next_to_it() {
        let folder = std::env::temp_dir().join(format!("kapp {}", std::process::id()));
        std::fs::create_dir_all(folder.join("Dependencies").join("x64")).unwrap();
        std::fs::create_dir_all(folder.join("Dependencies").join("arm")).unwrap();
        for file in ["Dependencies/x64/Lib.appx", "Dependencies/arm/Lib.appx", "Dependencies/x64/read.txt"] {
            std::fs::write(folder.join(file), "").unwrap();
        }
        assert_eq!(beside(&folder.join("App.msix")).len(), 1);
        assert!(beside(Path::new("C:/nothing/App.msix")).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
