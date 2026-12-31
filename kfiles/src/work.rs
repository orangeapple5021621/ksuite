//! Renaming, moving, copying and deleting. Windows does the work; what there is to ask and to show is ours, and so is
//! the list of what came of it.

use crate::bin;
use crate::history::{self, Step};
use crate::plan::{self, is_same, is_within, Choice, Clash, Job};
use crate::progress::Progress;
use crate::shell::{finish_later, place_of, say};
use kit::dialog::Card;
use kit::{Dialog, Win};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::RestartManager::*;
use windows::Win32::UI::Shell::PropertiesSystem::{PDOPSTATUS, PDOPS_CANCELLED, PDOPS_PAUSED, PDOPS_RUNNING};
use windows::Win32::UI::Shell::*;

/// Windows neither asks nor complains, since that is done here.
const QUIET: FILEOPERATION_FLAGS = FILEOPERATION_FLAGS(FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_NOCONFIRMMKDIR.0);
const AS_ADMINISTRATOR: FILEOPERATION_FLAGS = FILEOPERATION_FLAGS(FOFX_SHOWELEVATIONPROMPT.0 | FOFX_REQUIREELEVATION.0);
/// Says for whom it was stopped, which is no trouble.
const STOPPED: [HRESULT; 4] = [E_ABORT, COPYENGINE_E_USER_CANCELLED, COPYENGINE_E_CANCELLED, HRESULT(0x8007_04C7_u32 as i32)];

type Failed = Vec<(Job, HRESULT)>;

/// What Windows told while it worked.
#[derive(Default)]
struct Seen {
    steps: RefCell<Vec<Step>>,
    failed: RefCell<Failed>,
    /// Whether everything has to go to the Recycle Bin, and whether something could not.
    only_bin: Cell<bool>,
    has_no_bin: Cell<bool>,
}

struct Work {
    work: IFileOperation,
    seen: Rc<Seen>,
    progress: Arc<Progress>,
    /// What lies in the Recycle Bin, by where that is.
    binned: HashMap<PathBuf, IShellItem>,
}

struct Done {
    steps: Vec<Step>,
    failed: Failed,
    is_stopped: bool,
    has_no_bin: bool,
}

impl Work {
    fn new(owner: HWND, flags: FILEOPERATION_FLAGS, title: &str) -> Result<Self> {
        let (seen, progress) = (Rc::<Seen>::default(), Arc::new(Progress::start(title)));
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            work.SetOwnerWindow(owner)?;
            work.SetOperationFlags(QUIET | flags)?;
            work.SetProgressDialog(&IOperationsProgressDialog::from(Meter(progress.clone())))?;
            work.Advise(&IFileOperationProgressSink::from(Witness(seen.clone())))?;
            Ok(Self { work, seen, progress, binned: HashMap::new() })
        }
    }

    /// Finds everything in the Recycle Bin at once, as that takes a while.
    fn with_bin(mut self) -> Self {
        self.binned = bin::by_place();
        self
    }

    fn item(&self, path: &Path) -> Result<IShellItem> {
        self.binned.get(path).cloned().map_or_else(|| item(path), Ok)
    }

    fn add(&self, job: &Job) -> Result<()> {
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
    fn run(self) -> Done {
        let _ = unsafe { self.work.PerformOperations() };
        self.progress.end();
        let is_stopped = self.progress.is_stopped();
        Done { steps: self.seen.steps.take(), failed: self.seen.failed.take(), is_stopped, has_no_bin: self.seen.has_no_bin.get() }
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

/// Large files take minutes, so the window stays free meanwhile.
pub fn aside(job: impl FnOnce() + Send + 'static) {
    finish_later(std::thread::spawn(move || {
        let ready = unsafe { OleInitialize(None) }.is_ok();
        job();
        if ready {
            unsafe { OleUninitialize() };
        }
    }));
}

/// Has Windows do all this. What goes wrong is told, and tried again if the user likes.
fn carry_out(mut jobs: Vec<Job>, owner: HWND, mut flags: FILEOPERATION_FLAGS, title: &str) -> Vec<Step> {
    let folders: Vec<PathBuf> = jobs.iter().filter(|job| matches!(job, Job::Move(..)) && job.from().is_dir()).map(|job| job.from().into()).collect();
    let (mut steps, mut went_wrong) = (Vec::new(), false);
    let is_stopped = loop {
        let Ok(work) = Work::new(owner, flags, title) else { break true };
        let work = if jobs.iter().any(|job| history::is_in_bin(job.from())) { work.with_bin() } else { work };
        let mut failed: Failed = jobs.iter().filter_map(|job| Some((job.clone(), work.add(job).err()?.code()))).collect();
        let done = work.run();
        steps.extend(done.steps);
        failed.extend(done.failed);
        if done.is_stopped || failed.is_empty() {
            break done.is_stopped;
        }
        went_wrong = true;
        let failed = plan::innermost(failed);
        match what_now(&failed, flags.contains(FOFX_REQUIREELEVATION)) {
            Next::Skip => break false,
            Next::Again => {}
            Next::AsAdministrator => flags |= AS_ADMINISTRATOR,
        }
        jobs = failed.into_iter().map(|(job, _)| job).collect();
    };
    if went_wrong && !is_stopped {
        folders.iter().for_each(|folder| sweep(folder));
    }
    history::outermost(steps)
}

/// Removes what is left of a folder that was moved, if there are no files in it.
fn sweep(folder: &Path) {
    let inside = std::fs::read_dir(folder).into_iter().flatten().flatten();
    inside.filter(|child| child.file_type().is_ok_and(|kind| kind.is_dir())).for_each(|child| sweep(&child.path()));
    let _ = std::fs::remove_dir(folder);
}

enum Next {
    Again,
    AsAdministrator,
    Skip,
}

fn quoted(path: &Path) -> String {
    format!("\u{201C}{}\u{201D}", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy())
}

/// The file by its name, or how many there are.
fn called(paths: &[&Path]) -> String {
    if let [one] = paths { quoted(one) } else { format!("{} items", paths.len()) }
}

fn what_now(failed: &Failed, is_administrator: bool) -> Next {
    const SHOWN: usize = 4;
    let paths: Vec<&Path> = failed.iter().map(|(job, _)| job.from()).collect();
    let done = match failed.first() {
        Some((Job::Copy(..), _)) => "copied",
        Some((Job::Delete(_), _)) => "deleted",
        Some((Job::Move(from, to), _)) if from.parent() == to.parent() => "renamed",
        _ => "moved",
    };
    let text = match &failed[..] {
        [(job, code)] => reason(job, *code),
        _ => {
            let mut lines: Vec<String> = failed.iter().take(SHOWN).map(|(job, code)| format!("{}: {}", quoted(job.from()), reason(job, *code))).collect();
            lines.extend((failed.len() > SHOWN).then(|| format!("and {} more", failed.len() - SHOWN)));
            lines.join("\n")
        }
    };
    let dialog = Dialog::new(format!("{} could not be {done}", called(&paths)), text);
    let leave = if failed.len() == 1 { "Cancel" } else { "Skip" };
    let needs_rights = !is_administrator && failed.iter().any(|(_, code)| is_forbidden(*code));
    match (needs_rights, dialog.buttons(&[if needs_rights { "As administrator" } else { "Try again" }, leave]).ask(None).button) {
        (true, 0) => Next::AsAdministrator,
        (false, 0) => Next::Again,
        _ => Next::Skip,
    }
}

fn is_forbidden(code: HRESULT) -> bool {
    [E_ACCESSDENIED, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_ACCESS_DENIED_DEST, COPYENGINE_E_ACCESSDENIED_READONLY, COPYENGINE_E_REQUIRES_ELEVATION].contains(&code)
}

/// Why it did not work.
fn reason(job: &Job, code: HRESULT) -> String {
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

const FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

pub fn rename(win: Win, path: &Path, name: &str) {
    if name.contains(FORBIDDEN) {
        return say("That name is not possible", "A name cannot have any of these in it:  \\  /  :  *  ?  \"  <  >  |");
    }
    let mut to = path.with_file_name(name);
    if to.symlink_metadata().is_ok() && !is_same(path, &to) {
        let other = plan::free(&to, &to.extension().filter(|_| !path.is_dir()).unwrap_or_default().to_string_lossy(), &[]);
        let ask = Dialog::new(format!("{} is there already", quoted(&to)), format!("It can be called {} instead.", quoted(&other)));
        if ask.buttons(&["Rename", "Cancel"]).ask(None).button != 0 {
            return;
        }
        to = other;
    }
    history::keep(carry_out(vec![Job::Move(path.into(), to)], win.hwnd, FOF_ALLOWUNDO, &format!("Renaming {}", quoted(path))));
}

/// Asks before something is gone for good.
fn is_sure(paths: &[PathBuf], why: &str) -> bool {
    let all: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    Dialog::new(format!("Delete {} for good?", called(&all)), format!("{why}Nobody can bring {} back after that.", if paths.len() == 1 { "it" } else { "them" })).buttons(&["Delete", "Cancel"]).warns().ask(None).button == 0
}

/// Into the Recycle Bin, or away for good.
pub fn delete(win: Win, paths: Vec<PathBuf>, forever: bool) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let owner = HWND(owner as *mut _);
        let title = format!("Deleting {}", called(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>()));
        let jobs = |paths: &[PathBuf]| paths.iter().cloned().map(Job::Delete).collect::<Vec<_>>();
        if forever {
            if is_sure(&paths, "") {
                carry_out(jobs(&paths), owner, FILEOPERATION_FLAGS(0), &title);
            }
            return;
        }
        // Windows would delete these for good without a word.
        let (large, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| !bin::has_room(path));
        if !large.is_empty() {
            if !is_sure(&large, "The Recycle Bin of this drive is too small for that. ") {
                return;
            }
            carry_out(jobs(&large), owner, FILEOPERATION_FLAGS(0), &title);
        }
        if paths.is_empty() {
            return;
        }
        let Ok(work) = Work::new(owner, FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE, &title) else { return };
        work.seen.only_bin.set(true);
        let mut failed: Failed = jobs(&paths).iter().filter_map(|job| Some((job.clone(), work.add(job).err()?.code()))).collect();
        let done = work.run();
        let mut steps = history::outermost(done.steps);
        failed.extend(done.failed);
        let left: Vec<PathBuf> = paths.into_iter().filter(|path| path.symlink_metadata().is_ok()).collect();
        let goes_on = match done.has_no_bin {
            true => is_sure(&left, "There is no Recycle Bin for this place. "),
            false => !done.is_stopped && !failed.is_empty(),
        };
        if goes_on && !left.is_empty() {
            steps.extend(carry_out(jobs(&left), owner, FOF_ALLOWUNDO, &title));
        }
        history::keep(steps);
    });
}

/// Deletes what is in the Recycle Bin for good.
pub fn erase(win: Win, paths: Vec<PathBuf>, names: Vec<PathBuf>) {
    let owner = win.hwnd.0 as isize;
    aside(move || if is_sure(&names, "") {
        carry_out(paths.into_iter().map(Job::Delete).collect(), HWND(owner as *mut _), FILEOPERATION_FLAGS(0), "Deleting for good");
    });
}

/// Brings things from the Recycle Bin back to where they were.
pub fn restore(win: Win, pairs: Vec<(PathBuf, PathBuf)>) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let (mut for_all, mut jobs, mut left) = (None, Vec::new(), pairs.iter().filter(|(_, to)| to.exists()).count());
        for (from, mut to) in pairs {
            if to.exists() {
                left -= 1;
                let clash = Clash { is_mixed: from.is_dir() || to.is_dir(), from: from.clone(), to: to.clone() };
                let Some((choice, is_for_all)) = for_all.map(|choice| (choice, true)).or_else(|| settle(&clash, left)) else { return };
                for_all = is_for_all.then_some(choice);
                match choice {
                    Choice::Skip => continue,
                    Choice::Replace if !clash.is_mixed => {}
                    _ => to = plan::free(&to, &to.extension().filter(|_| !from.is_dir()).unwrap_or_default().to_string_lossy(), &[]),
                }
            }
            let _ = std::fs::create_dir_all(to.parent().unwrap_or(&to));
            jobs.push(Job::Move(from, to));
        }
        if !jobs.is_empty() {
            history::keep(carry_out(jobs, HWND(owner as *mut _), FOF_ALLOWUNDO, "Putting back"));
        }
    });
}

/// Asks what happens to a file that has the name of another. None stops everything.
fn settle(clash: &Clash, left: usize) -> Option<(Choice, bool)> {
    let about = |path: &Path| path.metadata().map_or((0, 0), |about| (about.file_size(), about.last_write_time()));
    let (new, old) = (about(&clash.from), about(&clash.to));
    let card = |name: &str, path: &Path, own: (u64, u64), other: (u64, u64)| {
        let shown = path.to_string_lossy();
        let word = |is_more: bool, line: String, word: &str| (if is_more { format!("{line}, {word}") } else { line }, is_more);
        let size = if path.is_dir() { ("Folder".into(), false) } else { word(own.0 > other.0 && !clash.is_mixed, kit::amount(own.0), "larger") };
        Card { picture: kit::icon::thumbnail(&shown, 48).or_else(|| kit::icon::load(&shown, 48)), name: name.into(), about: vec![size, word(own.1 > other.1, kit::date(own.1), "newer")] }
    };
    let folder = clash.to.parent().unwrap_or(&clash.to);
    let text = if new == old && !clash.is_mixed { "Both have the same size and the same date." } else { "" };
    let title = format!("{} is already in {}", quoted(&clash.to), quoted(folder));
    let mut dialog = Dialog::new(title, text).note(folder.to_string_lossy()).cards([card(if history::is_in_bin(&clash.from) { "The one in the bin" } else { "The new one" }, &clash.from, new, old), card("The one there", &clash.to, old, new)]);
    if left > 0 {
        dialog = dialog.tick(format!("The same for {left} more"), false);
    }
    let choices = [("Replace", Choice::Replace), ("Keep both", Choice::Both), ("Skip", Choice::Skip)];
    let choices = &choices[clash.is_mixed as usize..];
    let labels: Vec<&str> = choices.iter().map(|(label, _)| *label).chain(["Stop"]).collect();
    let answer = dialog.buttons(&labels).ask(None);
    choices.get(answer.button).map(|(_, choice)| (*choice, answer.ticked))
}

/// Moves or copies files into a folder. What is to be moved to where it is already stays there.
pub fn bring(paths: &[PathBuf], folder: &Path, moves: bool) {
    let (mut pairs, mut taken) = (Vec::new(), Vec::new());
    for path in paths {
        let is_here = path.parent().is_some_and(|parent| is_same(parent, folder));
        let Some(name) = path.file_name() else { continue };
        if is_within(folder, path) && path.is_dir() {
            say(&format!("{} cannot go into itself", quoted(path)), "The folder that it should go to is inside of it.");
        } else if !moves {
            let to = if is_here { beside(path, &taken) } else { folder.join(name) };
            taken.push(to.clone());
            pairs.push((path.clone(), to));
        } else if !is_here {
            pairs.push((path.clone(), folder.join(name)));
        }
    }
    let Some(plan) = plan::plan(pairs, moves, settle) else { return };
    if plan.jobs.is_empty() {
        return;
    }
    let all: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let title = format!("{} {} to {}", if moves { "Moving" } else { "Copying" }, called(&all), quoted(folder));
    history::keep(carry_out(plan.jobs, HWND::default(), FOF_ALLOWUNDO, &title));
    plan.emptied.iter().for_each(|folder| _ = std::fs::remove_dir(folder));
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
        let Ok(work) = Work::new(HWND(owner as *mut _), FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION, if again { "Doing it again" } else { "Taking it back" }) else { return };
        let work = if steps.iter().any(|step| matches!(step, Step::Binned(..))) { work.with_bin() } else { work };
        let ready = steps.iter().rev().filter(|step| reverse(&work, step).is_ok()).count();
        let done = work.run();
        if let Some((job, code)) = done.failed.first() {
            say(&format!("{} is in the way", quoted(job.from())), &reason(job, *code));
        } else if ready == 0 {
            return say(if again { "This cannot be done again" } else { "This cannot be undone" }, "The files are not where they were any more.");
        }
        let steps_back = history::outermost(done.steps);
        if steps_back.is_empty() {
            // Stopped before anything happened.
            return history::put_back(steps, again);
        }
        history::put_back(steps_back, !again);
    });
}

fn reverse(work: &Work, step: &Step) -> Result<()> {
    if let Step::Moved(from, _) | Step::Binned(from, _) = step {
        // What was in it went into another folder of the same name, and this one was gone then.
        let _ = std::fs::create_dir_all(from.parent().unwrap_or(from));
    }
    work.add(&match step {
        Step::Moved(from, to) | Step::Binned(from, to) => Job::Move(to.clone(), from.clone()),
        Step::Made(path) => Job::Delete(path.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, read_to_string, write, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("kfiles work {name} {}", std::process::id()));
            for (file, text) in [("from\\x\\a.txt", "new a"), ("from\\x\\deep\\b.txt", "new b"), ("to\\x\\a.txt", "old a"), ("to\\x\\c.txt", "old c")] {
                create_dir_all(folder.join(file).parent().unwrap()).unwrap();
                write(folder.join(file), text).unwrap();
            }
            unsafe { OleInitialize(None).unwrap() };
            Self(folder)
        }

        fn at(&self, path: &str) -> PathBuf {
            self.0.join(path)
        }

        fn run(&self, jobs: &[Job]) -> Done {
            let work = Work::new(HWND::default(), FILEOPERATION_FLAGS(0), "").unwrap();
            jobs.iter().for_each(|job| work.add(job).unwrap());
            work.run()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folders_go_into_each_other_and_replace() {
        let place = Folder::new("merge");
        let done = place.run(&[Job::Move(place.at("from\\x"), place.at("to\\x"))]);
        assert!(done.failed.is_empty() && !done.is_stopped, "{:?}", done.failed);
        let texts = ["to\\x\\a.txt", "to\\x\\deep\\b.txt", "to\\x\\c.txt"].map(|file| read_to_string(place.at(file)).unwrap());
        assert_eq!((texts, place.at("from\\x").exists()), (["new a".into(), "new b".into(), "old c".into()], false));
        let done = place.run(&[Job::Move(place.at("to\\x\\c.txt"), place.at("to\\x\\d.txt")), Job::Copy(place.at("to\\x\\deep"), place.at("from\\other")), Job::Delete(place.at("to\\x\\a.txt"))]);
        assert!(place.at("to\\x\\d.txt").exists() && place.at("from\\other\\b.txt").exists() && !place.at("to\\x\\a.txt").exists());
        assert_eq!(done.steps[0], Step::Moved(place.at("to\\x\\c.txt"), place.at("to\\x\\d.txt")));
        assert!(done.steps.contains(&Step::Made(place.at("from\\other"))));
    }

    #[test]
    fn a_file_in_use_is_told_and_the_rest_is_done() {
        let place = Folder::new("used");
        let used = place.at("from\\x\\deep\\b.txt");
        let open = OpenOptions::new().read(true).share_mode(0).open(&used).unwrap();
        let done = place.run(&[Job::Copy(place.at("from\\x"), place.at("to\\y"))]);
        let failed = plan::innermost(done.failed);
        assert_eq!(failed.iter().map(|(job, _)| job.clone()).collect::<Vec<_>>(), [Job::Copy(used.clone(), place.at("to\\y\\deep\\b.txt"))]);
        assert!(place.at("to\\y\\a.txt").exists() && !done.is_stopped);
        let why = reason(&failed[0].0, failed[0].1);
        assert!(why.starts_with("It is open in "), "{why} {:?}", failed[0].1);
        assert_eq!(users_of(&place.at("from\\x")).len(), 1);
        drop(open);
        assert!(place.run(&[failed[0].0.clone()]).failed.is_empty() && place.at("to\\y\\deep\\b.txt").exists());
    }

    #[test]
    fn only_empty_folders_are_swept_away() {
        let place = Folder::new("sweep");
        create_dir_all(place.at("from\\y\\empty\\deeper")).unwrap();
        sweep(&place.at("from"));
        assert!(!place.at("from\\y").exists() && place.at("from\\x\\deep\\b.txt").exists());
    }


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
