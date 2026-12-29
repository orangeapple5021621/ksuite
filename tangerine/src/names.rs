//! The engine's own pages carry Tangerine's name: `tangerine://settings` instead of `chrome://settings`. The engine
//! has that word built in and offers no way to change it, so four of its functions are led through here first.
//! Their places belong to one version of the engine. With any other one its pages keep their old name.

use crate::text::*;
use cef::*;
use std::ffi::c_void;
use std::ptr::copy_nonoverlapping;
use std::sync::OnceLock;
use windows::core::w;
use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::GetCurrentProcess;

const THEIRS: &str = "chrome://";
const OURS: &str = "tangerine://";

/// Where a function begins in the engine, and with which bytes. Of those that are led through here, these are
/// whole instructions that work anywhere.
struct Place(usize, &'static [u8]);
/// Writes an address the way people read it, in the address bar and everywhere else.
const SHOW: Place = Place(0x222_1250, b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xec\xd8\x02\x00\x00");
/// The same for questions about what a page may do.
const NAME: Place = Place(0xa94_8df0, b"\x41\x57\x41\x56\x56\x57\x53\x48\x81\xec\xd0\x01\x00\x00");
/// What is copied from the address bar.
const COPY: Place = Place(0x9bf_e280, b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xec\x78\x0e\x00\x00");
/// Whether something that is typed is an address, going by what stands before its colon. Everything else is searched for.
const SORT: Place = Place(0x1ad_e410, b"\x56\x57\x48\x81\xec\x88\x01\x00\x00\x48\x89\xd6\x48\x89\xcf");
const MAKE: Place = Place(0x4da_8250, b"\x41\x57\x41\x56\x56\x57\x53\x48\x81\xec\x90\x00\x00\x00\x0f\x29");
const DROP: Place = Place(0x4da_8970, b"\x56\x57\x48\x83\xec\x28\x48\x89\xce\x48\x8b\x79\x70\x48\xc7\x41");
const READ: Place = Place(0x4da_8be0, b"\x56\x57\x48\x83\xec\x58\x48\x8b\x05\x53\x04\x80\x0c\x48\x31\xe0");
const INSERT: Place = Place(0x16b_8e30, b"\x56\x57\x48\x83\xec\x68\x48\x89\xce\x4d\x85\xc9\x0f\x94\xc0\x4d");

/// An address as the engine keeps it. It takes 120 bytes there.
#[repr(C, align(16))]
struct Address([u8; 256]);

/// A text as the engine keeps it: short ones right here, with their length in the last byte, longer ones elsewhere.
#[repr(C)]
struct Words([usize; 3]);

impl Words {
    unsafe fn letters<T>(&self) -> &mut [T] {
        let last = (self.0[2] >> 56) as u8;
        let (start, length) = if last & 0x80 == 0 { (self.0.as_ptr() as usize, last as usize) } else { (self.0[0], self.0[1]) };
        std::slice::from_raw_parts_mut(start as *mut T, length)
    }
}

type Show = unsafe extern "C" fn(*mut Words, *const Address, u32, u32, *mut c_void, *mut usize, *mut c_void) -> *mut Words;
type Name = unsafe extern "C" fn(*mut Words, *const Address, i32) -> *mut Words;
type Sort = unsafe extern "C" fn(*const c_void, *const Words) -> i32;
type Copy = unsafe extern "C" fn(*mut c_void, i32, *mut Words, *mut Address, *mut bool);

struct Engine {
    show: Show,
    name: Name,
    copy: Copy,
    sort: Sort,
    make: unsafe extern "C" fn(*mut Address, *const (*const u8, usize)) -> *mut Address,
    drop: unsafe extern "C" fn(*mut Address),
    read: unsafe extern "C" fn(*const Address) -> *const Words,
    insert: unsafe extern "C" fn(*mut Words, usize, *const u16, usize) -> *mut Words,
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

impl Engine {
    unsafe fn with<T>(&self, address: &str, act: impl FnOnce(*mut Address) -> T) -> T {
        let mut own = Address([0; 256]);
        (self.make)(&mut own, &(address.as_ptr(), address.len()));
        let result = act(&mut own);
        (self.drop)(&mut own);
        result
    }

    /// Does something with the address as it is called here.
    unsafe fn renamed<T>(&self, address: *const Address, act: impl FnOnce(*const Address) -> T) -> T {
        let known: &[u8] = (*(self.read)(address)).letters();
        match std::str::from_utf8(known).ok().and_then(|known| known.strip_prefix(THEIRS)) {
            Some(page) => self.with(&format!("{OURS}{page}"), |own| act(own)),
            None => act(address),
        }
    }
}

fn engine() -> &'static Engine {
    ENGINE.get().expect("nothing leads here before the engine is known")
}

unsafe extern "C" fn show(to: *mut Words, address: *const Address, how: u32, signs: u32, parts: *mut c_void, end: *mut usize, moves: *mut c_void) -> *mut Words {
    engine().renamed(address, |address| (engine().show)(to, address, how, signs, parts, end, moves))
}

unsafe extern "C" fn name(to: *mut Words, address: *const Address, how: i32) -> *mut Words {
    engine().renamed(address, |address| (engine().name)(to, address, how))
}

unsafe extern "C" fn copy(bar: *mut c_void, from: i32, words: *mut Words, address: *mut Address, is_address: *mut bool) {
    (engine().copy)(bar, from, words, address, is_address);
    rename(words);
}

unsafe extern "C" fn sort(bar: *const c_void, scheme: *const Words) -> i32 {
    let known: &[u8] = (*scheme).letters();
    if known != &OURS.as_bytes()[..OURS.len() - 3] {
        return (engine().sort)(bar, scheme);
    }
    let theirs = &THEIRS.as_bytes()[..THEIRS.len() - 3];
    let mut short = [0u8; 24];
    short[..theirs.len()].copy_from_slice(theirs);
    short[23] = theirs.len() as u8;
    (engine().sort)(bar, &std::mem::transmute::<[u8; 24], Words>(short))
}

unsafe fn rename(words: *mut Words) {
    let known: &[u16] = (*words).letters();
    if known.len() >= THEIRS.len() && THEIRS.encode_utf16().eq(known[..THEIRS.len()].iter().copied()) {
        let more: Vec<u16> = OURS.encode_utf16().take(OURS.len() - THEIRS.len()).collect();
        (engine().insert)(words, 0, more.as_ptr(), more.len());
        OURS.encode_utf16().zip((*words).letters()).for_each(|(letter, place)| *place = letter);
    }
}

/// Only before the engine runs, while nobody else is in these functions.
pub fn take_over() {
    let start = unsafe { GetModuleHandleW(w!("libcef.dll")) }.map_or(0, |engine| engine.0 as usize);
    if start == 0 || unsafe { !is_known(start) } {
        return;
    }
    let at = |place: &Place| (start + place.0) as *mut u8;
    unsafe {
        let ways = [&SHOW, &NAME, &COPY, &SORT].map(|place| way_back(at(place), place.1));
        let [Some(show_), Some(name_), Some(copy_), Some(sort_)] = ways else { return };
        let engine = Engine {
            show: std::mem::transmute::<*mut u8, Show>(show_),
            name: std::mem::transmute::<*mut u8, Name>(name_),
            copy: std::mem::transmute::<*mut u8, Copy>(copy_),
            sort: std::mem::transmute::<*mut u8, Sort>(sort_),
            make: std::mem::transmute::<*mut u8, unsafe extern "C" fn(*mut Address, *const (*const u8, usize)) -> *mut Address>(at(&MAKE)),
            drop: std::mem::transmute::<*mut u8, unsafe extern "C" fn(*mut Address)>(at(&DROP)),
            read: std::mem::transmute::<*mut u8, unsafe extern "C" fn(*const Address) -> *const Words>(at(&READ)),
            insert: std::mem::transmute::<*mut u8, unsafe extern "C" fn(*mut Words, usize, *const u16, usize) -> *mut Words>(at(&INSERT)),
        };
        // Whether texts lie where they are looked for, before anything depends on it.
        let is_read = ["chrome://a", "chrome://settings/privacy?search=somewhere"].iter().all(|address| engine.with(address, |own| (*(engine.read)(own)).letters::<u8>().starts_with(address.as_bytes())));
        if is_read && ENGINE.set(engine).is_ok() {
            lead(at(&SHOW), show as *const () as usize);
            lead(at(&NAME), name as *const () as usize);
            lead(at(&COPY), copy as *const () as usize);
            lead(at(&SORT), sort as *const () as usize);
        }
    }
}

unsafe fn is_known(start: usize) -> bool {
    let head = *((start + 0x3c) as *const u32) as usize;
    let size = *((start + head + 0x50) as *const u32) as usize;
    [SHOW, NAME, COPY, SORT, MAKE, DROP, READ, INSERT].iter().all(|Place(at, bytes)| at + bytes.len() < size && std::slice::from_raw_parts((start + at) as *const u8, bytes.len()) == *bytes)
}

/// `jmp` to an address that follows it.
fn jump(to: usize) -> [u8; 14] {
    let mut jump = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    jump[6..].copy_from_slice(&to.to_le_bytes());
    jump
}

/// The first instructions of a function elsewhere, and from there into the rest of it.
unsafe fn way_back(function: *mut u8, first: &[u8]) -> Option<*mut u8> {
    let way = VirtualAlloc(None, first.len() + 14, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
    if way.is_null() {
        return None;
    }
    copy_nonoverlapping(first.as_ptr(), way, first.len());
    copy_nonoverlapping(jump(function as usize + first.len()).as_ptr(), way.add(first.len()), 14);
    let mut before = PAGE_PROTECTION_FLAGS::default();
    VirtualProtect(way.cast(), first.len() + 14, PAGE_EXECUTE_READ, &mut before).ok()?;
    Some(way)
}

unsafe fn lead(function: *mut u8, to: usize) {
    let mut before = PAGE_PROTECTION_FLAGS::default();
    if VirtualProtect(function.cast(), 14, PAGE_EXECUTE_READWRITE, &mut before).is_ok() {
        copy_nonoverlapping(jump(to).as_ptr(), function, 14);
        let _ = VirtualProtect(function.cast(), 14, before, &mut before);
        let _ = FlushInstructionCache(GetCurrentProcess(), Some(function.cast()), 14);
    }
}

/// The engine's page that is meant by an address with our name.
fn meant(address: &str) -> Option<String> {
    let page = address.strip_prefix(OURS)?;
    (page.split(['/', '?', '#']).next() != Some("home")).then(|| format!("{THEIRS}{page}"))
}

/// Opens the engine's page when somebody wants to see it. Sites get nothing: they have no business in there.
pub fn stops(frame: Option<&mut Frame>, request: Option<&mut Request>) -> bool {
    /// Typed, or handed to the program.
    const BY_HAND: i32 = 0x0200_0000;
    const BOOKMARK: i32 = 2;
    let (Some(frame), Some(request)) = (frame, request) else { return false };
    let Some(page) = meant(&plain(&request.url())) else { return false };
    let how = request.transition_type().get_raw() as i32;
    let is_wanted = how & BY_HAND != 0 || how & 0xff == BOOKMARK || plain(&frame.url()).starts_with(crate::home::ADDRESS);
    if is_wanted && frame.is_main() == 1 {
        post_task(ThreadId::UI, Some(&mut Open::new(frame.clone(), page)));
    }
    true
}

wrap_task! {
    struct Open {
        frame: Frame,
        page: String,
    }

    impl Task {
        fn execute(&self) {
            self.frame.load_url(Some(&string(&self.page)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::System::LibraryLoader::{LoadLibraryExW, DONT_RESOLVE_DLL_REFERENCES};

    #[test]
    fn the_places_belong_to_this_engine() {
        let engine = std::path::Path::new(&std::env::var_os("CEF_PATH").expect("set by engine.sh")).join("libcef.dll");
        let engine = unsafe { LoadLibraryExW(&HSTRING::from(engine.as_path()), None, DONT_RESOLVE_DLL_REFERENCES) }.unwrap();
        assert!(unsafe { is_known(engine.0 as usize) }, "a new engine: look its functions up again");
    }

    #[test]
    fn our_names_stand_for_the_engines_pages() {
        assert_eq!(meant("tangerine://settings/privacy?search=a").as_deref(), Some("chrome://settings/privacy?search=a"));
        assert_eq!(meant("tangerine://homes/").as_deref(), Some("chrome://homes/"));
        for own in ["tangerine://home/", "tangerine://home", "tangerine://home/anyway?1&https://a.example", "https://tangerine://settings"] {
            assert_eq!(meant(own), None, "{own}");
        }
    }

    #[test]
    fn short_and_long_texts_are_found() {
        let mut short = [0u8; 24];
        short[..3].copy_from_slice(b"abc");
        short[23] = 3;
        let short: Words = unsafe { std::mem::transmute(short) };
        assert_eq!(unsafe { short.letters::<u8>() }, b"abc");
        let text = b"a text that is longer than twenty-three letters";
        let long = Words([text.as_ptr() as usize, text.len(), 1 << 63 | 48]);
        assert_eq!(unsafe { &*long.letters::<u8>() }, text);
    }

    #[test]
    fn functions_are_led_elsewhere_and_back() {
        unsafe extern "C" fn other(a: u64) -> u64 {
            a + 1000
        }
        // push rbx; sub rsp, 0x20; seven times nop; add rsp, 0x20; pop rbx; lea rax, [rcx + 1]; ret
        const CODE: [u8; 26] = [0x53, 0x48, 0x81, 0xec, 0x20, 0, 0, 0, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x48, 0x83, 0xc4, 0x20, 0x5b, 0x48, 0x8d, 0x41, 1, 0xc3, 0xcc, 0xcc];
        unsafe {
            let place = VirtualAlloc(None, CODE.len(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
            copy_nonoverlapping(CODE.as_ptr(), place, CODE.len());
            let mut before = PAGE_PROTECTION_FLAGS::default();
            VirtualProtect(place.cast(), CODE.len(), PAGE_EXECUTE_READ, &mut before).unwrap();
            let back = way_back(place, &CODE[..14]).unwrap();
            lead(place, other as *const () as usize);
            let call = |at: *mut u8| std::mem::transmute::<*mut u8, unsafe extern "C" fn(u64) -> u64>(at)(5);
            assert_eq!((call(place), call(back)), (1005, 6));
        }
    }
}
