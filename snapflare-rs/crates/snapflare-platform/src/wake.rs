//! Waking the event loop from other threads, and starting those threads.
//!
//! The loop sleeps until something wakes it: every channel it reads is made
//! by `waking_channel`, whose sender wakes the loop after each send, and a
//! burst of sends is one wake. `start_named` is the one place a thread
//! starts; it lends the thread's body a `WorkerToken`, which exists only on
//! such a thread, so worker code can only ever run off the loop.

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use snapflare_core::record::seam::{JobHandle, SpawnError, WorkKind};

/// The loop's wake function: true when the wake was delivered.
type WakeFn = Box<dyn FnMut() -> bool + Send>;

/// Wakes the event loop. Cheap to clone; any thread may call `wake`.
#[derive(Clone)]
pub struct Waker {
    inner: Arc<WakerInner>,
}

struct WakerInner {
    /// The loop's wake (an event-loop proxy send), set once the loop exists.
    /// The proxy is `Send` but not `Sync`, hence the lock.
    slot: OnceLock<Mutex<WakeFn>>,
    /// A wake is on its way and the loop has not started draining since.
    woken: AtomicBool,
}

impl Default for Waker {
    fn default() -> Self { Self::new() }
}

impl Waker {
    pub fn new() -> Self {
        Waker { inner: Arc::new(WakerInner { slot: OnceLock::new(), woken: AtomicBool::new(false) }) }
    }

    /// Gives the waker the loop's wake function. Only the first call counts.
    pub fn set_proxy(&self, wake: WakeFn) {
        let fresh = self.inner.slot.set(Mutex::new(wake)).is_ok();
        debug_assert!(fresh, "the waker's proxy is set once");
    }

    /// Wakes the loop, unless a wake is already on its way. Before the proxy
    /// is set this only notes the wake; the loop's first drain reads
    /// everything anyway.
    #[expect(clippy::disallowed_methods,
             reason = "NOT-BLOCKING: it takes the proxy slot's lock only for one proxy send")]
    pub fn wake(&self) {
        if self.inner.woken.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(slot) = self.inner.slot.get() else { return };
        // A send that panicked earlier poisoned the lock; the function is
        // still fine to call.
        let mut send = slot.lock().unwrap_or_else(PoisonError::into_inner);
        // A send that fails or unwinds clears the flag, so the next wake
        // tries again instead of waiting for a drain that never comes.
        let retry = ClearOnDrop(&self.inner.woken);
        if send() {
            std::mem::forget(retry);
        }
    }

    /// Called by the loop as its drain starts, before it reads anything, so
    /// a send during the drain wakes it again. True when a wake was pending.
    pub fn begin_drain(&self) -> bool { self.inner.woken.swap(false, Ordering::AcqRel) }
}

struct ClearOnDrop<'a>(&'a AtomicBool);

impl Drop for ClearOnDrop<'_> {
    fn drop(&mut self) { self.0.store(false, Ordering::Release); }
}

/// A channel sender that wakes the loop after each send.
pub struct WakingSender<T> {
    tx: mpsc::Sender<T>,
    waker: Waker,
}

impl<T> Clone for WakingSender<T> {
    fn clone(&self) -> Self { WakingSender { tx: self.tx.clone(), waker: self.waker.clone() } }
}

impl<T> WakingSender<T> {
    /// Sends, then wakes the loop. Fails only when the loop's end is gone.
    pub fn send(&self, value: T) -> Result<(), mpsc::SendError<T>> {
        self.tx.send(value)?;
        self.waker.wake();
        Ok(())
    }
}

/// The loop's end of a waking channel. It has no blocking receive: the loop
/// reads what is there and goes back to sleep.
#[expect(clippy::disallowed_types,
         reason = "NOT-BLOCKING: it holds an mpsc::Receiver and exposes only try_recv and try_iter")]
pub struct WakingReceiver<T> {
    rx: mpsc::Receiver<T>,
}

impl<T> WakingReceiver<T> {
    pub fn try_recv(&self) -> Result<T, mpsc::TryRecvError> { self.rx.try_recv() }

    pub fn try_iter(&self) -> mpsc::TryIter<'_, T> { self.rx.try_iter() }
}

/// A channel whose sends wake the loop through `waker`.
#[expect(clippy::disallowed_methods, reason = "NOT-BLOCKING: it only makes an mpsc channel")]
pub fn waking_channel<T>(waker: &Waker) -> (WakingSender<T>, WakingReceiver<T>) {
    let (tx, rx) = mpsc::channel();
    (WakingSender { tx, waker: waker.clone() }, WakingReceiver { rx })
}

/// Proof that the code holding it runs on a thread `start_named` started.
/// It is made only there, lent to the thread's body, and can never leave
/// that thread (neither `Send` nor `Sync`).
pub struct WorkerToken {
    _not_send: PhantomData<*const ()>,
}

thread_local! {
    /// True on a thread `start_named` started, from its first statement on.
    /// A forged token is caught here at run time.
    static ON_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Ends the process when a body is about to run anywhere but on a worker
/// thread: worker code on the loop's thread would freeze the app. Its line
/// goes to the crash file and the log ring first.
fn refuse_off_worker() {
    if !ON_WORKER.with(Cell::get) {
        crate::panic::write_crash_line("a body ran off a worker thread");
        std::process::abort();
    }
}

/// Work for a thread, run only with a token.
pub struct Body(Box<dyn FnOnce(&WorkerToken) + Send>);

impl Body {
    pub fn new(f: impl FnOnce(&WorkerToken) + Send + 'static) -> Self { Body(Box::new(f)) }

    pub fn run(self, t: &WorkerToken) {
        refuse_off_worker();
        (self.0)(t)
    }
}

/// A job the loop starts: an `Entry`'s function with its request, and
/// nothing else, so whatever the loop holds or drops unrun is only data.
pub struct JobBody(Box<dyn FnOnce(&WorkerToken) + Send>);

impl JobBody {
    pub fn run(self, t: &WorkerToken) {
        refuse_off_worker();
        (self.0)(t)
    }
}

/// One kind of job the loop starts: a worker function the loop can neither
/// call nor see, only pair with a request.
pub struct Entry<R> {
    f: fn(&WorkerToken, R),
}

impl<R> Clone for Entry<R> {
    fn clone(&self) -> Self { *self }
}

impl<R> Copy for Entry<R> {}

impl<R: Send + 'static> Entry<R> {
    pub fn new(f: fn(&WorkerToken, R)) -> Self { Entry { f } }

    pub fn body(self, req: R) -> JobBody {
        let f = self.f;
        JobBody(Box::new(move |t| f(t, req)))
    }
}

/// Starts a thread named `name` that runs `body` with a fresh token. The one
/// thread start in Snapflare's own code.
#[expect(clippy::disallowed_methods,
         reason = "NOT-BLOCKING: the one Builder::spawn; it starts the thread and returns without waiting for it")]
pub fn start_named(name: &'static str, body: Body) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            ON_WORKER.with(|w| w.set(true));
            let token = WorkerToken { _not_send: PhantomData };
            body.run(&token);
        })
        .map(drop)
}

/// Lends `f` this thread's token when this is a thread `start_named`
/// started, for worker code whose own signature carries none (it already
/// runs on a worker, which is all a token proves); `None` anywhere else.
pub fn on_worker<R>(f: impl FnOnce(&WorkerToken) -> R) -> Option<R> {
    if !ON_WORKER.with(Cell::get) { return None; }
    let token = WorkerToken { _not_send: PhantomData };
    Some(f(&token))
}

/// Starts a helper thread from a worker body (the token proves the caller is
/// one). The thread is named from its kind; `on_end` runs after `body`
/// returns or unwinds.
pub trait Spawn: Send + Sync {
    fn spawn(&self, t: &WorkerToken, kind: WorkKind, body: Body, on_end: Body) -> Result<JobHandle, SpawnError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    /// A waker whose sends are counted.
    fn counted() -> (Waker, Arc<AtomicUsize>) {
        let waker = Waker::new();
        let sends = Arc::new(AtomicUsize::new(0));
        let seen = sends.clone();
        waker.set_proxy(Box::new(move || { seen.fetch_add(1, Ordering::SeqCst); true }));
        (waker, sends)
    }

    #[test]
    fn a_burst_is_one_wake_and_a_send_during_the_drain_wakes_again() {
        let (waker, sends) = counted();
        let (tx, rx) = waking_channel(&waker);
        for i in 0..5 { tx.send(i).unwrap(); }
        assert_eq!(sends.load(Ordering::SeqCst), 1);
        assert!(waker.begin_drain());
        tx.send(5).unwrap();
        assert_eq!(rx.try_iter().count(), 6);
        assert_eq!(sends.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_wake_after_a_poisoned_slot_still_sends() {
        let waker = Waker::new();
        let sends = Arc::new(AtomicUsize::new(0));
        let seen = sends.clone();
        waker.set_proxy(Box::new(move || {
            if seen.fetch_add(1, Ordering::SeqCst) == 0 { panic!("the first send fails"); }
            true
        }));
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| waker.wake()));
        assert!(panicked.is_err());
        waker.wake();
        assert_eq!(sends.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failed_send_is_tried_again() {
        let waker = Waker::new();
        let sends = Arc::new(AtomicUsize::new(0));
        let seen = sends.clone();
        waker.set_proxy(Box::new(move || seen.fetch_add(1, Ordering::SeqCst) > 0));
        waker.wake();
        waker.wake();
        waker.wake();
        assert_eq!(sends.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_wake_before_the_proxy_is_set_loses_nothing() {
        let waker = Waker::new();
        waker.wake();
        let sends = Arc::new(AtomicUsize::new(0));
        let seen = sends.clone();
        waker.set_proxy(Box::new(move || { seen.fetch_add(1, Ordering::SeqCst); true }));
        assert_eq!(sends.load(Ordering::SeqCst), 0);
        assert!(waker.begin_drain(), "the first drain sees the early wake");
        waker.wake();
        assert_eq!(sends.load(Ordering::SeqCst), 1);
    }

    fn report_thread(_t: &WorkerToken, tx: mpsc::Sender<Option<String>>) {
        let _ = tx.send(std::thread::current().name().map(str::to_owned));
    }

    #[test]
    fn start_named_runs_the_body_on_a_named_worker_thread() {
        let (tx, rx) = mpsc::channel();
        let job = Entry::new(report_thread).body(tx);
        start_named("work-test", Body::new(move |t| job.run(t))).unwrap();
        let name = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(name.as_deref(), Some("work-test"));
    }

    /// The child process this test starts runs a body on its own test thread
    /// with a forged token, which must end the process before the body runs.
    #[test]
    fn a_body_run_off_a_worker_thread_aborts() {
        const CHILD: &str = "SNAPFLARE_OFF_WORKER_CHILD";
        if let Some(crash) = std::env::var_os(CHILD) {
            crate::panic::set_crash_file(std::fs::OpenOptions::new().append(true).create(true).open(crash).unwrap());
            // A zero-sized type: zeroed memory is a valid value.
            let forged: WorkerToken = unsafe { std::mem::zeroed() };
            Body::new(|_| println!("the body ran")).run(&forged);
            return;
        }
        let dir = std::env::temp_dir().join(format!("snapflare-off-worker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let crash = dir.join("crash.log");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "wake::tests::a_body_run_off_a_worker_thread_aborts", "--nocapture",
                   "--test-threads=1"])
            .env(CHILD, &crash)
            .output()
            .unwrap();
        assert!(!out.status.success());
        #[cfg(windows)]
        assert_eq!(out.status.code(), Some(0xC000_0409_u32 as i32), "{out:?}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("the body ran"), "{out:?}");
        let line = std::fs::read_to_string(&crash).unwrap();
        assert!(line.contains("a body ran off a worker thread"), "{line}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_token_is_lent_only_on_a_worker_thread() {
        assert!(on_worker(|_| ()).is_none(), "a test thread is no worker");
        let (tx, rx) = mpsc::channel();
        start_named("work-test", Body::new(move |_| { let _ = tx.send(on_worker(|_| 7)); })).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Some(7));
    }
}
