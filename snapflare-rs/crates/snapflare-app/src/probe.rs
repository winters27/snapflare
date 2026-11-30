//! The loop's side of the opt-in resource probe (`SNAPFLARE_RESOURCE_LOG=1`).
//!
//! Samples are the `ProbeSample` deadline's: one at each window close or
//! capture end, then 5 s and 11 s after it, plus one a minute. A mark
//! (`snapflare --resource-mark <label>`) takes two baseline readings 6 s
//! apart and names the next close or capture end with its label. The loop
//! sends only the stamp, the label, its owners' `bytes()` and its wakes;
//! `probe-write` reads the OS and writes the line.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use snapflare_platform::probe_api::{LoopWakes, ProbeMsg, ProbeSample, SampleKind};
use winit::event::StartCause;

/// Between the minute samples.
const MINUTE: Duration = Duration::from_secs(60);
/// After a close or capture end, the two later readings.
const AFTER: [(Duration, SampleKind); 2] =
    [(Duration::from_secs(5), SampleKind::After5), (Duration::from_secs(11), SampleKind::After11)];
/// Between a mark's two baseline readings.
const BASE_GAP: Duration = Duration::from_secs(6);

pub(crate) struct Probe {
    tx: Sender<ProbeMsg>,
    /// Samples still to take: when, which, and the label they carry.
    pending: Vec<(Instant, SampleKind, Option<String>)>,
    next_minute: Instant,
    /// A mark's label for the next close or capture end.
    label_next: Option<String>,
    wakes: LoopWakes,
    /// The windows open and whether a capture was under way at the last
    /// look.
    open: usize,
    busy: bool,
}

impl Probe {
    pub(crate) fn new(tx: Sender<ProbeMsg>, now: Instant) -> Probe {
        Probe {
            tx, pending: Vec::new(), next_minute: now + MINUTE, label_next: None, wakes: LoopWakes::default(),
            open: 0, busy: false,
        }
    }

    /// A wake of the loop, by winit's cause.
    pub(crate) fn woke(&mut self, cause: StartCause) {
        match cause {
            StartCause::Init => self.wakes.init += 1,
            StartCause::ResumeTimeReached { .. } => self.wakes.timer += 1,
            StartCause::WaitCancelled { .. } | StartCause::Poll => self.wakes.events += 1,
        }
    }

    /// A wake from another thread.
    pub(crate) fn woken(&mut self) { self.wakes.woken += 1; }

    /// A mark: two baseline readings 6 s apart from `now`, and `label` for
    /// the next close or capture end.
    pub(crate) fn mark(&mut self, label: String, now: Instant) {
        self.pending.push((now, SampleKind::Base1, Some(label.clone())));
        self.pending.push((now + BASE_GAP, SampleKind::Base2, Some(label.clone())));
        self.label_next = Some(label);
    }

    /// Names the next close or capture end `label` (the soak driver's
    /// iterations).
    #[cfg(feature = "soak")]
    pub(crate) fn label_next(&mut self, label: String) { self.label_next = Some(label); }

    /// Soak build: a message for `probe-write` itself.
    #[cfg(feature = "soak")]
    pub(crate) fn send(&self, msg: ProbeMsg) { let _ = self.tx.send(msg); }

    /// What is open now: a window that closed (fewer open than at the last
    /// look) or a capture that ended stamps an event at `now`.
    pub(crate) fn observe(&mut self, open: usize, busy: bool, now: Instant) {
        let event = open < self.open || (self.busy && !busy);
        (self.open, self.busy) = (open, busy);
        if !event { return; }
        let label = self.label_next.take();
        self.pending.push((now, SampleKind::Event, label.clone()));
        for (after, kind) in AFTER { self.pending.push((now + after, kind, label.clone())); }
    }

    /// When the next sample is due.
    pub(crate) fn next_at(&self) -> Instant {
        self.pending.iter().map(|p| p.0).min().map_or(self.next_minute, |t| t.min(self.next_minute))
    }

    /// Sends every sample due by `now`, each with `owners`' bytes then.
    pub(crate) fn due(&mut self, now: Instant, owners: &dyn Fn() -> Vec<(&'static str, usize)>) {
        let mut due: Vec<(Instant, SampleKind, Option<String>)> = Vec::new();
        self.pending.retain(|p| if p.0 <= now { due.push(p.clone()); false } else { true });
        if self.next_minute <= now {
            due.push((self.next_minute, SampleKind::Minute, None));
            self.next_minute = crate::schedule::step_after(self.next_minute, MINUTE, now);
        }
        due.sort_by_key(|p| p.0);
        for (_, kind, label) in due {
            let wakes = std::mem::take(&mut self.wakes);
            let _ = self.tx.send(ProbeMsg::Sample(ProbeSample { kind, label, owners: owners(), wakes }));
        }
    }
}

/// Where the soak build's notices and run lines go: `probe-write`.
#[cfg(feature = "soak")]
static LINES: std::sync::OnceLock<Sender<ProbeMsg>> = std::sync::OnceLock::new();

/// Soak build: sends run lines to `tx` from now on.
#[cfg(feature = "soak")]
pub(crate) fn set_lines(tx: Sender<ProbeMsg>) { let _ = LINES.set(tx); }

/// Soak build: one line for the run log.
#[cfg(feature = "soak")]
pub(crate) fn line(text: String) {
    match LINES.get() {
        Some(tx) => { let _ = tx.send(ProbeMsg::Line(text)); }
        None => snapflare_core::log!("{text}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(rx: &std::sync::mpsc::Receiver<ProbeMsg>) -> Vec<(SampleKind, Option<String>)> {
        rx.try_iter().map(|m| match m {
            ProbeMsg::Sample(s) => (s.kind, s.label),
            other => panic!("{other:?}"),
        }).collect()
    }

    #[test]
    fn a_close_is_sampled_then_5_and_11_s_after_and_a_mark_names_it() {
        let (tx, rx) = std::sync::mpsc::channel();
        let t0 = Instant::now();
        let mut p = Probe::new(tx, t0);
        let none = || Vec::new();
        assert_eq!(p.next_at(), t0 + MINUTE, "at rest only the minute");
        p.mark("settings".into(), t0);
        p.due(t0, &none);
        p.due(t0 + BASE_GAP, &none);
        assert_eq!(kinds(&rx), [(SampleKind::Base1, Some("settings".into())), (SampleKind::Base2, Some("settings".into()))]);
        let t1 = t0 + Duration::from_secs(8);
        p.observe(1, false, t1);
        assert!(kinds(&rx).is_empty() && p.next_at() == t0 + MINUTE, "an opening stamps nothing");
        p.observe(0, false, t1);
        assert_eq!(p.next_at(), t1);
        p.due(t1, &none);
        p.due(t1 + Duration::from_secs(5), &none);
        p.due(t1 + Duration::from_secs(11), &none);
        assert_eq!(kinds(&rx), [(SampleKind::Event, Some("settings".into())), (SampleKind::After5, Some("settings".into())),
                                (SampleKind::After11, Some("settings".into()))]);
        // The next close has no label; a capture's end stamps too.
        p.observe(0, true, t1 + Duration::from_secs(12));
        p.observe(0, false, t1 + Duration::from_secs(13));
        p.due(t1 + Duration::from_secs(13), &none);
        assert_eq!(kinds(&rx), [(SampleKind::Event, None)]);
        p.due(t0 + MINUTE, &none);
        assert_eq!(kinds(&rx), [(SampleKind::After5, None), (SampleKind::After11, None), (SampleKind::Minute, None)]);
        assert!(p.next_at() <= t0 + MINUTE * 2);
    }
}
