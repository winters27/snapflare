//! Our own child processes: the running image started in one of its child
//! modes (`--file-dialog`, `--ocr`, `--scroll-parts`, `--shell-open`,
//! `--audio-pump`), each
//! of which the `snapflare` binary runs before any start-up duty.
//!
//! Every child a worker waits on is created suspended, put in the app's
//! kill-on-close job and then in its own job's `KillSlot`, and only then
//! resumed, so none ever runs outside our jobs and none outlives us. A
//! `--shell-open` child is the exception: what it opens is the person's and
//! must outlive Snapflare, so it joins no job.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use snapflare_platform::child_api::{AppJob, KillSlot};

static IMAGE: OnceLock<PathBuf> = OnceLock::new();
static APP_JOB: OnceLock<Option<AppJob>> = OnceLock::new();

/// Called once by the root at start-up, before any child starts: the
/// running image's path, read once, which every child mode starts (never a
/// path worked out from the install), and the app's kill-on-close job.
pub fn install(image: PathBuf, job: Option<AppJob>) {
    let _ = IMAGE.set(image);
    let _ = APP_JOB.set(job);
}

/// The image child modes start: the installed one, else (tests) this
/// process's own.
pub(crate) fn image() -> PathBuf {
    IMAGE.get().cloned().or_else(|| std::env::current_exe().ok()).unwrap_or_else(|| PathBuf::from("snapflare"))
}

/// The app's kill-on-close job: the installed one, else (tests) one made
/// at first use.
pub(crate) fn app_job() -> Option<&'static AppJob> {
    APP_JOB.get_or_init(|| AppJob::new().ok()).as_ref()
}

/// `CREATE_NO_WINDOW`: no console flashes up for a child.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_SUSPENDED: u32 = 0x0000_0004;

/// The running image in child mode `mode`, with no stdin and its output
/// thrown away until the caller asks for pipes.
pub(crate) fn mode_command(mode: &str) -> Command {
    let mut cmd = Command::new(image());
    cmd.arg(mode).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Starts `cmd` suspended, puts it in `app` and then in `slot`, and resumes
/// it. A failed assignment (or a slot already killed) terminates the
/// suspended child, which never ran, and is the error.
#[cfg(windows)]
pub fn spawn_in(cmd: &mut Command, app: &AppJob, slot: &KillSlot) -> std::io::Result<Child> {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = cmd.spawn()?;
    if let Err(e) = slot.adopt(app, child.as_raw_handle()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    resume(child.id());
    Ok(child)
}

/// [`spawn_in`] with the app's own job.
#[cfg(windows)]
pub(crate) fn spawn_child(cmd: &mut Command, slot: &KillSlot) -> std::io::Result<Child> {
    let Some(app) = app_job() else { return Err(std::io::Error::other("no job to hold the child")) };
    spawn_in(cmd, app, slot)
}

/// Resumes every thread of process `pid`, found through a Toolhelp32
/// snapshot (std hands back no thread handle). A child created suspended
/// has the one.
#[cfg(windows)]
fn resume(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    // SAFETY: plain Win32 calls on handles opened and closed here.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return };
        let mut entry = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snap, &mut entry).is_ok();
        while more {
            if entry.th32OwnerProcessID == pid {
                if let Ok(thread) = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) {
                    ResumeThread(thread);
                    let _ = CloseHandle(thread);
                }
            }
            more = Thread32Next(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
}

/// Debug builds only, for the tests: a child mode set to answer without
/// showing or opening anything when `SNAPFLARE_TEST_FAKE` is set.
pub(crate) fn faking() -> bool {
    cfg!(debug_assertions) && std::env::var_os("SNAPFLARE_TEST_FAKE").is_some()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A child that would run for half a minute.
    fn long_child() -> Command {
        let mut cmd = Command::new("ping");
        cmd.args(["-n", "30", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd
    }

    fn ends_within(child: &mut Child, bound: Duration) -> bool {
        let end = Instant::now() + bound;
        while Instant::now() < end {
            if child.try_wait().ok().flatten().is_some() { return true; }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn a_child_in_the_kill_on_close_job_dies_when_the_job_closes() {
        let app = AppJob::new().unwrap();
        let slot = KillSlot::new();
        let mut child = spawn_in(&mut long_child(), &app, &slot).unwrap();
        assert!(!ends_within(&mut child, Duration::from_millis(300)), "it runs once resumed");
        // The slot's own job is kill-on-close too: only the app's is closed here.
        std::mem::forget(slot);
        drop(app);
        assert!(ends_within(&mut child, Duration::from_secs(5)), "the job's close killed it");
    }

    #[test]
    fn a_kill_ends_the_slots_children_and_refuses_the_next() {
        let app = AppJob::new().unwrap();
        let slot = KillSlot::new();
        let mut child = spawn_in(&mut long_child(), &app, &slot).unwrap();
        let killer = slot.clone();
        std::thread::spawn(move || killer.kill_all()).join().unwrap();
        assert!(ends_within(&mut child, Duration::from_secs(5)), "killed from another thread");
        assert!(slot.was_killed());
        assert!(spawn_in(&mut long_child(), &app, &slot).is_err(), "no child starts after the kill");
    }
}
