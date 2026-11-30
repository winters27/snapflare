//! The person's picks on a recording parked on them (`RemuxReq::Act`): on a
//! `NotConfirmed` park Try again, Save to another folder and Discard, on a
//! `ChangedBeforeCheck` park Put it back and Discard (`PARK_OFFERS`). Each
//! pick is honoured only while the entry's journaled park offers it; its
//! journal write comes first, then the close runs on from it, so every step
//! after the pick is the close's own and journaled.
//!
//! Put it back always places at the next free name, never over the file at
//! the final's name, and Save to another folder leaves the file on the first
//! destination as the person's. Discard deletes our local copies (the
//! person's choice), and the unconfirmed final too when the person said so
//! (`DISCARD_UNCONFIRMED`'s Delete it), listed first.

use std::path::{Path, PathBuf};

use snapflare_core::log;
use snapflare_core::record::journal::{with_ext, EntryPlace, JournalPhase, KeepStep, Parked};
use snapflare_core::run::{Deleted, StagedTarget};

use super::super::fs::CloseFs;
use super::super::{Role, Step};
use super::{role_of_path, Close, Halt, Outcome};

/// A pick as the close takes it: Save to another folder's new target is
/// worked out by the job first (its volume read on a helper).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    TryAgain,
    SaveElsewhere(Box<StagedTarget>),
    Discard { delete_unconfirmed: bool },
    PutBack,
}

/// What a pick came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Acted {
    /// The close ran on from the pick: how it ended this run.
    Ran(Outcome),
    /// Discard: the local copies deleted and the entry cleared.
    Discarded,
    /// The entry's park does not offer the pick (a doubled pick, or one
    /// behind a retry that moved the entry on): nothing done. Its park now.
    NotOffered(Option<Parked>),
}

/// A name our placement made beside a final: ours by its name alone.
fn tokened(p: &Path) -> bool { p.file_name().is_some_and(|n| n.to_string_lossy().contains(".snapflare-")) }

impl Close<'_> {
    /// Runs the person's pick on the entry in hand; `between` as `run`'s.
    pub fn act(&mut self, pick: Pick, between: &mut dyn FnMut(&mut dyn CloseFs)) -> Acted {
        let parked = self.e.as_ref().and_then(|e| e.parked);
        let offered = matches!((&pick, parked),
            (Pick::TryAgain | Pick::SaveElsewhere(_) | Pick::Discard { .. }, Some(Parked::NotConfirmed))
            | (Pick::PutBack | Pick::Discard { .. }, Some(Parked::ChangedBeforeCheck)));
        if !offered || !self.staged() {
            log!("snapflare: a pick on a parked recording dropped: {pick:?} on {parked:?}");
            return Acted::NotOffered(parked);
        }
        let done = match pick {
            Pick::TryAgain => self.try_again(),
            Pick::SaveElsewhere(target) => self.save_elsewhere(*target),
            Pick::PutBack => self.put_back(),
            Pick::Discard { delete_unconfirmed } => {
                // (only a NotConfirmed final is ours and unconfirmed; a
                // changed one is the person's)
                let unconfirmed = delete_unconfirmed && parked == Some(Parked::NotConfirmed);
                return match self.discard(unconfirmed) {
                    Ok(()) => Acted::Discarded,
                    Err(Halt(why)) => Acted::Ran(Outcome::Unwritable(why)),
                };
            }
        };
        if let Err(Halt(why)) = done { return Acted::Ran(Outcome::Unwritable(why)); }
        Acted::Ran(self.run(between))
    }

    /// The staged target the entry places onto now.
    fn target(&self) -> StagedTarget {
        match &self.e().place {
            EntryPlace::Staged { target, .. } => (**target).clone(),
            EntryPlace::InPlace => unreachable!("a person's park is a staged entry's"),
        }
    }

    /// The final the piece in hand places onto: a Keeping step's copy, or
    /// the finished piece's.
    fn placing_at(&self) -> Option<PathBuf> {
        let e = self.e();
        match (e.phase, &e.keeping) {
            (JournalPhase::Keeping, Some(k)) => match k.steps.get(k.next) {
                Some(KeepStep::Copy { to, .. }) => Some(to.clone()),
                _ => None,
            },
            _ => e.final_path.clone(),
        }
    }

    /// Try again: `PlaceLog::try_again` (the read-back count back to 1) and
    /// the park lifted; the close's call then reads back and places once
    /// more.
    fn try_again(&mut self) -> Result<(), Halt> {
        self.jw(Step::RecordTryAgain, |x| {
            x.parked = None;
            if let Some(s) = x.staged.as_mut() { s.read_back_failed = 1; }
            false
        })
    }

    /// The piece in hand onto `to` from a fresh placement, under `target`.
    fn place_fresh(&mut self, target: Option<StagedTarget>, to: PathBuf) -> Result<(), Halt> {
        let from = self.placing_at();
        self.jw(Step::RecordPlacing, |x| {
            x.parked = None;
            x.staged = None;
            x.final_id = None;
            if let Some(k) = x.keeping.as_mut() {
                let next = k.next;
                if let Some(KeepStep::Copy { to: t, .. }) = k.steps.get_mut(next) { *t = to.clone(); }
            }
            if x.final_path.is_none() || x.final_path == from { x.final_path = Some(to.clone()); }
            if let Some(target) = target {
                // the rest of the recording follows it to the new folder
                let folder = target.final_path.parent().map(Path::to_path_buf).unwrap_or_default();
                let moved = |p: &Path| folder.join(p.file_name().unwrap_or_default());
                x.base = moved(&x.base);
                if let Some(ps) = x.piece_stem.as_mut() { ps.stem = moved(&ps.stem); }
                if let Some(k) = x.keeping.as_mut() {
                    let next = k.next;
                    for s in k.steps.iter_mut().skip(next + 1) {
                        if let KeepStep::Copy { to: t, .. } = s { *t = moved(t); }
                    }
                }
                if let EntryPlace::Staged { target: t, .. } = &mut x.place { **t = target; }
            }
            false
        })
    }

    /// Save to another folder: our names on the first destination deleted
    /// (its unconfirmed final stays, the person's now), then the piece in
    /// hand placed in the new folder under its own name.
    fn save_elsewhere(&mut self, target: StagedTarget) -> Result<(), Halt> {
        self.delete_on_dest(false);
        let name = self.placing_at().and_then(|p| p.file_name().map(PathBuf::from)).unwrap_or_default();
        let to = target.final_path.parent().map(|f| f.join(&name)).unwrap_or_else(|| target.final_path.clone());
        self.place_fresh(Some(target), to)
    }

    /// Put it back: the kept copy placed at the final's name when nothing
    /// is there, else at the next free name, leaving the file there as it
    /// is.
    fn put_back(&mut self) -> Result<(), Halt> {
        self.delete_on_dest(false);
        let Some(old) = self.placing_at() else { return Ok(()) };
        let to = if self.exists(&old) {
            let ext = old.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            with_ext(&self.claim_stem(&[]), &ext)
        } else {
            old
        };
        self.place_fresh(None, to)
    }

    /// Our own names on the destination: a placement's tokened target and
    /// set-aside, and with `unconfirmed` the unconfirmed final by its
    /// journaled identity. Each is listed first, then deleted by its checked
    /// handle.
    fn delete_on_dest(&mut self, unconfirmed: bool) {
        let target = self.target();
        let staged = self.e().staged.clone().unwrap_or_default();
        let mut names: Vec<PathBuf> = Vec::new();
        names.extend(staged.named.as_ref().map(|n| n.target.clone()).filter(|p| tokened(p)));
        names.extend(staged.old_aside.as_ref().map(|(p, _)| p.clone()).filter(|p| tokened(p)));
        let mut listed: Vec<Deleted> = Vec::new();
        for p in names {
            if let Ok(id) = self.fs.identity(&p) { listed.push(Deleted { path: p, id }); }
        }
        if unconfirmed {
            if let Some(placed) = &staged.placed {
                if let (Some(id), Ok(seen)) = (placed.id, self.fs.identity(&placed.path)) {
                    if super::super::fs::is_file(&id, &seen) { listed.push(Deleted { path: placed.path.clone(), id }); }
                }
            }
        }
        if listed.is_empty() { return; }
        self.placer.list(&target, listed.clone());
        for d in listed {
            let role = if tokened(&d.path) { Role::Place } else { Role::Final };
            self.st(Step::DeleteChecked, Some(role));
            match self.fs.delete_checked(&d.path, &d.id) {
                Ok(true) => {}
                Ok(false) => log!("snapflare: {} changed on the destination and was left", d.path.display()),
                Err(e) => log!("snapflare: left {} on the destination: {e}", d.path.display()),
            }
        }
    }

    /// Discard: our names on the destination, then every local file of the
    /// piece in hand on (the finished copy, the recorded parts, the role
    /// files), then the entry cleared. What earlier pieces placed stays.
    fn discard(&mut self, unconfirmed: bool) -> Result<(), Halt> {
        self.delete_on_dest(unconfirmed);
        let e = self.e().clone();
        let dest = self.target().final_path.parent().map(Path::to_path_buf);
        for r in super::super::recover::live_refs(&e) {
            if r.path.parent().map(Path::to_path_buf) == dest || !self.ours(&r) { continue; }
            self.st(Step::DeleteWork, Some(role_of_path(&r.path)));
            if let Err(why) = self.fs.delete(&r.path) { log!("snapflare: a discarded recording's {} was left: {why}", r.path.display()); }
        }
        self.jw(Step::ClearEntry, |_| true)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use sha2::{Digest as _, Sha256};
    use snapflare_core::record::journal::{Answer, EndKind, Entry, FileRef, FinishFormat, GifHand, SavedPiece};
    use snapflare_core::run::{DestKind, Named, NetProtocol, PlaceCap, Placed, RunToken, StagedState};
    use snapflare_platform::child_api::{ExitFlag, StateDir};

    use crate::record::close::finish::{Finished, Finisher, Scanned};
    use crate::record::close::fs::RealFs;
    use crate::record::close::journal::{JournalStore as _, RealJournal};
    use crate::record::close::recover::StagedPlacer;

    const RUN: RunToken = RunToken::from_raw(0xac7);
    const ID: &str = "00000000000000000000000000000ac7";
    const BYTES: &[u8] = b"the whole recording, finished";

    /// A parked entry is placed, never finished again: no FFmpeg runs.
    struct NoFinish;

    impl Finisher for NoFinish {
        fn room(&mut self, _: &mut dyn CloseFs, _: &[PathBuf], _: &Path) -> bool { true }
        fn scan(&mut self, _: &mut dyn CloseFs, _: &[PathBuf], _: Option<std::time::Duration>) -> Scanned {
            Scanned::NoFrames
        }
        fn finish(&mut self, _: &mut dyn CloseFs, _: &[PathBuf], _: &Path, _: &Path, _: FinishFormat) -> Finished {
            Finished::Done
        }
        fn gif(&mut self, _: &mut dyn CloseFs, _: &[PathBuf], _: &Path, _: &Path, _: GifHand) -> Finished { Finished::Done }
    }

    /// A recording parked on the person on a NAS stand-in: its finished copy
    /// and its recorded part kept on this computer, and at its final's name
    /// `there` (a torn final for `NotConfirmed`, the person's edit for
    /// `ChangedBeforeCheck`).
    struct Bed {
        dir: PathBuf,
        state: StateDir,
        dest: PathBuf,
        fin: PathBuf,
        rec: PathBuf,
        final_path: PathBuf,
    }

    fn make(tag: &str, parked: Parked, there: &[u8]) -> Bed {
        let dir = std::env::temp_dir().join(format!("sf-act-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let state = crate::state::at(&dir.join("state")).unwrap();
        let work = dir.join("state").join("rec-work");
        std::fs::create_dir_all(&work).unwrap();
        let exit = ExitFlag::default();
        let mut fs = RealFs::new(&exit);
        let fin = work.join(format!("{RUN}.{ID}-fin-1.mp4"));
        let rec = work.join(format!("{RUN}.{ID}-rec1.mkv"));
        std::fs::write(&fin, BYTES).unwrap();
        std::fs::write(&rec, b"the recorded part").unwrap();
        let tokened = |fs: &mut RealFs<'_>, p: &Path| FileRef { id: Some(fs.identity(p).unwrap()), ..FileRef::tokened(p.to_path_buf()) };
        let final_path = dest.join("clip.mp4");
        std::fs::write(&final_path, there).unwrap();
        let id = fs.identity(&final_path).unwrap();
        let sha256: [u8; 32] = Sha256::digest(BYTES).into();
        let placed = Placed { path: final_path.clone(), mtime: id.modified, len: id.len, sha256, id: Some(id) };
        let named = Named { target: dest.join(format!("clip.mp4.{RUN}-00000000-0000000000000007.snapflare-place-part")),
                            final_path: final_path.clone(), len: BYTES.len() as u64, sha256, nonce: 7 };
        let read_back_failed = if parked == Parked::NotConfirmed { 2 } else { 0 };
        let staged = StagedState { named: Some(named), placed: Some(placed), read_back_failed, ..StagedState::default() };
        let volume = crate::state::work_place(&state, &dest).unwrap().dest().clone();
        let target = StagedTarget { final_path: final_path.clone(), cap: PlaceCap::Rename, same_volume: false, item: 0,
                                    dest: snapflare_core::run::DestVolume { kind: DestKind::Network { protocol: NetProtocol::Smb }, ..volume } };
        let entry = Entry {
            id: ID.into(), run: RUN, format: FinishFormat::Mp4, fps: 30, go_us: None, kbps: 160, base: dest.join("clip"),
            place: EntryPlace::Staged { target: Box::new(target), work: work.clone() }, phase: JournalPhase::Placing, cur: 0,
            pieces: vec![vec![tokened(&mut fs, &rec)]], placeholder: None, part: Some(tokened(&mut fs, &fin)),
            roles: Vec::new(), final_path: Some(final_path.clone()), final_id: None, piece_stem: None, attempts: 1,
            scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(),
            undeleted: Vec::new(), parked: Some(parked), keeping: None, staged: Some(staged), any_video: true,
            left: Vec::new(), answer: None, delivered: false, rev: 3, starts: 0, gif: None,
        };
        journal(&state).put(ID, Some(&entry)).unwrap();
        Bed { dir, state, dest, fin, rec, final_path }
    }

    fn journal(state: &StateDir) -> RealJournal {
        RealJournal::at(state.path().join("journal").join(format!("{RUN}.json"))).unwrap()
    }

    /// The pick on the bed's entry, on a worker thread as the `Remux` job
    /// runs it.
    fn pick(bed: &Bed, pick: Pick) -> Acted {
        let state_path = bed.state.path().to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        snapflare_platform::wake::start_named("work-test", snapflare_platform::wake::Body::new(move |_| {
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let state = crate::state::at(&state_path).unwrap();
                let exit = ExitFlag::default();
                let mut fs = RealFs::new(&exit);
                let mut journal = journal(&state);
                let entry = journal.get(ID).expect("journaled");
                let mut placer = StagedPlacer { state: &state, exit: &exit, run: RUN };
                Close::new(&mut fs, &mut journal, &mut NoFinish, &mut placer, entry).act(pick, &mut |_| {})
            }));
            let _ = tx.send(ran);
        })).unwrap();
        match rx.recv_timeout(std::time::Duration::from_secs(120)).expect("the pick ended") {
            Ok(acted) => acted,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(folder).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    fn saved(path: &Path) -> Acted {
        Acted::Ran(Outcome::Answered(Answer::Saved {
            pieces: vec![SavedPiece { path: Some(path.to_path_buf()), kind: EndKind::Finished }], left: Vec::new() }))
    }

    fn done(bed: Bed) {
        drop(bed.state);
        let _ = std::fs::remove_dir_all(&bed.dir);
    }

    /// Try again reads the torn final back, places once more, reads it
    /// back equal, and only then deletes the copies on this computer.
    #[test]
    fn try_again_places_once_more_and_deletes_the_local_copy_after_its_read_back() {
        let bed = make("again", Parked::NotConfirmed, b"THE TORN RECORDING, FINISHED");
        assert_eq!(pick(&bed, Pick::TryAgain), saved(&bed.final_path));
        assert_eq!(std::fs::read(&bed.final_path).unwrap(), BYTES, "the final whole");
        assert_eq!(names(&bed.dest), ["clip.mp4"], "nothing of ours left beside it");
        assert!(!bed.fin.exists() && !bed.rec.exists(), "the local copies go once the final is read back");
        assert!(journal(&bed.state).get(ID).is_none(), "the entry cleared");
        done(bed);
    }

    /// Discard deletes the copies on this computer and closes the entry;
    /// the unconfirmed final stays unless the person said to delete it too.
    #[test]
    fn discard_deletes_the_local_copy_and_the_unconfirmed_final_only_when_asked() {
        for delete_unconfirmed in [false, true] {
            let bed = make(&format!("discard-{delete_unconfirmed}"), Parked::NotConfirmed, b"THE TORN RECORDING, FINISHED");
            assert_eq!(pick(&bed, Pick::Discard { delete_unconfirmed }), Acted::Discarded);
            assert!(!bed.fin.exists() && !bed.rec.exists(), "{delete_unconfirmed}");
            assert_eq!(bed.final_path.exists(), !delete_unconfirmed);
            assert!(journal(&bed.state).get(ID).is_none());
            if delete_unconfirmed {
                let places = bed.state.path().join("places");
                assert_eq!(names(&places).len(), 1, "the final's delete listed first");
            }
            done(bed);
        }
    }

    /// Save to another folder places the copy there under its own name, and
    /// leaves the unconfirmed final on the first drive as the person's.
    #[test]
    fn save_elsewhere_places_in_the_new_folder() {
        let bed = make("elsewhere", Parked::NotConfirmed, b"THE TORN RECORDING, FINISHED");
        let other = bed.dir.join("other folder");
        std::fs::create_dir_all(&other).unwrap();
        let (dest, cap, same_volume) = match crate::state::work_place(&bed.state, &other).unwrap() {
            snapflare_core::run::WorkPlace::InPlace { dest, cap } => (dest, cap, false),
            snapflare_core::run::WorkPlace::Staged { dest, cap, same_volume, .. } => (dest, cap, same_volume),
        };
        let target = StagedTarget { final_path: other.join("clip.mp4"), dest, cap, same_volume, item: 0 };
        assert_eq!(pick(&bed, Pick::SaveElsewhere(Box::new(target))), saved(&other.join("clip.mp4")));
        assert_eq!(std::fs::read(other.join("clip.mp4")).unwrap(), BYTES);
        assert_eq!(std::fs::read(&bed.final_path).unwrap(), b"THE TORN RECORDING, FINISHED", "the first drive's file is left");
        assert!(!bed.fin.exists() && !bed.rec.exists());
        assert!(journal(&bed.state).get(ID).is_none());
        done(bed);
    }

    /// Put it back lands at the next free name, the person's file at the
    /// final's name left as it is; Discard on the same park keeps the
    /// person's file too.
    #[test]
    fn put_back_lands_at_the_next_free_name() {
        let bed = make("putback", Parked::ChangedBeforeCheck, b"the person's own edit");
        let next = bed.dest.join("clip (2).mp4");
        assert_eq!(pick(&bed, Pick::PutBack), saved(&next));
        assert_eq!(std::fs::read(&next).unwrap(), BYTES);
        assert_eq!(std::fs::read(&bed.final_path).unwrap(), b"the person's own edit");
        assert_eq!(names(&bed.dest), ["clip (2).mp4", "clip.mp4"]);
        assert!(!bed.fin.exists() && !bed.rec.exists());
        done(bed);

        let bed = make("cbc-discard", Parked::ChangedBeforeCheck, b"the person's own edit");
        assert_eq!(pick(&bed, Pick::Discard { delete_unconfirmed: true }), Acted::Discarded);
        assert_eq!(std::fs::read(&bed.final_path).unwrap(), b"the person's own edit", "a changed final is never ours to delete");
        assert!(!bed.fin.exists());
        done(bed);
    }

    /// A pick its park does not offer changes nothing.
    #[test]
    fn a_pick_the_park_does_not_offer_changes_nothing() {
        let bed = make("offers", Parked::ChangedBeforeCheck, b"the person's own edit");
        let before = journal(&bed.state).get(ID);
        assert_eq!(pick(&bed, Pick::TryAgain), Acted::NotOffered(Some(Parked::ChangedBeforeCheck)));
        assert_eq!(journal(&bed.state).get(ID), before);
        assert!(bed.fin.exists() && bed.rec.exists());
        done(bed);
        let bed = make("offers-nc", Parked::NotConfirmed, b"THE TORN RECORDING, FINISHED");
        assert_eq!(pick(&bed, Pick::PutBack), Acted::NotOffered(Some(Parked::NotConfirmed)));
        assert!(bed.fin.exists());
        done(bed);
    }
}
