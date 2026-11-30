//! The seam between a worker body and the pool that starts its threads: the
//! helper kinds a worker body may start, who owns each helper, and the plain
//! data a start answers with.
//!
//! The trait that starts a helper (`Spawn`) is platform's, since its bodies
//! run only with a worker token; these are the values it takes and returns.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// One job, unique for the life of the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

/// One recording session, unique for the life of the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

/// What a recording session's helper thread does. Its thread is named from
/// the role, so starting one takes no name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HelperRole {
    Progress,
    Stderr,
    AudioMic,
    AudioSys,
    Hooks,
    PipeWire,
    CastWrite,
    Screencast,
    Lock,
    SckAccept,
    DiskFree,
    KeyGrab,
}

impl HelperRole {
    /// The helper's thread name, 15 bytes or fewer (Linux cuts longer ones).
    pub const fn name(self) -> &'static str {
        match self {
            HelperRole::Progress => "rec-progress",
            HelperRole::Stderr => "rec-stderr",
            HelperRole::AudioMic => "rec-audio-mic",
            HelperRole::AudioSys => "rec-audio-sys",
            HelperRole::Hooks => "rec-hooks",
            HelperRole::PipeWire => "rec-pipewire",
            HelperRole::CastWrite => "rec-cast-write",
            HelperRole::Screencast => "rec-screencast",
            HelperRole::Lock => "rec-lock",
            HelperRole::SckAccept => "rec-sck-accept",
            HelperRole::DiskFree => "rec-diskfree",
            HelperRole::KeyGrab => "rec-keygrab",
        }
    }
}

/// The helper kinds a worker body starts; the loop's own jobs start from its
/// table instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkKind {
    RecHelper { session: SessionId, role: HelperRole },
    RecList(JobId),
    ReadStrip(JobId),
    ReadPipe(JobId),
    ScrollKeys(JobId),
    GifHelper(JobId),
    ChildPipe(JobId),
    OcrPipe,
    PlaceHelper { job: JobId },
    ReadBack { job: JobId },
}

/// Why a helper did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// Its kind is at its limit and refuses more.
    Refused,
    /// The system could not start the thread.
    Os(String),
}

/// A started helper: whether it has ended, and a way to stop waiting for it.
///
/// Plain data: nothing here joins the thread. A spawner that waits for a
/// helper's end waits on its own channel with a bound, then calls `detach`.
pub struct JobHandle {
    id: JobId,
    ended: Arc<AtomicBool>,
    detach: Option<Box<dyn FnOnce() + Send>>,
}

impl JobHandle {
    /// Made by the pool that started the helper: `ended` turns true when the
    /// body returns or unwinds, and `detach` frees the helper's place in its
    /// kind's limit.
    pub fn new(id: JobId, ended: Arc<AtomicBool>, detach: Box<dyn FnOnce() + Send>) -> Self {
        JobHandle { id, ended, detach: Some(detach) }
    }

    pub fn id(&self) -> JobId { self.id }

    pub fn is_ended(&self) -> bool { self.ended.load(Ordering::Acquire) }

    /// Stops counting the helper: it leaves its kind's limit and the live
    /// count now, and is left to end on its own.
    pub fn detach(mut self) {
        if let Some(hook) = self.detach.take() {
            hook();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_names_fit_a_thread_name() {
        use HelperRole::*;
        for role in [Progress, Stderr, AudioMic, AudioSys, Hooks, PipeWire, CastWrite, Screencast, Lock, SckAccept,
                     DiskFree, KeyGrab] {
            assert!(role.name().len() <= 15, "{role:?}");
        }
    }

    #[test]
    fn detach_runs_its_hook_once() {
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        let handle = JobHandle::new(JobId(1), Arc::new(AtomicBool::new(false)),
                                    Box::new(move || seen.store(true, Ordering::SeqCst)));
        assert_eq!(handle.id(), JobId(1));
        assert!(!handle.is_ended());
        handle.detach();
        assert!(ran.load(Ordering::SeqCst));
    }
}
