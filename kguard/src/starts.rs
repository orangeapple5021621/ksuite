//! Hears about every program that starts, from Windows' own reports.

use std::mem::offset_of;
use windows::core::*;
use windows::Win32::System::Diagnostics::Etw::*;

const NAME: &str = "K Suite Guard";
const PROCESSES: GUID = GUID::from_u128(0x22fb2cd6_0e7b_422b_a0c7_2fad1fd0e716);
const STARTED: u16 = 1;
const ABOUT_PROCESSES: u64 = 0x10;
/// Not named in the library. It makes the timer count in thousandths of a second.
const EVENT_TRACE_USE_MS_FLUSH_TIMER: u32 = 0x10;

pub struct Start {
    pub id: u32,
    /// Its file, as in `\Device\HarddiskVolume3\a.exe`. Some programs have ended before anybody can ask them for it.
    pub file: String,
}

#[repr(C)]
struct Session {
    about: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn session() -> Session {
    let mut session = Session { about: EVENT_TRACE_PROPERTIES::default(), name: [0; 64] };
    session.about.Wnode.BufferSize = size_of::<Session>() as u32;
    session.about.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    session.about.Wnode.ClientContext = 1;
    session.about.BufferSize = 16;
    session.about.MinimumBuffers = 2;
    session.about.MaximumBuffers = 8;
    // Whole seconds would be too late for a program that does its harm at once.
    session.about.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_USE_MS_FLUSH_TIMER;
    session.about.FlushTimer = 50;
    session.about.LoggerNameOffset = offset_of!(Session, name) as u32;
    session
}

pub fn stop() {
    let mut session = session();
    let _ = unsafe { ControlTraceW(CONTROLTRACE_HANDLE::default(), &HSTRING::from(NAME), &mut session.about, EVENT_TRACE_CONTROL_STOP) };
}

/// Calls `tell` with each new process until `stop`.
pub fn listen(tell: &mut dyn FnMut(Start)) -> Result<()> {
    stop();
    unsafe {
        let (mut handle, mut session) = (CONTROLTRACE_HANDLE::default(), session());
        StartTraceW(&mut handle, &HSTRING::from(NAME), &mut session.about).ok()?;
        EnableTraceEx2(handle, &PROCESSES, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, ABOUT_PROCESSES, 0, 0, None).ok()?;
        let mut tell = tell;
        let mut name: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), Context: (&raw mut tell).cast(), ..Default::default() };
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(heard);
        let trace = OpenTraceW(&mut log);
        if trace.Value == u64::MAX {
            return Err(Error::from_thread());
        }
        let ended = ProcessTrace(&[trace], None, None);
        let _ = CloseTrace(trace);
        ended.ok()
    }
}

unsafe extern "system" fn heard(record: *mut EVENT_RECORD) {
    let record = &*record;
    if record.EventHeader.ProviderId == PROCESSES && record.EventHeader.EventDescriptor.Id == STARTED && record.UserDataLength >= 4 {
        let tell = &mut *record.UserContext.cast::<&mut dyn FnMut(Start)>();
        let data = std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength as usize);
        tell(Start { id: record.UserData.cast::<u32>().read_unaligned(), file: file(data).unwrap_or_default() });
    }
}

/// The path in a report. What stands before it differs between versions of Windows.
fn file(report: &[u8]) -> Option<String> {
    const BEGINS: &str = r"\Device\";
    let begins: Vec<u8> = BEGINS.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let at = report.windows(begins.len()).position(|part| part == begins)?;
    let units = report[at..].chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).take_while(|unit| *unit != 0);
    Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_found_in_a_report() {
        let text = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let report = [&[7, 0, 0, 0, 1][..], &text("\\Device\\HarddiskVolume3\\a b.exe\0"), &[9, 9, 9]].concat();
        assert_eq!(file(&report).unwrap(), r"\Device\HarddiskVolume3\a b.exe");
        assert_eq!(file(&text("no path")), None);
    }
}
