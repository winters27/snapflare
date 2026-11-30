//! The held copies a start told of, and the person's picks on them in
//! Settings (Files, under Recordings): Put it back and Delete copy on a copy
//! whose saved file went missing or changed, Keep and Delete copy on the
//! copies kept for a drive not seen for a while. Each pick is a
//! `HeldRelease` job; its answer is told as a notice.

use super::*;
use snapflare_core::log;
use snapflare_core::record::contract::{words, ParkAction};
use snapflare_core::run::HeldNotice;
use snapflare_platform::jobs::{HeldAct, HeldAnswer, HeldJob, HeldWhat};

pub(crate) use crate::settings_form::HeldPick;

/// A pick's job on its way: its answer, and the notice it was for (shown
/// again when the job could not do it).
pub(super) struct HeldRunning {
    rx: snapflare_platform::wake::WakingReceiver<HeldAnswer>,
    notice: HeldNotice,
}

/// Whether a notice offers picks: a held copy told after a restart, or a
/// drive not seen for a while. One with no copy left has nothing to pick.
fn pickable(n: &HeldNotice) -> bool {
    matches!(n, HeldNotice::Gone { .. } | HeldNotice::NotWhole { copy: true, .. } | HeldNotice::Unseen { .. })
}

/// The job a pick on `notice` starts; `None` when the pick only lets the
/// row go (Keep: the copies stay, and the drive is counted on).
pub(super) fn held_what(notice: &HeldNotice, pick: HeldPick) -> Option<HeldWhat> {
    let act = |nonce: u64, action: ParkAction| Some(HeldWhat::Act(HeldAct { nonce, action }));
    match (notice, pick) {
        (HeldNotice::Gone { nonce, .. } | HeldNotice::NotWhole { nonce, .. }, HeldPick::PutBack) => act(*nonce, ParkAction::PutBack),
        (HeldNotice::Gone { nonce, .. } | HeldNotice::NotWhole { nonce, .. }, HeldPick::DeleteCopy) => act(*nonce, ParkAction::DeleteCopy),
        (HeldNotice::Unseen { drive, .. }, HeldPick::DeleteCopy) => Some(HeldWhat::DeleteUntold { drive: Some(drive.clone()) }),
        _ => None,
    }
}

/// A file's name from its path.
fn name_of(p: &std::path::Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }

impl TrayApp {
    /// The held copies a start told of: each waits for its pick.
    pub(super) fn held_notices(&mut self, notices: Vec<HeldNotice>) {
        for n in notices.into_iter().filter(pickable) {
            if !self.held.contains(&n) { self.held.push(n); }
        }
        self.show_held_in_settings();
    }

    /// The person's pick on held row `at`: its job starts and the row goes.
    pub(super) fn held_pick(&mut self, at: usize, pick: HeldPick) {
        if at >= self.held.len() { return; }
        let notice = self.held.remove(at);
        if let Some(what) = held_what(&notice, pick) {
            let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
            let job = HeldJob { exit: snapflare_platform::child_api::ExitFlag::default(), what, answer };
            let failed = job.answer.clone();
            let _ = crate::wake::start_job(crate::wake::WorkerKind::HeldRelease(crate::wake::VolumeKey(0)),
                                           self.workers.held_release, job, move |why| {
                let _ = failed.send(HeldAnswer::Failed { why });
            });
            self.held_jobs.push(HeldRunning { rx, notice });
        }
        self.show_held_in_settings();
    }

    /// Each pick's answer, as it comes, said in a notice; a pick that could
    /// not be done brings its row back.
    pub(super) fn poll_held(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let mut back = Vec::new();
        let mut answered = false;
        self.held_jobs.retain(|job| {
            let answer = match job.rx.try_recv() {
                Ok(a) => a,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => HeldAnswer::Failed { why: "the job stopped".into() },
            };
            answered = true;
            match answer {
                HeldAnswer::PutBack { placed: Ok(put), .. } => {
                    let said = match &put.left {
                        Some(old) => words::PUT_BACK_NEXT_NAME.replace("<new name>", &name_of(&put.path))
                            .replace("<old name>", &name_of(old)),
                        None => format!("Snapflare put {} back.", name_of(&put.path)),
                    };
                    notify("Snapflare: the copy is back", &said, false);
                }
                HeldAnswer::PutBack { placed: Err(why), .. } => {
                    log!("snapflare: a held copy was not put back: {why:?}");
                    notify("Snapflare: not put back", "Snapflare couldn't put the copy back. It is still kept on this computer.", true);
                    back.push(job.notice.clone());
                }
                HeldAnswer::Failed { why } => {
                    log!("snapflare: a held copy's pick failed: {why}");
                    back.push(job.notice.clone());
                }
                other => log!("snapflare: a held copy's pick: {other:?}"),
            }
            false
        });
        if !back.is_empty() { self.held_notices(back); }
        // A pick put a copy back or deleted it: the held line counts again.
        if answered { self.push_held_list(); }
    }

    /// The held rows as Settings shows them.
    pub(super) fn show_held_in_settings(&mut self) {
        let rows = self.held.clone();
        if let Some(v) = self.settings_view.as_mut() { v.set_held(rows); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gone(nonce: u64) -> HeldNotice { HeldNotice::Gone { nonce, name: "clip.mp4".into(), drive: "NAS".into() } }

    /// Each pick starts the job its row means: Put it back and Delete copy
    /// on the copy's own record, Delete copy on a drive not seen deletes
    /// that drive's untold copies, Keep starts nothing.
    #[test]
    fn a_held_copy_pick_starts_the_right_job() {
        let unseen = HeldNotice::Unseen { drive: "NAS".into(), bytes: 5, since: snapflare_core::run::WallTime(0) };
        assert_eq!(held_what(&gone(7), HeldPick::PutBack), Some(HeldWhat::Act(HeldAct { nonce: 7, action: ParkAction::PutBack })));
        assert_eq!(held_what(&gone(7), HeldPick::DeleteCopy), Some(HeldWhat::Act(HeldAct { nonce: 7, action: ParkAction::DeleteCopy })));
        assert_eq!(held_what(&unseen, HeldPick::DeleteCopy), Some(HeldWhat::DeleteUntold { drive: Some("NAS".into()) }));
        assert_eq!(held_what(&unseen, HeldPick::Keep), None);
        // the rows offer only picks that mean something for their notice
        for p in HeldPick::of(false) { assert!(held_what(&gone(1), *p).is_some()); }
        assert_eq!(HeldPick::of(true), [HeldPick::Keep, HeldPick::DeleteCopy]);
        let no_copy = HeldNotice::NotWhole { nonce: 2, name: "a.mp4".into(), drive: "NAS".into(), copy: false };
        assert!(!pickable(&no_copy) && pickable(&gone(1)) && pickable(&unseen));
    }

    /// A pick takes its row away and its job's answer comes back; a pick
    /// that could not start brings the row back.
    #[test]
    fn a_pick_that_cannot_start_brings_its_row_back() {
        let mut app = TrayApp::resting();
        app.held_notices(vec![gone(3), gone(3), gone(4)]);
        assert_eq!(app.held.len(), 2, "told once");
        app.held_pick(0, HeldPick::PutBack);
        assert_eq!(app.held, [gone(4)]);
        assert_eq!(app.held_jobs.len(), 1);
        // the resting app's workers never run: its start answers Failed
        app.poll_held();
        assert!(app.held_jobs.is_empty());
        assert_eq!(app.held, [gone(4), gone(3)]);
        let unseen = HeldNotice::Unseen { drive: "NAS".into(), bytes: 5, since: snapflare_core::run::WallTime(0) };
        app.held_notices(vec![unseen]);
        app.held_pick(2, HeldPick::Keep);
        assert!(app.held_jobs.is_empty(), "Keep starts nothing");
        assert_eq!(app.held, [gone(4), gone(3)]);
    }
}
