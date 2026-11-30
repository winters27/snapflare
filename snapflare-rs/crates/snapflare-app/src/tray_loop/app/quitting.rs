//! Quitting: the loop's last states. Quit never waits on the loop's thread.
//!
//! With recording work under way (a recording, its GIF, an annotation burn)
//! Quit enters `Quitting`: every window but the tray closes, nothing new
//! starts, the recording is asked to finish its file, and the loop stays live
//! until that work is done. Then, or at once with no such work, `Exiting`
//! waits a bounded moment for the work it lets finish (a screenshot being
//! saved, a picture being copied or converted, an update's step) and the loop
//! ends. "Quit now" stops the recording work and quits 3 s later at the
//! latest; in `Exiting` it skips what is left but the update's step. The
//! binary writes what is unsaved once the loop has ended.

use super::*;
use snapflare_core::log;
use snapflare_core::record::contract::SessionCmd;

use super::recording::RecState;
use crate::tray_loop::{EndRoute, Ended};
use crate::tray_menu::Finishing;

/// How long the work "Quit now" stops has to confirm before quitting goes
/// on without it.
pub(super) const QUIT_NOW_BOUND: Duration = Duration::from_secs(3);
/// A recording's own stop bound: its encoder is ended by force at it, so
/// "Quit now" is offered for a recording only after it.
pub(super) const REC_STOP_BOUND: Duration = Duration::from_secs(15);
/// In `Exiting`, "Quit now" is offered once quitting has waited this long.
const QUIT_NOW_AFTER: Duration = Duration::from_secs(1);
/// What the session's end leaves the binary to finish in: Windows may end
/// the process 3 s after it, and this keeps 500 ms of that free.
pub(super) const SESSION_END_FLUSH: Duration = Duration::from_millis(2500);
/// `Exiting`'s waits, each from its start: a screenshot to a slow network
/// folder, a picture for the clipboard, a converted picture.
const SAVE_BOUND: Duration = Duration::from_secs(30);
const COPY_BOUND: Duration = Duration::from_secs(5);
const CONVERT_IMAGE_BOUND: Duration = Duration::from_secs(5);
/// How long a stopped burn has to kill its FFmpeg and remove its copy.
const BURN_STOP_BOUND: Duration = Duration::from_secs(2);

/// Where the loop is in quitting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Closing {
    Running,
    /// Recording work finishes with the loop live; `quit_now` is when "Quit
    /// now" was pressed.
    Quitting { since: Instant, quit_now: Option<Instant> },
    /// Quitting for good: nothing starts, launches are answered `Closing`,
    /// and the loop ends once its waits are over.
    Exiting { since: Instant, quit_now: bool },
}

impl TrayApp {
    /// Quitting has begun.
    pub(super) fn closing(&self) -> bool { self.closing != Closing::Running }

    /// The recording work Quit waits for, as the quitting menu names it, the
    /// first by priority. This list and `exit_waits` are Quit's truth, not
    /// `WorkerKind::at_quit` (which also names kinds Quit must not wait on,
    /// such as settings writes and clipboard releases): a kind that joins
    /// recording work (slice V's `Remux`, `RecHelper`'s session; the `Burn`
    /// has its rows) adds its row here.
    pub(super) fn recording_work(&self) -> Option<&'static str> {
        if self.rec.is_some() {
            Some("Finishing the recording...")
        } else if self.gif_job.is_some() || self.session_making_gif() {
            Some("Finishing the GIF...")
        } else if self.remux.iter().any(|r| r.finish.is_some()) {
            Some("Finishing the recording...")
        } else if !self.burns.is_empty() {
            Some("Finishing the annotated recording...")
        } else if !self.remux.is_empty() {
            Some("Finishing an earlier recording...")
        } else {
            None
        }
    }

    /// What `Exiting` still waits for, first by priority, each with the end
    /// of its wait (`None`: no bound). After "Quit now" only the update's
    /// current step is waited for: every step leaves a Snapflare that starts.
    fn exit_waits(&self, since: Instant, quit_now: bool) -> Vec<(&'static str, Option<Instant>)> {
        let mut waits = Vec::new();
        if self.upd.swap.is_some() { waits.push(("Finishing the update...", None)); }
        // Only a burn "Quit now" stopped is still here: a bounded moment for
        // its FFmpeg to be killed and its half-made copy removed.
        if !self.burns.is_empty() { waits.push(("Stopping the annotated recording...", Some(since + BURN_STOP_BOUND))); }
        if quit_now { return waits; }
        if !self.saves.is_empty() { waits.push(("Saving the screenshot...", Some(since + SAVE_BOUND))); }
        if self.copying() { waits.push(("Copying the picture...", Some(since + COPY_BOUND))); }
        if self.convert_image_view.as_ref().is_some_and(|v| v.converting()) {
            waits.push(("Converting the picture...", Some(since + CONVERT_IMAGE_BOUND)));
        }
        waits
    }

    /// The tray's Quit, and every other way the app quits through Quit's
    /// gate (the signals thread's death, closing the last window without a
    /// tray). While quitting it is "Quit now" once that is offered.
    pub(super) fn quit(&mut self) { self.quit_at(Instant::now()) }

    pub(super) fn quit_at(&mut self, now: Instant) {
        match self.closing {
            Closing::Running => {
                // (a recording's countdown is the recording's: Quit tells it)
                self.cancel_capture_countdown();
                self.end_listening();
                match self.recording_work() {
                    Some(label) => self.begin_quitting(label, now),
                    None => self.begin_exiting(now, false),
                }
            }
            _ if self.quit_now_offered(now) => self.quit_now(now),
            _ => log!("snapflare: Quit again while quitting; nothing to do yet"),
        }
    }

    /// `Quitting`: the windows close and the recording is asked to finish its
    /// file (a GIF recording's MP4 is kept as it is: there is no time to make
    /// the GIF now).
    fn begin_quitting(&mut self, label: &'static str, now: Instant) {
        log!("snapflare: quitting once this finishes: {label}");
        self.closing = Closing::Quitting { since: now, quit_now: None };
        self.close_windows();
        if let Some(s) = self.rec.as_mut() {
            s.send(SessionCmd::Quit);
            s.state = RecState::Stopping;
        }
        if let Some(t) = &self.tray { let _ = t.set_tooltip(&format!("Snapflare is quitting. {label}")); }
    }

    /// "Quit now": the recording work is stopped (the recording told, a GIF
    /// ended through its flag, which keeps its MP4, a burn ended through its
    /// flag, which removes its half-made copy) and quitting goes on
    /// once each has answered or 3 s have passed; in `Exiting` only the
    /// update's step is still waited for. Launches are answered `Closing`
    /// from here on, and the quit is never cancelled.
    fn quit_now(&mut self, now: Instant) {
        log!("snapflare: Quit now");
        self.end_route = EndRoute::QuitNow;
        #[cfg(windows)]
        if let Some(s) = &self.signals { s.send(SignalsCmd::Closing); }
        match self.closing {
            Closing::Quitting { since, .. } => {
                self.closing = Closing::Quitting { since, quit_now: Some(now) };
                if let Some(s) = self.rec.as_mut() { s.send(SessionCmd::QuitNow); }
                if let Some(g) = &self.gif_job { g.stop.cancel(); }
                self.cancel_burns();
            }
            Closing::Exiting { since, .. } => self.closing = Closing::Exiting { since, quit_now: true },
            Closing::Running => {}
        }
        self.step_closing(now);
    }

    /// `Exiting`: launches are answered `Closing`, every window closes, a
    /// prepared update is left for the binary, and the loop ends once its
    /// waits are over.
    fn begin_exiting(&mut self, now: Instant, quit_now: bool) {
        self.closing = Closing::Exiting { since: now, quit_now };
        #[cfg(windows)]
        if let Some(s) = &self.signals { s.send(SignalsCmd::Closing); }
        self.close_windows();
        self.leave_update();
        self.step_closing(now);
    }

    /// Every window but the tray icon. A converter still converting stays
    /// until its answer, which quitting may wait for.
    fn close_windows(&mut self) {
        if self.overlay.is_some() || self.color_pick.is_some() { self.close_editor(&OverlayOutcome::Cancelled); }
        self.settings_view = None;
        self.firstrun_view = None;
        self.pinned.clear();
        self.tray_menu = None;
        self.recording_view = None;
        if self.convert_image_view.as_ref().is_some_and(|v| !v.converting()) { self.convert_image_view = None; }
        if self.convert_video_view.as_ref().is_some_and(|v| !v.converting()) { self.convert_video_view = None; }
    }

    /// A prepared update that won't be used leaves nothing behind; one whose
    /// running build is stranded aside goes in, so a Snapflare is there for
    /// the next start. The binary does either once the loop has ended.
    pub(super) fn leave_update(&mut self) {
        if self.left_update.is_some() { return; }
        let Some(r) = self.upd.run.take() else { return };
        let left = |handoff: &snapflare_platform::jobs::Handoff, stranded| updating::LeftUpdate {
            handoff: handoff.clone(), stranded, tag: r.tag.clone(), state: self.app_state.clone(),
            state_path: self.paths.state.clone(),
        };
        self.left_update = match &r.phase {
            updating::Phase::Ready(h) => Some(left(h, false)),
            updating::Phase::Stranded(h) => Some(left(h, true)),
            _ => None,
        };
    }

    /// After every drain and at quitting's deadline: whether quitting moves
    /// on, to `Exiting` or to the loop's end.
    pub(super) fn step_closing(&mut self, now: Instant) {
        if self.exit_now { return; }
        match self.closing {
            Closing::Running => {}
            Closing::Quitting { quit_now: None, .. } => {
                if self.recording_work().is_none() { self.begin_exiting(now, false); }
            }
            Closing::Quitting { quit_now: Some(at), .. } => {
                if let Some(left) = self.recording_work().filter(|_| now >= at + QUIT_NOW_BOUND) {
                    log!("snapflare: Quit now went on without an answer: {left}");
                    self.begin_exiting(now, true);
                } else if self.recording_work().is_none() {
                    self.begin_exiting(now, true);
                }
            }
            Closing::Exiting { since, quit_now } => {
                let waits = self.exit_waits(since, quit_now);
                if waits.iter().all(|(_, end)| end.is_some_and(|e| now >= e)) {
                    for (what, _) in &waits { log!("snapflare: quit went on without waiting any longer: {what}"); }
                    self.exit_now = true;
                }
            }
        }
    }

    /// When quitting next needs a wake of its own.
    pub(super) fn quit_bound_at(&self, now: Instant) -> Option<Instant> {
        if self.exit_now { return None; }
        let at = match self.closing {
            Closing::Quitting { quit_now: Some(at), .. } => Some(at + QUIT_NOW_BOUND),
            Closing::Exiting { since, quit_now } => self.exit_waits(since, quit_now).into_iter().filter_map(|w| w.1).min(),
            _ => None,
        };
        at.filter(|t| *t > now)
    }

    /// Whether "Quit now" is offered: in `Quitting` at once, but for a
    /// recording only after its own stop bound (it finishes its file by
    /// then); in `Exiting` after its first second.
    pub(super) fn quit_now_offered(&self, now: Instant) -> bool {
        match self.closing {
            Closing::Quitting { since, quit_now: None } => self.rec.is_none() || now >= since + REC_STOP_BOUND,
            Closing::Exiting { since, quit_now: false } => now >= since + QUIT_NOW_AFTER,
            _ => false,
        }
    }

    /// What the quitting tray menu shows, or `None` while running.
    pub(super) fn finishing(&self, now: Instant) -> Option<Finishing> {
        let label = match self.closing {
            Closing::Running => return None,
            Closing::Quitting { .. } => self.recording_work().unwrap_or("Quitting Snapflare..."),
            Closing::Exiting { since, quit_now } => {
                self.exit_waits(since, quit_now).first().map_or("Quitting Snapflare...", |w| w.0)
            }
        };
        Some(Finishing { label, quit_now: self.quit_now_offered(now) })
    }

    /// A later launch while quitting. In `Quitting`, before "Quit now", it
    /// cancels the quit, and its request is then acted on as at any other
    /// time (`false`). After "Quit now" and in `Exiting` nothing is acted on
    /// (`true`); the request channel answers such launches `Closing` itself.
    pub(super) fn launch_while_closing(&mut self) -> bool {
        match self.closing {
            Closing::Running => false,
            Closing::Quitting { quit_now: None, .. } => {
                log!("snapflare: a later launch cancelled the quit");
                self.closing = Closing::Running;
                if let Some(t) = &self.tray { let _ = t.set_tooltip(&self.tooltip_now()); }
                notify("Snapflare keeps running", "Starting Snapflare again cancelled its quit.", false);
                false
            }
            _ => {
                log!("snapflare: a later launch came while quitting; nothing is started");
                true
            }
        }
    }

    /// Windows is ending the session (a sign-out, a shutdown): the recording
    /// is told, so it finishes its file, a GIF keeps its MP4, and the loop
    /// ends at once. The binary writes what is unsaved within the session's
    /// bound, while the signals thread holds Windows' message.
    pub(super) fn session_end(&mut self, now: Instant) {
        log!("snapflare: Windows is ending the session");
        if let Some(s) = self.rec.as_mut() { s.send(SessionCmd::SessionEnd); }
        if let Some(g) = &self.gif_job { g.stop.cancel(); }
        self.cancel_burns();
        self.cancel_capture_countdown();
        self.closing = Closing::Exiting { since: now, quit_now: true };
        #[cfg(windows)]
        if let Some(s) = &self.signals { s.send(SignalsCmd::Closing); }
        self.leave_update();
        self.end_route = EndRoute::SessionEnd { by: now + SESSION_END_FLUSH };
        self.exit_now = true;
    }

    /// The loop's end, once quitting asked for it.
    pub(super) fn exit_if_done(&self, loop_target: &ActiveEventLoop) {
        if self.exit_now { loop_target.exit(); }
    }

    /// Runs the loop through `run`, catching a panic that unwinds out of it,
    /// and gives back what the binary still does. After a panic the binary's
    /// flush still runs, and the process then ends with 101.
    pub(in crate::tray_loop) fn run_guarded(&mut self, run: impl FnOnce(&mut TrayApp) -> std::result::Result<(), String>) -> Ended {
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(self)));
        let mut ended = self.finish();
        match ran {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log!("snapflare: the event loop stopped with an error: {e}"),
            Err(_) => {
                log!("snapflare: the event loop panicked; what is unsaved is written before the end");
                ended.route = EndRoute::Panicked;
            }
        }
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::Deadline;
    use snapflare_core::record::contract::{EndWhy, FinishJob, SessionEvent};
    use snapflare_core::record::seam::SessionId;
    use snapflare_platform::record_link::SessionLink;
    use snapflare_platform::wake::{waking_channel, Waker};
    use std::sync::mpsc;

    fn s(n: u64) -> Duration { Duration::from_secs(n) }

    /// An app recording through a fake session whose commands land in the
    /// receiver given back. It answers only when a test says so.
    fn recording() -> (TrayApp, mpsc::Receiver<SessionCmd>) {
        let mut app = TrayApp::resting();
        let (tx, cmds) = mpsc::channel();
        let (_updates, rx) = waking_channel(&Waker::new());
        app.rec = Some(super::super::recording::RecordingSession::fake(SessionLink::new(SessionId(1), tx), rx));
        (app, cmds)
    }

    /// An app making a GIF whose job never answers; its flag comes back.
    fn making_a_gif() -> (TrayApp, snapflare_platform::child_api::CancelFlag) {
        let mut app = TrayApp::resting();
        let (_answer, rx) = waking_channel(&Waker::new());
        let stop = snapflare_platform::child_api::CancelFlag::new();
        app.gif_job = Some(GifRunning { rx, stop: stop.clone() });
        (app, stop)
    }

    #[test]
    fn quit_at_rest_ends_the_loop_at_once() {
        let mut app = TrayApp::resting();
        let t0 = Instant::now();
        app.quit_at(t0);
        assert!(app.exit_now);
        assert!(matches!(app.closing, Closing::Exiting { quit_now: false, .. }));
        assert_eq!(app.quit_bound_at(t0), None);
        assert_eq!(app.finish().route, EndRoute::Quit);
    }

    /// Running, then `Quitting` while the recording finishes its file (the
    /// loop live, a second Quit ignored), then `Exiting` at its last word,
    /// and with nothing else to wait for the loop's end.
    #[test]
    fn quit_during_a_recording_waits_for_its_file_then_ends() {
        let (mut app, cmds) = recording();
        let t0 = Instant::now();
        app.quit_at(t0);
        assert!(matches!(app.closing, Closing::Quitting { quit_now: None, .. }));
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::Quit]);
        assert!(!app.exit_now);
        assert_eq!(app.finishing(t0), Some(Finishing { label: "Finishing the recording...", quit_now: false }));
        app.quit_at(t0 + s(1));
        assert!(matches!(app.closing, Closing::Quitting { quit_now: None, .. }), "a second Quit is not Quit now yet");
        assert!(cmds.try_recv().is_err());
        app.step_closing(t0 + s(2));
        assert!(!app.exit_now, "still finishing");
        let session = app.rec.take().unwrap();
        let path = std::env::temp_dir().join("snapflare-quit-test.mp4");
        app.recording_ended(session, SessionEvent::Ended { job: FinishJob::Placed { path }, split: false, why: EndWhy::Quit });
        assert!(app.gif_job.is_none(), "a recording ended by Quit starts no GIF");
        app.step_closing(t0 + s(3));
        assert!(matches!(app.closing, Closing::Exiting { quit_now: false, .. }));
        assert!(app.exit_now);
        let ended = app.finish();
        assert_eq!(ended.route, EndRoute::Quit);
        assert!(ended.session.is_none());
    }

    /// A recording that never answers: "Quit now" is offered only after its
    /// own stop bound; it tells the session, and quitting goes on at its 3 s
    /// bound, not before.
    #[test]
    fn quit_now_goes_on_at_its_bound_when_the_recording_never_answers() {
        let (mut app, cmds) = recording();
        let t0 = Instant::now();
        app.quit_at(t0);
        assert!(!app.quit_now_offered(t0 + REC_STOP_BOUND - Duration::from_millis(1)));
        let at = t0 + REC_STOP_BOUND;
        assert!(app.quit_now_offered(at));
        assert_eq!(app.finishing(at).map(|f| f.quit_now), Some(true));
        app.quit_at(at);
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::Quit, SessionCmd::QuitNow]);
        app.refresh_schedule(at);
        assert_eq!(app.schedule.at(Deadline::QuitBound), Some(at + QUIT_NOW_BOUND));
        app.due(at + QUIT_NOW_BOUND - Duration::from_millis(1));
        assert!(!app.exit_now, "not before the bound");
        assert!(app.launch_while_closing(), "after Quit now a launch cancels nothing");
        app.due(at + QUIT_NOW_BOUND);
        assert!(app.exit_now);
        let ended = app.finish();
        assert_eq!(ended.route, EndRoute::QuitNow);
        assert!(ended.session.is_some(), "the binary is handed the session, and waits nothing for it");
    }

    /// A GIF being made is waited for, with "Quit now" offered at once,
    /// which ends it through its flag; its answer ends the wait.
    #[test]
    fn quit_now_during_a_gif_stops_it_through_its_flag() {
        let (mut app, stop) = making_a_gif();
        let t0 = Instant::now();
        app.quit_at(t0);
        assert_eq!(app.finishing(t0), Some(Finishing { label: "Finishing the GIF...", quit_now: true }));
        app.quit_at(t0);
        assert!(stop.is_cancelled());
        assert!(!app.exit_now);
        // The job's answer to its flag: its work is over.
        app.gif_job = None;
        app.step_closing(t0 + s(1));
        assert!(app.exit_now);
    }

    /// A burn is waited for with no bound; its answer ends the wait.
    #[test]
    fn quit_during_a_burn_waits_for_its_answer() {
        let mut app = TrayApp::resting();
        let (answer, rx) = waking_channel(&Waker::new());
        let stop = snapflare_platform::child_api::CancelFlag::new();
        app.burns.push(BurnRunning { rx, stop: stop.clone() });
        let t0 = Instant::now();
        app.quit_at(t0);
        assert_eq!(app.finishing(t0), Some(Finishing { label: "Finishing the annotated recording...", quit_now: true }));
        app.step_closing(t0 + s(600));
        assert!(!app.exit_now && !stop.is_cancelled(), "waited for, not stopped");
        answer.send(snapflare_platform::jobs::Converted(Err("cancelled".into()))).unwrap();
        app.poll_burns();
        app.step_closing(t0 + s(601));
        assert!(app.exit_now);
    }

    /// "Quit now" stops a burn through its flag, and quitting gives it 2 s
    /// more in `Exiting` to remove its copy.
    #[test]
    fn quit_now_during_a_burn_stops_it_and_waits_a_bounded_moment() {
        let mut app = TrayApp::resting();
        let (_answer, rx) = waking_channel(&Waker::new());
        let stop = snapflare_platform::child_api::CancelFlag::new();
        app.burns.push(BurnRunning { rx, stop: stop.clone() });
        let t0 = Instant::now();
        app.quit_at(t0);
        app.quit_at(t0);
        assert!(stop.is_cancelled());
        let exiting = t0 + QUIT_NOW_BOUND;
        app.step_closing(exiting);
        assert!(matches!(app.closing, Closing::Exiting { quit_now: true, .. }));
        assert!(!app.exit_now);
        assert_eq!(app.finishing(exiting).map(|f| f.label), Some("Stopping the annotated recording..."));
        app.step_closing(exiting + BURN_STOP_BOUND);
        assert!(app.exit_now);
    }

    /// Before "Quit now", a later launch cancels the quit and is acted on.
    #[test]
    fn a_launch_while_quitting_cancels_the_quit() {
        let (mut app, _cmds) = recording();
        app.quit_at(Instant::now());
        assert!(!app.launch_while_closing());
        assert_eq!(app.closing, Closing::Running);
        assert!(!app.exit_now);
    }

    /// The session's end: the recording is told, the loop ends at once and
    /// the unsaved settings go to the binary with the session's bound.
    #[test]
    fn the_session_end_tells_the_recording_and_hands_over_what_is_unsaved() {
        let (mut app, cmds) = recording();
        let p = patch_of(&app.settings, |s| s.keep_recent = !s.keep_recent);
        app.store_patch(p);
        let t0 = Instant::now();
        app.session_end(t0);
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::SessionEnd]);
        assert!(app.exit_now);
        let ended = app.finish();
        assert_eq!(ended.route, EndRoute::SessionEnd { by: t0 + SESSION_END_FLUSH });
        assert!(ended.unsaved.is_some());
        assert!(ended.session.is_some());
    }

    /// A panic out of the loop still gives the binary what is unsaved, and
    /// says so for the exit code.
    #[test]
    fn a_panic_on_the_loop_still_hands_over_what_is_unsaved() {
        let mut app = TrayApp::resting();
        let p = patch_of(&app.settings, |s| s.keep_recent = !s.keep_recent);
        app.store_patch(p);
        let ended = app.run_guarded(|_| panic!("a loop callback panicked"));
        assert_eq!(ended.route, EndRoute::Panicked);
        assert!(ended.unsaved.is_some());
    }
}
