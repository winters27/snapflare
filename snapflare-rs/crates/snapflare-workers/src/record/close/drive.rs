//! The close of one recording: each piece scanned, finished and placed (or
//! kept as its MKV), its work files listed and deleted, and the one answer
//! sent, every step journaled first so a crash at any point leaves a
//! playable MKV or a finished file, never neither.
//!
//! The steps and their order are the crash model's (`V-crash-model.py`,
//! `drive_body` and what it calls): every journal write, file step and send
//! runs through `close::step`. A piece is closed by three writes (the move's
//! `RecordRenamed`, the deletes' `RecordWorkDeleted`, the `ClosePiece` that
//! puts the next piece in hand) and the last close carries the answer.

use std::io;
use std::path::{Path, PathBuf};

use snapflare_core::log;
use snapflare_core::record::journal::{
    progress, stem_of, with_ext, Answer, EndKind, Entry, EntryPlace, FileRef, JournalPhase, KeepStep, Keeping, Parked,
    PieceStem, SavedPiece,
};
use snapflare_core::run::{MoveAnswer, PlaceAnswer, StagedTarget, WallTime};

use super::finish::{Finished, Finisher, Scanned};
use super::fs::{is_file, CloseFs, FsError};
use super::journal::{EntryLog, JournalStore};
use super::{step, Role, Step};

/// The person's picks on a recording parked on them.
mod act;
pub use act::{Acted, Pick};

/// The staged placement of one finished file, through the entry's own log.
pub trait Placer {
    fn place(&mut self, src: &Path, target: &StagedTarget, log: &mut dyn crate::files::PlaceLog) -> PlaceAnswer;
    /// Our own names about to be deleted on `target`'s destination, listed
    /// first in a place record where its kind keeps one.
    fn list(&mut self, _target: &StagedTarget, _deleted: Vec<snapflare_core::run::Deleted>) {}
}

/// A placer for a close that has no staged destination.
pub struct NoPlacer;

impl Placer for NoPlacer {
    fn place(&mut self, _: &Path, _: &StagedTarget, _: &mut dyn crate::files::PlaceLog) -> PlaceAnswer {
        PlaceAnswer::FolderMissing
    }
}

/// How a close ended this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The answer was sent.
    Answered(Answer),
    /// Parked for a retry, the files safe.
    Parked(Parked),
    /// Our own stop cut it; the files stay for the next start.
    Stopped,
    /// The journal could not be written; nothing after the last write ran.
    Unwritable(String),
}

/// A step's end: go on with the piece in hand, or end this job.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Go {
    On,
    Stop,
}

/// A journal write failed: the job ends where it is.
struct Halt(String);

type R = Result<Go, Halt>;

/// What one job remembers outside the journal: deletes it retried, deletes
/// refused since the last write, a phase hint, whether a piece held video
/// under one frame, and whether this job itself journaled the GIF's runs as
/// next.
#[derive(Default)]
struct Mem {
    removed: Vec<FileRef>,
    add_und: Vec<FileRef>,
    any_video: bool,
    hint: Option<JournalPhase>,
    gif_fresh: bool,
}

/// The pushes one run gives an entry that parked or left something.
const PUSHES: usize = 8;

/// One recording's close.
pub struct Close<'a> {
    pub fs: &'a mut dyn CloseFs,
    pub journal: &'a mut dyn JournalStore,
    pub finisher: &'a mut dyn Finisher,
    pub placer: &'a mut dyn Placer,
    e: Option<Entry>,
    id: String,
    mem: Mem,
    sent: Option<Answer>,
    /// This run already sent the entry's answer: a later job sends no
    /// repeat.
    pub already_sent: bool,
    stopped: bool,
    del_busy: bool,
    del_err: bool,
}

impl<'a> Close<'a> {
    pub fn new(fs: &'a mut dyn CloseFs, journal: &'a mut dyn JournalStore, finisher: &'a mut dyn Finisher,
               placer: &'a mut dyn Placer, entry: Entry) -> Close<'a> {
        let id = entry.id.clone();
        finisher.begin(&entry);
        Close { fs, journal, finisher, placer, e: Some(entry), id, mem: Mem::default(), sent: None,
                already_sent: false, stopped: false, del_busy: false, del_err: false }
    }

    /// The entry as journaled now (`None` once cleared).
    pub fn entry(&self) -> Option<&Entry> { self.e.as_ref() }

    /// One job of the entry: the work its journal says is next, until it
    /// parks, stops or sends its answer. A later start's recovery runs one
    /// per entry in turn, push by push.
    pub fn job(&mut self) -> Result<(), String> { self.drive().map_err(|Halt(why)| why) }

    /// The answer this close sent.
    pub fn answered(&self) -> Option<&Answer> { self.sent.as_ref() }

    /// Our own stop cut the close.
    pub fn stopped(&self) -> bool { self.stopped }

    /// A journal write of the entry outside its jobs (a recovery start's).
    pub(crate) fn write(&mut self, s: Step, f: impl FnOnce(&mut Entry)) -> Result<(), String> {
        self.jw(s, |x| {
            f(x);
            false
        }).map_err(|Halt(why)| why)
    }

    /// Whether a file the entry names is ours now.
    pub(crate) fn owns(&mut self, r: &FileRef) -> bool { self.ours(r) }

    /// Whether a path is there now.
    pub(crate) fn there(&mut self, path: &Path) -> bool { self.exists(path) }

    /// Runs the close, pushing it again while it parked or left something:
    /// `between` runs between two pushes (time passing: a holder lets go).
    pub fn run(&mut self, between: &mut dyn FnMut(&mut dyn CloseFs)) -> Outcome {
        for _ in 0..PUSHES {
            if let Err(Halt(why)) = self.drive() { return Outcome::Unwritable(why); }
            if self.stopped { return Outcome::Stopped; }
            let Some(e) = self.e.clone() else { break };
            let again = e.parked.is_some_and(|p| !p.on_person()) || !e.undeleted.is_empty()
                || e.work_deleted.iter().any(|r| self.ours(r))
                || (e.answer.is_some() && !e.delivered);
            if !again { break; }
            // time passes before the next push: a holder lets go
            between(&mut *self.fs);
        }
        match (&self.sent, self.e.as_ref()) {
            (Some(answer), _) => Outcome::Answered(answer.clone()),
            (None, Some(e)) => Outcome::Parked(e.parked.unwrap_or(Parked::PlacementBusy)),
            (None, None) => Outcome::Stopped,
        }
    }

    // ---- steps, names and identity -----------------------------------------------------------------------------

    /// The point before a step: the crash hook, then the step in hand made
    /// known to the volumes.
    fn st(&mut self, s: Step, role: Option<Role>) {
        step(s, role);
        self.fs.at_step(s);
    }

    fn e(&self) -> &Entry { self.e.as_ref().expect("an entry in hand") }

    fn staged(&self) -> bool { matches!(self.e().place, EntryPlace::Staged { .. }) }

    fn ext(&self) -> &'static str { self.e().ext() }

    /// A tokened work name: beside `final_path` in the one grammar when
    /// `InPlace`, else in the work folder by the entry and the piece.
    fn work_name(&self, final_path: &Path, kind: &str) -> PathBuf {
        let e = self.e();
        match &e.place {
            EntryPlace::InPlace => {
                let mut name = final_path.as_os_str().to_owned();
                name.push(format!(".{}.snapflare-{kind}-part", e.run));
                PathBuf::from(name)
            }
            EntryPlace::Staged { work, .. } => {
                let ext = if kind == "fin" || kind == "vgif" { self.ext().trim_start_matches('.') } else { "txt" };
                work.join(format!("{}.{}-{kind}-{}.{ext}", e.run, e.id, e.cur + 1))
            }
        }
    }

    /// The piece's finish part: V's GIF part while the GIF is still to be
    /// made.
    fn fin_of(&self, final_path: &Path) -> PathBuf {
        self.work_name(final_path, if self.e().gif_on().is_some() { "vgif" } else { "fin" })
    }
    fn role_of(&self, final_path: &Path) -> PathBuf { self.work_name(final_path, "join1") }
    fn hold_of(&self, final_path: &Path) -> PathBuf { self.work_name(final_path, "hold") }

    fn exists(&mut self, path: &Path) -> bool { self.fs.exists(path).unwrap_or(false) }

    /// A file the entry names is ours: a tokened name by its name, a final
    /// name only by its journaled identity.
    fn ours(&mut self, r: &FileRef) -> bool {
        if r.tokened { return self.exists(&r.path); }
        let Some(want) = r.id else { return false };
        self.fs.identity(&r.path).is_ok_and(|seen| is_file(&want, &seen))
    }

    fn len_of(&mut self, path: &Path) -> u64 { self.fs.identity(path).map_or(0, |i| i.len) }

    /// `r` with the identity its file has now.
    fn stamp(&mut self, r: &FileRef) -> FileRef {
        match self.fs.identity(&r.path) {
            Ok(id) => r.stamped(id),
            Err(_) => r.clone(),
        }
    }

    fn in_work_deleted(e: &Entry, r: &FileRef) -> bool { e.work_deleted.iter().any(|w| w.same(r)) }

    /// A free stem for a new piece or a collision: `<base> (n)` from 2, taken
    /// by no name the entry or another journaled recording holds and by no
    /// file whose name starts with it.
    fn claim_stem(&mut self, extra: &[PathBuf]) -> PathBuf {
        let e = self.e().clone();
        let mut taken = e.stems();
        taken.extend(extra.iter().cloned());
        taken.extend(self.journal.other_stems(&self.id));
        let name = e.base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = e.base.parent().map(Path::to_path_buf).unwrap_or_default();
        for n in 2u32.. {
            let stem = folder.join(format!("{name} ({n})"));
            if taken.contains(&stem) { continue; }
            if self.any_named(&stem) { continue; }
            return stem;
        }
        unreachable!("a free stem")
    }

    /// Whether a file at `stem.<anything>` is there now: the two final
    /// names and every tokened name of the stem.
    fn any_named(&mut self, stem: &Path) -> bool {
        [".mp4", ".mkv", ".gif"].iter().any(|ext| self.exists(&with_ext(stem, ext)))
    }

    // ---- journal writes ----------------------------------------------------------------------------------------

    /// One journal write: `f` changes a copy of the entry (true clears it).
    /// A delete no sync has made durable is synced first, so a power cut can
    /// never bring back a file the journal no longer names.
    fn jw(&mut self, s: Step, f: impl FnOnce(&mut Entry) -> bool) -> Result<(), Halt> {
        let old = self.e().clone();
        let mut new = old.clone();
        let clear = f(&mut new);
        new.rev = old.rev + 1;
        // any step forward ends a run of crashed starts
        if progress(&new) > progress(&old) { new.starts = 0; }
        let pending = self.fs.pending_deletes();
        if !pending.is_empty() {
            self.st(Step::SyncDeletes, None);
            for folder in pending {
                if let Err(e) = self.fs.sync_folder(&folder) { log!("snapflare: a recording's folder sync: {e}"); }
            }
        }
        self.st(s, None);
        let put = if clear { None } else { Some(&new) };
        self.journal.put(&self.id, put).map_err(|e: io::Error| Halt(e.to_string()))?;
        self.e = (!clear).then_some(new);
        Ok(())
    }

    /// The deletes this job retried and refused, folded into a write.
    fn apply_mem(mem: &mut Mem, x: &mut Entry) {
        x.undeleted.retain(|u| !mem.removed.iter().any(|r| r.same(u)));
        for u in mem.add_und.drain(..) {
            if !x.undeleted.iter().any(|v| v.same(&u)) { x.undeleted.push(u); }
        }
        mem.removed.clear();
    }

    /// A write that also folds in this job's deletes.
    fn jwm(&mut self, s: Step, f: impl FnOnce(&mut Entry)) -> Result<(), Halt> {
        let mut mem = std::mem::take(&mut self.mem);
        let done = self.jw(s, |x| {
            f(x);
            Self::apply_mem(&mut mem, x);
            false
        });
        self.mem.any_video |= mem.any_video;
        self.mem.hint = self.mem.hint.or(mem.hint);
        self.mem.gif_fresh |= mem.gif_fresh;
        done
    }

    fn park_busy(&mut self) -> R {
        self.jwm(Step::ParkBusy, |x| x.parked = Some(Parked::PlacementBusy))?;
        Ok(Go::Stop)
    }

    /// A park on the person's answer, the local copy kept.
    fn park_person(&mut self, s: Step, why: Parked) -> R {
        if self.e().parked != Some(why) { self.jwm(s, |x| x.parked = Some(why))?; }
        Ok(Go::Stop)
    }

    fn park_missing(&mut self) -> R {
        if self.e().parked != Some(Parked::FolderMissing) {
            self.jw(Step::ParkFolderMissing, |x| {
                x.parked = Some(Parked::FolderMissing);
                false
            })?;
        }
        Ok(Go::Stop)
    }

    /// Our own stop cut the attempt in hand: it is redone under its own
    /// number at the next start.
    fn interrupted(&mut self) -> R {
        self.jw(Step::RecordInterrupted, |x| {
            x.interrupted = true;
            false
        })?;
        self.stopped = true;
        Ok(Go::Stop)
    }

    fn leftovers(&mut self) -> bool {
        let e = self.e().clone();
        let und = e.undeleted.iter().any(|u| !self.mem.removed.iter().any(|r| r.same(u)));
        und || e.work_deleted.iter().any(|r| self.ours(r))
    }

    // ---- deletes -----------------------------------------------------------------------------------------------

    /// Deletes a file the entry names by identity: a tokened name by its
    /// name under `s`, a final name by the checked handle's one step. True
    /// when it was ours and is gone.
    fn delete_ref(&mut self, r: &FileRef, s: Step) -> bool {
        if !self.exists(&r.path) { return true; }
        if !r.tokened {
            self.st(Step::DeleteChecked, Some(Role::Final));
            // (the step it serves is the one in hand for another program:
            // the placeholder's own delete before the move is DeleteChecked)
            if s != Step::DeleteChecked { self.fs.at_step(s); }
            let Some(want) = r.id else { return false };
            return match self.fs.delete_checked(&r.path, &want) {
                Ok(gone) => gone,
                Err(FsError::Busy) => {
                    self.del_busy = true;
                    false
                }
                Err(FsError::Io(why)) => {
                    log!("snapflare: a recording's checked delete: {why}");
                    self.del_err = true;
                    false
                }
                Err(_) => false,
            };
        }
        self.st(s, Some(role_of_path(&r.path)));
        self.fs.delete(&r.path).is_ok()
    }

    // ---- one job -----------------------------------------------------------------------------------------------

    fn drive(&mut self) -> Result<(), Halt> {
        if self.e.is_none() { return Ok(()); }
        self.mem = Mem::default();
        let e = self.e().clone();
        if matches!(e.place, EntryPlace::InPlace) {
            // the recordings folder's volume away: the files wait for it
            let folder = e.base.parent().map(Path::to_path_buf).unwrap_or_default();
            if !self.fs.reachable(&folder) {
                self.park_missing()?;
                return Ok(());
            }
        }
        // the person's to answer (Put it back, Discard)
        if e.parked == Some(Parked::ChangedBeforeCheck) && e.answer.is_none() { return Ok(()); }
        let in_hand: Vec<FileRef> = e.pieces.get(e.cur).cloned().unwrap_or_default();
        for r in &e.work_deleted {
            // the piece in hand's own parts go only by its phase's own step
            if in_hand.iter().any(|h| h.same(r)) { continue; }
            if self.ours(r) { self.delete_ref(r, Step::DeleteWorkDeleted); }
        }
        for r in &e.undeleted {
            if !self.ours(r) {
                self.mem.removed.push(r.clone());
                continue;
            }
            self.st(Step::RetryUndeleted, Some(role_of_path(&r.path)));
            if self.fs.delete(&r.path).is_ok() { self.mem.removed.push(r.clone()); }
        }
        for _ in 0..300 {
            let Some(e) = self.e.clone() else { return Ok(()) };
            if let Some(answer) = e.answer.clone() {
                if !e.delivered {
                    if self.sent.is_none() && !self.already_sent {
                        self.st(Step::SendAnswer, None);
                        self.sent = Some(answer);
                    }
                    if self.leftovers() {
                        self.jwm(Step::RecordDelivered, |x| x.delivered = true)?;
                    } else {
                        self.jw(Step::RecordDelivered, |_| true)?;
                    }
                    return Ok(());
                }
                if !self.leftovers() {
                    self.jw(Step::ClearEntry, |_| true)?;
                } else if !self.mem.removed.is_empty() {
                    self.jwm(Step::RecordDelivered, |_| {})?;
                }
                return Ok(());
            }
            super::piece_in_hand(&self.id, e.cur);
            let mut phase = self.mem.hint.take().unwrap_or(e.phase);
            if phase == JournalPhase::Renamed && e.final_path.is_none() { phase = JournalPhase::Remuxing; }
            let go = match phase {
                JournalPhase::Placing | JournalPhase::Copying => self.placing()?,
                JournalPhase::Keeping => self.keeping()?,
                JournalPhase::Renamed => self.renamed()?,
                _ => self.attempt()?,
            };
            if go == Go::Stop || self.stopped { return Ok(()); }
        }
        log!("snapflare: a recording's close made no progress");
        Ok(())
    }

    // ---- an attempt --------------------------------------------------------------------------------------------

    fn attempt(&mut self) -> R {
        let e = self.e().clone();
        if e.gif.is_some_and(|g| g.ready || g.placing) && !self.mem.gif_fresh { self.clear_gif_ready()?; }
        let e = self.e().clone();
        let i = e.cur;
        // the stale finish part and role files of a crashed attempt
        if let Some(part) = e.part.clone().filter(|p| self.ours(p)) {
            self.st(Step::DeletePart, Some(role_of_path(&part.path)));
            if self.fs.delete(&part.path).is_err() { let s = self.stamp(&part); self.mem.add_und.push(s); }
        }
        for r in &e.roles {
            if self.ours(r) {
                self.st(Step::DeleteRoleFile, Some(Role::Role));
                if self.fs.delete(&r.path).is_err() { let s = self.stamp(r); self.mem.add_und.push(s); }
            }
        }
        let parts = e.pieces[i].clone();
        let live: Vec<FileRef> = parts.iter().filter(|r| self.ours(r) && self.len_of(&r.path) > 0).cloned().collect();
        if live.is_empty() {
            if parts.iter().any(|r| r.len > 0 && !Self::in_work_deleted(&e, r)) { return self.rule_b(None); }
            return self.close_empty(Scanned::NoFrames);
        }
        let paths: Vec<PathBuf> = live.iter().map(|r| r.path.clone()).collect();
        let out_folder = match &e.place {
            EntryPlace::InPlace => e.base.parent().map(Path::to_path_buf).unwrap_or_default(),
            EntryPlace::Staged { work, .. } => work.clone(),
        };
        if !self.finisher.room(&mut *self.fs, &paths, &out_folder) { return self.raw_end(EndKind::FreeSpace); }
        let excused = e.interrupted;
        if e.attempts >= 2 && !excused { return self.raw_end(EndKind::RawMkv); }
        // the names this attempt makes, if a live child's refusal left them
        if let Some(stem) = e.stem_in_hand() {
            let final_path = e.final_of(&stem);
            let mine = [self.fin_of(&final_path), self.role_of(&final_path)];
            let listed: Vec<FileRef> = e.undeleted.iter().chain(&self.mem.add_und).cloned().collect();
            for u in listed {
                if !u.tokened || !mine.contains(&u.path) || self.mem.removed.iter().any(|r| r.same(&u)) { continue; }
                if !self.ours(&u) { continue; }
                self.st(Step::RetryUndeleted, Some(role_of_path(&u.path)));
                if self.fs.delete(&u.path).is_ok() {
                    if let Some(at) = self.mem.add_und.iter().position(|a| a.same(&u)) {
                        self.mem.add_und.remove(at);
                    } else {
                        self.mem.removed.push(u);
                    }
                } else {
                    return self.park_busy();
                }
            }
        }
        self.jwm(Step::CountAttempt, |x| {
            if excused { x.interrupted = false } else { x.attempts += 1 }
            x.scan = true;
            x.part = None;
            x.roles.clear();
            x.parked = None;
        })?;
        self.st(Step::ScanParts, None);
        // The countdown's go cuts only the recording's first piece; a later
        // piece starts where its first part does.
        let go = if i == 0 { e.go_us.map(std::time::Duration::from_micros) } else { None };
        match self.finisher.scan(&mut *self.fs, &paths, go) {
            Scanned::Frames => {}
            Scanned::Unreadable => return self.raw_end(EndKind::RawMkv),
            Scanned::Stopped => return self.interrupted(),
            kind => return self.close_empty(kind),
        }
        let e = self.e().clone();
        let reserved = e.placed.is_empty();
        let stem = match (&e.piece_stem, reserved) {
            (Some(ps), _) => ps.stem.clone(),
            (None, true) => e.base.clone(),
            (None, false) => self.claim_stem(&[]),
        };
        let final_path = e.final_of(&stem);
        let fresh = !(stem == e.base && reserved) && e.piece_stem.is_none();
        let gone = parts.iter().filter(|r| r.len > 0 && !Self::in_work_deleted(&e, r)).filter(|r| !self.ours(r)).count();
        let (fin, role, hold) = (self.fin_of(&final_path), self.role_of(&final_path), self.hold_of(&final_path));
        let staged = self.staged();
        self.jwm(Step::PieceStart, |x| {
            x.gone = u32::try_from(gone).unwrap_or(u32::MAX);
            // A cleared GIF hand-off listed an earlier attempt's files under
            // these same names (the work names carry the entry's run), and
            // they are gone: the names are this attempt's now.
            x.work_deleted.retain(|r| !(r.tokened && (r.path == fin || r.path == role)));
            x.part = Some(FileRef::tokened(fin));
            x.roles = vec![FileRef::tokened(role)];
            x.scan = false;
            if fresh {
                let hold = (!staged).then(|| FileRef::tokened(hold));
                x.piece_stem = Some(PieceStem { stem, claimed_at: WallTime::now(), hold });
            }
        })?;
        if self.e().piece_stem.is_some() && self.make_placeholder()? == Go::Stop { return Ok(Go::Stop); }
        let e = self.e().clone();
        let final_path = e.final_of(&e.stem_in_hand().unwrap_or(e.base.clone()));
        let fin = e.part.clone().expect("the part, journaled");
        let role = e.roles[0].clone();
        let gif = e.gif_on();
        if gif.is_some() {
            // the GIF's runs journaled as next before its part is made: a
            // later job that finds them so clears them with what it deletes
            self.st(Step::CreateRoleFile, Some(Role::Role));
            let _ = self.fs.create_new(&role.path);
            self.jw(Step::RecordGifReady, |x| {
                if let Some(g) = x.gif.as_mut() { g.ready = true; }
                false
            })?;
            self.mem.gif_fresh = true;
        }
        self.st(Step::CreatePart, Some(role_of_path(&fin.path)));
        let fid = match self.fs.create_new(&fin.path) {
            Ok(id) => id,
            Err(why) => {
                log!("snapflare: a recording's finish part: {why}");
                self.jwm(Step::RecordFailure, |x| {
                    x.part = None;
                    x.scan = false;
                })?;
                return Ok(Go::On);
            }
        };
        let fin = fin.stamped(fid);
        let stamped = fin.clone();
        self.jwm(Step::RecordPartId, |x| x.part = Some(stamped))?;
        if let Some(g) = gif {
            self.st(Step::RunGif, None);
            match self.finisher.gif(&mut *self.fs, &paths, &role.path, &fin.path, g) {
                Finished::Done => {}
                Finished::Stopped => return self.interrupted(),
                Finished::Failed(why) => {
                    // the GIF is given up: the next attempt finishes the MP4
                    log!("snapflare: a recording's GIF failed, so it is kept as an MP4: {why}");
                    self.st(Step::DeletePart, Some(Role::Gif));
                    let _ = self.fs.delete(&fin.path);
                    self.jwm(Step::RecordGifFailed, |x| {
                        if let Some(g) = x.gif.as_mut() {
                            g.failed = true;
                            g.ready = false;
                        }
                        x.part = None;
                    })?;
                    self.mem.gif_fresh = false;
                    return Ok(Go::On);
                }
            }
        } else {
            self.st(Step::CreateRoleFile, Some(Role::Role));
            let _ = self.fs.create_new(&role.path);
            self.st(Step::RunFinish, None);
            match self.finisher.finish(&mut *self.fs, &paths, &role.path, &fin.path, e.format) {
                Finished::Done => {}
                Finished::Stopped => return self.interrupted(),
                Finished::Failed(why) => {
                    log!("snapflare: a recording's finish failed: {why}");
                    self.st(Step::DeletePart, Some(Role::Fin));
                    if self.fs.delete(&fin.path).is_err() { let s = self.stamp(&fin); self.mem.add_und.push(s); }
                    if self.ours(&role) {
                        self.st(Step::DeleteRoleFile, Some(Role::Role));
                        let _ = self.fs.delete(&role.path);
                    }
                    self.jwm(Step::RecordFailure, |x| {
                        x.part = None;
                        x.roles.clear();
                        x.scan = false;
                    })?;
                    return Ok(Go::On);
                }
            }
        }
        self.st(Step::SyncPart, Some(role_of_path(&fin.path)));
        if let Err(why) = self.fs.flush(&fin.path) { log!("snapflare: a recording's finish part flush: {why}"); }
        let folder = self.fs.folder_key(&fin.path);
        let _ = self.fs.sync_folder(&folder);
        let fin_id = fin.id;
        self.jw(Step::RecordPlacing, |x| {
            x.phase = JournalPhase::Placing;
            x.final_path = Some(final_path);
            x.final_id = fin_id;
            if let Some(g) = x.gif.as_mut().filter(|g| !g.failed) { g.placing = true; }
            false
        })?;
        Ok(Go::On)
    }

    /// A GIF hand-off a crashed job left (its runs next, or its part being
    /// placed): cleared in the write that lists the role files and the GIF
    /// part it deletes, so the redo makes them afresh and spends an attempt.
    fn clear_gif_ready(&mut self) -> Result<(), Halt> {
        let e = self.e().clone();
        let drop: Vec<FileRef> = e.roles.iter().chain(e.part.iter()).filter(|r| self.ours(r)).cloned().collect();
        let listed = drop.clone();
        self.jwm(Step::ClearGifReady, |x| {
            if let Some(g) = x.gif.as_mut() {
                g.ready = false;
                g.placing = false;
            }
            for r in listed {
                if !Self::in_work_deleted(x, &r) { x.work_deleted.push(r); }
            }
            x.part = None;
            x.roles.clear();
            x.phase = JournalPhase::Remuxing;
            x.final_path = None;
            x.final_id = None;
        })?;
        for r in &drop {
            if self.ours(r) { self.delete_ref(r, Step::DeleteWork); }
        }
        Ok(())
    }

    /// The placeholder `final` names, as a final-name ref with the identity
    /// to check.
    fn placeholder_ref(&self, final_path: &Path) -> Option<FileRef> {
        let e = self.e();
        if let Some(ph) = e.placeholder.as_ref().filter(|ph| ph.path == final_path) { return Some(ph.clone()); }
        let ps = e.piece_stem.as_ref()?;
        let hold = ps.hold.as_ref()?;
        if e.final_of(&ps.stem) != final_path { return None; }
        if !hold.tokened { return Some(hold.clone()); }
        Some(FileRef::final_name(final_path.to_path_buf(), hold.id))
    }

    fn placeholder_ours(&mut self, final_path: &Path) -> bool {
        let Some(r) = self.placeholder_ref(final_path) else { return false };
        if r.id.is_none() { return false; }
        self.exists(final_path) && self.ours(&r)
    }

    /// A fresh stem's placeholder: tokened, its id journaled, then renamed
    /// onto the final name with no replace.
    fn make_placeholder(&mut self) -> R {
        for _ in 0..8 {
            let e = self.e().clone();
            let ps = e.piece_stem.clone().expect("a stem in hand");
            let final_path = e.final_of(&ps.stem);
            if self.placeholder_ours(&final_path) { return Ok(Go::On); }
            let Some(hold) = ps.hold.clone() else { return Ok(Go::On) };
            let mut made = false;
            if !self.exists(&hold.path) {
                self.st(Step::CreatePlaceholder, Some(Role::Hold));
                if self.fs.create_new(&hold.path).is_err() {
                    self.fresh_stem(None)?;
                    continue;
                }
                made = true;
            }
            let now = self.fs.identity(&hold.path).ok();
            if hold.id.is_none() || made || now.map(|i| i.file) != hold.id.map(|i| i.file) {
                let st = self.stamp(&hold);
                self.jw(Step::RecordPlaceholderId, |x| {
                    if let Some(ps) = x.piece_stem.as_mut() { ps.hold = Some(st); }
                    false
                })?;
            }
            self.st(Step::PlacePlaceholder, Some(Role::Final));
            match self.fs.move_no_replace(&hold.path, &final_path) {
                MoveAnswer::Moved => return Ok(Go::On),
                MoveAnswer::Busy => return self.park_busy(),
                MoveAnswer::SourceGone => continue,
                _ => {
                    self.fresh_stem(None)?;
                    continue;
                }
            }
        }
        log!("snapflare: a recording's placeholder kept meeting taken names");
        Ok(Go::Stop)
    }

    /// The piece in hand moves to a fresh stem, its old tokened placeholder
    /// listed and deleted.
    fn fresh_stem(&mut self, left: Option<PathBuf>) -> Result<(), Halt> {
        let stem2 = self.claim_stem(&[]);
        let e = self.e().clone();
        let old = e.piece_stem.as_ref().and_then(|ps| ps.hold.clone());
        let old_ours = old.as_ref().is_some_and(|o| o.tokened && self.ours(o));
        let final2 = e.final_of(&stem2);
        let (hold, fin, role) = (self.hold_of(&final2), self.fin_of(&final2), self.role_of(&final2));
        let old2 = old.clone();
        self.jwm(Step::RecordFreshStem, |x| {
            if let (true, Some(old)) = (old_ours, old2) { x.work_deleted.push(old); }
            x.piece_stem = Some(PieceStem { stem: stem2, claimed_at: WallTime::now(), hold: Some(FileRef::tokened(hold)) });
            x.part = Some(FileRef::tokened(fin));
            x.roles = vec![FileRef::tokened(role)];
            if let Some(left) = left { if !x.left.contains(&left) { x.left.push(left); } }
        })?;
        if let (true, Some(old)) = (old_ours, old) {
            if self.ours(&old) { self.delete_ref(&old, Step::DeleteWork); }
        }
        Ok(())
    }

    /// A piece with nothing to keep closes by its list and its close; the
    /// reserved placeholder goes with the last one when nothing was placed.
    fn close_empty(&mut self, kind: Scanned) -> R {
        let e = self.e().clone();
        let i = e.cur;
        let mut drop: Vec<FileRef> = e.pieces[i].iter().chain(&e.roles).cloned().collect();
        if e.placed.is_empty() && i + 1 == e.pieces.len() {
            if let Some(ph) = e.placeholder.clone() { drop.push(ph); }
        }
        let short = kind == Scanned::Short;
        if short { self.mem.any_video = true; }
        let listed = drop.clone();
        self.jwm(Step::RecordWorkDeleted, |x| {
            for d in listed {
                if !Self::in_work_deleted(x, &d) { x.work_deleted.push(d); }
            }
            if short { x.any_video = true; }
            x.scan = false;
        })?;
        for r in &drop {
            if self.ours(r) { self.delete_ref(r, Step::DeleteWork); }
        }
        self.close_piece(Vec::new(), Vec::new())
    }

    /// The checked output and every part of the piece in hand are gone: the
    /// piece went missing, named so in the answer.
    fn rule_b(&mut self, left: Option<PathBuf>) -> R {
        let e = self.e().clone();
        let final_path = e.final_path.clone();
        let mut drop = Vec::new();
        if let Some(f) = final_path.as_ref() {
            if self.exists(f) && self.placeholder_ours(f) {
                let r = self.stamp(&FileRef::final_name(f.clone(), None));
                drop.push(r);
            }
        }
        for r in &e.roles {
            if self.ours(r) { drop.push(r.clone()); }
        }
        if !drop.is_empty() {
            let listed = drop.clone();
            self.jwm(Step::RecordWorkDeleted, |x| x.work_deleted.extend(listed))?;
            for r in &drop {
                if self.ours(r) { self.delete_ref(r, Step::DeleteWork); }
            }
        }
        self.close_piece(vec![SavedPiece { path: final_path, kind: EndKind::Missing }], left.into_iter().collect())
    }

    /// Another program took the checked output: the piece is finished again
    /// from its parts, the redo spending the attempt back (a second loss
    /// keeps it raw).
    fn return_to_remux(&mut self) -> R {
        self.jw(Step::ReturnToRemux, |x| {
            x.redo = x.redo.saturating_add(1);
            x.attempts = if x.redo >= 2 { 2 } else { x.attempts.saturating_sub(1) };
            x.phase = JournalPhase::Remuxing;
            x.part = None;
            x.final_path = None;
            x.final_id = None;
            let hand = x.pieces[x.cur].clone();
            x.work_deleted.retain(|r| !hand.iter().any(|h| h.same(r)));
            if let Some(g) = x.gif.as_mut() {
                g.ready = false;
                g.placing = false;
            }
            false
        })?;
        Ok(Go::On)
    }

    /// The final name is another file's: a fresh stem journaled before
    /// anything moves.
    fn collide(&mut self) -> R {
        let stem = self.claim_stem(&[]);
        let e = self.e().clone();
        let final_path = e.final_of(&stem);
        let old = e.piece_stem.as_ref().and_then(|ps| ps.hold.clone()).filter(|h| h.tokened);
        let old = old.filter(|h| self.ours(h));
        let listed = old.clone();
        self.jw(Step::RecordPlacing, |x| {
            x.final_path = Some(final_path);
            x.piece_stem = Some(PieceStem { stem, claimed_at: WallTime::now(), hold: None });
            if let Some(o) = listed { x.work_deleted.push(o); }
            false
        })?;
        if let Some(o) = old {
            if self.ours(&o) { self.delete_ref(&o, Step::DeleteWork); }
        }
        Ok(Go::On)
    }

    // ---- placement ---------------------------------------------------------------------------------------------

    /// How a placed piece ended: a GIF, or a finished MP4 or MKV.
    fn done_kind(&self) -> EndKind { if self.e().gif_on().is_some() { EndKind::Gif } else { EndKind::Finished } }

    fn placing(&mut self) -> R {
        let e = self.e().clone();
        let i = e.cur;
        let final_path = e.final_path.clone().expect("a final in Placing");
        let fr = FileRef::final_name(final_path.clone(), e.final_id);
        if self.exists(&final_path) && e.final_id.is_some() && self.ours(&fr) {
            return self.write1(vec![SavedPiece { path: Some(final_path), kind: self.done_kind() }]);
        }
        if self.staged() { return self.stage_place(); }
        if let Some(part) = e.part.clone().filter(|p| self.ours(p)) {
            if self.exists(&final_path) {
                if self.placeholder_ours(&final_path) {
                    self.del_busy = false;
                    self.del_err = false;
                    let ph = self.placeholder_ref(&final_path).expect("ours");
                    self.delete_ref(&ph, Step::DeleteChecked);
                    if std::mem::take(&mut self.del_err) { return self.park_missing(); }
                    if std::mem::take(&mut self.del_busy) { return self.park_busy(); }
                } else {
                    return self.collide();
                }
            }
            self.st(Step::MovePart, Some(Role::Final));
            match self.fs.move_no_replace(&part.path, &final_path) {
                MoveAnswer::Moved => {}
                MoveAnswer::Taken => return self.collide(),
                MoveAnswer::SourceGone => return Ok(Go::On),
                MoveAnswer::TargetFolderGone => return self.park_missing(),
                MoveAnswer::Stopped => {
                    self.stopped = true;
                    return Ok(Go::Stop);
                }
                other => {
                    log!("snapflare: a recording's move onto its name: {other:?}");
                    return self.park_busy();
                }
            }
            self.st(Step::SyncFolder, Some(Role::Final));
            let folder = self.fs.folder_key(&final_path);
            let _ = self.fs.sync_folder(&folder);
            return self.write1(vec![SavedPiece { path: Some(final_path), kind: self.done_kind() }]);
        }
        if !e.pieces[i].iter().any(|r| self.ours(r)) { return self.rule_b(None); }
        self.return_to_remux()
    }

    /// A Staged piece's checked file goes onto its destination by the
    /// staged placement, the entry's journal its log.
    fn stage_place(&mut self) -> R {
        let e = self.e().clone();
        let parts = e.pieces[e.cur].clone();
        let part = e.part.clone();
        if !part.as_ref().is_some_and(|p| self.ours(p)) && e.staged.is_none() {
            if parts.iter().any(|r| self.ours(r)) { return self.return_to_remux(); }
            return self.rule_b(None);
        }
        let src = part.expect("the checked part").path;
        let final_path = e.final_path.clone().expect("a final in Placing");
        match self.place(&src, &final_path)? {
            Placed::At(path) => {
                if self.exists(&src) {
                    self.st(Step::DeleteSource, Some(role_of_path(&src)));
                    let _ = self.fs.delete(&src);
                }
                self.write1(vec![SavedPiece { path: Some(path), kind: self.done_kind() }])
            }
            Placed::Held => self.write1(vec![SavedPiece { path: Some(final_path), kind: self.done_kind() }]),
            Placed::Taken => self.collide(),
            Placed::Next(go) => Ok(go),
            Placed::Remux => self.return_to_remux(),
        }
    }

    /// One staged placement of `src` at `final_path`.
    fn place(&mut self, src: &Path, final_path: &Path) -> Result<Placed, Halt> {
        let EntryPlace::Staged { target, .. } = &self.e().place else { unreachable!("a staged entry") };
        let target = StagedTarget { final_path: final_path.to_path_buf(), item: u32::try_from(self.e().cur).unwrap_or(0),
                                    ..(**target).clone() };
        let mut entry = self.e.take().expect("an entry in hand");
        let mut log = EntryLog { entry: &mut entry, journal: &mut *self.journal, failed: None };
        let answer = self.placer.place(src, &target, &mut log);
        let failed = log.failed.take();
        self.e = Some(entry);
        if let Some(why) = failed { return Err(Halt(why)); }
        Ok(match answer {
            PlaceAnswer::Placed { path, held: false } => Placed::At(path),
            PlaceAnswer::Placed { held: true, .. } => Placed::Held,
            PlaceAnswer::Taken { .. } => Placed::Taken,
            PlaceAnswer::SourceGone => Placed::Remux,
            PlaceAnswer::FolderMissing => Placed::Next(self.park_missing()?),
            PlaceAnswer::Stopped { .. } => {
                self.stopped = true;
                Placed::Next(Go::Stop)
            }
            PlaceAnswer::NotConfirmed { .. } => Placed::Next(self.park_person(Step::ParkNotConfirmed, Parked::NotConfirmed)?),
            PlaceAnswer::ChangedBeforeCheck { .. } => {
                Placed::Next(self.park_person(Step::ParkChangedBeforeCheck, Parked::ChangedBeforeCheck)?)
            }
            other => {
                log!("snapflare: a recording's placement answered {other:?}");
                Placed::Next(self.park_busy()?)
            }
        })
    }

    // ---- the end states ----------------------------------------------------------------------------------------

    /// The piece's parts kept as playable MKVs: the first onto the piece's
    /// own stem, each further one onto a fresh stem, the placeholder deleted
    /// by its identity (before the move when it holds the `.mkv` name).
    fn raw_end(&mut self, kind: EndKind) -> R {
        let e = self.e().clone();
        let i = e.cur;
        let reserved = e.placed.is_empty();
        let stem0 = match (&e.piece_stem, reserved) {
            (Some(ps), _) => ps.stem.clone(),
            (None, true) => e.base.clone(),
            (None, false) => self.claim_stem(&[]),
        };
        let covered: Vec<FileRef> = e.pieces[i].iter().filter(|r| self.ours(r) && self.len_of(&r.path) > 0)
            .cloned().collect();
        let mut stems = vec![stem0.clone()];
        while stems.len() < covered.len() {
            let next = self.claim_stem(&stems);
            stems.push(next);
        }
        let staged = self.staged();
        let mut moves = Vec::new();
        for (r, st) in covered.iter().zip(&stems) {
            let to = with_ext(st, ".mkv");
            moves.push(if staged { KeepStep::Copy { from: r.clone(), to } } else { KeepStep::Move { from: r.clone(), to } });
        }
        let mut deletes = Vec::new();
        for ph in [e.placeholder.clone(), e.piece_stem.as_ref().and_then(|ps| ps.hold.clone())].into_iter().flatten() {
            if !ph.tokened && stems.contains(&stem_of(&ph.path)) && self.ours(&ph) {
                let s = self.stamp(&ph);
                deletes.push(KeepStep::Delete { file: s });
            }
        }
        if let Some(ps) = e.piece_stem.as_ref() {
            if let Some(hold) = ps.hold.clone().filter(|h| h.tokened) {
                let fin = e.final_of(&ps.stem);
                if self.placeholder_ours(&fin) {
                    let s = self.stamp(&FileRef::final_name(fin, None));
                    deletes.push(KeepStep::Delete { file: s });
                } else if self.ours(&hold) {
                    deletes.push(KeepStep::Delete { file: hold });
                }
            }
        }
        // A placeholder at a name a move takes goes first; the others after.
        let tos: Vec<PathBuf> = moves.iter().filter_map(|s| match s {
            KeepStep::Move { to, .. } | KeepStep::Copy { to, .. } => Some(to.clone()),
            KeepStep::Delete { .. } => None,
        }).collect();
        let (first, after): (Vec<KeepStep>, Vec<KeepStep>) = deletes.into_iter()
            .partition(|d| matches!(d, KeepStep::Delete { file } if tos.contains(&file.path)));
        let steps: Vec<KeepStep> = first.into_iter().chain(moves).chain(after).collect();
        let ps = e.piece_stem.clone().unwrap_or(PieceStem { stem: stem0, claimed_at: WallTime::now(), hold: None });
        let final_path = with_ext(&stems[0], ".mkv");
        self.jw(Step::RecordKeeping, |x| {
            x.phase = JournalPhase::Keeping;
            x.final_path = Some(final_path);
            x.piece_stem = Some(ps);
            x.keeping = Some(Keeping { steps, next: 0, kind, out: Vec::new() });
            false
        })?;
        Ok(Go::On)
    }

    /// A Move or Copy step's name went to another file: a fresh one,
    /// journaled first.
    fn keep_fresh_to(&mut self, idx: usize, to: &Path) -> Result<(), Halt> {
        let stem = self.claim_stem(&[]);
        let fresh = with_ext(&stem, ".mkv");
        let to = to.to_path_buf();
        self.jw(Step::KeepFreshTo, |x| {
            if let Some(k) = x.keeping.as_mut() {
                if let Some(KeepStep::Move { to: t, .. } | KeepStep::Copy { to: t, .. }) = k.steps.get_mut(idx) {
                    *t = fresh.clone();
                }
            }
            if x.final_path.as_ref() == Some(&to) { x.final_path = Some(fresh); }
            false
        })
    }

    fn keeping(&mut self) -> R {
        loop {
            let k = self.e().keeping.clone().expect("Keeping's steps");
            if k.next >= k.steps.len() { break; }
            let idx = k.next;
            let mut out: Option<SavedPiece> = None;
            match k.steps[idx].clone() {
                KeepStep::Move { from, to } => {
                    let here = from.id.is_some_and(|want| self.fs.identity(&to).is_ok_and(|seen| is_file(&want, &seen)));
                    if here {
                        out = Some(SavedPiece { path: Some(to), kind: k.kind });
                    } else if self.ours(&from) {
                        if self.exists(&to) {
                            self.keep_fresh_to(idx, &to)?;
                            continue;
                        }
                        self.st(Step::KeepMove, Some(Role::Final));
                        match self.fs.move_no_replace(&from.path, &to) {
                            MoveAnswer::Moved => {}
                            MoveAnswer::Taken => {
                                self.keep_fresh_to(idx, &to)?;
                                continue;
                            }
                            MoveAnswer::SourceGone => continue,
                            MoveAnswer::TargetFolderGone => return self.park_missing(),
                            MoveAnswer::Stopped => {
                                self.stopped = true;
                                return Ok(Go::Stop);
                            }
                            other => {
                                if other != MoveAnswer::Busy { log!("snapflare: a recording's keep move: {other:?}"); }
                                return self.park_busy();
                            }
                        }
                        self.st(Step::SyncFolder, Some(Role::Final));
                        let folder = self.fs.folder_key(&to);
                        let _ = self.fs.sync_folder(&folder);
                        out = Some(SavedPiece { path: Some(to), kind: k.kind });
                    } else {
                        out = Some(SavedPiece { path: Some(to), kind: EndKind::Missing });
                    }
                }
                KeepStep::Delete { file } => {
                    if self.ours(&file) { self.delete_ref(&file, Step::KeepDelete); }
                }
                KeepStep::Copy { from, to } => {
                    if !self.ours(&from) {
                        out = Some(SavedPiece { path: Some(to), kind: EndKind::Missing });
                    } else {
                        match self.place(&from.path, &to)? {
                            Placed::At(path) => {
                                self.st(Step::DeleteSource, Some(Role::Rec));
                                let _ = self.fs.delete(&from.path);
                                out = Some(SavedPiece { path: Some(path), kind: k.kind });
                            }
                            Placed::Held => out = Some(SavedPiece { path: Some(to), kind: k.kind }),
                            Placed::Remux => out = Some(SavedPiece { path: Some(to), kind: EndKind::Missing }),
                            Placed::Next(go) => return Ok(go),
                            Placed::Taken => {
                                // another file has the name: the copy goes onto a fresh one
                                self.keep_fresh_to(idx, &to)?;
                                continue;
                            }
                        }
                    }
                }
            }
            self.jw(Step::KeepNext, |x| {
                if let Some(k) = x.keeping.as_mut() {
                    k.next += 1;
                    if let Some(o) = out { k.out.push(o); }
                }
                x.staged = None;
                false
            })?;
        }
        let items = self.e().keeping.as_ref().map(|k| k.out.clone()).unwrap_or_default();
        self.write1(items)
    }

    // ---- the close of a piece ----------------------------------------------------------------------------------

    /// Write (1): the piece placed, by whatever end.
    fn write1(&mut self, items: Vec<SavedPiece>) -> R {
        self.jwm(Step::RecordRenamed, |x| {
            x.phase = JournalPhase::Renamed;
            if let Some(Some(first)) = items.first().map(|p| p.path.clone()) { x.final_path = Some(first); }
            for it in items {
                if !x.placed.contains(&it) { x.placed.push(it); }
            }
        })?;
        Ok(Go::On)
    }

    /// Writes (2) and (3): the piece's work files listed and deleted, then
    /// the next piece in hand.
    fn renamed(&mut self) -> R {
        let e = self.e().clone();
        let i = e.cur;
        let final_path = e.final_path.clone();
        let part = e.part.clone();
        let fr = final_path.clone().map(|f| FileRef::final_name(f, e.final_id));
        let final_ours = fr.as_ref().is_some_and(|f| self.exists(&f.path) && self.ours(f));
        if !self.staged() && final_path.is_some() && e.final_id.is_some() && !final_ours
            && part.as_ref().is_some_and(|p| self.ours(p)) {
            // the move was undone: place again, delete nothing
            self.jw(Step::RecordPlacing, |x| {
                x.phase = JournalPhase::Placing;
                false
            })?;
            return Ok(Go::On);
        }
        let mut covers: Vec<FileRef> = e.pieces[i].iter().chain(&e.roles).cloned().collect();
        if let Some(hold) = e.piece_stem.as_ref().and_then(|ps| ps.hold.clone()).filter(|h| h.tokened) {
            if self.ours(&hold) { covers.push(hold); }
        }
        if let Some(ph) = e.placeholder.clone() {
            let placed_there = e.placed.iter().any(|p| p.path.as_ref() == Some(&ph.path));
            if Some(&ph.path) != final_path.as_ref() && !placed_there && self.ours(&ph) { covers.push(ph); }
        }
        if !covers.iter().all(|r| Self::in_work_deleted(&e, r)) {
            let listed = covers.clone();
            self.jwm(Step::RecordWorkDeleted, |x| {
                for r in listed {
                    if !Self::in_work_deleted(x, &r) { x.work_deleted.push(r); }
                }
            })?;
        }
        for r in &covers {
            if self.ours(r) { self.delete_ref(r, Step::DeleteWork); }
        }
        if let Some(part) = part.filter(|p| self.ours(p)) {
            self.st(Step::DeletePart, Some(role_of_path(&part.path)));
            if self.fs.delete(&part.path).is_err() { let s = self.stamp(&part); self.mem.add_und.push(s); }
        }
        self.close_piece(Vec::new(), Vec::new())
    }

    /// Write (3): the piece closed and the next in hand; the last close
    /// carries the final answer.
    fn close_piece(&mut self, saved: Vec<SavedPiece>, left: Vec<PathBuf>) -> R {
        let mut x = self.e().clone();
        for p in left {
            if !x.left.contains(&p) { x.left.push(p); }
        }
        let mut saved = saved;
        if x.gone > 0 && !saved.iter().any(|s| s.kind == EndKind::Missing) {
            saved.extend((0..x.gone).map(|_| SavedPiece { path: None, kind: EndKind::Missing }));
        }
        x.gone = 0;
        x.cur += 1;
        x.phase = JournalPhase::Remuxing;
        x.part = None;
        x.final_path = None;
        x.final_id = None;
        x.piece_stem = None;
        x.keeping = None;
        x.staged = None;
        x.roles.clear();
        x.attempts = 0;
        x.scan = false;
        x.redo = 0;
        for s in saved {
            if !x.placed.contains(&s) { x.placed.push(s); }
        }
        let last = x.cur >= x.pieces.len();
        if last {
            let any_video = x.any_video || self.mem.any_video;
            x.answer = Some(if !x.placed.is_empty() {
                Answer::Saved { pieces: x.placed.clone(), left: x.left.clone() }
            } else if any_video {
                Answer::TooShort
            } else {
                Answer::NoFrames
            });
        }
        self.jwm(Step::ClosePiece, |y| *y = x)?;
        if !last { self.mem.hint = Some(JournalPhase::Remuxing); }
        Ok(Go::On)
    }
}

/// What a staged placement came to.
enum Placed {
    At(PathBuf),
    /// Placed, its local copy held by the placement itself.
    Held,
    /// Another file has the final name.
    Taken,
    /// Parked, stopped, or a fresh name journaled: the job's next step.
    Next(Go),
    /// The local file went: finish again from the parts.
    Remux,
}

/// The role a file step acts on, by the kind word in its name.
pub(crate) fn role_of_path(path: &Path) -> Role {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.contains(".snapflare-vgif-part") || name.contains("-vgif-") { return Role::Gif; }
    if name.contains(".snapflare-fin-part") || name.contains("-fin-") { return Role::Fin; }
    if name.contains(".snapflare-rec") || name.contains("-rec") { return Role::Rec; }
    if name.contains(".snapflare-join") || name.contains("-join") { return Role::Role; }
    if name.contains(".snapflare-hold-part") { return Role::Hold; }
    Role::Final
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_s_role_is_its_name_s_kind_word() {
        let t = "00000000000000ab";
        assert_eq!(role_of_path(Path::new(&format!(r"D\clip.mp4.{t}.snapflare-rec1-part.mkv"))), Role::Rec);
        assert_eq!(role_of_path(Path::new(&format!(r"D\clip.mp4.{t}.snapflare-fin-part"))), Role::Fin);
        assert_eq!(role_of_path(Path::new(&format!(r"D\my-recording.gif.{t}.snapflare-vgif-part"))), Role::Gif);
        assert_eq!(role_of_path(Path::new(&format!(r"W\{t}.abc-vgif-1.gif"))), Role::Gif);
        assert_eq!(role_of_path(Path::new(&format!(r"D\clip.mp4.{t}.snapflare-join1-part"))), Role::Role);
        assert_eq!(role_of_path(Path::new(&format!(r"D\clip.mp4.{t}.snapflare-hold-part"))), Role::Hold);
        assert_eq!(role_of_path(Path::new(&format!(r"W\{t}.abc-rec1.mkv"))), Role::Rec);
        assert_eq!(role_of_path(Path::new(&format!(r"W\{t}.abc-fin-1.mp4"))), Role::Fin);
        assert_eq!(role_of_path(Path::new(r"D\clip (2).mkv")), Role::Final);
    }
}
