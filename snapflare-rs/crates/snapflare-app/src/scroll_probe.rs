//! SCROLL mode's helper: asks a `ScrollProbe` job which part of a window
//! scrolls (`snapflare_workers::scroll_parts`), so the capture screen can
//! light up the page instead of the whole window. One `ScrollProbe` job
//! serves the whole capture session and ends when the `Probe` is dropped.
//! One question is asked at a time; the newest one asked meanwhile waits
//! and goes next, older ones are dropped.

use std::sync::mpsc;

use snapflare_platform::jobs::{ScrollAsk, ScrollProbeJob};
use snapflare_platform::wake::{waking_channel, Entry, Waker, WakingReceiver, WakingSender};

use crate::wake::{start_job, WorkerKind};

pub type Rect = (i32, i32, i32, i32);

/// A question: window handle and virtual-screen point.
pub type Ask = ScrollAsk;

type Answer = (Ask, Option<Rect>);

pub struct Probe {
    /// The probe job; none before the loop's table is installed (tests).
    entry: Option<Entry<ScrollProbeJob>>,
    /// The session's job's questions, once it is started.
    asks: Option<mpsc::Sender<Ask>>,
    tx: WakingSender<Answer>,
    rx: WakingReceiver<Answer>,
    /// A question is on its way, and the one to ask once it answers.
    asking: bool,
    pending: Option<Ask>,
}

impl Probe {
    pub fn start() -> Probe {
        let jobs = crate::wake::loop_jobs();
        let waker = jobs.map_or_else(Waker::new, |(_, w)| w.clone());
        let (tx, rx) = waking_channel(&waker);
        Probe { entry: jobs.map(|(w, _)| w.scroll_probe), asks: None, tx, rx, asking: false, pending: None }
    }

    pub fn ask(&mut self, ask: Ask) {
        if self.asking { self.pending = Some(ask); } else { self.send(ask); }
    }

    /// The question goes to the session's job, which starts at the first
    /// (or again, when the last one ended).
    fn send(&mut self, ask: Ask) {
        let Some(entry) = self.entry else { return };
        self.asking = true;
        if self.asks.as_ref().is_some_and(|asks| asks.send(ask).is_ok()) { return; }
        let (asks, asked) = snapflare_platform::jobs::scroll_asks();
        let _ = asks.send(ask);
        self.asks = Some(asks);
        start_probe_job(entry, ScrollProbeJob { asks: asked, answer: self.tx.clone() }, ask);
    }

    /// Answers that came in since the last call; the question waiting is
    /// asked once they have.
    pub fn answers(&mut self) -> Vec<Answer> {
        let got: Vec<Answer> = self.rx.try_iter().collect();
        if !got.is_empty() {
            self.asking = false;
            if let Some(next) = self.pending.take() { self.send(next); }
        }
        got
    }
}

/// Starts a session's `ScrollProbe` job with `ask` its first question; a
/// start that fails answers on the job's own channel as a window with no
/// part that scrolls, and the next question tries a new job.
fn start_probe_job(entry: Entry<ScrollProbeJob>, job: ScrollProbeJob, ask: Ask) {
    let failed = job.answer.clone();
    let _ = start_job(WorkerKind::ScrollProbe, entry, job, move |_| { let _ = failed.send((ask, None)); });
}

/// Close enough to an earlier question that its answer stands.
pub fn near(a: (i32, i32), b: (i32, i32)) -> bool {
    (a.0 - b.0).abs() <= 24 && (a.1 - b.1).abs() <= 24
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::WorkerToken;

    fn never_runs(_t: &WorkerToken, _job: ScrollProbeJob) { panic!("a refused job never runs"); }

    #[test]
    fn a_probe_that_cannot_start_answers_no_part() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, answers) = waking_channel(&waker);
        let (_asks, asked) = snapflare_platform::jobs::scroll_asks();
        start_probe_job(Entry::new(never_runs), ScrollProbeJob { asks: asked, answer }, (7, (1, 2)));
        assert_eq!(answers.try_recv().ok(), Some(((7, (1, 2)), None)));
    }

    #[test]
    fn a_question_near_an_earlier_one_keeps_its_answer() {
        assert!(near((100, 100), (120, 80)) && !near((100, 100), (130, 100)));
    }
}
