//! The log: `log!` pushes a line into a 64 KB ring and returns at once.
//!
//! Writing to stderr can block (a full terminal or journald pipe), so no
//! thread but the log writer ever writes. The ring holds a `writer_live`
//! flag beside its lines, set and cleared only under the ring's lock: the
//! push that finds it clear sets it and starts a writer through the hook
//! the app installs, and the writer clears it only from the read that finds
//! the ring empty, so no push can fall between the two and be left unwritten.
//! A start that fails clears the flag again, so the next push tries again.
//! When the ring is full the newest lines are dropped and counted, and the
//! next line written says how many were lost. The panic hook pushes without
//! waiting and starts no writer; `kick` starts one for its lines, and every
//! end of the process kicks and then waits a moment for `is_drained`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use crate::sync::ShortLock;

/// How many bytes of lines the ring holds before it drops new ones.
pub const CAP: usize = 64 * 1024;

/// Starts a log writer; false when it could not.
pub type WriterHook = Box<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
struct Lines {
    lines: VecDeque<String>,
    bytes: usize,
    lost: u64,
    writer_live: bool,
}

/// Lines waiting for the writer.
pub struct Ring {
    inner: ShortLock<Lines>,
    /// Lines the panic hook dropped because the ring was held.
    hook_lost: AtomicU64,
}

impl Default for Ring {
    fn default() -> Self { Self::new() }
}

impl Ring {
    pub const fn new() -> Self {
        Ring {
            inner: ShortLock::new(Lines { lines: VecDeque::new(), bytes: 0, lost: 0, writer_live: false }),
            hook_lost: AtomicU64::new(0),
        }
    }

    /// Adds a line; when no writer is live, starts one through `start`.
    pub fn push(&self, line: String, start: impl FnOnce() -> bool) {
        let start_one = self.inner.hold(|l| {
            if l.bytes + line.len() > CAP {
                l.lost += 1;
            } else {
                l.bytes += line.len();
                l.lines.push_back(line);
            }
            let start_one = !l.writer_live && !l.lines.is_empty();
            if start_one { l.writer_live = true; }
            start_one
        });
        if start_one && !start() {
            self.inner.hold(|l| l.writer_live = false);
        }
    }

    /// Adds a line from the panic hook, which may run on the thread that
    /// holds the ring: only when the lock is free, and never starting a
    /// writer ([`Ring::kick`] does that later). A busy ring drops the line and
    /// counts it.
    pub fn push_from_hook(&self, line: String) {
        let pushed = self.inner.try_hold(|l| {
            if l.bytes + line.len() > CAP {
                l.lost += 1;
            } else {
                l.bytes += line.len();
                l.lines.push_back(line);
            }
        });
        if pushed.is_none() { self.hook_lost.fetch_add(1, Ordering::Relaxed); }
    }

    /// Starts a writer through `start` when lines wait and none is live:
    /// for lines the panic hook pushed, which start none.
    pub fn kick(&self, start: impl FnOnce() -> bool) {
        let start_one = self.inner.hold(|l| {
            l.lost += self.hook_lost.swap(0, Ordering::Relaxed);
            let start_one = !l.writer_live && (!l.lines.is_empty() || l.lost > 0);
            if start_one { l.writer_live = true; }
            start_one
        });
        if start_one && !start() {
            self.inner.hold(|l| l.writer_live = false);
        }
    }

    /// Every line written: the ring empty and its writer ended.
    pub fn is_drained(&self) -> bool { self.inner.hold(|l| l.lines.is_empty() && !l.writer_live) }

    /// For the writer: every line waiting, or `None` once the ring is empty,
    /// in which case the writer is no longer live and must end.
    pub fn take(&self) -> Option<Vec<String>> {
        let (lines, lost) = self.inner.hold(|l| {
            if l.lines.is_empty() && l.lost == 0 {
                l.writer_live = false;
                return None;
            }
            l.bytes = 0;
            Some((std::mem::take(&mut l.lines), std::mem::take(&mut l.lost)))
        })?;
        let mut out = Vec::with_capacity(lines.len() + 1);
        if lost > 0 {
            out.push(format!("snapflare: {lost} log lines were lost while the log was full"));
        }
        out.extend(lines);
        Some(out)
    }
}

static RING: Ring = Ring::new();
static HOOK: OnceLock<WriterHook> = OnceLock::new();

/// Sets how a writer starts. Only the first call counts.
pub fn set_writer_hook(hook: WriterHook) { let _ = HOOK.set(hook); }

/// Adds a line to the process's log.
pub fn push(line: String) { RING.push(line, || HOOK.get().is_some_and(|start| start())) }

/// For the process's log writer: see [`Ring::take`].
pub fn take() -> Option<Vec<String>> { RING.take() }

/// The panic hook's line: see [`Ring::push_from_hook`].
pub fn push_from_hook(line: String) { RING.push_from_hook(line) }

/// Starts a writer for lines the panic hook left: see [`Ring::kick`]. Every
/// end of the process calls it before it waits for [`is_drained`].
pub fn kick() { RING.kick(|| HOOK.get().is_some_and(|start| start())) }

/// Every line logged so far has been written.
pub fn is_drained() -> bool { RING.is_drained() }

/// Logs a line, formatted like `format!`, without ever blocking on stderr.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::push(::std::format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn only_the_push_that_finds_no_writer_starts_one() {
        let ring = Ring::new();
        let starts = Cell::new(0);
        let start = || { starts.set(starts.get() + 1); true };
        ring.push("a".into(), start);
        ring.push("b".into(), start);
        assert_eq!(starts.get(), 1);
        assert_eq!(ring.take(), Some(vec!["a".to_owned(), "b".to_owned()]));
    }

    #[test]
    fn a_push_after_the_writers_empty_read_starts_a_new_writer() {
        let ring = Ring::new();
        let starts = Cell::new(0);
        let start = || { starts.set(starts.get() + 1); true };
        ring.push("first".into(), start);
        assert!(ring.take().is_some());
        // The writer reads empty and is about to end.
        assert_eq!(ring.take(), None);
        ring.push("second".into(), start);
        assert_eq!(starts.get(), 2, "the second push starts a writer of its own");
        assert_eq!(ring.take(), Some(vec!["second".to_owned()]));
    }

    #[test]
    fn a_failed_start_followed_by_a_push_writes_both_lines() {
        let ring = Ring::new();
        ring.push("one".into(), || false);
        let started = Cell::new(false);
        ring.push("two".into(), || { started.set(true); true });
        assert!(started.get(), "the failed start let the next push try again");
        assert_eq!(ring.take(), Some(vec!["one".to_owned(), "two".to_owned()]));
    }

    #[test]
    fn a_full_ring_drops_the_newest_and_says_how_many() {
        let ring = Ring::new();
        let big = "x".repeat(CAP);
        ring.push(big.clone(), || true);
        ring.push("dropped".into(), || true);
        ring.push("dropped too".into(), || true);
        let lines = ring.take().unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("2 log lines were lost"), "{}", lines[0]);
        assert_eq!(lines[1], big);
    }

    /// The hook's line starts no writer; the kick at the process's end does,
    /// and the ring reads drained only once that writer has read it empty.
    #[test]
    fn a_hook_line_is_written_by_the_kick_and_drained_after() {
        let ring = Ring::new();
        assert!(ring.is_drained());
        ring.push_from_hook("panicked".into());
        assert!(!ring.is_drained());
        let starts = Cell::new(0);
        ring.kick(|| { starts.set(starts.get() + 1); true });
        ring.kick(|| { starts.set(starts.get() + 1); true });
        assert_eq!(starts.get(), 1, "one writer");
        assert_eq!(ring.take(), Some(vec!["panicked".to_owned()]));
        assert!(!ring.is_drained(), "the writer is still live");
        assert_eq!(ring.take(), None);
        assert!(ring.is_drained());
    }

    #[test]
    fn a_hook_line_that_met_a_held_ring_is_counted() {
        let ring = Ring::new();
        ring.inner.hold(|_| ring.push_from_hook("lost".into()));
        ring.kick(|| true);
        let lines = ring.take().unwrap();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("1 log lines were lost"), "{}", lines[0]);
    }
}
