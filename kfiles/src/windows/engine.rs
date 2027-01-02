//! Has Windows copy, move and delete, and listens to what comes of it.

use crate::history::Step;
use crate::native::bin;
use crate::native::shell::place_of;
use crate::plan::Job;
use crate::progress::Progress;
use crate::work::{Done, Failed, How};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::RestartManager::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::Shell::PropertiesSystem::{PDOPSTATUS, PDOPS_CANCELLED, PDOPS_PAUSED, PDOPS_RUNNING};

/// Windows neither asks nor complains, since that is done here.
const QUIET: FILEOPERATION_FLAGS = FILEOPERATION_FLAGS(FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_NOCONFIRMMKDIR.0);
const AS_ADMINISTRATOR: FILEOPERATION_FLAGS = FILEOPERATION_FLAGS(FOFX_SHOWELEVATIONPROMPT.0 | FOFX_REQUIREELEVATION.0);
/// Says for whom it was stopped, which is no trouble.
const STOPPED: [HRESULT; 4] = [E_ABORT, COPYENGINE_E_USER_CANCELLED, COPYENGINE_E_CANCELLED, HRESULT(0x8007_04C7_u32 as i32)];

/// What it says when something does not work.
pub type Code = HRESULT;

/// What Windows told while it worked.
#[derive(Default)]
struct Seen {
    steps: RefCell<Vec<Step>>,
    failed: RefCell<Failed>,
    /// Whether everything has to go to the Recycle Bin, and whether something could not.
    only_bin: Cell<bool>,
    has_no_bin: Cell<bool>,
}

pub struct Work {
    work: IFileOperation,
    seen: Rc<Seen>,
    progress: Arc<Progress>,
    /// What lies in the Recycle Bin, by where that is.
    binned: HashMap<PathBuf, IShellItem>,
}

impl Work {
    pub fn new(owner: HWND, how: How, title: &str) -> Result<Self> {
        let (seen, progress) = (Rc::<Seen>::default(), Arc::new(Progress::start(title)));
        seen.only_bin.set(how.only_bin);
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            work.SetOwnerWindow(owner)?;
            work.SetOperationFlags(flags(how))?;
            work.SetProgressDialog(&IOperationsProgressDialog::from(Meter(progress.clone())))?;
            work.Advise(&IFileOperationProgressSink::from(Witness(seen.clone())))?;
            Ok(Self { work, seen, progress, binned: HashMap::new() })
        }
    }

    /// Finds everything in the Recycle Bin at once, as that takes a while.
    pub fn with_bin(mut self) -> Self {
        self.binned = bin::by_place();
        self
    }

    fn item(&self, path: &Path) -> Result<IShellItem> {
        self.binned.get(path).cloned().map_or_else(|| item(path), Ok)
    }

    pub fn add(&self, job: &Job) -> std::result::Result<(), Code> {
        self.plan(job).map_err(|error| error.code())
    }

    fn plan(&self, job: &Job) -> Result<()> {
        let from = self.item(job.from())?;
        let place = |to: &Path| Ok::<_, Error>((item(to.parent().unwrap_or(to))?, HSTRING::from(to.file_name().unwrap_or_default())));
        unsafe {
            match job {
                Job::Delete(_) => self.work.DeleteItem(&from, None),
                Job::Move(path, to) if path.parent() == to.parent() => self.work.RenameItem(&from, &place(to)?.1, None),
                Job::Move(_, to) => place(to).and_then(|(folder, name)| self.work.MoveItem(&from, &folder, &name, None)),
                Job::Copy(_, to) => place(to).and_then(|(folder, name)| self.work.CopyItem(&from, &folder, &name, None)),
            }
        }
    }

    /// What was done, also if the user stopped it half way.
    pub fn run(self) -> Done {
        let _ = unsafe { self.work.PerformOperations() };
        self.progress.end();
        let is_stopped = self.progress.is_stopped();
        Done { steps: self.seen.steps.take(), failed: self.seen.failed.take(), is_stopped, has_no_bin: self.seen.has_no_bin.get() }
    }
}

fn flags(how: How) -> FILEOPERATION_FLAGS {
    let flags = [(how.to_bin, FOF_ALLOWUNDO), (how.only_bin, FOFX_RECYCLEONDELETE), (how.renames, FOF_RENAMEONCOLLISION), (how.as_administrator, AS_ADMINISTRATOR)];
    flags.into_iter().filter(|(is_on, _)| *is_on).fold(QUIET, |all, (_, flag)| all | flag)
}

/// Does a job on a thread that Windows' helpers can be used on.
pub fn prepared(job: impl FnOnce()) {
    let ready = unsafe { OleInitialize(None) }.is_ok();
    job();
    if ready {
        unsafe { OleUninitialize() };
    }
}

fn item(path: &Path) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }
}

/// Stands in for the window in which Windows would show how far it is.
#[implement(IOperationsProgressDialog)]
struct Meter(Arc<Progress>);

impl IOperationsProgressDialog_Impl for Meter_Impl {
    fn StartProgressDialog(&self, _: HWND, _: u32) -> Result<()> {
        Ok(())
    }

    fn StopProgressDialog(&self) -> Result<()> {
        Ok(())
    }

    fn SetOperation(&self, _: SPACTION) -> Result<()> {
        Ok(())
    }

    fn SetMode(&self, _: u32) -> Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u64, _: u64, size: u64, sizes: u64, count: u64, counts: u64) -> Result<()> {
        self.0.set((size, sizes), (count, counts));
        // Windows asks for the state but copies on while it is paused; it does wait for this.
        self.0.goes_on();
        Ok(())
    }

    fn UpdateLocations(&self, _: Ref<IShellItem>, _: Ref<IShellItem>, item: Ref<IShellItem>) -> Result<()> {
        if let Some(path) = item.as_ref().and_then(|item| unsafe { place_of(item) }) {
            self.0.name(&path.file_name().unwrap_or_default().to_string_lossy());
        }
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

    fn GetMilliseconds(&self, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetOperationStatus(&self) -> Result<PDOPSTATUS> {
        Ok(match (self.0.is_stopped(), self.0.rests()) {
            (true, _) => PDOPS_CANCELLED,
            (_, true) => PDOPS_PAUSED,
            _ => PDOPS_RUNNING,
        })
    }
}

/// Is told by Windows where everything ended up.
#[implement(IFileOperationProgressSink)]
struct Witness(Rc<Seen>);

impl Witness {
    fn saw(&self, result: HRESULT, from: Ref<IShellItem>, to: Ref<IShellItem>, step: fn(PathBuf, PathBuf) -> Step, job: impl FnOnce(PathBuf) -> Option<Job>) -> Result<()> {
        let place = |item: Ref<IShellItem>| item.as_ref().and_then(|item| unsafe { place_of(item) });
        let Some(from) = place(from) else { return Ok(()) };
        if result.is_err() && !STOPPED.contains(&result) {
            self.0.failed.borrow_mut().extend(job(from).map(|job| (job, result)));
            return Ok(());
        }
        if result.is_ok() {
            // It was refused before Windows took the rights for it.
            self.0.failed.borrow_mut().retain(|(job, _)| job.from() != from);
        }
        // A folder that went into one that was there already is left out; what is in it is told one by one.
        if result.is_ok() && result != COPYENGINE_S_MERGE {
            self.0.steps.borrow_mut().extend(place(to).map(|to| step(from, to)));
        }
        Ok(())
    }
}

/// Where something was on its way to.
fn goal(folder: Ref<IShellItem>, name: &PCWSTR, from: &Path) -> Option<PathBuf> {
    let folder = folder.as_ref().and_then(|folder| unsafe { place_of(folder) })?;
    let name = if name.is_null() { OsString::new() } else { unsafe { name.to_hstring() }.to_os_string() };
    Some(folder.join(if name.is_empty() { from.file_name()?.into() } else { name }))
}

impl IFileOperationProgressSink_Impl for Witness_Impl {
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, name: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        let name = unsafe { name.to_hstring() }.to_os_string();
        self.saw(result, item, new, Step::moved, |from| Some(Job::Move(from.clone(), from.with_file_name(name))))
    }

    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, folder: Ref<IShellItem>, name: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, Step::moved, |from| goal(folder, name, &from).map(|to| Job::Move(from, to)))
    }

    fn PostCopyItem(&self, _: u32, item: Ref<IShellItem>, folder: Ref<IShellItem>, name: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, |_, new| Step::Made(new), |from| goal(folder, name, &from).map(|to| Job::Copy(from, to)))
    }

    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.saw(result, item, new, Step::Binned, |from| Some(Job::Delete(from)))
    }

    /// Windows says beforehand whether something can go to the Recycle Bin. It would delete the rest for good.
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if self.0.only_bin.get() && flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.has_no_bin.set(true);
            return Err(E_ABORT.into());
        }
        Ok(())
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

pub fn is_forbidden(code: HRESULT) -> bool {
    [E_ACCESSDENIED, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_ACCESS_DENIED_DEST, COPYENGINE_E_ACCESSDENIED_READONLY, COPYENGINE_E_REQUIRES_ELEVATION].contains(&code)
}

/// Why it did not work.
pub fn reason(job: &Job, code: HRESULT) -> String {
    const IN_USE: HRESULT = HRESULT::from_win32(ERROR_SHARING_VIOLATION.0);
    const FULL: HRESULT = HRESULT::from_win32(ERROR_DISK_FULL.0);
    const PROTECTED: HRESULT = HRESULT::from_win32(ERROR_WRITE_PROTECT.0);
    const NO_NAME: HRESULT = HRESULT::from_win32(ERROR_INVALID_NAME.0);
    let to = match job {
        Job::Copy(_, to) | Job::Move(_, to) => to,
        Job::Delete(from) => from,
    };
    match code {
        IN_USE | COPYENGINE_E_SHARING_VIOLATION_SRC | COPYENGINE_E_SHARING_VIOLATION_DEST => {
            let programs = users_of(if code == COPYENGINE_E_SHARING_VIOLATION_DEST { to } else { job.from() });
            if programs.is_empty() { "A program is using it. Close that first.".into() } else { format!("It is open in {}. Close that first.", programs.join(" and ")) }
        }
        code if is_forbidden(code) => "This account is not allowed to do that.".into(),
        FULL | COPYENGINE_E_DISK_FULL | COPYENGINE_E_DISK_FULL_CLEAN | COPYENGINE_E_REMOVABLE_FULL => "There is not enough room left there.".into(),
        PROTECTED => "That drive is protected from changes.".into(),
        COPYENGINE_E_FILE_TOO_LARGE => "It is too large for the way that drive is formatted.".into(),
        COPYENGINE_E_PATH_TOO_DEEP_SRC | COPYENGINE_E_PATH_TOO_DEEP_DEST | COPYENGINE_E_NEWFILE_NAME_TOO_LONG | COPYENGINE_E_NEWFOLDER_NAME_TOO_LONG => "Its name and the folders around it are too long together.".into(),
        COPYENGINE_E_PATH_NOT_FOUND_SRC => "It is not there any more.".into(),
        COPYENGINE_E_PATH_NOT_FOUND_DEST => "The folder it should go to is not there any more.".into(),
        COPYENGINE_E_NET_DISCONNECT_SRC | COPYENGINE_E_NET_DISCONNECT_DEST | COPYENGINE_E_CANT_REACH_SOURCE => "The place cannot be reached.".into(),
        NO_NAME | COPYENGINE_E_INVALID_FILES_SRC | COPYENGINE_E_INVALID_FILES_DEST => "That name is not possible there.".into(),
        code => Some(code.message()).filter(|text| !text.is_empty()).unwrap_or_else(|| format!("Windows says no more than 0x{:08X}.", code.0)),
    }
}

/// The programs that have this file open, or something in this folder.
fn users_of(path: &Path) -> Vec<String> {
    const SEARCHED: usize = 200;
    let mut files = vec![path.to_path_buf()];
    let mut at = 0;
    while at < files.len() && files.len() < SEARCHED {
        files.extend(std::fs::read_dir(&files[at]).into_iter().flatten().flatten().map(|child| child.path()));
        at += 1;
    }
    let names: Vec<Vec<u16>> = files.iter().filter(|path| path.is_file()).map(|path| path.as_os_str().encode_wide().chain([0]).collect()).collect();
    let names: Vec<PCWSTR> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
    let (mut session, mut key) = (0, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
    let mut found = vec![RM_PROCESS_INFO::default(); 16];
    let (mut needed, mut count, mut reasons) = (0, found.len() as u32, 0);
    unsafe {
        if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).is_err() {
            return Vec::new();
        }
        let is_known = RmRegisterResources(session, Some(&names), None, None).is_ok() && RmGetList(session, &mut needed, &mut count, Some(found.as_mut_ptr()), &mut reasons).is_ok();
        let _ = RmEndSession(session);
        found.truncate(if is_known { count as usize } else { 0 });
    }
    let mut programs: Vec<String> = found.iter().map(|program| String::from_utf16_lossy(&program.strAppName).split('\0').next().unwrap_or_default().into()).collect();
    programs.sort();
    programs.dedup();
    programs.retain(|name| !name.is_empty());
    programs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan;
    use crate::work::tests::Folder;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn a_file_in_use_is_told_and_the_rest_is_done() {
        let place = Folder::new("used");
        let used = place.at("from/x/deep/b.txt");
        let open = OpenOptions::new().read(true).share_mode(0).open(&used).unwrap();
        let done = place.run(&[Job::Copy(place.at("from/x"), place.at("to/y"))]);
        let failed = plan::innermost(done.failed);
        assert_eq!(failed.iter().map(|(job, _)| job.clone()).collect::<Vec<_>>(), [Job::Copy(used.clone(), place.at("to/y/deep/b.txt"))]);
        assert!(place.at("to/y/a.txt").exists() && !done.is_stopped);
        let why = reason(&failed[0].0, failed[0].1);
        assert!(why.starts_with("It is open in "), "{why} {:?}", failed[0].1);
        assert_eq!(users_of(&place.at("from/x")).len(), 1);
        drop(open);
        assert!(place.run(&[failed[0].0.clone()]).failed.is_empty() && place.at("to/y/deep/b.txt").exists());
    }
}
