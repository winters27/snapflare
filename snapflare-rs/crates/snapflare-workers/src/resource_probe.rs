//! The `probe-write` thread of the opt-in resource probe
//! (`SNAPFLARE_RESOURCE_LOG=1`): for each sample the loop stamps it reads
//! the OS's view of this process and appends one line to `resource.log` in
//! the state folder, which rotates at 1 MB keeping one old file.
//!
//! Each line holds the private working set (`PrivateWorkingSetSize`, else
//! the unshared pages `QueryWorkingSet` lists, "unsupported" when both read
//! 0), `PrivateUsage`, the kernel, GDI and USER handle counts, the threads
//! by name, the loaded modules with their difference from the last
//! baseline, the process's CPU cycles, the loop's wakes and the signals
//! thread's turns since the last line, and the five largest owners. The
//! probe's own cost (this thread, its file handle while it appends, the
//! loop's wake per sample) is in every reading; each line names it so a
//! reader subtracts it.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use snapflare_core::log;
use snapflare_platform::probe_api::{ProbeMsg, ProbeSample, SampleKind, PROBE_FILE, PROBE_FILE_CAP};

use windows::Win32::Foundation::{CloseHandle, HLOCAL, HMODULE, LocalFree};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
use windows::Win32::System::ProcessStatus::{
    EnumProcessModulesEx, GetModuleBaseNameW, GetProcessMemoryInfo, QueryWorkingSet, LIST_MODULES_ALL,
    PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetGuiResources, GetProcessHandleCount, GetThreadDescription, OpenThread,
    GR_GDIOBJECTS, GR_USEROBJECTS, THREAD_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

/// One reading of this process by the OS.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Private working set in bytes; `None` when neither way could read it.
    pub private_ws: Option<u64>,
    pub private_usage: u64,
    pub handles: u32,
    pub gdi: u32,
    pub user: u32,
    /// Threads by their description (`(unnamed)` for none), with counts.
    pub threads: BTreeMap<String, u32>,
    /// The loaded modules' file names, lowercase.
    pub modules: BTreeSet<String>,
    pub cycles: u64,
}

/// The x64 page size, which `QueryWorkingSet` counts in.
const PAGE: u64 = 4096;
/// A working set entry's shared bit.
const SHARED: usize = 1 << 8;

/// Reads this process now.
pub fn read() -> Reading {
    let me = unsafe { GetCurrentProcess() };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // A failed call reads as 0.
    let _ = unsafe {
        GetProcessMemoryInfo(me, (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb)
    };
    let private_ws = match counters.PrivateWorkingSetSize as u64 {
        0 => unshared_pages().filter(|b| *b > 0),
        n => Some(n),
    };
    let mut handles = 0;
    let _ = unsafe { GetProcessHandleCount(me, &mut handles) };
    let mut cycles = 0;
    let _ = unsafe { QueryProcessCycleTime(me, &mut cycles) };
    Reading {
        private_ws,
        private_usage: counters.PrivateUsage as u64,
        handles,
        gdi: unsafe { GetGuiResources(me, GR_GDIOBJECTS) },
        user: unsafe { GetGuiResources(me, GR_USEROBJECTS) },
        threads: threads(),
        modules: modules(),
        cycles,
    }
}

/// The bytes of the working set's pages that are not shared, from
/// `QueryWorkingSet`; `None` when it fails.
fn unshared_pages() -> Option<u64> {
    let me = unsafe { GetCurrentProcess() };
    let mut entries = 16 * 1024;
    for _ in 0..4 {
        // The count, then one entry per page.
        let mut buf = vec![0usize; entries + 1];
        let bytes = (buf.len() * size_of::<usize>()) as u32;
        if unsafe { QueryWorkingSet(me, buf.as_mut_ptr().cast(), bytes) }.is_ok() {
            let n = buf[0].min(entries);
            return Some(buf[1..=n].iter().filter(|e| **e & SHARED == 0).count() as u64 * PAGE);
        }
        // Too small: the count says how many there are now.
        entries = buf[0].max(entries) + 4096;
    }
    None
}

/// This process's threads by description.
fn threads() -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else { return out };
    let pid = unsafe { GetCurrentProcessId() };
    let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
    let mut more = unsafe { Thread32First(snap, &mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid {
            *out.entry(thread_name(entry.th32ThreadID)).or_insert(0) += 1;
        }
        more = unsafe { Thread32Next(snap, &mut entry) }.is_ok();
    }
    unsafe { let _ = CloseHandle(snap); }
    out
}

fn thread_name(id: u32) -> String {
    let unnamed = || "(unnamed)".to_owned();
    let Ok(thread) = (unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }) else { return unnamed() };
    let name = unsafe { GetThreadDescription(thread) }.ok().map(|p| {
        let text = unsafe { p.to_string() }.unwrap_or_default();
        unsafe { let _ = LocalFree(Some(HLOCAL(p.0.cast()))); }
        text
    });
    unsafe { let _ = CloseHandle(thread); }
    name.filter(|n| !n.is_empty()).unwrap_or_else(unnamed)
}

/// The loaded modules' file names, lowercase.
fn modules() -> BTreeSet<String> {
    let me = unsafe { GetCurrentProcess() };
    let mut list = vec![HMODULE::default(); 512];
    for _ in 0..4 {
        let mut needed = 0u32;
        let bytes = (list.len() * size_of::<HMODULE>()) as u32;
        if unsafe { EnumProcessModulesEx(me, list.as_mut_ptr(), bytes, &mut needed, LIST_MODULES_ALL) }.is_err() {
            return BTreeSet::new();
        }
        let count = needed as usize / size_of::<HMODULE>();
        if count <= list.len() {
            return list[..count].iter().map(|m| {
                let mut name = [0u16; 260];
                let n = unsafe { GetModuleBaseNameW(me, Some(*m), &mut name) } as usize;
                String::from_utf16_lossy(&name[..n.min(name.len())]).to_lowercase()
            }).collect();
        }
        list = vec![HMODULE::default(); count + 64];
    }
    BTreeSet::new()
}

/// One line of the log, without its line end. `t_ms` is the time since the
/// probe started; `base` the module list of the last baseline; `turns`
/// the signals thread's turns since the last line.
pub fn line(t_ms: u128, sample: &ProbeSample, r: &Reading, base: Option<&BTreeSet<String>>, turns: u64) -> String {
    let mut out = format!("t={}.{:03} kind={}", t_ms / 1000, t_ms % 1000, sample.kind.word());
    if let Some(label) = &sample.label { out += &format!(" label=\"{}\"", label.replace('"', "'")); }
    match r.private_ws {
        Some(b) => out += &format!(" private_ws={b}"),
        None => out += " private_ws=unsupported",
    }
    out += &format!(" private_usage={} handles={} gdi={} user={}", r.private_usage, r.handles, r.gdi, r.user);
    let threads: Vec<String> = r.threads.iter().map(|(n, c)| format!("{n}:{c}")).collect();
    out += &format!(" threads=[{}]", threads.join(","));
    out += &format!(" modules={}", r.modules.len());
    if let Some(base) = base {
        let added: Vec<&str> = r.modules.difference(base).map(String::as_str).collect();
        let gone: Vec<&str> = base.difference(&r.modules).map(String::as_str).collect();
        out += &format!(" vs_B=+{}[{}]-{}[{}]", added.len(), added.join(","), gone.len(), gone.join(","));
    }
    out += &format!(" cycles={}", r.cycles);
    let w = sample.wakes;
    out += &format!(" wakes=init:{},events:{},timer:{},woken:{} signals_turns={turns}", w.init, w.events, w.timer, w.woken);
    let mut owners = sample.owners.clone();
    owners.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let top: Vec<String> = owners.iter().take(5).map(|(n, b)| format!("{n}:{b}")).collect();
    out += &format!(" top=[{}]", top.join(","));
    out += " self=probe-write:1thread,1file,1wake";
    out
}

/// Appends `line` to `path`, first moving a file that would pass `cap`
/// to `<path>.1` (replacing the old one), so at most two files exist.
pub fn append(path: &Path, line: &str, cap: u64) -> std::io::Result<()> {
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len > 0 && len + line.len() as u64 + 1 > cap {
        std::fs::rename(path, old_of(path))?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

/// The one old file kept beside `path`.
pub fn old_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// What a soak run adds to the thread: its run log and its clipboard file.
#[derive(Default)]
pub struct SoakSide {
    pub run_log: Option<PathBuf>,
    pub clipboard: Option<PathBuf>,
}

/// The `probe-write` thread's body: writes each sample to `dir`'s
/// `resource.log` until the loop's sender is gone.
pub fn run(rx: Receiver<ProbeMsg>, dir: PathBuf, side: SoakSide) {
    let path = dir.join(PROBE_FILE);
    let start = Instant::now();
    let mut base: Option<BTreeSet<String>> = None;
    let mut turns_seen = crate::signals::TURNS.load(Ordering::Relaxed);
    let mut failed = false;
    for msg in rx {
        match msg {
            ProbeMsg::Sample(sample) => {
                let reading = read();
                let turns = crate::signals::TURNS.load(Ordering::Relaxed);
                let text = line(start.elapsed().as_millis(), &sample, &reading, base.as_ref(), turns.wrapping_sub(turns_seen));
                turns_seen = turns;
                if sample.kind == SampleKind::Base2 { base = Some(reading.modules); }
                if let Err(e) = append(&path, &text, PROBE_FILE_CAP) {
                    if !failed { log!("probe: {} not written ({e})", path.display()); }
                    failed = true;
                }
            }
            ProbeMsg::Line(text) => match &side.run_log {
                Some(run_log) => { let _ = append(run_log, &text, u64::MAX); }
                None => log!("{text}"),
            },
            ProbeMsg::SaveClipboard => {
                #[cfg(feature = "soak")]
                if let (Some(file), Some(run_log)) = (&side.clipboard, &side.run_log) {
                    crate::soak::save_clipboard(file, run_log);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::probe_api::LoopWakes;

    fn sample(kind: SampleKind) -> ProbeSample {
        ProbeSample {
            kind, label: Some("settings \"close\"".into()),
            owners: vec![("a", 1), ("b", 6), ("c", 3), ("d", 5), ("e", 4), ("f", 2)],
            wakes: LoopWakes { init: 0, events: 7, timer: 2, woken: 3 },
        }
    }

    #[test]
    fn a_line_holds_every_reading_in_its_order() {
        let r = Reading {
            private_ws: Some(9_000_000), private_usage: 12_000_000, handles: 300, gdi: 40, user: 30,
            threads: [("(unnamed)".to_owned(), 4), ("signals".to_owned(), 1)].into(),
            modules: ["a.dll".to_owned(), "b.dll".to_owned(), "c.dll".to_owned()].into(),
            cycles: 123,
        };
        let base: BTreeSet<String> = ["a.dll".to_owned(), "b.dll".to_owned(), "z.dll".to_owned()].into();
        assert_eq!(line(12_345, &sample(SampleKind::After5), &r, Some(&base), 9),
            "t=12.345 kind=+5s label=\"settings 'close'\" private_ws=9000000 private_usage=12000000 handles=300 gdi=40 \
             user=30 threads=[(unnamed):4,signals:1] modules=3 vs_B=+1[c.dll]-1[z.dll] cycles=123 \
             wakes=init:0,events:7,timer:2,woken:3 signals_turns=9 top=[b:6,d:5,e:4,c:3,f:2] \
             self=probe-write:1thread,1file,1wake");
        let none = Reading { private_ws: None, ..r };
        let text = line(5, &ProbeSample { label: None, ..sample(SampleKind::Minute) }, &none, None, 0);
        assert!(text.starts_with("t=0.005 kind=minute private_ws=unsupported "), "{text}");
        assert!(!text.contains("vs_B"), "{text}");
    }

    #[test]
    fn a_reading_of_this_process_sees_its_memory_threads_and_modules() {
        let r = read();
        assert!(r.private_ws.is_some_and(|b| b > 0), "{r:?}");
        assert!(r.private_usage > 0 && r.handles > 0 && r.cycles > 0, "{r:?}");
        assert!(r.threads.values().sum::<u32>() >= 1, "{r:?}");
        assert!(r.modules.contains("ntdll.dll"), "{:?}", r.modules);
        assert!(unshared_pages().is_some_and(|b| b > 0), "the fallback reads too");
    }

    #[test]
    fn the_log_rotates_at_its_cap_and_keeps_one_old_file() {
        let dir = std::env::temp_dir().join(format!("snapflare-probe-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(PROBE_FILE);
        let text = "x".repeat(999);
        // 3.5 MB written through a 1 MB cap.
        for _ in 0..3500 { append(&path, &text, PROBE_FILE_CAP).unwrap(); }
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(files.len(), 2, "{files:?}");
        for p in [&path, &old_of(&path)] {
            let len = std::fs::metadata(p).unwrap().len();
            assert!(len <= PROBE_FILE_CAP && len > 0, "{} is {len} bytes", p.display());
        }
        assert!(std::fs::metadata(old_of(&path)).unwrap().len() > PROBE_FILE_CAP - 1000, "the old file was full");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
