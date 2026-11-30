//! A job's FFmpeg under the liveness watchdog: spawned into the job's own
//! `KillSlot` (a job object nested in the app's kill-on-close job, so it
//! never outlives us), its I/O counters read at each look, and killed after
//! 30 s with no byte read or written. There is no wall-clock limit, so a
//! slow disk or a long silent `+faststart` move is never cut short.
//!
//! Recording's own FFmpeg is not watched here: its start check and its
//! progress rules are the session's.

use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use snapflare_platform::child_api::KillSlot;

/// No I/O this long kills the child.
pub const NO_IO: Duration = Duration::from_secs(30);

/// The rule itself: the counters' last advance, and the bound.
#[derive(Debug)]
struct Watch {
    io: Option<u64>,
    since: Instant,
    bound: Duration,
}

impl Watch {
    /// Whether `io` (read and written bytes so far, `None` when they
    /// cannot be read) has stood still past the bound at `now`.
    fn stalled(&mut self, io: Option<u64>, now: Instant) -> bool {
        let Some(io) = io else { return false };
        if self.io != Some(io) {
            self.io = Some(io);
            self.since = now;
            return false;
        }
        now.duration_since(self.since) > self.bound
    }
}

/// How a look at the child found it.
#[derive(Debug)]
pub enum Look {
    Running,
    Exited(ExitStatus),
    /// No I/O past the bound: it was killed.
    Stalled,
}

/// One watched child.
pub struct Watched {
    child: Child,
    slot: KillSlot,
    watch: Watch,
}

impl Watched {
    /// Starts `cmd` in a slot of its own.
    pub fn spawn(cmd: &mut Command) -> std::io::Result<Watched> { Watched::spawn_in(cmd, KillSlot::new()) }

    /// Starts `cmd` in `slot`, which the caller may kill from any thread.
    pub fn spawn_in(cmd: &mut Command, slot: KillSlot) -> std::io::Result<Watched> {
        #[cfg(windows)]
        let child = crate::children::spawn_child(cmd, &slot)?;
        #[cfg(not(windows))]
        let child = cmd.spawn()?;
        Ok(Watched { child, slot, watch: Watch { io: None, since: Instant::now(), bound: NO_IO } })
    }

    /// The same, killed after `bound` with no I/O (tests).
    #[cfg(test)]
    pub fn bounded(mut self, bound: Duration) -> Watched {
        self.watch.bound = bound;
        self
    }

    pub fn child_mut(&mut self) -> &mut Child { &mut self.child }

    /// One look: its exit, or a kill once its I/O stood still past the
    /// bound.
    pub fn look(&mut self) -> Look {
        match self.child.try_wait() {
            Ok(Some(status)) => return Look::Exited(status),
            Ok(None) => {}
            // can't be told: treated as stuck
            Err(_) => {
                self.kill();
                return Look::Stalled;
            }
        }
        if self.watch.stalled(io_of(&self.child), Instant::now()) {
            snapflare_core::log!("snapflare: an FFmpeg did no I/O for {} s and was ended", self.watch.bound.as_secs());
            self.kill();
            return Look::Stalled;
        }
        Look::Running
    }

    /// Killed and waited for.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        self.slot.kill_all();
        let _ = self.child.wait();
    }
}

/// The bytes `child` has read and written so far.
#[cfg(windows)]
fn io_of(child: &Child) -> Option<u64> {
    use std::os::windows::io::AsRawHandle as _;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{GetProcessIoCounters, IO_COUNTERS};
    let mut counters = IO_COUNTERS::default();
    // SAFETY: the child's handle is open while `child` lives.
    unsafe { GetProcessIoCounters(HANDLE(child.as_raw_handle()), &mut counters) }.ok()?;
    Some(counters.ReadTransferCount.saturating_add(counters.WriteTransferCount))
}

/// Off Windows (frozen): no counters, so no watchdog.
#[cfg(not(windows))]
fn io_of(_child: &Child) -> Option<u64> { None }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_seconds_with_no_io_is_a_stall_and_any_advance_restarts_it() {
        let t0 = Instant::now();
        let mut w = Watch { io: None, since: t0, bound: NO_IO };
        assert!(!w.stalled(Some(100), t0));
        assert!(!w.stalled(Some(100), t0 + Duration::from_secs(30)), "at the bound, not past it");
        assert!(!w.stalled(Some(101), t0 + Duration::from_secs(31)), "an advance restarts the window");
        assert!(!w.stalled(Some(101), t0 + Duration::from_secs(60)));
        assert!(w.stalled(Some(101), t0 + Duration::from_secs(62)));
        // unreadable counters never kill
        let mut w = Watch { io: None, since: t0, bound: NO_IO };
        assert!(!w.stalled(None, t0 + Duration::from_secs(3600)));
    }

    /// A real child's counters move, and a quiet one is killed at a short
    /// bound.
    #[cfg(windows)]
    #[test]
    fn a_quiet_child_is_killed_by_the_watchdog() {
        use std::process::Stdio;
        let mut cmd = Command::new("ping");
        cmd.args(["-n", "30", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut w = Watched::spawn(&mut cmd).unwrap().bounded(Duration::ZERO);
        let end = Instant::now() + Duration::from_secs(20);
        let mut stalled = false;
        while Instant::now() < end {
            match w.look() {
                Look::Stalled => { stalled = true; break; }
                Look::Exited(_) => break,
                Look::Running => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        assert!(stalled, "a zero bound ends it at its first quiet look");
        assert!(matches!(w.child_mut().try_wait(), Ok(Some(_))), "and it is gone");
    }

    /// A job body that panics while its child runs leaves no child alive:
    /// the unwind drops the child's slot, whose job kills it on close, before
    /// the job's failure answer goes (RECORDING-SLICE 4.13).
    #[cfg(windows)]
    #[test]
    fn a_planted_panic_leaves_no_child_alive() {
        use std::process::Stdio;
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        let pid = std::sync::Mutex::new(None);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut cmd = Command::new("ping");
            cmd.args(["-n", "30", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let mut w = Watched::spawn(&mut cmd).unwrap();
            *pid.lock().unwrap() = Some(w.child_mut().id());
            panic!("a bug in the job while its child runs");
        }));
        assert!(ran.is_err());
        let pid = pid.lock().unwrap().expect("the child started");
        // SAFETY: a plain open of a process by its id; closed below.
        let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return }; // gone already
        // SAFETY: the handle is ours until it is closed.
        let ended = unsafe { WaitForSingleObject(process, 2000) } == WAIT_OBJECT_0;
        unsafe { let _ = CloseHandle(process); }
        assert!(ended, "the child was still running 2 s after the panic");
    }
}
