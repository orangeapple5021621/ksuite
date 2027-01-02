//! A program that believes it runs in a console window. Windows turns what it writes there into text
//! with marks for colours and places.

use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::thread::{Builder, JoinHandle};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::*;
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;

/// The terminal breaks long lines anew by itself when its width changes.
const KEEPS_ITS_LINES: u32 = 2;
/// Keys are told as they were pressed, not as the letters old terminals sent for them.
const WANTS_KEYS: u32 = 4;
/// Letters are as wide as `wcswidth` says, which is what the grid goes by as well.
const WIDTHS_BY_LETTER: u32 = 0x10;
const STACK: usize = 128 << 10;

/// A problem in words.
pub fn why(problem: Error) -> String {
    problem.message()
}

/// Windows' own part that plays the console, or the newer one that lies next to this program: it passes on
/// the mouse and is faster.
struct Host {
    create: unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT,
    resize: unsafe extern "system" fn(HPCON, COORD) -> HRESULT,
    close: unsafe extern "system" fn(HPCON),
    flags: u32,
}

fn host() -> &'static Host {
    static HOST: OnceLock<Host> = OnceLock::new();
    HOST.get_or_init(|| newer().unwrap_or(Host { create: old_create, resize: old_resize, close: old_close, flags: KEEPS_ITS_LINES | WANTS_KEYS }))
}

fn newer() -> Option<Host> {
    let library = std::env::current_exe().ok()?.with_file_name("conpty.dll");
    let library = [library.with_file_name("console").join("conpty.dll"), library].into_iter().find(|path| path.with_file_name("OpenConsole.exe").exists())?;
    unsafe {
        let library = LoadLibraryW(&HSTRING::from(library.as_os_str())).ok()?;
        Some(Host {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(GetProcAddress(library, s!("ConptyCreatePseudoConsole"))?),
            resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(GetProcAddress(library, s!("ConptyResizePseudoConsole"))?),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(GetProcAddress(library, s!("ConptyClosePseudoConsole"))?),
            flags: WIDTHS_BY_LETTER,
        })
    }
}

unsafe extern "system" fn old_create(size: COORD, input: HANDLE, output: HANDLE, flags: u32, console: *mut HPCON) -> HRESULT {
    match CreatePseudoConsole(size, input, output, flags) {
        Ok(made) => {
            *console = made;
            S_OK
        }
        Err(error) => error.code(),
    }
}

unsafe extern "system" fn old_resize(console: HPCON, size: COORD) -> HRESULT {
    ResizePseudoConsole(console, size).map_or_else(|error| error.code(), |()| S_OK)
}

unsafe extern "system" fn old_close(console: HPCON) {
    ClosePseudoConsole(console);
}

/// A handle that may go to another thread and is closed at the end.
struct Owned(HANDLE);
unsafe impl Send for Owned {}

impl Owned {
    fn get(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Pty {
    console: HPCON,
    pub id: u32,
    out: Sender<Vec<u8>>,
}

/// What a program is started with.
pub struct Start<'a> {
    pub command: &'a str,
    pub folder: Option<&'a str>,
    pub more: &'a [(&'a str, &'a str)],
    pub size: (u16, u16),
}

impl Pty {
    /// Starts a program. `heard` gets everything it writes, on a thread of its own; `ended` its last word.
    pub fn new(start: &Start, mut heard: impl FnMut(&[u8]) + Send + 'static, ended: impl FnOnce(u32) + Send + 'static) -> Result<Self> {
        unsafe {
            let (their_in, our_out) = pipe()?;
            let (our_in, their_out) = pipe()?;
            let size = COORD { X: start.size.0 as i16, Y: start.size.1 as i16 };
            let (host, mut console) = (host(), HPCON::default());
            (host.create)(size, their_in.get(), their_out.get(), host.flags, &mut console).ok()?;
            drop((their_in, their_out));
            let child = match spawn(console, start) {
                Ok(child) => child,
                Err(error) => {
                    drop(our_in);
                    (host.close)(console);
                    return Err(error);
                }
            };
            let (process, id) = (Owned(child.hProcess), child.dwProcessId);
            let _ = CloseHandle(child.hThread);

            let (out, writes) = channel::<Vec<u8>>();
            thread("kterm writes", move || {
                let pipe = our_out;
                while let Ok(bytes) = writes.recv() {
                    let mut rest = &bytes[..];
                    while !rest.is_empty() {
                        let mut done = 0;
                        if WriteFile(pipe.get(), Some(rest), Some(&mut done), None).is_err() {
                            return;
                        }
                        rest = &rest[done as usize..];
                    }
                }
            });
            thread("kterm reads", move || {
                let pipe = our_in;
                let mut bytes = vec![0; 64 << 10];
                let mut got = 0;
                while ReadFile(pipe.get(), Some(&mut bytes), Some(&mut got), None).is_ok() && got > 0 {
                    heard(&bytes[..got as usize]);
                }
            });
            thread("kterm waits", move || {
                let process = process;
                let mut code = 0;
                WaitForSingleObject(process.get(), INFINITE);
                let _ = GetExitCodeProcess(process.get(), &mut code);
                ended(code);
            });
            Ok(Self { console, id, out })
        }
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.out.send(bytes.into());
    }

    pub fn sender(&self) -> Sender<Vec<u8>> {
        self.out.clone()
    }

    /// Where the shell is, which only the shell itself can say here.
    pub fn folder(&self) -> Option<String> {
        None
    }

    pub fn resize(&self, (columns, rows): (u16, u16)) {
        let _ = unsafe { (host().resize)(self.console, COORD { X: columns as i16, Y: rows as i16 }) };
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // It waits until its last words are read, and ends everything that still runs in it.
        let console = self.console.0;
        thread("kterm closes", move || unsafe { (host().close)(HPCON(console)) });
    }
}

fn thread(name: &str, job: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    Builder::new().name(name.into()).stack_size(STACK).spawn(job).ok()
}

unsafe fn pipe() -> Result<(Owned, Owned)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    CreatePipe(&mut read, &mut write, None::<*const SECURITY_ATTRIBUTES>, 0)?;
    Ok((Owned(read), Owned(write)))
}

unsafe fn spawn(console: HPCON, start: &Start) -> Result<PROCESS_INFORMATION> {
    // Being deaf to Ctrl+C is handed down from program to program.
    let _ = SetConsoleCtrlHandler(None, false);
    let mut size = 0;
    let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
    let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
    InitializeProcThreadAttributeList(Some(list), 1, None, &mut size)?;
    UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, Some(console.0 as *const _), size_of::<HPCON>(), None, None)?;
    let mut about = STARTUPINFOEXW { lpAttributeList: list, ..Default::default() };
    about.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // Otherwise the program would write into whatever this one was started with.
    about.StartupInfo.dwFlags = STARTF_USESTDHANDLES;

    let mut line: Vec<u16> = start.command.encode_utf16().chain([0]).collect();
    let around = environment(start.more);
    let folder = start.folder.map(HSTRING::from);
    let folder = folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr()));
    let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    let mut child = PROCESS_INFORMATION::default();
    let done = CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, false, flags, Some(around.as_ptr().cast()), folder, &about.StartupInfo, &mut child);
    DeleteProcThreadAttributeList(list);
    done.map(|()| child)
}

/// The variables as they are now, not as they were when this program was started, and `more`.
unsafe fn environment(more: &[(&str, &str)]) -> Vec<u16> {
    let mut all: Vec<(String, String)> = fresh().unwrap_or_else(|| std::env::vars().collect());
    for (name, value) in more {
        all.retain(|(known, _)| !known.eq_ignore_ascii_case(name));
        all.push((name.to_string(), value.to_string()));
    }
    all.sort_by_key(|(name, _)| name.to_uppercase());
    let mut block: Vec<u16> = all.iter().flat_map(|(name, value)| format!("{name}={value}\0").encode_utf16().collect::<Vec<_>>()).collect();
    block.push(0);
    block
}

unsafe fn fresh() -> Option<Vec<(String, String)>> {
    let mut token = HANDLE::default();
    OpenProcessToken(GetCurrentProcess(), windows::Win32::Security::TOKEN_QUERY | windows::Win32::Security::TOKEN_DUPLICATE, &mut token).ok()?;
    let token = Owned(token);
    let mut block = std::ptr::null_mut();
    CreateEnvironmentBlock(&mut block, Some(token.get()), false).ok()?;
    let mut all = Vec::new();
    let mut at = block as *const u16;
    while *at != 0 {
        let line = PCWSTR(at);
        let text = String::from_utf16_lossy(line.as_wide());
        at = at.add(line.as_wide().len() + 1);
        if let Some((name, value)) = text.split_once('=').filter(|(name, _)| !name.is_empty()) {
            all.push((name.to_string(), value.to_string()));
        }
    }
    let _ = DestroyEnvironmentBlock(block);
    Some(all)
}
