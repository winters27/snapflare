//! What needs the person, in the tray's attention group: the recordings
//! parked on them (a NAS or OneDrive save that could not be confirmed, or
//! changed before its check), each pick a `Remux` job's `Act`, and the held
//! copies told of, each pick a `HeldRelease` job's. A row's line shows its
//! notice again; Discard on an unconfirmed final first asks whether to
//! delete that file too.
//!
//! Also the copies kept on this computer until a restart: the tray's held
//! line, which opens Settings' Files, and its rows there per drive, whose
//! Delete removes that drive's copies not yet told.

use super::*;
use snapflare_core::log;
use snapflare_core::record::contract::{words, ParkAction, RecId, WaitWhy};
use snapflare_core::run::HeldNotice;
use snapflare_platform::jobs::{DialogAnswer, DialogAsk, HeldAnswer, HeldCopy, HeldJob, HeldWhat, ParkedRec, RemuxWhat};
use snapflare_platform::wake::WakingReceiver;

use crate::settings_form::{HeldPick, KeptRow};
use crate::tray::{AttKey, AttPick};
use crate::tray_menu::AttentionItem;

/// The attention group's own state.
#[derive(Default)]
pub(super) struct Attention {
    /// The recordings parked on the person, in the order they came.
    pub(super) parked: Vec<ParkedRec>,
    /// The copies held now, and whether Fast Startup is on.
    pub(super) copies: Vec<HeldCopy>,
    pub(super) fast_startup: bool,
    /// Save to another folder's picker, and the entry it is for.
    elsewhere: Option<(RecId, crate::file_dialog::Asked)>,
    /// The held list's jobs and Delete's on their way.
    jobs: Vec<WakingReceiver<HeldAnswer>>,
    /// Drives that appeared and hold copies kept for them (a unit mask),
    /// and when their release pass runs: [`ARRIVAL_SETTLE`] after the last
    /// of them, so a drive that brings several volumes, or comes and goes,
    /// starts one pass.
    arrived: u32,
    pub(super) arrival_at: Option<Instant>,
}

/// How long after the last drive appearing its held copies are released.
pub(super) const ARRIVAL_SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

/// The title of a held copy's notice (the workers' `HELD_TITLE`).
const HELD_TITLE: &str = "Snapflare: a copy kept on this computer";

/// A held notice's key: its record's nonce, or for a drive not seen for a
/// while its drive's.
pub(super) fn held_key(n: &HeldNotice) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    match n {
        HeldNotice::Gone { nonce, .. } | HeldNotice::NotWhole { nonce, .. } => *nonce,
        HeldNotice::Unseen { drive, .. } => {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            drive.hash(&mut h);
            h.finish() | 1 << 63
        }
    }
}

/// A parked recording's row: its picks as its park offers them
/// (`PARK_OFFERS`), and on an unconfirmed final Discard's question (its
/// name filled where the row is drawn, as it fits).
pub(super) fn parked_item(p: &ParkedRec) -> Option<AttentionItem> {
    let (picks, ask) = match p.why {
        WaitWhy::NotConfirmed { .. } => (
            vec![AttPick::TryAgain, AttPick::SaveElsewhere, AttPick::Discard { delete_unconfirmed: false }],
            Some(words::DISCARD_UNCONFIRMED.replace("<drive>", &p.drive)),
        ),
        WaitWhy::ChangedBeforeCheck { .. } => (vec![AttPick::PutBack, AttPick::Discard { delete_unconfirmed: false }], None),
        _ => return None,
    };
    Some(AttentionItem { key: AttKey::Parked(p.entry), label: p.name.clone(), picks, ask })
}

/// A held notice's row: Put it back and Delete copy, or for a drive not
/// seen for a while Keep and Delete copy.
pub(super) fn held_item(n: &HeldNotice) -> AttentionItem {
    let (label, picks) = match n {
        HeldNotice::Gone { name, .. } | HeldNotice::NotWhole { name, .. } => (name.clone(), vec![AttPick::PutBack, AttPick::DeleteCopy]),
        HeldNotice::Unseen { drive, .. } => (drive.clone(), vec![AttPick::Keep, AttPick::DeleteCopy]),
    };
    AttentionItem { key: AttKey::Held(held_key(n)), label, picks, ask: None }
}

impl TrayApp {
    /// The attention group's rows: the parked recordings, then the held
    /// notices.
    pub(super) fn attention_items(&self) -> Vec<AttentionItem> {
        self.attn.parked.iter().filter_map(parked_item).chain(self.held.iter().map(held_item)).collect()
    }

    /// The tray's held line while copies are kept until a restart.
    pub(super) fn held_line(&self) -> Option<String> {
        let n = self.attn.copies.iter().filter(|c| !c.told).count();
        let text = if self.attn.fast_startup { words::HELD_TRAY_ROW_FAST_STARTUP } else { words::HELD_TRAY_ROW };
        (n > 0).then(|| crate::settings_form::files_words(text, n))
    }

    /// Settings' kept-copies rows: each drive's copies not yet told.
    pub(super) fn kept_rows(&self) -> Vec<KeptRow> {
        let mut rows: Vec<KeptRow> = Vec::new();
        for c in self.attn.copies.iter().filter(|c| !c.told) {
            match rows.iter_mut().find(|r| r.drive == c.drive) {
                Some(r) => { r.files += 1; r.bytes += c.bytes; }
                None => rows.push(KeptRow { drive: c.drive.clone(), files: 1, bytes: c.bytes }),
            }
        }
        rows
    }

    /// What the `Remux` jobs said waits on the person, and what their picks
    /// closed.
    pub(super) fn parked_news(&mut self, parked: Vec<ParkedRec>, closed: &[(RecId, snapflare_core::record::contract::CloseWhy)]) {
        self.attn.parked.retain(|p| !closed.iter().any(|(e, _)| *e == p.entry));
        for p in parked {
            match self.attn.parked.iter_mut().find(|q| q.entry == p.entry) {
                Some(q) => *q = p,
                None => self.attn.parked.push(p),
            }
        }
    }

    /// A pick on an attention row: a parked recording's goes to its
    /// `Remux` job (Save to another folder asks for the folder first), a
    /// held copy's to its `HeldRelease` job. The row goes at once and comes
    /// back with the job's answer if the entry still waits.
    pub(super) fn attention_pick(&mut self, key: AttKey, pick: AttPick) {
        match key {
            AttKey::Parked(entry) => {
                let action = match pick {
                    AttPick::TryAgain => ParkAction::TryAgain,
                    AttPick::Discard { delete_unconfirmed } => ParkAction::Discard { delete_unconfirmed },
                    AttPick::PutBack => ParkAction::PutBack,
                    AttPick::SaveElsewhere => return self.ask_elsewhere(entry),
                    AttPick::DeleteCopy | AttPick::Keep => return,
                };
                self.act_on_parked(entry, action);
            }
            AttKey::Held(k) => {
                let Some(at) = self.held.iter().position(|n| held_key(n) == k) else { return };
                let pick = match pick {
                    AttPick::PutBack => HeldPick::PutBack,
                    AttPick::DeleteCopy => HeldPick::DeleteCopy,
                    AttPick::Keep => HeldPick::Keep,
                    _ => return,
                };
                self.held_pick(at, pick);
            }
        }
    }

    /// The pick's `Remux` job, its row gone meanwhile.
    fn act_on_parked(&mut self, entry: RecId, action: ParkAction) {
        self.attn.parked.retain(|p| p.entry != entry);
        self.push_remux(RemuxWhat::Act { entry, action }, None);
    }

    /// Save to another folder: the folder picker, from the recordings
    /// folder.
    fn ask_elsewhere(&mut self, entry: RecId) {
        if self.attn.elsewhere.is_some() { return; }
        let ask = DialogAsk::Folder { title: "Snapflare: Save to another folder".to_owned(), start: self.folders.recordings.clone() };
        self.attn.elsewhere = crate::file_dialog::ask_tray(ask).map(|asked| (entry, asked));
    }

    /// An attention row's notice again, in full.
    pub(super) fn attention_notice(&self, key: AttKey) {
        match key {
            AttKey::Parked(entry) => {
                if let Some(p) = self.attn.parked.iter().find(|p| p.entry == entry) {
                    notify("Snapflare: a recording is kept on this computer", &p.words, true);
                }
            }
            AttKey::Held(k) => {
                if let Some(n) = self.held.iter().find(|n| held_key(n) == k) {
                    notify(HELD_TITLE, &n.words(), true);
                }
            }
        }
    }

    /// Drives appeared (the signals thread's `VolumeArrived`): when copies
    /// are kept for one of them, their release pass is set for
    /// [`ARRIVAL_SETTLE`] after this; any other drive costs nothing.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn volume_arrived(&mut self, drives: u32, now: Instant) {
        let held_on: u32 = self.attn.copies.iter().filter(|c| !c.told).map(|c| snapflare_platform::jobs::drive_bit(&c.drive)).fold(0, |a, b| a | b);
        let hit = drives & held_on;
        if hit == 0 { return; }
        self.attn.arrived |= hit;
        self.attn.arrival_at = Some(now + ARRIVAL_SETTLE);
    }

    /// The settle after drives appeared has passed: their release pass, on
    /// a `HeldRelease` job.
    pub(super) fn release_arrived(&mut self, now: Instant) {
        if self.attn.arrival_at.is_none_or(|at| at > now) { return; }
        self.attn.arrival_at = None;
        let drives = std::mem::take(&mut self.attn.arrived);
        if drives != 0 { self.held_job(HeldWhat::Arrived { drives }); }
    }

    /// The held copies listed again, for the held line and Settings' rows.
    pub(super) fn push_held_list(&mut self) { self.held_job(HeldWhat::List); }

    /// Delete on Settings' kept-copies row `at`: that drive's copies not
    /// yet told.
    pub(super) fn delete_kept(&mut self, at: usize) {
        let Some(row) = self.kept_rows().into_iter().nth(at) else { return };
        self.held_job(HeldWhat::DeleteUntold { drive: Some(row.drive) });
    }

    fn held_job(&mut self, what: HeldWhat) {
        let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        let job = HeldJob { exit: snapflare_platform::child_api::ExitFlag::default(), what, answer };
        let failed = job.answer.clone();
        let _ = crate::wake::start_job(crate::wake::WorkerKind::HeldRelease(crate::wake::VolumeKey(0)),
                                       self.workers.held_release, job, move |why| {
            let _ = failed.send(HeldAnswer::Failed { why });
        });
        self.attn.jobs.push(rx);
    }

    /// The folder picker's answer, and the held jobs' answers: a list sets
    /// the held line and Settings' rows, a Delete lists again.
    pub(super) fn poll_attention(&mut self) {
        use std::sync::mpsc::TryRecvError;
        if let Some(answer) = self.attn.elsewhere.as_ref().and_then(|(_, asked)| asked.answer()) {
            let Some((entry, _)) = self.attn.elsewhere.take() else { return };
            match answer {
                DialogAnswer::Picked(paths) => {
                    if let Some(folder) = paths.into_iter().next() { self.act_on_parked(entry, ParkAction::SaveElsewhere(folder)); }
                }
                DialogAnswer::Failed(why) => notify("Snapflare: couldn't choose a folder", &why, true),
                DialogAnswer::Cancelled | DialogAnswer::Button(_) => {}
            }
        }
        let mut listed = None;
        let mut again = false;
        let mut told = Vec::new();
        self.attn.jobs.retain(|rx| match rx.try_recv() {
            Ok(HeldAnswer::Listed { copies, fast_startup }) => { listed = Some((copies, fast_startup)); false }
            Ok(HeldAnswer::Deleted { nonces }) => {
                log!("snapflare: {} held copies deleted", nonces.len());
                again = true;
                false
            }
            // A drive's release pass: copies let go, and any the person is
            // told of, as at a start.
            Ok(HeldAnswer::Notices(notices)) => {
                told.extend(notices);
                again = true;
                false
            }
            Ok(other) => {
                log!("snapflare: held copies: {other:?}");
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        if let Some((copies, fast)) = listed {
            (self.attn.copies, self.attn.fast_startup) = (copies, fast);
            let rows = self.kept_rows();
            if let Some(v) = self.settings_view.as_mut() { v.set_kept(rows, fast); }
        }
        if !told.is_empty() {
            for n in &told { notify(HELD_TITLE, &n.words(), false); }
            self.held_notices(told);
        }
        if again { self.push_held_list(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parked(n: u128, why: WaitWhy) -> ParkedRec {
        ParkedRec { entry: RecId(n), name: format!("clip {n}.mp4"), drive: "NAS".into(), why, words: "kept".into() }
    }

    /// Each park offers its own picks; an unconfirmed final's Discard asks
    /// about it first.
    #[test]
    fn a_parked_recording_offers_the_picks_of_its_park() {
        let nc = parked_item(&parked(1, WaitWhy::NotConfirmed { folder: "N".into() })).unwrap();
        assert_eq!(nc.picks, [AttPick::TryAgain, AttPick::SaveElsewhere, AttPick::Discard { delete_unconfirmed: false }]);
        assert_eq!(nc.ask.as_deref(), Some("Also delete the unconfirmed <name> on NAS?"));
        let cbc = parked_item(&parked(2, WaitWhy::ChangedBeforeCheck { folder: "N".into() })).unwrap();
        assert_eq!(cbc.picks, [AttPick::PutBack, AttPick::Discard { delete_unconfirmed: false }]);
        assert!(cbc.ask.is_none());
        let unseen = HeldNotice::Unseen { drive: "E:".into(), bytes: 5, since: snapflare_core::run::WallTime(0) };
        assert_eq!(held_item(&unseen).picks, [AttPick::Keep, AttPick::DeleteCopy]);
        assert_ne!(held_key(&unseen), 0);
    }

    /// A pick takes its row away and starts its job; a closed entry and a
    /// parked-again one come back through the job's answer.
    #[test]
    fn a_pick_goes_to_its_job_and_the_answer_brings_the_row_back_or_drops_it() {
        let mut app = TrayApp::resting();
        let nc = WaitWhy::NotConfirmed { folder: "N".into() };
        app.parked_news(vec![parked(1, nc.clone()), parked(2, nc.clone())], &[]);
        assert_eq!(app.attention_items().len(), 2);
        app.attention_pick(AttKey::Parked(RecId(1)), AttPick::TryAgain);
        assert_eq!(app.attn.parked.len(), 1, "the row goes at once");
        assert_eq!(app.remux.len(), 1, "on a Remux job");
        app.parked_news(vec![parked(1, nc.clone())], &[]);
        assert_eq!(app.attn.parked.len(), 2, "parked again: back");
        app.parked_news(Vec::new(), &[(RecId(2), snapflare_core::record::contract::CloseWhy::Discarded)]);
        assert_eq!(app.attn.parked.iter().map(|p| p.entry).collect::<Vec<_>>(), [RecId(1)]);
        // a held notice's pick takes its row through the held job
        let gone = HeldNotice::Gone { nonce: 9, name: "a.mp4".into(), drive: "NAS".into() };
        app.held_notices(vec![gone]);
        app.attention_pick(AttKey::Held(9), AttPick::DeleteCopy);
        assert!(app.held.is_empty() && app.held_jobs.len() == 1);
    }

    /// A drive appearing with copies kept for it sets one release pass for
    /// the settle after the last such drive; a drive with none, or with only
    /// copies told already, sets nothing; the pass starts its job once.
    #[test]
    fn a_drive_appearing_starts_one_settled_release_for_its_copies() {
        let mut app = TrayApp::resting();
        let t0 = Instant::now();
        let copy = |nonce, drive: &str, told| HeldCopy { nonce, drive: drive.into(), bytes: 1, told };
        app.attn.copies = vec![copy(1, "E:", false), copy(2, "F:", true), copy(3, r"\\nas\clips", false)];
        let (e, f, g) = (1u32 << 4, 1u32 << 5, 1u32 << 6);
        app.volume_arrived(g, t0);
        app.volume_arrived(f, t0);
        assert_eq!(app.attn.arrival_at, None, "no copy waits for G:, and F:'s was told: no work");
        app.volume_arrived(e | g, t0);
        assert_eq!(app.attn.arrival_at, Some(t0 + ARRIVAL_SETTLE));
        let later = t0 + std::time::Duration::from_millis(500);
        app.volume_arrived(e, later);
        assert_eq!(app.attn.arrival_at, Some(later + ARRIVAL_SETTLE), "each arrival moves the pass back");
        app.release_arrived(later + std::time::Duration::from_secs(1));
        assert_eq!(app.attn.jobs.len(), 0, "not before the settle");
        app.release_arrived(later + ARRIVAL_SETTLE);
        assert_eq!((app.attn.jobs.len(), app.attn.arrival_at, app.attn.arrived), (1, None, 0), "one pass, for E:");
        app.release_arrived(later + ARRIVAL_SETTLE * 3);
        assert_eq!(app.attn.jobs.len(), 1, "and only one");
    }

    /// The held line and Settings' rows count the copies not yet told, per
    /// drive, and one file is said as such.
    #[test]
    fn the_held_line_counts_the_untold_copies() {
        let mut app = TrayApp::resting();
        assert_eq!(app.held_line(), None);
        let copy = |nonce, drive: &str, told| HeldCopy { nonce, drive: drive.into(), bytes: 3 << 20, told };
        app.attn.copies = vec![copy(1, "E:", false), copy(2, "E:", false), copy(3, r"\\nas\clips", false), copy(4, "E:", true)];
        assert_eq!(app.held_line().as_deref(), Some("3 files kept on this computer until a restart"));
        let rows = app.kept_rows();
        assert_eq!(rows, [KeptRow { drive: "E:".into(), files: 2, bytes: 6 << 20 },
                          KeptRow { drive: r"\\nas\clips".into(), files: 1, bytes: 3 << 20 }]);
        assert_eq!(rows[1].words(false), "Kept on this computer until a restart: 1 file, 3 MB");
        app.attn.fast_startup = true;
        app.attn.copies.truncate(1);
        assert_eq!(app.held_line().as_deref(), Some("1 file kept on this computer until Windows restarts (Restart, not Shut down)"));
    }
}
