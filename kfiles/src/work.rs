//! Renaming, moving, copying and deleting through Windows, which asks and shows how far it is, and notes what came of it.

use crate::bin;
use crate::history::{self, Step};
use crate::shell::{finish_later, place_of, say};
use kit::Win;
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::*;

type Steps = Rc<RefCell<Vec<Step>>>;

struct Work {
    work: IFileOperation,
    steps: Steps,
}

impl Work {
    fn new(owner: HWND, flags: FILEOPERATION_FLAGS) -> Result<Self> {
        let steps = Steps::default();
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            work.SetOwnerWindow(owner)?;
            work.SetOperationFlags(flags)?;
            work.Advise(&IFileOperationProgressSink::from(Witness(steps.clone())))?;
            Ok(Self { work, steps })
        }
    }

    fn rename(&self, path: &Path, name: &str) -> Result<()> {
        unsafe { self.work.RenameItem(&item(path)?, &HSTRING::from(name), None) }
    }

    fn shift(&self, what: &IShellItem, to: &Path) -> Result<()> {
        let folder = item(to.parent().unwrap_or(to))?;
        unsafe { self.work.MoveItem(what, &folder, &HSTRING::from(to.file_name().unwrap_or_default()), None) }
    }

    fn copy(&self, path: &Path, to: &Path) -> Result<()> {
        let folder = item(to.parent().unwrap_or(to))?;
        unsafe { self.work.CopyItem(&item(path)?, &folder, &HSTRING::from(to.file_name().unwrap_or_default()), None) }
    }

    fn delete(&self, path: &Path) -> Result<()> {
        unsafe { self.work.DeleteItem(&item(path)?, None) }
    }

    /// What was done, also if the user stopped it half way.
    fn run(self) -> Vec<Step> {
        let _ = unsafe { self.work.PerformOperations() };
        history::outermost(self.steps.take())
    }
}

fn item(path: &Path) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }
}

/// Is told by Windows where everything ended up.
#[implement(IFileOperationProgressSink)]
struct Witness(Steps);

impl Witness {
    fn saw(&self, result: HRESULT, from: Ref<IShellItem>, to: Ref<IShellItem>, step: fn(PathBuf, PathBuf) -> Step) -> Result<()> {
        // A folder that went into one that was there already; what is in it is told one by one.
        const MERGED: HRESULT = HRESULT(0x0027_0006);
        let place = |item: Ref<IShellItem>| item.as_ref().and_then(|item| unsafe { place_of(item) });
        if let (true, Some(from), Some(to)) = (result.is_ok() && result != MERGED, place(from), place(to)) {
            self.0.borrow_mut().push(step(from, to));
        }
        Ok(())
    }
}

impl IFileOperationProgressSink_Impl for Witness_Impl {
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, Step::moved)
    }

    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, Step::moved)
    }

    fn PostCopyItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, |_, new| Step::Made(new))
    }

    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, Step::Binned)
    }

    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Large files take minutes, so the window stays free meanwhile.
fn aside(job: impl FnOnce() + Send + 'static) {
    finish_later(std::thread::spawn(move || {
        let ready = unsafe { OleInitialize(None) }.is_ok();
        job();
        if ready {
            unsafe { OleUninitialize() };
        }
    }));
}

/// Windows asks before it would ever replace another file.
pub fn rename(win: Win, path: &Path, name: &str) -> Result<()> {
    let work = Work::new(win.hwnd, FOF_ALLOWUNDO)?;
    work.rename(path, name)?;
    history::keep(work.run());
    Ok(())
}

/// Into the Recycle Bin, or away for good.
pub fn delete(win: Win, paths: Vec<PathBuf>, forever: bool) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let flags = if forever { FILEOPERATION_FLAGS(0) } else { FOF_ALLOWUNDO | FOF_WANTNUKEWARNING };
        let Ok(work) = Work::new(HWND(owner as *mut _), flags) else { return };
        paths.iter().for_each(|path| _ = work.delete(path));
        history::keep(work.run());
    });
}

/// Moves or copies files into a folder. What is to be moved to where it is already stays there.
pub fn bring(paths: &[PathBuf], folder: &Path, moves: bool) {
    let Ok(work) = Work::new(HWND::default(), FOF_ALLOWUNDO) else { return };
    let mut taken = Vec::new();
    for path in paths {
        let is_here = path.parent() == Some(folder);
        let Some(name) = path.file_name() else { continue };
        if !moves {
            let to = if is_here { beside(path, &taken) } else { folder.join(name) };
            let _ = work.copy(path, &to);
            taken.push(to);
        } else if !is_here {
            let _ = item(path).and_then(|item| work.shift(&item, &folder.join(name)));
        }
    }
    history::keep(work.run());
}

pub fn bring_aside(paths: Vec<PathBuf>, folder: PathBuf, moves: bool) {
    aside(move || bring(&paths, &folder, moves));
}

/// The name for a copy in the same folder: `a - Copy.txt`, then `a - Copy (2).txt`.
fn beside(path: &Path, taken: &[PathBuf]) -> PathBuf {
    let is_folder = path.is_dir();
    let stem = if is_folder { path.file_name() } else { path.file_stem() }.unwrap_or_default();
    let ending = path.extension().filter(|_| !is_folder);
    let named = |number: u32| {
        let mut name = OsString::from(stem);
        name.push(if number == 1 { " - Copy".into() } else { format!(" - Copy ({number})") });
        if let Some(ending) = ending {
            name.push(".");
            name.push(ending);
        }
        path.with_file_name(name)
    };
    (1..).map(named).find(|path| !path.exists() && !taken.contains(path)).unwrap()
}

/// Takes back what was done last in any window, or does it again.
pub fn undo(win: Win, again: bool) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let Some(steps) = history::take(again) else { return };
        let Ok(work) = Work::new(HWND(owner as *mut _), FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_RENAMEONCOLLISION) else { return };
        let ready = steps.iter().rev().filter(|step| reverse(&work, step).is_ok()).count();
        let done = work.run();
        if ready == 0 {
            return say(if again { "This cannot be done again" } else { "This cannot be undone" }, "The files are not where they were any more.");
        }
        if done.is_empty() {
            // Stopped before anything happened.
            return history::put_back(steps, again);
        }
        history::put_back(done, !again);
    });
}

fn reverse(work: &Work, step: &Step) -> Result<()> {
    if let Step::Moved(from, _) | Step::Binned(from, _) = step {
        // What was in it went into another folder of the same name, and this one was gone then.
        let _ = std::fs::create_dir_all(from.parent().unwrap_or(from));
    }
    match step {
        Step::Moved(from, to) => work.shift(&item(to)?, from),
        Step::Made(path) => work.delete(path),
        Step::Binned(from, inside) => work.shift(&bin::item(inside)?, from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_get_names_that_are_free() {
        let folder = std::env::temp_dir().join(format!("kfiles-names-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("some.thing")).unwrap();
        std::fs::write(folder.join("a.txt"), "").unwrap();
        let name = |path: &str, taken: &[PathBuf]| beside(&folder.join(path), taken).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!((name("a.txt", &[]), name("some.thing", &[])), ("a - Copy.txt".into(), "some.thing - Copy".into()));
        assert_eq!(name("a.txt", &[folder.join("a - Copy.txt")]), "a - Copy (2).txt");
        std::fs::write(folder.join("a - Copy.txt"), "").unwrap();
        assert_eq!(name("a.txt", &[]), "a - Copy (2).txt");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
