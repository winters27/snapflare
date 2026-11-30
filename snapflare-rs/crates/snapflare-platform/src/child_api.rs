//! What the loop holds to stop a job it started, without ever waiting on it,
//! and the job objects that keep our children from outliving us.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use snapflare_core::sync::ShortLock;

/// Asks a running job to stop. The loop keeps one clone and the job's
/// request another; the job reads it between its steps and ends early.
#[derive(Clone, Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self { Self::default() }

    pub fn cancel(&self) { self.0.store(true, Ordering::Release); }

    pub fn is_cancelled(&self) -> bool { self.0.load(Ordering::Acquire) }
}

/// Set once as Quit (`Quitting` or `Exiting`) begins and never cleared:
/// long file work reads it between its steps and stops before the next.
#[derive(Clone, Debug, Default)]
pub struct ExitFlag(Arc<AtomicBool>);

impl ExitFlag {
    pub fn new() -> Self { Self::default() }

    pub fn set(&self) { self.0.store(true, Ordering::Release); }

    pub fn is_set(&self) -> bool { self.0.load(Ordering::Acquire) }
}

/// The size and SHA-256 of the FFmpeg a build ships, written by the root
/// crate's build script from the very file it puts beside the binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FfmpegStamp {
    pub size: u64,
    pub sha256: [u8; 32],
}

impl FfmpegStamp {
    /// The first 16 hex digits of the hash, which name this FFmpeg build.
    pub fn short_hex(&self) -> String {
        self.sha256[..8].iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The one FFmpeg this build runs: the file beside the running image (the
/// MSI), or for the single-file portable exe the copy it unpacks in the
/// state folder; its stamp (`None` for a build made with no FFmpeg); and the
/// portable exe's deflated copy. The root makes it once at start-up; nothing
/// ever searches for another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundledFfmpeg {
    pub path: std::path::PathBuf,
    pub stamp: Option<FfmpegStamp>,
    pub embedded: Option<Embedded>,
}

/// The deflated FFmpeg the portable exe carries inside its image (the
/// `snapflare` crate's `embed-ffmpeg` feature), unpacked to
/// [`BundledFfmpeg::path`] when that copy is missing or damaged.
#[derive(Clone, Copy)]
pub struct Embedded(pub &'static [u8]);

impl std::fmt::Debug for Embedded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Embedded({} bytes)", self.0.len()) }
}

/// The same bytes in the image, not an equal copy: comparing 10 MB to say
/// so is never worth it.
impl PartialEq for Embedded {
    fn eq(&self, other: &Embedded) -> bool { std::ptr::eq(self.0, other.0) }
}

impl Eq for Embedded {}

/// The bundled FFmpeg after `snapflare_workers::ffmpeg::verify` found it
/// whole on the job's own thread: the only way a job names FFmpeg. The
/// check is not a security boundary (whoever can write the install folder
/// can replace Snapflare itself); it turns a missing or damaged file into a
/// clear message and keeps any other FFmpeg from ever running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedFfmpeg {
    path: std::path::PathBuf,
}

impl VerifiedFfmpeg {
    /// Only `snapflare_workers::ffmpeg::verify` makes one, after its check.
    pub fn checked(path: std::path::PathBuf) -> VerifiedFfmpeg { VerifiedFfmpeg { path } }

    /// The file to run.
    pub fn path(&self) -> &std::path::Path { &self.path }
}

/// The app's kill-on-close job: every child a worker waits on is put in it,
/// so when the last handle to it closes (our process ending, however it
/// ends) the kernel kills them all. The root makes it once at start-up,
/// before any child starts.
#[derive(Clone, Debug)]
pub struct AppJob(#[allow(dead_code)] Arc<imp::Job>);

impl AppJob {
    /// A fresh kill-on-close job.
    pub fn new() -> std::io::Result<AppJob> { imp::Job::kill_on_close().map(|j| AppJob(Arc::new(j))) }

    /// The job's handle, as a number, for the job object calls.
    #[cfg(windows)]
    pub fn raw(&self) -> isize { self.0.raw() }
}

/// One job's children, killable from any thread: on Windows a job object of
/// its own, nested in the app's job and made at the first child, with
/// kill-on-close set, so the slot's last drop kills a child still running.
/// The loop makes the slot before it starts the job and keeps a clone.
#[derive(Clone, Debug, Default)]
pub struct KillSlot(Arc<ShortLock<SlotState>>);

#[derive(Debug, Default)]
struct SlotState {
    job: Option<imp::Job>,
    killed: bool,
}

impl KillSlot {
    pub fn new() -> Self { Self::default() }

    /// Puts a child created suspended into `app`, then into this slot's own
    /// job. Refused once the slot was killed, so no child starts after its
    /// kill; the caller then terminates the suspended child.
    #[cfg(windows)]
    pub fn adopt(&self, app: &AppJob, process: std::os::windows::io::RawHandle) -> std::io::Result<()> {
        self.0.hold(|state| {
            if state.killed {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "the job was stopped"));
            }
            imp::assign(app.raw(), process)?;
            if state.job.is_none() { state.job = Some(imp::Job::kill_on_close()?); }
            let job = state.job.as_ref().map(imp::Job::raw).unwrap_or_default();
            imp::assign(job, process)
        })
    }

    /// Kills every child in the slot (`TerminateJobObject`) and refuses any
    /// later one.
    pub fn kill_all(&self) {
        self.0.hold(|state| {
            state.killed = true;
            if let Some(job) = &state.job { imp::terminate(job); }
        })
    }

    /// Whether `kill_all` ran: a child that ended without its answer was
    /// stopped, not crashed.
    pub fn was_killed(&self) -> bool { self.0.hold(|state| state.killed) }
}

/// The machine-local state folder (`%LOCALAPPDATA%\Snapflare` on Windows),
/// held open for the run: the handle shares reading and writing but never
/// deletion, so the folder cannot be moved or deleted while Snapflare runs.
/// Made only by `snapflare_workers::state`.
#[cfg(windows)]
#[derive(Debug)]
pub struct StateDir {
    path: std::path::PathBuf,
    #[allow(dead_code)]
    dir: std::os::windows::io::OwnedHandle,
    durable: bool,
    deleted: std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, std::time::Instant>>,
    held_lock: ShortLock<()>,
}

#[cfg(windows)]
impl StateDir {
    pub fn from_parts(path: std::path::PathBuf, dir: std::os::windows::io::OwnedHandle, durable: bool) -> StateDir {
        StateDir { path, dir, durable, deleted: Default::default(), held_lock: ShortLock::new(()) }
    }

    /// The one lock over `held/`: every change to a held copy or its record
    /// happens under it, one at a time. Its holders change files only,
    /// never wait on a destination.
    pub fn held_lock(&self) -> &ShortLock<()> { &self.held_lock }

    /// The folder's path.
    pub fn path(&self) -> &std::path::Path { &self.path }

    /// Whether the folder outlives a restart.
    pub fn durable(&self) -> bool { self.durable }

    /// Every name this run deleted or renamed away on a destination, with
    /// when: a create or rename onto one soon after may meet the delete
    /// still pending. Only the workers' state functions lock it.
    pub fn deleted(&self) -> &std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, std::time::Instant>> {
        &self.deleted
    }
}

/// What the running copy keeps from its take of `instance.lock` until the
/// process ends: the lock's handle and the handle `pipe-name` was written
/// under (it shares reading only, so nobody replaces the name). Nothing
/// releases them; the kernel does when the process ends, however it ends.
/// The request channel's first pipe instance comes with it until the
/// signals thread takes it ([`HeldInstance::take_listener`]).
#[cfg(windows)]
#[derive(Debug)]
pub struct HeldInstance {
    #[allow(dead_code)]
    lock: std::os::windows::io::OwnedHandle,
    #[allow(dead_code)]
    name_file: std::os::windows::io::OwnedHandle,
    listener: Option<PipeListener>,
}

#[cfg(windows)]
impl HeldInstance {
    pub fn from_parts(
        lock: std::os::windows::io::OwnedHandle, name_file: std::os::windows::io::OwnedHandle, listener: PipeListener,
    ) -> HeldInstance {
        HeldInstance { lock, name_file, listener: Some(listener) }
    }

    /// The channel's first instance, for the thread that serves it.
    pub fn take_listener(&mut self) -> Option<PipeListener> { self.listener.take() }
}

/// The request channel's first pipe instance and its name
/// (`\\.\pipe\Snapflare-<name>`), made under the lock.
#[cfg(windows)]
#[derive(Debug)]
pub struct PipeListener {
    pipe: std::os::windows::io::OwnedHandle,
    name: String,
}

#[cfg(windows)]
impl PipeListener {
    pub fn from_parts(pipe: std::os::windows::io::OwnedHandle, name: String) -> PipeListener { PipeListener { pipe, name } }

    pub fn into_parts(self) -> (std::os::windows::io::OwnedHandle, String) { (self.pipe, self.name) }
}

#[cfg(windows)]
mod imp {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// A job object handle, closed on drop. Kept as a number because a raw
    /// handle is not `Send`.
    #[derive(Debug)]
    pub struct Job(isize);

    impl Job {
        /// An unnamed job (no other process can open it by name) whose last
        /// handle's close kills everything in it.
        pub fn kill_on_close() -> std::io::Result<Job> {
            unsafe {
                let handle = CreateJobObjectW(None, PCWSTR::null()).map_err(std::io::Error::other)?;
                let job = Job(handle.0 as isize);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                let ptr: *const core::ffi::c_void = (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast();
                SetInformationJobObject(handle, JobObjectExtendedLimitInformation, ptr, size)
                    .map_err(std::io::Error::other)?;
                Ok(job)
            }
        }

        pub fn raw(&self) -> isize { self.0 }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed only here.
            unsafe { let _ = CloseHandle(HANDLE(self.0 as *mut _)); }
        }
    }

    pub fn assign(job: isize, process: std::os::windows::io::RawHandle) -> std::io::Result<()> {
        // SAFETY: both handles are open for the length of the call.
        unsafe { AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(process)) }.map_err(std::io::Error::other)
    }

    pub fn terminate(job: &Job) {
        // SAFETY: the handle is open while `job` lives.
        unsafe { let _ = TerminateJobObject(HANDLE(job.0 as *mut _), 1); }
    }
}

#[cfg(not(windows))]
mod imp {
    /// No job objects here: children are tied to us by other means.
    #[derive(Debug)]
    pub struct Job;

    impl Job {
        pub fn kill_on_close() -> std::io::Result<Job> { Ok(Job) }
    }

    pub fn terminate(_job: &Job) {}
}
