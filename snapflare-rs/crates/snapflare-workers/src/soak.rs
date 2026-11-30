//! The soak build's own OS work (feature `soak`, never shipped): the
//! clipboard saved to a file before a run and put back after it, the grab
//! that answers with one fixed picture instead of the live screen, and the
//! hold that keeps the PC and its display awake while a run goes.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::Duration;

use snapflare_core::log;
use snapflare_platform::jobs::{GrabAnswer, GrabJob, Grabbed};
use snapflare_platform::wake::WorkerToken;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};

/// Formats whose data is a GDI or owner-drawn handle, not global memory:
/// `CF_BITMAP`, `CF_METAFILEPICT`, `CF_PALETTE`, `CF_ENHMETAFILE`,
/// `CF_OWNERDISPLAY`, `CF_DSPBITMAP`, `CF_DSPMETAFILEPICT`,
/// `CF_DSPENHMETAFILE`, and the private GDI range. Windows makes the
/// bitmap ones again from the saved DIBs.
fn not_global(format: u32) -> bool {
    matches!(format, 2 | 3 | 9 | 14 | 128 | 130 | 131 | 142 | 0x300..=0x3FF)
}

/// The clipboard opened, a few tries 50 ms apart while another app holds it.
fn open() -> bool {
    for _ in 0..20 {
        if unsafe { OpenClipboard(None) }.is_ok() { return true; }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// A registered format's name, empty for a standard one.
fn name_of(format: u32) -> Vec<u16> {
    if format < 0xC000 { return Vec::new(); }
    let mut buf = [0u16; 256];
    let n = unsafe { GetClipboardFormatNameW(format, &mut buf) }.max(0) as usize;
    buf[..n.min(buf.len())].to_vec()
}

/// One format's bytes, or `None` when its data is not readable memory.
fn bytes_of(format: u32) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let mem = HGLOBAL(handle.0);
    let len = unsafe { GlobalSize(mem) };
    let at = unsafe { GlobalLock(mem) };
    if at.is_null() { return None; }
    let bytes = unsafe { std::slice::from_raw_parts(at.cast::<u8>(), len) }.to_vec();
    unsafe { let _ = GlobalUnlock(mem); }
    Some(bytes)
}

/// One line appended to the run log, which a GUI build's stderr would lose.
fn note(run_log: &Path, text: &str) {
    let _ = crate::resource_probe::append(run_log, &format!("soak: {text}"), u64::MAX);
}

/// The run's log, for lines from threads that hold no path to it.
static RUN_LOG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Names the run's log. Only the first call counts.
pub fn set_run_log(run_log: std::path::PathBuf) { let _ = RUN_LOG.set(run_log); }

/// A recording part's FFmpeg ended: its last progress block's frames,
/// repeated and dropped, so a run shows each recording's count, not only
/// whether the overload notice came (which fires only above about 15
/// repeats a second).
pub(crate) fn part_ended(frame: u64, dup: u64, drop: u64) {
    if let Some(run_log) = RUN_LOG.get() {
        note(run_log, &format!("a recording part ended: frame={frame} repeated={dup} dropped={drop}"));
    }
}

/// Saves every clipboard format held in global memory to `file`: per
/// format its id, its registered name and its bytes. What it saved, and the
/// formats it could not save by name or number, go to `run_log`.
pub fn save_clipboard(file: &Path, run_log: &Path) {
    if !open() {
        note(run_log, "the clipboard stayed busy, so it was not saved");
        return;
    }
    let mut out = Vec::new();
    let (mut saved, mut skipped) = (0, Vec::new());
    let mut format = unsafe { EnumClipboardFormats(0) };
    while format != 0 {
        let name = name_of(format);
        match (!not_global(format)).then(|| bytes_of(format)).flatten() {
            Some(bytes) => {
                out.extend_from_slice(&format.to_le_bytes());
                out.extend_from_slice(&(name.len() as u32).to_le_bytes());
                for u in &name { out.extend_from_slice(&u.to_le_bytes()); }
                out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                out.extend_from_slice(&bytes);
                saved += 1;
            }
            None if name.is_empty() => skipped.push(format.to_string()),
            None => skipped.push(String::from_utf16_lossy(&name)),
        }
        format = unsafe { EnumClipboardFormats(format) };
    }
    unsafe { let _ = CloseClipboard(); }
    match std::fs::File::create(file).and_then(|mut f| f.write_all(&out)) {
        Ok(()) => note(run_log, &format!("the clipboard's {saved} formats saved to {}; not saved: [{}]", file.display(),
            skipped.join(", "))),
        Err(e) => note(run_log, &format!("the clipboard was not saved to {} ({e})", file.display())),
    }
}

/// Puts back what [`save_clipboard`] saved in `file`, if it saved anything,
/// and says in `run_log` that it was restored or why not.
pub fn restore_clipboard(file: &Path, run_log: &Path) {
    let mut data = Vec::new();
    if let Err(e) = std::fs::File::open(file).and_then(|mut f| f.read_to_end(&mut data)) {
        note(run_log, &format!("the clipboard was not restored: {} could not be read ({e})", file.display()));
        return;
    }
    if !open() {
        note(run_log, &format!("the clipboard was not restored: it stayed busy; it is saved in {}", file.display()));
        return;
    }
    unsafe { let _ = EmptyClipboard(); }
    let mut at = 0;
    let mut put = 0;
    let mut take = |n: usize| { let s = data.get(at..at + n); at += n; s };
    while let Some(head) = take(8) {
        let format = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let name_len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(name) = take(name_len * 2) else { break };
        let mut name: Vec<u16> = name.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let Some(len) = take(8) else { break };
        let len = u64::from_le_bytes(len.try_into().unwrap_or([0; 8])) as usize;
        let Some(bytes) = take(len) else { break };
        let format = if name.is_empty() { format } else {
            name.push(0);
            unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) }
        };
        if format != 0 && put_format(format, bytes) { put += 1; }
    }
    unsafe { let _ = CloseClipboard(); }
    note(run_log, &format!("the clipboard was restored: {put} formats put back from {}", file.display()));
}

/// One format's bytes on the open clipboard, which then owns the memory.
fn put_format(format: u32, bytes: &[u8]) -> bool {
    let Ok(mem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }) else { return false };
    let at = unsafe { GlobalLock(mem) };
    if at.is_null() {
        unsafe { let _ = GlobalFree(Some(mem)); }
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(mem);
    }
    if unsafe { SetClipboardData(format, Some(HANDLE(mem.0))) }.is_ok() { return true; }
    unsafe { let _ = GlobalFree(Some(mem)); }
    false
}

/// The soak's `Grab` job: the screens' layout as the OS reports it, every
/// pixel replaced by one fixed pattern, so each iteration copies the same
/// picture and never the live screen.
pub fn grab(_t: &WorkerToken, job: GrabJob) {
    if !job.settle.is_zero() { std::thread::sleep(job.settle); }
    let found = crate::capture::capture_all_screens().map_err(|e| e.to_string()).map(|mut shot| {
        for (x, y, p) in shot.bitmap.enumerate_pixels_mut() {
            *p = image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x / 256 + y / 256) * 40 % 256) as u8, 255]);
        }
        Grabbed { shot, windows: Vec::new(), dimmed: None }
    });
    let _ = job.answer.send(GrabAnswer(found));
}

/// Keeps the PC and its display awake for as long as the calling thread
/// lives (a thread-bound hold: call it on the loop's thread). A lock still
/// comes; the driver voids an iteration that saw one.
pub fn hold_awake() {
    let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
    if before.0 == 0 { log!("soak: the PC may sleep during the run (SetThreadExecutionState refused)"); }
}
