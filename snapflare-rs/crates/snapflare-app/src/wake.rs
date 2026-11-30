//! Every thread the app starts, and the rules each kind of job follows.
//!
//! A job is a `WorkerKind` and a body. `spawn_worker` starts the loop's jobs,
//! `AppSpawn` the helpers a worker body starts, and `start_listed` the
//! long-lived threads; all three go through platform's `start_named`. Each
//! kind says, in four matches below, whether it keeps the app busy, whether
//! it fills the process caches, how many may run at once and what happens to
//! one more, and what Quit does with it. A worker's count falls and the loop
//! wakes when its thread ends, a panic included.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use snapflare_core::log;
use snapflare_core::sync::ShortLock;
use snapflare_core::record::seam::{HelperRole, JobHandle, JobId, SessionId, SpawnError, WorkKind};
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{
    BurnJob, ConvertImageJob, ConvertJob, CopyJob, DialogJob, FilesJob, FoldersJob, GifJob, GrabJob, HeldJob, LaunchJob, LogReq, MicsJob, ProbeJob, ReadJob, RemuxJob, SaveJob, ScrollJob,
    ScrollProbeJob, SeekJob, SessionJob, ThumbJob, UpdateCheckJob, UpdateDownloadJob, UpdateSwapJob, VideoOpenJob,
};
use snapflare_platform::wake::{
    start_named, waking_channel, Body, Entry, JobBody, Spawn, Waker, WakingReceiver, WakingSender, WorkerToken,
};
use winit::window::WindowId;

/// The worker functions behind the loop's jobs, one per kind the loop
/// starts. The `snapflare` binary fills it from the workers crate, which
/// this crate cannot name, so the loop can start these jobs but never run
/// their code itself.
#[derive(Clone, Copy)]
pub struct Workers {
    pub files: Entry<FilesJob>,
    pub launch: Entry<LaunchJob>,
    pub probe: Entry<FoldersJob>,
    pub grab: Entry<GrabJob>,
    pub save: Entry<SaveJob>,
    pub copy: Entry<CopyJob>,
    pub read: Entry<ReadJob>,
    pub thumb: Entry<ThumbJob>,
    pub scroll: Entry<ScrollJob>,
    pub scroll_probe: Entry<ScrollProbeJob>,
    pub video_open: Entry<VideoOpenJob>,
    pub seek: Entry<SeekJob>,
    pub convert_image: Entry<ConvertImageJob>,
    pub convert: Entry<ConvertJob>,
    pub gif: Entry<GifJob>,
    pub update_check: Entry<UpdateCheckJob>,
    pub update_download: Entry<UpdateDownloadJob>,
    pub update_swap: Entry<UpdateSwapJob>,
    pub rec_session: Entry<SessionJob>,
    pub dialog: Entry<DialogJob>,
    pub burn: Entry<BurnJob>,
    /// The start's recovery of recordings a dead run left unfinished.
    pub remux: Entry<RemuxJob>,
    /// The encoder probe.
    pub rec_probe: Entry<ProbeJob>,
    /// The microphones, for Settings' Microphone row and the missing mic's
    /// notice.
    pub rec_mics: Entry<MicsJob>,
    /// The held copies: a pick on one (Put it back, Delete copy, Keep).
    pub held_release: Entry<HeldJob>,
}

/// The items outside workers and the root whose disallowed call or held type
/// does not block their caller, each with `#[expect(.., reason =
/// "NOT-BLOCKING: <why>")]`. A source test checks that these and only these
/// carry such a reason.
pub const NOT_BLOCKING: &[&str] = &[
    "snapflare_core::sync::ShortLock::hold",
    "snapflare_platform::wake::Waker::wake",
    "snapflare_platform::wake::WakingReceiver",
    "snapflare_platform::wake::waking_channel",
    "snapflare_platform::wake::start_named",
    "snapflare_platform::jobs::ScrollAsks",
    "snapflare_platform::jobs::scroll_asks",
    "snapflare_platform::panic::CRASH",
    "snapflare_platform::panic::set_crash_file",
];

/// The loop's worker table and waker, for the windows that start jobs of
/// their own (the editor's word reading). Set once, by `run`.
static LOOP_JOBS: OnceLock<(Workers, Waker)> = OnceLock::new();

pub(crate) fn install_loop_jobs(workers: Workers, waker: &Waker) {
    let _ = LOOP_JOBS.set((workers, waker.clone()));
}

/// The table and waker `install_loop_jobs` set; `None` before it.
pub(crate) fn loop_jobs() -> Option<&'static (Workers, Waker)> { LOOP_JOBS.get() }

/// Whether a live job keeps the app busy (the update gate and Quit's
/// wording read this).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Busy,
    Uncounted,
}

/// What a refused job tells the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    Silent,
    Toast(&'static str),
}

/// What a request past its kind's limit does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overflow {
    /// Waits its turn; a running thread of the kind takes it next.
    Queue,
    /// Is refused.
    Refuse(Notice),
    /// Replaces the job already waiting, if any.
    Latest,
    /// Is merged into the job that runs or waits: no new job.
    Coalesce,
}

/// How many jobs of one key may run at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    Single(Overflow),
    Cap(usize, Overflow),
}

impl Limit {
    fn parts(self) -> (usize, Overflow) {
        match self {
            Limit::Single(o) => (1, o),
            Limit::Cap(n, o) => (n, o),
        }
    }
}

/// What Quit does with a live job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtQuit {
    /// Recording work: Quit waits for it with no bound.
    Recording,
    /// The exit waits for its end, up to the bound (`None`: no bound).
    Finish(Option<Duration>),
    /// Its cancel flag is set, then it is waited for up to the bound.
    Cancel(Duration),
    /// Not waited for: the process ends under it.
    Drop,
}

/// The clipboard's jobs, which share one limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CopyOp {
    Write,
    Release,
}

/// Whose dialogs a dialog job belongs to: a window's, or the message boxes'.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DialogOwner {
    Window(WindowId),
    Boxes,
    /// The tray's own pickers (an attention row's Save to another folder).
    Tray,
}

/// One volume, for the held release's one-at-a-time rule.
#[allow(dead_code)] // Made by the held release once placement lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct VolumeKey(pub(crate) u64);

/// One variant per kind of job. A variant carries its key where the limit is
/// per owner.
#[allow(dead_code)] // Most kinds start from the loop once their jobs move onto workers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WorkerKind {
    Save,
    Copy(CopyOp),
    Files,
    Probe,
    Grab,
    Dialog(DialogOwner),
    ExitDialog,
    Read,
    OcrPipe,
    ChildPipe(JobId),
    ReadStrip(JobId),
    ReadPipe(JobId),
    Scroll,
    ScrollKeys(JobId),
    ScrollProbe,
    Thumb,
    FontLookup,
    Gif,
    GifHelper(JobId),
    Convert,
    ConvertImage,
    Burn,
    VideoOpen,
    Seek,
    UpdateCheck,
    UpdateDownload,
    UpdateSwap,
    RecSession,
    Remux,
    RecProbe,
    RecMics,
    RecHelper { session: SessionId, role: HelperRole },
    RecList(JobId),
    Launch,
    LogWrite,
    HeldRelease(VolumeKey),
    PlaceHelper { job: JobId },
    ReadBack { job: JobId },
}

#[allow(dead_code)] // Read by the update gate, Background and Quit as those land.
impl WorkerKind {
    pub(crate) fn class(&self) -> Class {
        use WorkerKind::*;
        match self {
            Save => Class::Busy,
            Copy(CopyOp::Write) => Class::Busy,
            Copy(CopyOp::Release) => Class::Uncounted,
            Files => Class::Busy,
            Probe => Class::Uncounted,
            Grab => Class::Busy,
            Dialog(_) => Class::Busy,
            ExitDialog => Class::Busy,
            Read => Class::Busy,
            OcrPipe => Class::Uncounted,
            ChildPipe(_) => Class::Uncounted,
            ReadStrip(_) => Class::Uncounted,
            ReadPipe(_) => Class::Uncounted,
            Scroll => Class::Busy,
            ScrollKeys(_) => Class::Uncounted,
            ScrollProbe => Class::Busy,
            Thumb => Class::Uncounted,
            FontLookup => Class::Uncounted,
            Gif => Class::Busy,
            GifHelper(_) => Class::Uncounted,
            Convert => Class::Busy,
            ConvertImage => Class::Busy,
            Burn => Class::Busy,
            VideoOpen => Class::Busy,
            Seek => Class::Uncounted,
            UpdateCheck => Class::Busy,
            UpdateDownload => Class::Busy,
            UpdateSwap => Class::Busy,
            RecSession => Class::Busy,
            Remux => Class::Busy,
            RecProbe => Class::Busy,
            RecMics => Class::Uncounted,
            // Its session counts.
            RecHelper { .. } => Class::Uncounted,
            // Its recovery job counts.
            RecList(_) => Class::Uncounted,
            Launch => Class::Uncounted,
            LogWrite => Class::Uncounted,
            HeldRelease(_) => Class::Uncounted,
            PlaceHelper { .. } => Class::Uncounted,
            ReadBack { .. } => Class::Uncounted,
        }
    }

    /// True for the kinds that draw through or fill the process caches.
    pub(crate) fn holds_background(&self) -> bool {
        use WorkerKind::*;
        match self {
            Save => true,
            Copy(CopyOp::Write) => true,
            Copy(CopyOp::Release) => false,
            Files => false,
            Probe => false,
            Grab => true,
            Dialog(_) => false,
            ExitDialog => false,
            Read => true,
            OcrPipe => false,
            ChildPipe(_) => false,
            ReadStrip(_) => false,
            ReadPipe(_) => false,
            Scroll => false,
            ScrollKeys(_) => false,
            ScrollProbe => false,
            Thumb => false,
            FontLookup => false,
            Gif => false,
            GifHelper(_) => false,
            Convert => false,
            ConvertImage => false,
            Burn => true,
            VideoOpen => false,
            Seek => false,
            UpdateCheck => false,
            UpdateDownload => false,
            UpdateSwap => false,
            RecSession => false,
            Remux => false,
            RecProbe => false,
            RecMics => false,
            RecHelper { .. } => false,
            RecList(_) => false,
            Launch => false,
            LogWrite => false,
            HeldRelease(_) => false,
            PlaceHelper { .. } => false,
            ReadBack { .. } => false,
        }
    }

    /// How many may run at once, per key (`key`), and what one more does.
    pub(crate) fn limit(&self) -> Limit {
        use Limit::*;
        use Overflow::*;
        use WorkerKind::*;
        const SILENT: Overflow = Refuse(Notice::Silent);
        match self {
            Save => Single(Queue),
            // The newest copy wins over a waiting copy or release; a release
            // waits behind a copy and replaces only a waiting release.
            Copy(_) => Single(Latest),
            Files => Single(Queue),
            // A poll is skipped while one runs, so a hung share blocks nothing.
            Probe => Single(Coalesce),
            Grab => Single(SILENT),
            Dialog(_) => Single(Queue),
            ExitDialog => Single(Queue),
            Read => Single(Latest),
            OcrPipe => Single(SILENT),
            ChildPipe(_) => Single(SILENT),
            ReadStrip(_) => Cap(4, Queue),
            ReadPipe(_) => Cap(2, SILENT),
            Scroll => Single(SILENT),
            ScrollKeys(_) => Single(SILENT),
            ScrollProbe => Single(SILENT),
            Thumb => Single(Latest),
            FontLookup => Single(Latest),
            Gif => Single(Queue),
            GifHelper(_) => Single(SILENT),
            Convert => Single(Refuse(Notice::Toast("A video is already converting"))),
            ConvertImage => Single(Refuse(Notice::Toast("A picture is already converting"))),
            Burn => Cap(2, Queue),
            VideoOpen => Single(SILENT),
            Seek => Single(Latest),
            UpdateCheck => Single(Coalesce),
            UpdateDownload => Single(SILENT),
            UpdateSwap => Single(SILENT),
            RecSession => Single(Refuse(Notice::Toast("Finishing the last recording..."))),
            Remux => Single(Queue),
            RecProbe => Single(Coalesce),
            RecMics => Single(Latest),
            // A refusal reaches the session as its own failure; queuing
            // would stall FFmpeg on a full pipe.
            RecHelper { .. } => Cap(8, SILENT),
            RecList(_) => Single(SILENT),
            Launch => Cap(4, Queue),
            // The ring's `writer_live` flag already keeps it to one writer
            // and one start at a time. Queue, not Coalesce: a push that
            // lands while the last writer is on its way out must start a
            // writer of its own, which a merge into that writer would lose.
            LogWrite => Single(Queue),
            HeldRelease(_) => Single(Queue),
            PlaceHelper { .. } => Single(SILENT),
            ReadBack { .. } => Single(SILENT),
        }
    }

    /// What Quit does with a live job of this kind. A helper is not waited
    /// for on its own: it ends with its parent. The design's table, kept as
    /// the record of each kind's rule; Quit itself reads the hand lists in
    /// `tray_loop/app/quitting.rs`, where a new recording-work kind adds its
    /// row.
    pub(crate) fn at_quit(&self) -> AtQuit {
        use AtQuit::*;
        use WorkerKind::*;
        const NOW: Duration = Duration::ZERO;
        match self {
            Save => Finish(Some(Duration::from_secs(30))),
            Copy(_) => Finish(Some(Duration::from_secs(5))),
            Files => Finish(Some(Duration::from_secs(5))),
            Probe => Drop,
            Grab => Cancel(NOW),
            // The dialog's child is killed and its answer ignored.
            Dialog(_) => Drop,
            // The person answers it; "Quit now" is offered meanwhile.
            ExitDialog => Finish(None),
            Read => Cancel(NOW),
            OcrPipe => Drop,
            ChildPipe(_) => Drop,
            ReadStrip(_) => Drop,
            ReadPipe(_) => Drop,
            Scroll => Cancel(NOW),
            ScrollKeys(_) => Drop,
            ScrollProbe => Cancel(NOW),
            Thumb => Drop,
            FontLookup => Drop,
            Gif => Recording,
            GifHelper(_) => Drop,
            Convert => Cancel(Duration::from_secs(2)),
            ConvertImage => Finish(Some(Duration::from_secs(5))),
            Burn => Recording,
            VideoOpen => Cancel(NOW),
            Seek => Drop,
            UpdateCheck => Cancel(NOW),
            UpdateDownload => Cancel(NOW),
            UpdateSwap => Finish(None),
            RecSession => Recording,
            Remux => Recording,
            RecProbe => Cancel(NOW),
            RecMics => Drop,
            RecHelper { .. } => Drop,
            RecList(_) => Drop,
            Launch => Drop,
            // Waited for last, after everything else.
            LogWrite => Finish(Some(Duration::from_secs(1))),
            // A cut release starts again from the beginning at the next start.
            HeldRelease(_) => Cancel(NOW),
            PlaceHelper { .. } => Drop,
            ReadBack { .. } => Drop,
        }
    }

    /// The thread's name, 15 bytes or fewer.
    pub(crate) fn name(&self) -> &'static str {
        use WorkerKind::*;
        match self {
            Save => "work-save",
            Copy(_) => "work-copy",
            Files => "work-files",
            Probe => "work-probe",
            Grab => "work-grab",
            Dialog(_) => "work-dialog",
            ExitDialog => "work-exitdialog",
            Read => "work-read",
            OcrPipe => "work-ocrpipe",
            ChildPipe(_) => "work-childpipe",
            ReadStrip(_) => "work-readstrip",
            ReadPipe(_) => "work-readpipe",
            Scroll => "work-scroll",
            ScrollKeys(_) => "work-scrollkeys",
            ScrollProbe => "work-scrprobe",
            Thumb => "work-thumb",
            FontLookup => "work-fontlookup",
            Gif => "work-gif",
            GifHelper(_) => "work-gifstderr",
            Convert => "work-convert",
            ConvertImage => "work-convimage",
            Burn => "work-burn",
            VideoOpen => "work-videoopen",
            Seek => "work-seek",
            UpdateCheck => "work-updcheck",
            UpdateDownload => "work-download",
            UpdateSwap => "work-updswap",
            RecSession => "rec-session",
            Remux => "rec-remux",
            RecProbe => "rec-probe",
            RecMics => "rec-mics",
            RecHelper { role, .. } => role.name(),
            RecList(_) => "rec-list",
            Launch => "work-launch",
            LogWrite => "work-log",
            HeldRelease(_) => "work-heldrel",
            PlaceHelper { .. } => "work-place",
            ReadBack { .. } => "work-readback",
        }
    }

    /// The key the limit counts by: the kind itself, except that every
    /// clipboard job shares one, and a session's helpers count together
    /// whatever their role.
    fn key(&self) -> WorkerKind {
        match *self {
            WorkerKind::Copy(_) => WorkerKind::Copy(CopyOp::Write),
            WorkerKind::RecHelper { session, .. } => WorkerKind::RecHelper { session, role: HelperRole::Progress },
            other => other,
        }
    }
}

impl From<WorkKind> for WorkerKind {
    fn from(kind: WorkKind) -> Self {
        match kind {
            WorkKind::RecHelper { session, role } => WorkerKind::RecHelper { session, role },
            WorkKind::RecList(job) => WorkerKind::RecList(job),
            WorkKind::ReadStrip(job) => WorkerKind::ReadStrip(job),
            WorkKind::ReadPipe(job) => WorkerKind::ReadPipe(job),
            WorkKind::ScrollKeys(job) => WorkerKind::ScrollKeys(job),
            WorkKind::GifHelper(job) => WorkerKind::GifHelper(job),
            WorkKind::ChildPipe(job) => WorkerKind::ChildPipe(job),
            WorkKind::OcrPipe => WorkerKind::OcrPipe,
            WorkKind::PlaceHelper { job } => WorkerKind::PlaceHelper { job },
            WorkKind::ReadBack { job } => WorkerKind::ReadBack { job },
        }
    }
}

/// What a started job's failure answer becomes when its body panics, so the
/// loop meets the panic on the job's one failure path.
type OnPanic = Box<dyn FnOnce() + Send>;

/// The words a job's failure answer carries when its body panicked.
pub(crate) const PANIC_WORDS: &str = "Snapflare hit a bug in this job; try again";

/// What one job runs: a loop job's body (with the answer a panic in it
/// gives), or a helper's body and the wake it asked for at its end. A job
/// dropped unrun drops its panic answer unsent.
enum Work {
    Loop(JobBody, Option<OnPanic>),
    Helper { body: Body, on_end: Body },
}

struct Job {
    id: JobId,
    kind: WorkerKind,
    work: Work,
    /// Turns true once the body has returned or unwound.
    ended: Arc<AtomicBool>,
}

/// A thread of a key, and the job it runs now.
struct Slot {
    thread: u64,
    job: JobId,
    /// The job's own kind (a key can hold several, like the clipboard's).
    kind: WorkerKind,
}

#[derive(Default)]
struct KeyState {
    running: Vec<Slot>,
    waiting: VecDeque<Job>,
}

#[derive(Default)]
struct PoolState {
    keys: HashMap<WorkerKind, KeyState>,
    /// Threads counted now, of every kind.
    live: usize,
    /// Tests: every start is refused, as when the OS cannot start a thread.
    #[cfg(test)]
    refuse_all: bool,
}

/// The threads one loop started: their counts, their queues and the waker
/// their ends wake. Every thread it starts carries it, so a helper started
/// from a worker joins the same pool.
#[derive(Clone)]
struct Pool(Arc<PoolInner>);

struct PoolInner {
    waker: Waker,
    state: ShortLock<PoolState>,
}

thread_local! {
    /// The pool this thread starts jobs in: set on the loop's thread by
    /// `install_pool`, and on every thread a pool starts.
    static POOL: RefCell<Option<Pool>> = const { RefCell::new(None) };
}

static NEXT_JOB: AtomicU64 = AtomicU64::new(1);
static NEXT_THREAD: AtomicU64 = AtomicU64::new(1);

/// Makes this thread's pool, whose workers wake the loop through `waker`.
pub(crate) fn install_pool(waker: &Waker) {
    let pool = Pool::new(waker);
    POOL.with(|p| *p.borrow_mut() = Some(pool));
}

fn current_pool() -> Option<Pool> { POOL.with(|p| p.borrow().clone()) }

/// Tests: makes every start in this thread's pool fail from now on.
#[cfg(test)]
pub(crate) fn refuse_every_start() {
    if let Some(pool) = current_pool() { pool.0.state.hold(|s| s.refuse_all = true); }
}

/// Starts the log writer whenever the log ring asks for one, from whatever
/// thread pushed the line, in a pool of its own so it can start before the
/// loop's pool exists and after it is gone.
pub fn install_log_hook(entry: Entry<LogReq>, waker: &Waker) {
    let pool = Pool::new(waker);
    log::set_writer_hook(Box::new(move || {
        pool.submit(WorkerKind::LogWrite, Work::Loop(entry.body(LogReq), None), Arc::new(AtomicBool::new(false))).is_ok()
    }));
}

/// Threads counted now, of every kind (tests and the soak read this).
#[allow(dead_code)] // Read by the soak and Quit as those land.
pub(crate) fn live_workers() -> usize { current_pool().map_or(0, |p| p.0.state.hold(|s| s.live)) }

/// Whether a job running or waiting in this thread's pool draws through or
/// fills the process caches (`WorkerKind::holds_background`), which keeps
/// the app out of Background.
pub(crate) fn holds_background_now() -> bool {
    current_pool().is_some_and(|p| p.0.state.hold(|s| {
        s.keys.values().any(|k| k.running.iter().any(|r| r.kind.holds_background())
            || k.waiting.iter().any(|j| j.kind.holds_background()))
    }))
}

/// The message a panic carried, for the log.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> &str {
    let text: Option<&str> = payload.downcast_ref::<&str>().copied();
    text.or_else(|| payload.downcast_ref::<String>().map(String::as_str)).unwrap_or("no message")
}

/// Runs one part of a job, logging a panic instead of passing it on. False
/// when it panicked.
fn caught(name: &str, f: impl FnOnce()) -> bool {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(()) => true,
        Err(payload) => {
            log!("snapflare: a {name} job panicked: {}", panic_text(&*payload));
            false
        }
    }
}

impl Pool {
    fn new(waker: &Waker) -> Pool {
        Pool(Arc::new(PoolInner { waker: waker.clone(), state: ShortLock::new(PoolState::default()) }))
    }

    /// Starts the job, or queues, refuses or merges it by its kind's limit.
    fn submit(&self, kind: WorkerKind, work: Work, ended: Arc<AtomicBool>) -> Result<JobId, SpawnError> {
        let key = kind.key();
        let (cap, overflow) = kind.limit().parts();
        let job = Job { id: JobId(NEXT_JOB.fetch_add(1, Ordering::Relaxed)), kind, work, ended };
        let id = job.id;
        // What the lock decided, carried out after it is let go: a start, or
        // the jobs a newer one replaced, dropped outside it.
        enum Next { Launch(u64, Job), Replaced(VecDeque<Job>), Answer(Result<JobId, SpawnError>, Option<Job>) }
        let next = self.0.state.hold(|state| {
            #[cfg(test)]
            if state.refuse_all {
                return Next::Answer(Err(SpawnError::Os("refused by the test".into())), Some(job));
            }
            let keyed = state.keys.entry(key).or_default();
            if keyed.running.len() < cap {
                let thread = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
                keyed.running.push(Slot { thread, job: id, kind });
                state.live += 1;
                return Next::Launch(thread, job);
            }
            match overflow {
                Overflow::Queue => {
                    keyed.waiting.push_back(job);
                    Next::Answer(Ok(id), None)
                }
                Overflow::Latest => {
                    let waiting = std::mem::take(&mut keyed.waiting);
                    // A release replaces only a release waiting: a copy waiting
                    // is the person's picture, and it goes first.
                    let (replaced, kept): (VecDeque<Job>, VecDeque<Job>) = match kind {
                        WorkerKind::Copy(CopyOp::Release) => waiting.into_iter().partition(|j| j.kind == kind),
                        _ => (waiting, VecDeque::new()),
                    };
                    keyed.waiting = kept;
                    keyed.waiting.push_back(job);
                    Next::Replaced(replaced)
                }
                Overflow::Refuse(_) => Next::Answer(Err(SpawnError::Refused), Some(job)),
                Overflow::Coalesce => {
                    let merged_into = keyed.waiting.back().map(|j| j.id).or(keyed.running.first().map(|s| s.job));
                    Next::Answer(Ok(merged_into.unwrap_or(id)), Some(job))
                }
            }
        });
        match next {
            Next::Launch(thread, job) => {
                self.launch(kind, thread, job)?;
                Ok(id)
            }
            Next::Replaced(replaced) => {
                drop(replaced);
                Ok(id)
            }
            Next::Answer(answer, unrun) => {
                drop(unrun);
                answer
            }
        }
    }

    /// Starts the thread for a slot already counted; on failure the slot is
    /// given back and the job dropped here.
    fn launch(&self, kind: WorkerKind, thread: u64, job: Job) -> Result<(), SpawnError> {
        let pool = self.clone();
        let name = kind.name();
        let key = kind.key();
        let body = Body::new(move |t| pool.drain(t, name, key, thread, job));
        start_named(name, body).map_err(|e| {
            self.free_slot(key, thread);
            SpawnError::Os(e.to_string())
        })
    }

    /// The thread's whole life: its first job, then the key's waiting jobs
    /// until none is left or the thread was detached.
    fn drain(&self, t: &WorkerToken, name: &'static str, key: WorkerKind, thread: u64, first: Job) {
        POOL.with(|p| *p.borrow_mut() = Some(self.clone()));
        let mut job = first;
        loop {
            run_job(t, name, job);
            match self.next_job(key, thread) {
                Some(next) => job = next,
                None => break,
            }
        }
        self.0.waker.wake();
    }

    /// The next waiting job for this thread, or `None` after its slot is
    /// given back (or was already, by a detach). Decided under the lock, so
    /// a job queued meanwhile either is taken here or starts a new thread.
    fn next_job(&self, key: WorkerKind, thread: u64) -> Option<Job> {
        self.0.state.hold(|state| {
            let keyed = state.keys.get_mut(&key)?;
            let at = keyed.running.iter().position(|s| s.thread == thread)?;
            if let Some(next) = keyed.waiting.pop_front() {
                keyed.running[at].job = next.id;
                keyed.running[at].kind = next.kind;
                return Some(next);
            }
            keyed.running.swap_remove(at);
            if keyed.running.is_empty() {
                state.keys.remove(&key);
            }
            state.live -= 1;
            None
        })
    }

    fn free_slot(&self, key: WorkerKind, thread: u64) {
        self.0.state.hold(|state| {
            let Some(keyed) = state.keys.get_mut(&key) else { return };
            let Some(at) = keyed.running.iter().position(|s| s.thread == thread) else { return };
            keyed.running.swap_remove(at);
            if keyed.running.is_empty() && keyed.waiting.is_empty() {
                state.keys.remove(&key);
            }
            state.live -= 1;
        })
    }

    /// Takes a waiting job out of its queue. False when it is not waiting.
    fn cancel(&self, key: WorkerKind, id: JobId) -> bool {
        let removed = self.0.state.hold(|state| {
            let keyed = state.keys.get_mut(&key)?;
            let at = keyed.waiting.iter().position(|j| j.id == id)?;
            keyed.waiting.remove(at)
        });
        removed.is_some()
    }

    /// Stops counting a helper: a waiting one leaves its queue, a running
    /// one gives its slot back now (its thread ends on its own, uncounted),
    /// and the freed slot starts the next waiting job.
    fn detach(&self, kind: WorkerKind, id: JobId) {
        if self.cancel(kind.key(), id) {
            return;
        }
        let key = kind.key();
        let (cap, _) = kind.limit().parts();
        let thread = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
        let next = self.0.state.hold(|state| {
            let keyed = state.keys.get_mut(&key)?;
            let at = keyed.running.iter().position(|s| s.job == id)?;
            keyed.running.swap_remove(at);
            let next = if keyed.running.len() < cap { keyed.waiting.pop_front() } else { None };
            match &next {
                Some(job) => keyed.running.push(Slot { thread, job: job.id, kind: job.kind }),
                None => state.live -= 1,
            }
            if state.keys.get(&key).is_some_and(|k| k.running.is_empty() && k.waiting.is_empty()) {
                state.keys.remove(&key);
            }
            next
        });
        if let Some(job) = next {
            if let Err(e) = self.launch(kind, thread, job) {
                log!("snapflare: a waiting {} job could not start: {e:?}", kind.name());
            }
        }
    }
}

fn run_job(t: &WorkerToken, name: &str, job: Job) {
    let Job { work, ended, .. } = job;
    match work {
        Work::Loop(body, on_panic) => {
            if !caught(name, || body.run(t)) {
                if let Some(answer) = on_panic { caught(name, answer); }
            }
        }
        Work::Helper { body, on_end } => {
            caught(name, || body.run(t));
            ended.store(true, Ordering::Release);
            caught(name, || on_end.run(t));
        }
    }
    ended.store(true, Ordering::Release);
}

/// A started or queued loop job. Dropping it leaves the job running;
/// `cancel` takes a waiting one out of its queue.
#[must_use = "drop detaches; call cancel() to stop the job"]
#[allow(dead_code)] // Held by the loop once its jobs move onto workers.
pub(crate) struct WorkerGuard {
    id: JobId,
    key: WorkerKind,
    pool: Pool,
    /// The flag in the job's request, for a kind that can stop part way.
    flag: Option<CancelFlag>,
}

#[allow(dead_code)] // Called by the loop once its jobs move onto workers.
impl WorkerGuard {
    pub(crate) fn id(&self) -> JobId { self.id }

    /// Keeps a clone of the cancel flag the job's request holds, so `cancel`
    /// can stop the job once it runs.
    pub(crate) fn cancels(mut self, flag: &CancelFlag) -> WorkerGuard {
        self.flag = Some(flag.clone());
        self
    }

    /// Takes the job out of its queue if it is still waiting (true when it
    /// was), and sets its cancel flag, which a running job reads between its
    /// steps.
    pub(crate) fn cancel(self) -> bool {
        if let Some(flag) = &self.flag { flag.cancel(); }
        self.pool.cancel(self.key, self.id)
    }
}

/// Starts one of the loop's jobs on a worker thread, by its kind's limit.
/// The thread's count falls and the loop wakes when it ends; a panic in the
/// body is caught and logged, and the job's own answer is the caller's.
#[allow(dead_code)] // Called by the loop once its jobs move onto workers.
pub(crate) fn spawn_worker(kind: WorkerKind, body: JobBody) -> Result<WorkerGuard, SpawnError> {
    spawn_answering(kind, body, None)
}

fn spawn_answering(kind: WorkerKind, body: JobBody, on_panic: Option<OnPanic>) -> Result<WorkerGuard, SpawnError> {
    let pool = current_pool();
    debug_assert!(pool.is_some(), "spawn_worker runs on a thread with a pool");
    let Some(pool) = pool else { return Err(SpawnError::Os("no worker pool on this thread".into())) };
    let id = pool.submit(kind, Work::Loop(body, on_panic), Arc::new(AtomicBool::new(false)))?;
    Ok(WorkerGuard { id, key: kind.key(), pool, flag: None })
}

/// The panic answer a job carries: `failed` with [`PANIC_WORDS`].
fn panic_answer(failed: impl FnOnce(String) + Send + 'static) -> Option<OnPanic> {
    Some(Box::new(move || failed(PANIC_WORDS.to_owned())))
}

/// Starts `req` on `entry` as a job of `kind`. A start that fails (the kind
/// refused it, or the OS could not start a thread) goes to `failed`, which
/// answers through the job's own channel, so the loop meets a failed start
/// on the job's one failure path; so does a body that panics. A job dropped
/// unrun (a newer one replaced it while it waited) answers nothing.
#[allow(dead_code)] // Called by the loop as its jobs move onto workers.
pub(crate) fn start_job<R: Send + 'static>(kind: WorkerKind, entry: Entry<R>, req: R,
                                           failed: impl FnOnce(String) + Clone + Send + 'static)
    -> Option<WorkerGuard> {
    answer_failed_start(kind, spawn_answering(kind, entry.body(req), panic_answer(failed.clone())), failed)
}

/// The loop's pool, held to start the loop's jobs from another thread (a
/// notice a worker sends).
#[derive(Clone)]
pub(crate) struct LoopPool(Pool);

/// This thread's pool, to hand to other threads.
pub(crate) fn loop_pool() -> Option<LoopPool> { current_pool().map(LoopPool) }

impl LoopPool {
    /// [`start_job`], in this pool, from any thread.
    pub(crate) fn start_job<R: Send + 'static>(&self, kind: WorkerKind, entry: Entry<R>, req: R,
                                                failed: impl FnOnce(String) + Clone + Send + 'static)
        -> Option<WorkerGuard> {
        let pool = self.0.clone();
        let work = Work::Loop(entry.body(req), panic_answer(failed.clone()));
        let started = pool.submit(kind, work, Arc::new(AtomicBool::new(false)))
            .map(|id| WorkerGuard { id, key: kind.key(), pool, flag: None });
        answer_failed_start(kind, started, failed)
    }
}

fn answer_failed_start(kind: WorkerKind, started: Result<WorkerGuard, SpawnError>, failed: impl FnOnce(String))
    -> Option<WorkerGuard> {
    match started {
        Ok(guard) => Some(guard),
        Err(e) => {
            let why = match (e, kind.limit().parts().1) {
                // The kind's own words for one more, where it has them.
                (SpawnError::Refused, Overflow::Refuse(Notice::Toast(words))) => words.to_owned(),
                (SpawnError::Refused, _) => format!("a {} job is already running", kind.name()),
                (SpawnError::Os(why), _) => why,
            };
            log!("snapflare: a {} job could not start: {why}", kind.name());
            failed(why);
            None
        }
    }
}

/// The app's `Spawn`: a worker body starts its helpers through this, in the
/// pool that started the worker.
pub struct AppSpawn;

/// The one `AppSpawn`, for the worker entries.
pub const APP_SPAWN: AppSpawn = AppSpawn;

impl Spawn for AppSpawn {
    fn spawn(&self, _t: &WorkerToken, kind: WorkKind, body: Body, on_end: Body) -> Result<JobHandle, SpawnError> {
        let pool = current_pool();
        debug_assert!(pool.is_some(), "a helper starts from a pool's worker");
        let Some(pool) = pool else { return Err(SpawnError::Os("no worker pool on this thread".into())) };
        let kind = WorkerKind::from(kind);
        let ended = Arc::new(AtomicBool::new(false));
        let id = pool.submit(kind, Work::Helper { body, on_end }, ended.clone())?;
        Ok(JobHandle::new(id, ended, Box::new(move || pool.detach(kind, id))))
    }
}

/// One of the long-lived threads, which start once and run for the session.
pub struct ThreadEntry {
    name: &'static str,
}

impl ThreadEntry {
    pub const SIGNALS: ThreadEntry = ThreadEntry { name: "signals" };
    pub const RECENT: ThreadEntry = ThreadEntry { name: "recent" };
    /// The resource probe's reader and writer, only while the probe is on.
    pub const PROBE_WRITE: ThreadEntry = ThreadEntry { name: "probe-write" };

    pub fn name(&self) -> &'static str { self.name }
}

/// A long-lived thread died of a panic. The loop decides what follows.
pub(crate) struct ListedDied(pub(crate) &'static str);

/// Where `ListedDied` goes: made at the first listed start or by the loop,
/// whichever comes first, and read by the loop.
type Deaths = (WakingSender<ListedDied>, ShortLock<Option<WakingReceiver<ListedDied>>>);
static LISTED_DEATHS: OnceLock<Deaths> = OnceLock::new();

fn deaths(waker: &Waker) -> &'static Deaths {
    LISTED_DEATHS.get_or_init(|| {
        let (tx, rx) = waking_channel(waker);
        (tx, ShortLock::new(Some(rx)))
    })
}

/// The loop's end of the listed threads' deaths; `None` once taken.
pub(crate) fn listed_deaths(waker: &Waker) -> Option<WakingReceiver<ListedDied>> {
    deaths(waker).1.hold(Option::take)
}

/// Starts a long-lived thread. A panic in its body is caught and reported to
/// the loop as `ListedDied`.
pub fn start_listed(entry: &ThreadEntry, body: Body, waker: &Waker) -> std::io::Result<()> {
    let died = deaths(waker).0.clone();
    let name = entry.name;
    let pool = current_pool();
    start_named(name, Body::new(move |t| {
        if let Some(pool) = pool {
            POOL.with(|p| *p.borrow_mut() = Some(pool));
        }
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| body.run(t))) {
            log!("snapflare: the {name} thread panicked: {}", panic_text(&*payload));
            let _ = died.send(ListedDied(name));
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::Entry;
    use std::sync::mpsc;
    use std::time::Instant;

    const WAIT: Duration = Duration::from_secs(10);

    /// Installs this test thread's pool; each wake of it arrives on the
    /// returned channel.
    fn pool() -> mpsc::Receiver<()> {
        let waker = Waker::new();
        let (tx, rx) = mpsc::channel();
        waker.set_proxy(Box::new(move || tx.send(()).is_ok()));
        install_pool(&waker);
        rx
    }

    fn wait_idle() {
        let end = Instant::now() + WAIT;
        while live_workers() > 0 {
            assert!(Instant::now() < end, "workers still live");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A test job: waits for its gate if it has one, panics if asked, then
    /// reports its tag and thread.
    struct Req {
        tag: &'static str,
        gate: Option<mpsc::Receiver<()>>,
        panics: bool,
        ran: mpsc::Sender<(&'static str, Option<String>)>,
    }

    fn job(_t: &WorkerToken, r: Req) {
        if let Some(gate) = r.gate { let _ = gate.recv_timeout(WAIT); }
        if r.panics { panic!("a test job panics"); }
        let _ = r.ran.send((r.tag, std::thread::current().name().map(str::to_owned)));
    }

    const JOB: fn(&WorkerToken, Req) = job;

    fn body(tag: &'static str, gate: Option<mpsc::Receiver<()>>, ran: &mpsc::Sender<(&'static str, Option<String>)>)
        -> JobBody {
        Entry::new(JOB).body(Req { tag, gate, panics: false, ran: ran.clone() })
    }

    /// Starts a job of `kind` held at a gate; the gate's sender lets it go.
    fn held(kind: WorkerKind, ran: &mpsc::Sender<(&'static str, Option<String>)>) -> (WorkerGuard, mpsc::Sender<()>) {
        let (open, gate) = mpsc::channel();
        let guard = spawn_worker(kind, body("first", Some(gate), ran)).unwrap();
        (guard, open)
    }

    fn tags(ran: &mpsc::Receiver<(&'static str, Option<String>)>) -> Vec<&'static str> {
        wait_idle();
        ran.try_iter().map(|(tag, _)| tag).collect()
    }

    /// A save running or a copy waiting holds Background off; a folder
    /// probe or a clipboard release never does.
    #[test]
    fn only_the_kinds_that_fill_the_caches_hold_background() {
        let _wakes = pool();
        let (tx, _ran) = mpsc::channel();
        let (_probe, open_probe) = held(WorkerKind::Probe, &tx);
        let (_release, open_release) = held(WorkerKind::Copy(CopyOp::Release), &tx);
        assert!(!holds_background_now());
        let _copy = spawn_worker(WorkerKind::Copy(CopyOp::Write), body("copy", None, &tx)).unwrap();
        assert!(holds_background_now(), "a copy waiting behind the release");
        open_probe.send(()).unwrap();
        open_release.send(()).unwrap();
        wait_idle();
        assert!(!holds_background_now());
        let (_save, open_save) = held(WorkerKind::Save, &tx);
        assert!(holds_background_now(), "a save running");
        open_save.send(()).unwrap();
        wait_idle();
        assert!(!holds_background_now());
    }

    #[test]
    fn queue_runs_every_job_in_order_on_one_thread() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (_first, open) = held(WorkerKind::Files, &tx);
        let _second = spawn_worker(WorkerKind::Files, body("second", None, &tx)).unwrap();
        let _third = spawn_worker(WorkerKind::Files, body("third", None, &tx)).unwrap();
        assert_eq!(live_workers(), 1);
        open.send(()).unwrap();
        wait_idle();
        let seen: Vec<_> = ran.try_iter().collect();
        assert_eq!(seen.iter().map(|(t, _)| *t).collect::<Vec<_>>(), ["first", "second", "third"]);
        assert!(seen.iter().all(|(_, name)| name.as_deref() == Some("work-files")));
    }

    #[test]
    fn refuse_answers_refused_while_one_runs() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (_first, open) = held(WorkerKind::Grab, &tx);
        assert_eq!(spawn_worker(WorkerKind::Grab, body("second", None, &tx)).err(), Some(SpawnError::Refused));
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first"]);
    }

    #[test]
    fn latest_replaces_the_waiting_job() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (_first, open) = held(WorkerKind::Read, &tx);
        let _older = spawn_worker(WorkerKind::Read, body("older", None, &tx)).unwrap();
        let _newer = spawn_worker(WorkerKind::Read, body("newer", None, &tx)).unwrap();
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first", "newer"]);
    }

    #[test]
    fn a_release_waits_behind_a_copy_and_never_replaces_it() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (_first, open) = held(WorkerKind::Copy(CopyOp::Write), &tx);
        let _copy = spawn_worker(WorkerKind::Copy(CopyOp::Write), body("copy", None, &tx)).unwrap();
        let _older = spawn_worker(WorkerKind::Copy(CopyOp::Release), body("older release", None, &tx)).unwrap();
        let _release = spawn_worker(WorkerKind::Copy(CopyOp::Release), body("release", None, &tx)).unwrap();
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first", "copy", "release"], "one release, after the copy");
    }

    #[test]
    fn a_copy_replaces_a_waiting_release_and_a_waiting_copy() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (_first, open) = held(WorkerKind::Copy(CopyOp::Write), &tx);
        let _older = spawn_worker(WorkerKind::Copy(CopyOp::Write), body("older copy", None, &tx)).unwrap();
        let _release = spawn_worker(WorkerKind::Copy(CopyOp::Release), body("release", None, &tx)).unwrap();
        let _copy = spawn_worker(WorkerKind::Copy(CopyOp::Write), body("copy", None, &tx)).unwrap();
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first", "copy"]);
    }

    #[test]
    fn coalesce_merges_into_the_running_job() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (first, open) = held(WorkerKind::Probe, &tx);
        let merged = spawn_worker(WorkerKind::Probe, body("second", None, &tx)).unwrap();
        assert_eq!(merged.id(), first.id());
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first"]);
    }

    #[test]
    fn a_panicking_body_lowers_the_count_and_wakes() {
        let wakes = pool();
        let (tx, ran) = mpsc::channel();
        let req = Req { tag: "panics", gate: None, panics: true, ran: tx.clone() };
        let _guard = spawn_worker(WorkerKind::Grab, Entry::new(JOB).body(req)).unwrap();
        wakes.recv_timeout(WAIT).expect("the thread's end wakes the loop");
        assert_eq!(live_workers(), 0);
        assert!(ran.try_recv().is_err());
    }

    #[test]
    fn a_queued_kind_goes_on_after_a_panic() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (open, gate) = mpsc::channel();
        let req = Req { tag: "panics", gate: Some(gate), panics: true, ran: tx.clone() };
        let _first = spawn_worker(WorkerKind::Save, Entry::new(JOB).body(req)).unwrap();
        let _next = spawn_worker(WorkerKind::Save, body("next", None, &tx)).unwrap();
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["next"]);
    }

    #[test]
    fn dropping_the_guard_leaves_the_job_running() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (guard, open) = held(WorkerKind::Scroll, &tx);
        drop(guard);
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first"]);
    }

    #[test]
    fn cancel_takes_a_waiting_job_out_of_its_queue() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (first, open) = held(WorkerKind::Files, &tx);
        let second = spawn_worker(WorkerKind::Files, body("second", None, &tx)).unwrap();
        assert!(second.cancel());
        assert!(!first.cancel(), "a running job is not waiting");
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first"]);
    }

    /// A job that runs until its flag is set, then says whether it was.
    struct Stoppable {
        flag: CancelFlag,
        started: mpsc::Sender<()>,
        stopped: mpsc::Sender<bool>,
    }

    fn stoppable(_t: &WorkerToken, r: Stoppable) {
        let _ = r.started.send(());
        let end = Instant::now() + WAIT;
        while !r.flag.is_cancelled() && Instant::now() < end { std::thread::sleep(Duration::from_millis(5)); }
        let _ = r.stopped.send(r.flag.is_cancelled());
    }

    #[test]
    fn cancel_stops_a_running_job_through_its_flag() {
        let _wakes = pool();
        let (started, has_started) = mpsc::channel();
        let (stopped, has_stopped) = mpsc::channel();
        let flag = CancelFlag::new();
        let req = Stoppable { flag: flag.clone(), started, stopped };
        let entry = Entry::new(stoppable as fn(&WorkerToken, Stoppable));
        let guard = spawn_worker(WorkerKind::Convert, entry.body(req)).unwrap().cancels(&flag);
        has_started.recv_timeout(WAIT).unwrap();
        assert!(!guard.cancel(), "it was running, not waiting");
        assert_eq!(has_stopped.recv_timeout(WAIT), Ok(true));
        wait_idle();
    }

    #[test]
    fn a_start_that_fails_answers_through_the_jobs_failure() {
        let _wakes = pool();
        refuse_every_start();
        let (tx, ran) = mpsc::channel();
        let (failed, why) = mpsc::channel();
        let req = Req { tag: "never", gate: None, panics: false, ran: tx };
        let guard = start_job(WorkerKind::Files, Entry::new(JOB), req, move |w| { let _ = failed.send(w); });
        assert!(guard.is_none());
        assert!(why.try_recv().is_ok(), "the failure was answered");
        assert!(ran.try_recv().is_err(), "the job never ran");
    }

    #[test]
    fn a_panicking_job_answers_its_failure_and_a_queued_kind_goes_on() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (failed, why) = mpsc::channel();
        let (open, gate) = mpsc::channel();
        let answer = move |w: String| { let _ = failed.send(w); };
        let first = Req { tag: "panics", gate: Some(gate), panics: true, ran: tx.clone() };
        let _first = start_job(WorkerKind::Save, Entry::new(JOB), first, answer.clone());
        let second = Req { tag: "also panics", gate: None, panics: true, ran: tx.clone() };
        let _second = start_job(WorkerKind::Save, Entry::new(JOB), second, answer.clone());
        let third = Req { tag: "next", gate: None, panics: false, ran: tx };
        let _third = start_job(WorkerKind::Save, Entry::new(JOB), third, answer);
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["next"]);
        let answers: Vec<String> = why.try_iter().collect();
        assert_eq!(answers, [PANIC_WORDS, PANIC_WORDS], "each panicking job answered once");
    }

    #[test]
    fn a_job_replaced_while_it_waits_answers_nothing() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (failed, why) = mpsc::channel();
        let (_first, open) = held(WorkerKind::Read, &tx);
        let answer = move |w: String| { let _ = failed.send(w); };
        let older = Req { tag: "older", gate: None, panics: true, ran: tx.clone() };
        let _older = start_job(WorkerKind::Read, Entry::new(JOB), older, answer.clone());
        let newer = Req { tag: "newer", gate: None, panics: false, ran: tx };
        let _newer = start_job(WorkerKind::Read, Entry::new(JOB), newer, answer);
        open.send(()).unwrap();
        assert_eq!(tags(&ran), ["first", "newer"]);
        assert!(why.try_recv().is_err(), "the replaced job never ran, so never answered");
    }

    /// A helper started from a worker: it runs, its end runs after it, and
    /// detaching a running helper frees its place at once.
    struct Parent {
        ran: mpsc::Sender<(&'static str, Option<String>)>,
        handles: mpsc::Sender<JobHandle>,
    }

    fn parent(t: &WorkerToken, p: Parent) {
        let (open, gate) = mpsc::channel::<()>();
        let ran = p.ran.clone();
        let helper = Body::new(move |_| {
            let _ = gate.recv_timeout(WAIT);
            let _ = ran.send(("helper", std::thread::current().name().map(str::to_owned)));
        });
        let ended = p.ran.clone();
        let on_end = Body::new(move |_| { let _ = ended.send(("on_end", None)); });
        let kind = WorkKind::RecHelper { session: SessionId(1), role: HelperRole::DiskFree };
        let handle = APP_SPAWN.spawn(t, kind, helper, on_end).unwrap();
        let _ = p.handles.send(handle);
        // The helper is let go only after the test has detached it.
        std::thread::sleep(Duration::from_millis(200));
        let _ = open.send(());
        std::thread::sleep(Duration::from_millis(200));
    }

    #[test]
    fn a_detached_helper_leaves_the_count_and_ends_on_its_own() {
        let _wakes = pool();
        let (tx, ran) = mpsc::channel();
        let (handles, handle) = mpsc::channel();
        let _guard = spawn_worker(WorkerKind::RecSession, Entry::new(parent as fn(&WorkerToken, Parent))
            .body(Parent { ran: tx, handles })).unwrap();
        let handle = handle.recv_timeout(WAIT).unwrap();
        assert_eq!(live_workers(), 2);
        assert!(!handle.is_ended());
        handle.detach();
        assert_eq!(live_workers(), 1);
        let seen: Vec<_> = (0..2).map(|_| ran.recv_timeout(WAIT).unwrap()).collect();
        assert_eq!(seen[0], ("helper", Some("rec-diskfree".to_owned())));
        assert_eq!(seen[1].0, "on_end");
        wait_idle();
    }

    #[test]
    fn a_listed_thread_that_panics_reports_its_death() {
        let waker = Waker::new();
        let deaths = listed_deaths(&waker).expect("this test takes the deaths' receiver");
        start_listed(&ThreadEntry::RECENT, Body::new(|_| panic!("a listed thread panics")), &waker).unwrap();
        let end = Instant::now() + WAIT;
        loop {
            if let Ok(ListedDied(name)) = deaths.try_recv() {
                assert_eq!(name, "recent");
                break;
            }
            assert!(Instant::now() < end, "no ListedDied");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn every_thread_name_fits_15_bytes() {
        use WorkerKind::*;
        let job = JobId(1);
        let mut kinds = vec![Save, Copy(CopyOp::Write), Copy(CopyOp::Release), Files, Probe, Grab,
            Dialog(DialogOwner::Boxes), ExitDialog, Read, OcrPipe, ChildPipe(job), ReadStrip(job), ReadPipe(job),
            Scroll, ScrollKeys(job), ScrollProbe, Thumb, FontLookup, Gif, GifHelper(job), Convert, ConvertImage,
            Burn, VideoOpen, Seek, UpdateCheck, UpdateDownload, UpdateSwap, RecSession, Remux, RecProbe, RecMics,
            RecList(job), Launch, LogWrite, HeldRelease(VolumeKey(0)), PlaceHelper { job }, ReadBack { job }];
        use HelperRole::*;
        for role in [Progress, Stderr, AudioMic, AudioSys, Hooks, PipeWire, CastWrite, Screencast, Lock, SckAccept,
                     DiskFree, KeyGrab] {
            kinds.push(RecHelper { session: SessionId(1), role });
        }
        for kind in kinds {
            assert!(!kind.name().is_empty() && kind.name().len() <= 15, "{kind:?}: {}", kind.name());
            let _ = (kind.class(), kind.holds_background(), kind.limit(), kind.at_quit());
        }
        for name in [ThreadEntry::SIGNALS.name(), ThreadEntry::RECENT.name(), ThreadEntry::PROBE_WRITE.name()] {
            assert!(name.len() <= 15, "{name}");
        }
    }

    /// Background trims run during a recording: no recording kind draws
    /// through or fills the process caches (RECORDING-SLICE 4.10).
    #[test]
    fn background_trims_run_during_a_recording() {
        use WorkerKind::*;
        let job = JobId(1);
        let mut kinds = vec![RecSession, Remux, RecProbe, RecMics, RecList(job), Gif, GifHelper(job), HeldRelease(VolumeKey(0)),
                             PlaceHelper { job }, ReadBack { job }, Dialog(DialogOwner::Tray)];
        use HelperRole::*;
        for role in [Progress, Stderr, AudioMic, AudioSys, Hooks, DiskFree] {
            kinds.push(RecHelper { session: SessionId(1), role });
        }
        for kind in kinds { assert!(!kind.holds_background(), "{kind:?}"); }
    }
}
