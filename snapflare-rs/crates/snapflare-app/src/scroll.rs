//! Scrolling capture from the loop's side: whether it is offered here, and
//! the `Scroll` job that follows the page (`snapflare_workers::scroll`).
//! You scroll the page at your own pace and either way; the job stitches
//! what passes through the area, and Enter, a click or the capture key
//! finishes it, Esc cancels it.
//!
//! Windows only for now; elsewhere [`supported`] is false and SCROLL isn't
//! offered.

use image::RgbaImage;
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{ScrollEnd, ScrollEvent, ScrollJob};
use snapflare_platform::wake::{waking_channel, Entry, Waker, WakingReceiver};

use crate::wake::{start_job, WorkerKind};

/// Whether Snapflare can follow a scrolling page here.
pub fn supported() -> bool { cfg!(windows) }

/// A scrolling capture on its `Scroll` job.
pub struct Session {
    rx: WakingReceiver<ScrollEvent>,
    stop: CancelFlag,
    /// The area being followed, in desktop pixels.
    pub area: (i32, i32, i32, i32),
}

impl Session {
    /// Start following the page under `area`. A job that cannot start ends
    /// at once as a failed capture.
    pub fn start(entry: Entry<ScrollJob>, waker: &Waker, area: (i32, i32, i32, i32)) -> Session {
        let (events, rx) = waking_channel(waker);
        let stop = CancelFlag::new();
        start_scroll_job(entry, ScrollJob { area, stop: stop.clone(), events });
        Session { rx, stop, area }
    }

    /// Finish now, keeping what is stitched.
    pub fn stop(&self) { self.stop.cancel(); }

    /// What the job has said since the last call.
    pub fn poll(&self) -> Vec<ScrollEvent> { self.rx.try_iter().collect() }
}

/// Starts a `Scroll` job; a start that fails answers on the job's own
/// channel as a capture that failed.
fn start_scroll_job(entry: Entry<ScrollJob>, job: ScrollJob) {
    let failed = job.events.clone();
    let _ = start_job(WorkerKind::Scroll, entry, job, move |why| {
        let _ = failed.send(ScrollEvent::Done { img: RgbaImage::new(1, 1), end: ScrollEnd::Failed(why) });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::WorkerToken;

    fn never_runs(_t: &WorkerToken, _job: ScrollJob) { panic!("a refused job never runs"); }

    #[test]
    fn a_scroll_that_cannot_start_ends_as_a_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let session = Session::start(Entry::new(never_runs), &waker, (0, 0, 100, 100));
        let events = session.poll();
        assert!(matches!(events.as_slice(), [ScrollEvent::Done { end: ScrollEnd::Failed(_), .. }]));
    }
}
