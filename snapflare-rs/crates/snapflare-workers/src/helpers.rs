//! How a job's body starts its helper threads: through the app's `Spawn`,
//! which the `snapflare` binary installs before the loop starts, so every
//! helper is counted and named in the pool of the job that started it.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use snapflare_core::record::seam::{JobId, WorkKind};
use snapflare_platform::child_api::ExitFlag;
use snapflare_platform::wake::{Body, Spawn, WorkerToken};

static SPAWN: OnceLock<&'static dyn Spawn> = OnceLock::new();

/// Makes `spawn` the way every job body starts its helpers. Only the first
/// call counts.
pub fn install(spawn: &'static dyn Spawn) {
    let _ = SPAWN.set(spawn);
}

/// The installed `Spawn`; tests that install none get one that starts the
/// helper on its own thread, uncounted.
pub(crate) fn spawn() -> &'static dyn Spawn {
    #[cfg(test)]
    if SPAWN.get().is_none() { return &direct::Direct; }
    SPAWN.get().copied().expect("the binary installs the app's Spawn before any job runs")
}

/// A fresh id for the helpers one job body starts, which share their kind's
/// limit by it.
pub(crate) fn parent_id() -> JobId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    JobId(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// When a bounded helper is given up on: after `total`, or after `idle`
/// with no progress counted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bound {
    pub idle: Option<Duration>,
    pub total: Duration,
}

/// What a bounded helper's run came to.
#[derive(Debug)]
pub(crate) enum Bounded<T> {
    Done(T),
    /// Its bound passed, or it ended without an answer: it is left to end
    /// on its own, and its volume starts no other helper of its kind until
    /// it does.
    Abandoned,
    /// Its volume already has one left running, or the pool refused it.
    Refused,
    /// The exit flag was set while it ran; it is left as `Abandoned` is.
    Stopped,
}

/// The volumes whose placement helper or read-back was left running past
/// its bound, each with its kind: at most one per volume and kind.
static ABANDONED: Mutex<Option<HashSet<(bool, String)>>> = Mutex::new(None);

/// How often a bounded wait looks at its helper's progress.
const BOUND_LOOK: Duration = Duration::from_millis(50);

/// Runs `body` on a `PlaceHelper` or `ReadBack` helper and waits for its
/// answer within `bound`. `key` names the helper's volume (its journaled
/// `VolumeId`, else the path's root); `body` adds each byte it reads to
/// its counter, which is the progress `bound.idle` measures.
pub(crate) fn bounded<T: Send + 'static>(t: &WorkerToken, kind: WorkKind, key: String, exit: &ExitFlag, bound: Bound,
    body: impl FnOnce(&AtomicU64) -> T + Send + 'static) -> Bounded<T> {
    let slot = (matches!(kind, WorkKind::ReadBack { .. }), key);
    let abandoned = || ABANDONED.lock().unwrap_or_else(PoisonError::into_inner);
    if abandoned().as_ref().is_some_and(|set| set.contains(&slot)) { return Bounded::Refused; }
    let progress = Arc::new(AtomicU64::new(0));
    let (tx, rx) = mpsc::channel();
    let counted = progress.clone();
    let run = Body::new(move |_| { let _ = tx.send(body(&counted)); });
    let left = Arc::new(AtomicBool::new(false));
    let (left_end, slot_end) = (left.clone(), slot.clone());
    let on_end = Body::new(move |_| {
        let mut set = ABANDONED.lock().unwrap_or_else(PoisonError::into_inner);
        if left_end.load(Ordering::Acquire) {
            if let Some(set) = set.as_mut() { set.remove(&slot_end); }
        }
    });
    let Ok(handle) = spawn().spawn(t, kind, run, on_end) else { return Bounded::Refused };
    let (start, mut seen, mut moved) = (Instant::now(), 0, Instant::now());
    let outcome = loop {
        match rx.recv_timeout(BOUND_LOOK) {
            Ok(answer) => return Bounded::Done(answer),
            Err(mpsc::RecvTimeoutError::Disconnected) => break Bounded::Abandoned,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        let read = progress.load(Ordering::Relaxed);
        if read != seen { (seen, moved) = (read, now); }
        if exit.is_set() { break Bounded::Stopped; }
        let idle = bound.idle.is_some_and(|idle| now.duration_since(moved) > idle);
        if idle || now.duration_since(start) > bound.total { break Bounded::Abandoned; }
    };
    // Under the set's lock, so the helper's end either sees the mark and
    // takes its volume back out, or ended first and is never put in.
    {
        let mut set = abandoned();
        left.store(true, Ordering::Release);
        if !handle.is_ended() { set.get_or_insert_with(HashSet::new).insert(slot); }
    }
    handle.detach();
    outcome
}

#[cfg(test)]
mod direct {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use snapflare_core::record::seam::{JobHandle, JobId, SpawnError, WorkKind};
    use snapflare_platform::wake::{start_named, Body, Spawn, WorkerToken};

    /// Tests: every helper on its own named thread, with no limit.
    pub struct Direct;

    impl Spawn for Direct {
        fn spawn(&self, _t: &WorkerToken, _kind: WorkKind, body: Body, on_end: Body) -> Result<JobHandle, SpawnError> {
            let ended = Arc::new(AtomicBool::new(false));
            let done = ended.clone();
            start_named("work-test", Body::new(move |t| {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body.run(t)));
                done.store(true, Ordering::Release);
                on_end.run(t);
            })).map_err(|e| SpawnError::Os(e.to_string()))?;
            Ok(JobHandle::new(JobId(0), ended, Box::new(|| {})))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::start_named;

    #[test]
    fn an_abandoned_helper_holds_its_volume_until_it_ends() {
        let (tx, rx) = mpsc::channel();
        start_named("work-test", Body::new(move |t| {
            let exit = ExitFlag::new();
            let kind = || WorkKind::ReadBack { job: parent_id() };
            let short = Bound { idle: None, total: Duration::from_millis(100) };
            let (release, wait) = mpsc::channel::<()>();
            let slow = bounded(t, kind(), "helpers-test".into(), &exit, short, move |_| { let _ = wait.recv(); 1 });
            let refused = bounded(t, kind(), "helpers-test".into(), &exit, short, |_| 2);
            let other = bounded(t, kind(), "helpers-test-other".into(), &exit, short, |_| 3);
            let _ = release.send(());
            let end = Instant::now() + Duration::from_secs(10);
            let again = loop {
                match bounded(t, kind(), "helpers-test".into(), &exit, short, |_| 4) {
                    Bounded::Refused if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
                    other => break other,
                }
            };
            let _ = tx.send((matches!(slow, Bounded::Abandoned), matches!(refused, Bounded::Refused),
                matches!(other, Bounded::Done(3)), matches!(again, Bounded::Done(4))));
        })).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(30)).unwrap(), (true, true, true, true));
    }
}
