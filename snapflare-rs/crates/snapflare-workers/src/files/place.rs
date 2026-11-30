//! Placing a finished local file at its final name on a destination volume
//! the work place called `Staged`: one synced log record per step, so a
//! cut at any point resumes to one whole final and loses nothing.
//!
//! Three forms, each `FORM_`'s step order. **Rename**: a fresh tokened
//! target beside the final (`<final>.<own>-<item>-<nonce>.snapflare-place-part`),
//! the copy into it, its flush, then the no-replace rename onto the final
//! by its handle. **CreateCopy** (a volume with no rename): the final's own
//! exclusive create, then the copy into it. **RenameThenCopy**: Rename's
//! form until its rename answers Unsupported, then CreateCopy's. On the
//! work file's own volume the work file itself is renamed onto the final.
//!
//! A taken final is judged: the same bytes are adopted, other bytes answer
//! `Taken`, and the caller's next call names the next free name and reuses
//! the target. On Network, Virtual and Unlisted volumes the final is read
//! back past this computer's cache before the log says `verified`; where
//! that read cannot be proven, and on Unlisted volumes, the local file is
//! held in `held/` until a later boot's read-back releases it. Nothing here
//! deletes the local file: the caller does, once the answer is `Placed`
//! with `held` clear.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use snapflare_core::log;
use snapflare_core::record::seam::WorkKind;
use snapflare_core::run::{
    AdoptAnswer, DestKind, Deleted, FileIdentity, HeldRecord, HeldState, HeldWhy, IdentityMatch as _, MoveAnswer, Named,
    OwnPath, PlaceAnswer, PlaceCap, PlaceRecord, PlaceStep, Placed, Replace, StagedState, StagedTarget, StopWhy,
    VolumeId, WallTime,
};
use snapflare_platform::child_api::{ExitFlag, StateDir};
use snapflare_platform::wake::WorkerToken;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, DELETE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES};

use super::{point, read_back, Read, READ_CHUNK};
use crate::helpers::{self, Bound, Bounded};
use crate::state::{self, MoveFrom};

/// What a placement's caller keeps, one synced record per call: M's ledger
/// entry and V's journal. A failed record fails its step before the step's
/// I/O.
pub trait PlaceLog {
    fn state(&self) -> StagedState;
    fn named(&mut self, named: &Named) -> io::Result<()>;
    fn target_id(&mut self, id: FileIdentity) -> io::Result<()>;
    /// `aside`: the identity of a file set aside from `to`; `target`: the
    /// target's identity after its flush (`None` on CreateCopy, which
    /// leaves `target_id` as it is).
    fn renaming(&mut self, to: &Path, cap: PlaceCap, aside: Option<FileIdentity>, target: Option<FileIdentity>)
        -> io::Result<()>;
    fn old_kept(&mut self, old: &Path) -> io::Result<()>;
    fn placed(&mut self, placed: &Placed) -> io::Result<()>;
    fn read_back_failed(&mut self, count: u8) -> io::Result<()>;
    /// Written only after an equal read-back, before the hold's first write.
    fn holding(&mut self, nonce: u64) -> io::Result<()>;
    fn verified(&mut self) -> io::Result<()>;
    /// Written by the person's Try again before the call: the count back
    /// to 1.
    fn try_again(&mut self) -> io::Result<()>;
}

/// Judges a final that took the name and is not ours by identity. Never
/// asked about a dataless final (a cloud placeholder): that is `Different`.
pub trait AdoptJudge {
    fn same(&mut self, exit: &ExitFlag, taken: &Path, named: &Named) -> AdoptAnswer;
}

/// M's judge: the length, then the whole file's SHA-256, against `named`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sha256Judge;

impl AdoptJudge for Sha256Judge {
    fn same(&mut self, exit: &ExitFlag, taken: &Path, named: &Named) -> AdoptAnswer {
        if exit.is_set() { return AdoptAnswer::Stopped; }
        if state::is_dataless(taken) { return AdoptAnswer::Different; }
        let mut file = match OpenOptions::new().read(true).share_mode(SHARE_ALL).open(taken) {
            Ok(file) => file,
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return AdoptAnswer::Different,
            Err(_) => return AdoptAnswer::Busy,
        };
        match hash_open(&mut file, Some(exit)) {
            Ok(Some((len, sha256))) if len == named.len && sha256 == named.sha256 => AdoptAnswer::Same { len, sha256 },
            Ok(Some(_)) => AdoptAnswer::Different,
            Ok(None) => AdoptAnswer::Stopped,
            Err(_) => AdoptAnswer::Busy,
        }
    }
}

/// `path`, or when something is there, the first free `<stem> (n).<ext>`
/// from 2 up: the name a taken final, and Put it back, place at.
pub fn next_free_name(path: &Path) -> PathBuf {
    if !path.exists() { return path.to_owned(); }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let folder = path.parent().unwrap_or(Path::new(""));
    (2u32..).map(|n| folder.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or_else(|| path.to_owned())
}

/// Every share mode, so a look never refuses another program's open.
const SHARE_ALL: u32 = 7;

/// The room a copy needs beyond the file itself.
const ROOM_SLACK: u64 = 64 * 1024 * 1024;

/// Fresh attempts one call makes (a failed read-back's or sync's re-place,
/// a source changed while copied) before it parks.
const ATTEMPTS: u32 = 3;

/// A busy answer is tried again after this.
const BUSY_RETRY: Duration = Duration::from_secs(5);

/// The work place's read at the final step is given up after this.
const PLACE_HELPER_BOUND: Duration = Duration::from_secs(10);

/// Places the staged file `src` at `target`, resuming from what `log`
/// already holds; the same call with the same log carries on after any cut.
/// `replace` is the Save As dialog's confirmed Replace; Put it back passes
/// none. Runs on a worker thread (it starts its helpers from there).
pub fn place_staged(dir: &StateDir, exit: &ExitFlag, src: &OwnPath, target: &StagedTarget, log: &mut dyn PlaceLog,
    adopt: &mut dyn AdoptJudge, replace: Option<Replace>) -> PlaceAnswer {
    let answer = snapflare_platform::wake::on_worker(|t| {
        Place { t, dir, exit, src, target, log, adopt, replace, deleted: Vec::new(), replaced: false, copy_form: false }
            .run()
    });
    answer.unwrap_or_else(|| {
        log!("snapflare: place_staged ran off a worker thread");
        PlaceAnswer::FolderMissing
    })
}

/// A step's early end: an answer for the caller, or a fresh attempt.
enum Next {
    Answer(PlaceAnswer),
    Again,
}

impl From<PlaceAnswer> for Next {
    fn from(answer: PlaceAnswer) -> Next { Next::Answer(answer) }
}

type Step<T> = Result<T, Next>;

fn unwritable(_: io::Error) -> Next { PlaceAnswer::Stopped { why: StopWhy::StateUnwritable }.into() }

fn later() -> WallTime { WallTime(WallTime::now().0 + BUSY_RETRY.as_millis() as u64) }

/// A file to be set aside from the final's name before the place: the
/// person's confirmed Replace, or our own placed final on a re-place.
struct Aside {
    file: File,
    id: FileIdentity,
    person: bool,
}

struct Place<'a> {
    t: &'a WorkerToken,
    dir: &'a StateDir,
    exit: &'a ExitFlag,
    src: &'a OwnPath,
    target: &'a StagedTarget,
    log: &'a mut dyn PlaceLog,
    adopt: &'a mut dyn AdoptJudge,
    replace: Option<Replace>,
    /// The names this call deleted on the destination, for its place record.
    deleted: Vec<Deleted>,
    /// A re-place already ran in this call.
    replaced: bool,
    /// The copy form, after the work file's own rename was refused.
    copy_form: bool,
}

impl Place<'_> {
    fn run(mut self) -> PlaceAnswer {
        if self.exit.is_set() { return PlaceAnswer::Stopped { why: StopWhy::Exit }; }
        let st = self.log.state();
        if st.verified { return self.finish_verified(&st); }
        if let (Some(nonce), Some(placed)) = (st.holding, st.placed.clone()) {
            let why = if self.target.dest.kind == DestKind::Unlisted { HeldWhy::Unlisted } else { HeldWhy::UnprovenRead };
            return answer_of(self.hold(nonce, why, &placed));
        }
        if let Err(answer) = self.confirm_volume() { return answer; }
        let mut resume = true;
        for _ in 0..ATTEMPTS {
            let step = if resume { self.resume() } else { self.fresh() };
            match step {
                Ok(answer) | Err(Next::Answer(answer)) => return answer,
                Err(Next::Again) => resume = false,
            }
        }
        PlaceAnswer::Busy { retry_at: later() }
    }

    fn kind(&self) -> &DestKind { &self.target.dest.kind }

    /// Network, Virtual and Unlisted volumes are read back, and their
    /// deletes of our own names are listed in a place record first.
    fn checked_kind(&self) -> bool { matches!(self.kind(), DestKind::Network { .. } | DestKind::Virtual | DestKind::Unlisted) }

    fn folder(&self) -> PathBuf { self.target.final_path.parent().map(Path::to_owned).unwrap_or_default() }

    /// The key a volume's helpers are counted under: its journaled id, else
    /// the final's root.
    fn volume_key(&self) -> String {
        match &self.target.dest.id {
            VolumeId::Unknown => self.target.final_path.components().next()
                .map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default(),
            id => format!("{id:?}"),
        }
    }

    fn finish_verified(&mut self, st: &StagedState) -> PlaceAnswer {
        let path = st.placed.as_ref().map_or_else(|| self.target.final_path.clone(), |p| p.path.clone());
        match st.holding {
            Some(nonce) => {
                point(PlaceStep::MarkHeld);
                match state::mark_held(self.dir, nonce) {
                    Ok(()) => PlaceAnswer::Placed { path, held: true },
                    Err(_) => PlaceAnswer::Stopped { why: StopWhy::HoldFailed },
                }
            }
            None => PlaceAnswer::Placed { path, held: false },
        }
    }

    /// The destination's volume read again at the final step, on a bounded
    /// `PlaceHelper`: it must still be the volume the work place named.
    fn confirm_volume(&self) -> Result<(), PlaceAnswer> {
        let (state_path, durable, folder) = (self.dir.path().to_owned(), self.dir.durable(), self.folder());
        let kind = WorkKind::PlaceHelper { job: helpers::parent_id() };
        let bound = Bound { idle: None, total: PLACE_HELPER_BOUND };
        match helpers::bounded(self.t, kind, self.volume_key(), self.exit, bound,
            move |_| state::work_place_at(&state_path, durable, &folder)) {
            Bounded::Done(Ok(place)) if place.dest().id == self.target.dest.id => Ok(()),
            Bounded::Stopped => Err(PlaceAnswer::Stopped { why: StopWhy::Exit }),
            _ => Err(PlaceAnswer::FolderMissing),
        }
    }

    /// Carries on from the log's last record.
    fn resume(&mut self) -> Step<PlaceAnswer> {
        let st = self.log.state();
        match (st.named.clone(), st.placed.clone(), st.renaming.clone()) {
            (_, Some(placed), _) => self.resume_placed(&st, &placed),
            (Some(named), None, Some((to, cap))) => self.resume_renaming(&st, &named, &to, cap),
            _ => self.fresh(),
        }
    }

    fn fresh(&mut self) -> Step<PlaceAnswer> {
        if self.exit.is_set() { return Err(PlaceAnswer::Stopped { why: StopWhy::Exit }.into()); }
        if self.target.same_volume && !self.copy_form { self.same_volume() } else { self.copy() }
    }

    // The steps.

    /// RecordNamed: the local file's length and SHA-256, a fresh nonce and
    /// the target it names.
    fn record_named(&mut self, same_volume: bool) -> Step<Named> {
        let (len, sha256) = match hash_path(self.src.path()) {
            Ok(hashed) => hashed,
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return Err(PlaceAnswer::SourceGone.into()),
            Err(_) => return Err(PlaceAnswer::Busy { retry_at: later() }.into()),
        };
        let nonce = state_random();
        let target = if same_volume { self.src.path().to_owned() } else { self.target_name(nonce) };
        let named = Named { target, final_path: self.target.final_path.clone(), len, sha256, nonce };
        point(PlaceStep::RecordNamed);
        self.log.named(&named).map_err(unwritable)?;
        Ok(named)
    }

    /// `<final>.<own>-<item>-<nonce>.snapflare-place-part`, the final's part
    /// shortened to fit the volume's longest name.
    fn target_name(&self, nonce: u64) -> PathBuf {
        let tail = format!(".{}-{:08x}-{nonce:016x}.snapflare-place-part", self.src.owner(), self.target.item);
        self.beside_final(&tail)
    }

    /// `<final>.<own>-<nonce>.snapflare-old-part.<ext>`: where a file at the
    /// final's name is set aside.
    fn old_name(&self, nonce: u64) -> PathBuf {
        let ext = self.target.final_path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        self.beside_final(&format!(".{}-{nonce:016x}.snapflare-old-part.{ext}", self.src.owner()))
    }

    fn beside_final(&self, tail: &str) -> PathBuf {
        let name = self.target.final_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let room = usize::from(self.target.dest.name_max).saturating_sub(tail.encode_utf16().count());
        let mut head = String::new();
        for c in name.chars() {
            if head.encode_utf16().count() + c.len_utf16() > room { break; }
            head.push(c);
        }
        self.folder().join(format!("{head}{tail}"))
    }

    /// DeleteTarget of the targets an earlier attempt named.
    fn delete_older(&mut self, old: &StagedState, named: &Named) -> Step<()> {
        let Some(prev) = &old.named else { return Ok(()) };
        if prev.target == named.target || prev.target == self.src.path() || !prev.target.exists() { return Ok(()); }
        self.delete_listed(&prev.target.clone(), PlaceStep::DeleteTarget, false)
    }

    /// Deletes one of our own names on the destination: opened by name with
    /// `DELETE`, its identity read on that handle, listed in the place record
    /// (before the delete, unless `leftover`: a name left after the place,
    /// which the main record that follows lists), then the delete set on
    /// that handle.
    fn delete_listed(&mut self, path: &Path, step: PlaceStep, leftover: bool) -> Step<()> {
        let file = match OpenOptions::new().access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0).share_mode(SHARE_ALL).open(path) {
            Ok(file) => file,
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return Ok(()),
            Err(e) => {
                log!("snapflare: left {} on the destination: {e}", path.display());
                return Ok(());
            }
        };
        if let Ok(id) = state::identity_of(&file) {
            self.deleted.push(Deleted { path: path.to_owned(), id });
        }
        if !leftover {
            point(PlaceStep::WritePlaceRecord);
            self.write_record()?;
        }
        point(step);
        if let Err(e) = state::delete_by_handle(&file) {
            log!("snapflare: left {} on the destination: {e}", path.display());
        }
        drop(file);
        state::note_deleted(self.dir, path);
        Ok(())
    }

    /// WritePlaceRecord, on the kinds that keep one and once a name is
    /// listed.
    fn write_record(&mut self) -> Step<()> {
        if !self.checked_kind() || self.deleted.is_empty() { return Ok(()); }
        let record = PlaceRecord {
            dest: self.target.dest.id.clone(),
            folder_rel: self.target.dest.rel.clone(),
            deleted: self.deleted.clone(),
            written: WallTime::now(),
            boot: state::boot_read(),
            clean_passes: 0,
        };
        state::write_place_record(self.dir, &record).map_err(unwritable)
    }

    /// The format's largest file and the destination's free room, before
    /// anything is written there.
    fn room(&self, len: u64) -> Step<()> {
        if let Some(limit) = self.target.dest.max_file.filter(|limit| len > *limit) {
            return Err(PlaceAnswer::TooLarge { limit, why: snapflare_core::run::TooLargeWhy::Fat32 }.into());
        }
        let needed = len.saturating_add(ROOM_SLACK);
        match disk_free(&self.folder()) {
            Some((free, total_free)) if free < needed =>
                Err(PlaceAnswer::NoRoom { needed, free, quota: free < total_free }.into()),
            _ => Ok(()),
        }
    }

    /// A file's create refused by `e`, as its answer.
    fn create_failed(&self, e: &io::Error) -> Next {
        let folder = self.folder();
        let answer = match e.raw_os_error().unwrap_or(0) {
            5 => move_failed(state::create_denied(&folder), &folder),
            32 | 33 => PlaceAnswer::Busy { retry_at: later() },
            19 => PlaceAnswer::Denied { folder, why: snapflare_core::run::DeniedWhy::Folder },
            39 | 112 => match disk_free(&self.folder()) {
                Some((free, total_free)) => PlaceAnswer::NoRoom { needed: ROOM_SLACK, free, quota: free < total_free },
                None => PlaceAnswer::FolderMissing,
            },
            _ => PlaceAnswer::FolderMissing,
        };
        answer.into()
    }

    /// CreateTarget: the target made exclusively, sharing nothing, its handle
    /// kept through the place so no sync client reads it partial.
    fn create_target(&self, named: &Named) -> Step<File> {
        point(PlaceStep::CreateTarget);
        create_exclusive(&named.target).map_err(|e| match e.raw_os_error() {
            Some(80 | 183) => Next::Again,
            _ => self.create_failed(&e),
        })
    }

    /// RecordTargetId: the identity read on the target's own handle.
    fn record_target_id(&mut self, file: &File) -> Step<FileIdentity> {
        point(PlaceStep::RecordTargetId);
        let id = state::identity_of(file).map_err(|_| Next::from(PlaceAnswer::FolderMissing))?;
        self.log.target_id(id).map_err(unwritable)?;
        Ok(id)
    }

    /// CopyData: the local file into `out`, read once, hashed as it goes.
    fn copy_data(&self, out: &mut File, named: &Named) -> Step<[u8; 32]> {
        point(PlaceStep::CopyData);
        let mut src = match OpenOptions::new().read(true).share_mode(1).open(self.src.path()) {
            Ok(src) => src,
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return Err(PlaceAnswer::SourceGone.into()),
            Err(_) => return Err(PlaceAnswer::Busy { retry_at: later() }.into()),
        };
        let mut buf = vec![0u8; READ_CHUNK];
        let mut digest = Sha256::new();
        let mut written = 0u64;
        loop {
            if self.exit.is_set() { return Err(PlaceAnswer::Stopped { why: StopWhy::Exit }.into()); }
            let got = match src.read(&mut buf) {
                Ok(0) => break,
                Ok(got) => got,
                Err(_) => return Err(PlaceAnswer::SourceGone.into()),
            };
            if let Err(e) = out.write_all(&buf[..got]) { return Err(self.write_failed(&e, written, named.len)); }
            digest.update(&buf[..got]);
            written += got as u64;
        }
        Ok(digest.finalize().into())
    }

    /// A write that failed after `written` of `len` bytes.
    fn write_failed(&self, e: &io::Error, written: u64, len: u64) -> Next {
        use snapflare_core::run::TooLargeWhy;
        let answer = match e.raw_os_error().unwrap_or(0) {
            39 | 112 => match disk_free(&self.folder()) {
                // The drive still reports room for the rest: it stopped
                // taking this file, whatever it says.
                Some((free, _)) if free > (len - written).saturating_add(ROOM_SLACK) =>
                    PlaceAnswer::TooLarge { limit: written, why: TooLargeWhy::StoppedAt { free } },
                Some((free, total_free)) =>
                    PlaceAnswer::NoRoom { needed: len.saturating_add(ROOM_SLACK), free, quota: free < total_free },
                None => PlaceAnswer::FolderMissing,
            },
            223 => PlaceAnswer::TooLarge { limit: written, why: TooLargeWhy::WebDavLimit { limit: written } },
            _ => PlaceAnswer::FolderMissing,
        };
        answer.into()
    }

    /// SyncTarget.
    fn sync_target(&self, file: &File) -> Step<()> {
        point(PlaceStep::SyncTarget);
        file.sync_all().map_err(|_| PlaceAnswer::FolderMissing.into())
    }

    /// RecordRenaming.
    fn record_renaming(&mut self, to: &Path, cap: PlaceCap, aside: Option<FileIdentity>, target: Option<FileIdentity>)
        -> Step<()> {
        point(PlaceStep::RecordRenaming);
        self.log.renaming(to, cap, aside, target).map_err(unwritable)
    }

    /// RecordPlaced: the final's identity read on `file` after its last
    /// write (or on a fresh open), with the SHA-256 it must hold.
    fn record_placed(&mut self, path: &Path, file: Option<&File>, len: u64, sha256: [u8; 32]) -> Step<Placed> {
        point(PlaceStep::RecordPlaced);
        let id = match file {
            Some(file) => state::identity_of(file).ok(),
            None => open_look(path).ok().and_then(|f| state::identity_of(&f).ok()),
        };
        let placed = Placed { path: path.to_owned(), mtime: id.map(|id| id.modified).unwrap_or_default(), len, sha256, id };
        self.log.placed(&placed).map_err(unwritable)?;
        Ok(placed)
    }

    // The forms.

    /// The work file's own volume: the work file itself renamed onto the
    /// final by its handle.
    fn same_volume(&mut self) -> Step<PlaceAnswer> {
        let named = self.record_named(true)?;
        let file = open_for_rename(self.src.path()).map_err(|e| match e.raw_os_error() {
            Some(2 | 3) => Next::from(PlaceAnswer::SourceGone),
            _ => PlaceAnswer::Busy { retry_at: later() }.into(),
        })?;
        self.record_target_id(&file)?;
        self.place_renamed(file, &named)
    }

    /// The copy form: Rename (and RenameThenCopy) or CreateCopy by the
    /// volume's capability.
    fn copy(&mut self) -> Step<PlaceAnswer> {
        let old = self.log.state();
        let named = self.record_named(false)?;
        self.delete_older(&old, &named)?;
        self.room(named.len)?;
        if self.target.cap != PlaceCap::Rename { return self.place_created(&named, None); }
        let mut file = self.create_target(&named)?;
        self.record_target_id(&file)?;
        let hash = match self.copy_data(&mut file, &named) {
            Ok(hash) => hash,
            Err(next) => {
                drop(file);
                self.delete_listed(&named.target, PlaceStep::DeleteTarget, false)?;
                return Err(next);
            }
        };
        self.sync_target(&file)?;
        point(PlaceStep::CheckTarget);
        // The bytes copied are not the ones named: the local file changed
        // while it was read, so a fresh attempt names it again.
        if hash != named.sha256 { return Err(Next::Again); }
        self.place_renamed(file, &named)
    }

    /// RecordRenaming, SetAsideOld and PlaceTarget by the target's handle,
    /// then the place's record or the judge of a taken final.
    fn place_renamed(&mut self, file: File, named: &Named) -> Step<PlaceAnswer> {
        let final_path = self.target.final_path.clone();
        let id = state::identity_of(&file).ok();
        let aside = self.aside(&final_path, named)?;
        self.record_renaming(&final_path, PlaceCap::Rename, aside.as_ref().map(|a| a.id), id)?;
        let (old, person) = match aside {
            Some(aside) => (Some(self.set_aside(aside.file, named)?), aside.person),
            None => (None, false),
        };
        point(PlaceStep::PlaceTarget);
        // A test's volume whose renames answer Unsupported.
        #[cfg(test)]
        let refused = tests::rename_refused();
        #[cfg(not(test))]
        let refused = false;
        let moved = if refused {
            MoveAnswer::Unsupported
        } else {
            state::rename_after_delete(self.dir, self.exit, MoveFrom::Handle(&file), &final_path)
        };
        match moved {
            MoveAnswer::Moved => {
                let placed = self.record_placed(&final_path, Some(&file), named.len, named.sha256)?;
                drop(file);
                self.after_place(&placed, old)
            }
            MoveAnswer::Taken if person => {
                let old = old.unwrap_or_default();
                point(PlaceStep::RecordOldKept);
                self.log.old_kept(&old).map_err(unwritable)?;
                Ok(PlaceAnswer::Taken { target: named.target.clone(), taken: final_path })
            }
            MoveAnswer::Taken => {
                drop(file);
                let leftover = (named.target != self.src.path()).then(|| named.target.clone());
                self.judge(named, &final_path, leftover)
            }
            MoveAnswer::Unsupported if named.target == self.src.path() => {
                self.copy_form = true;
                Err(Next::Again)
            }
            MoveAnswer::Unsupported => {
                drop(file);
                self.place_created(named, Some(named.target.clone()))
            }
            other => Err(move_failed(other, &self.folder()).into()),
        }
    }

    /// The file at the final's name a place sets aside first: the one the
    /// person confirmed (it must be unchanged since the dialog read it, or
    /// the place takes the next name), or our own placed final on a
    /// re-place. Nothing there, or another file: none.
    fn aside(&mut self, final_path: &Path, named: &Named) -> Step<Option<Aside>> {
        let open = || OpenOptions::new().access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0).share_mode(SHARE_ALL).open(final_path);
        match &self.replace {
            Some(Replace::Person(confirmed)) => {
                let Ok(file) = open() else { return Ok(None) };
                let id = state::identity_of(&file).map_err(|_| Next::from(PlaceAnswer::FolderMissing))?;
                if confirmed.identity.is_some_and(|want| !want.unchanged(&id)) {
                    return Err(PlaceAnswer::Taken { target: named.target.clone(), taken: final_path.to_owned() }.into());
                }
                Ok(Some(Aside { file, id, person: true }))
            }
            None => {
                let st = self.log.state();
                let Some(placed) = st.placed.filter(|p| p.path == final_path) else { return Ok(None) };
                let Ok(file) = open() else { return Ok(None) };
                let Ok(id) = state::identity_of(&file) else { return Ok(None) };
                let ours = placed.id.is_some_and(|p| p.same_file(&id, self.kind()));
                Ok(ours.then_some(Aside { file, id, person: false }))
            }
        }
    }

    /// SetAsideOld: the file at the final's name renamed with no replace to
    /// its tokened old name, by the handle its identity was read on.
    fn set_aside(&mut self, file: File, named: &Named) -> Step<PathBuf> {
        point(PlaceStep::SetAsideOld);
        let old = self.old_name(named.nonce);
        match state::rename_no_replace(self.exit, MoveFrom::Handle(&file), &old) {
            MoveAnswer::Moved => {
                state::note_deleted(self.dir, &self.target.final_path);
                Ok(old)
            }
            other => Err(move_failed(other, &self.folder()).into()),
        }
    }

    /// CreateCopy's place: RecordRenaming, the final's exclusive create
    /// (PlaceTarget), RecordTargetId on it, CopyData and SyncTarget, then the
    /// Rename target left by RenameThenCopy deleted before RecordPlaced.
    fn place_created(&mut self, named: &Named, leftover: Option<PathBuf>) -> Step<PlaceAnswer> {
        let final_path = self.target.final_path.clone();
        if let Some(Replace::Person(_)) = &self.replace {
            // A volume with no rename sets nothing aside: the confirmed file
            // is deleted through its checked handle, listed first.
            if let Some(aside) = self.aside(&final_path, named)? {
                self.deleted.push(Deleted { path: final_path.clone(), id: aside.id });
                point(PlaceStep::WritePlaceRecord);
                self.write_record()?;
                if state::delete_by_handle(&aside.file).is_err() { return Err(PlaceAnswer::Busy { retry_at: later() }.into()); }
                drop(aside);
                state::note_deleted(self.dir, &final_path);
            }
        }
        self.record_renaming(&final_path, PlaceCap::CreateCopy, None, None)?;
        point(PlaceStep::PlaceTarget);
        let created = state::settle_after_delete(self.dir, &final_path,
            |r: &io::Result<File>| matches!(r.as_ref().err().and_then(io::Error::raw_os_error), Some(5 | 80 | 183)),
            || create_exclusive(&final_path));
        let file = match created {
            Ok(file) => file,
            Err(e) if matches!(e.raw_os_error(), Some(80 | 183)) => return self.judge(named, &final_path, leftover),
            Err(e) => return Err(self.create_failed(&e)),
        };
        self.record_target_id(&file)?;
        self.fill_final(file, named, leftover)
    }

    /// CopyData and SyncTarget into a CreateCopy final we made, then the
    /// leftover target deleted and RecordPlaced.
    fn fill_final(&mut self, mut file: File, named: &Named, leftover: Option<PathBuf>) -> Step<PlaceAnswer> {
        let final_path = self.target.final_path.clone();
        let hash = self.copy_data(&mut file, named);
        let hash = match hash {
            Ok(hash) => hash,
            Err(next) => {
                let _ = state::delete_by_handle(&file);
                state::note_deleted(self.dir, &final_path);
                return Err(next);
            }
        };
        self.sync_target(&file)?;
        if hash != named.sha256 {
            let _ = state::delete_by_handle(&file);
            state::note_deleted(self.dir, &final_path);
            return Err(Next::Again);
        }
        if let Some(leftover) = leftover { self.delete_listed(&leftover, PlaceStep::DeleteTarget, true)?; }
        let placed = self.record_placed(&final_path, Some(&file), named.len, named.sha256)?;
        // Closed before the checks, which open the final again.
        drop(file);
        self.after_place(&placed, None)
    }

    /// CheckTarget's judge of a taken final: the same bytes are adopted as
    /// placed (our target then deleted, listed first), other bytes answer
    /// `Taken` with the target kept for the next name.
    fn judge(&mut self, named: &Named, taken: &Path, leftover: Option<PathBuf>) -> Step<PlaceAnswer> {
        point(PlaceStep::CheckTarget);
        match self.adopt.same(self.exit, taken, named) {
            AdoptAnswer::Same { len, sha256 } => {
                if let Some(leftover) = leftover { self.delete_listed(&leftover, PlaceStep::DeleteTarget, false)?; }
                let placed = self.record_placed(taken, None, len, sha256)?;
                self.after_place(&placed, None)
            }
            AdoptAnswer::Different => Ok(PlaceAnswer::Taken { target: named.target.clone(), taken: taken.to_owned() }),
            AdoptAnswer::Busy => Ok(PlaceAnswer::Busy { retry_at: later() }),
            AdoptAnswer::Stopped => Ok(PlaceAnswer::Stopped { why: StopWhy::Exit }),
        }
    }

    /// DeleteOld (the set-aside, a post-place leftover), the main
    /// WritePlaceRecord, then the post-place sync and the check.
    fn after_place(&mut self, placed: &Placed, old: Option<PathBuf>) -> Step<PlaceAnswer> {
        if let Some(old) = old { self.delete_listed(&old, PlaceStep::DeleteOld, true)?; }
        point(PlaceStep::WritePlaceRecord);
        self.write_record()?;
        self.post_and_check(placed)
    }

    /// PostPlaceSync, then the read-back on the kinds that take one, else
    /// RecordVerified.
    fn post_and_check(&mut self, placed: &Placed) -> Step<PlaceAnswer> {
        point(PlaceStep::PostPlaceSync);
        if let Err(e) = self.post_sync(placed) {
            if matches!(e.raw_os_error(), Some(32 | 33)) { return Ok(PlaceAnswer::Busy { retry_at: later() }); }
            // A failed sync proves nothing; a fresh target from the local
            // file replaces the final, never a compare that may read cache.
            return self.again_or(PlaceAnswer::FolderMissing);
        }
        if !self.checked_kind() {
            point(PlaceStep::RecordVerified);
            self.log.verified().map_err(unwritable)?;
            return Ok(PlaceAnswer::Placed { path: placed.path.clone(), held: false });
        }
        self.read_back(placed)
    }

    /// The sync form by kind: Local, Virtual and Unlisted flush the final;
    /// Network checks its length and first MiB against the local file first
    /// (the server's own flush then commits it); Memory syncs nothing.
    fn post_sync(&self, placed: &Placed) -> io::Result<()> {
        match self.kind() {
            DestKind::Memory => return Ok(()),
            DestKind::Network { .. } => {
                let mut final_file = open_look_read(&placed.path)?;
                if state::identity_of(&final_file)?.len != placed.len {
                    return Err(io::Error::other("the final's length changed"));
                }
                let theirs = head_hash(&mut final_file)?;
                if let Ok(mut local) = OpenOptions::new().read(true).share_mode(SHARE_ALL).open(self.src.path()) {
                    if head_hash(&mut local)? != theirs { return Err(io::Error::other("the final's head differs")); }
                }
            }
            _ => {}
        }
        OpenOptions::new().write(true).share_mode(SHARE_ALL).open(&placed.path)?.sync_all()
    }

    /// A re-place, once per call; after that, `answer`.
    fn again_or(&mut self, answer: PlaceAnswer) -> Step<PlaceAnswer> {
        if self.replaced { return Ok(answer); }
        self.replaced = true;
        Err(Next::Again)
    }

    /// ReadBack, and what its answer leads to.
    fn read_back(&mut self, placed: &Placed) -> Step<PlaceAnswer> {
        point(PlaceStep::ReadBack);
        let read = read_back(self.t, self.exit, self.volume_key(), &placed.path, placed.len, placed.sha256);
        match read {
            Read::Equal { proven } => self.verified(placed, proven),
            Read::Differs => self.unequal(),
            Read::Gone => Ok(PlaceAnswer::ChangedBeforeCheck { folder: self.folder() }),
            Read::Busy => Ok(PlaceAnswer::Busy { retry_at: later() }),
            Read::Failed => Ok(PlaceAnswer::FolderMissing),
            Read::Stopped => Ok(PlaceAnswer::Stopped { why: StopWhy::Exit }),
        }
    }

    /// RecordReadBackFailed: the first unequal read-back of a call
    /// re-places from the local file; the next, or one with no local file,
    /// answers `NotConfirmed`.
    fn unequal(&mut self) -> Step<PlaceAnswer> {
        let count = self.log.state().read_back_failed;
        point(PlaceStep::RecordReadBackFailed);
        if self.replaced || count >= 2 || !self.src.path().exists() {
            self.log.read_back_failed(2).map_err(unwritable)?;
            return Ok(PlaceAnswer::NotConfirmed { folder: self.folder() });
        }
        self.log.read_back_failed(count + 1).map_err(unwritable)?;
        self.replaced = true;
        Err(Next::Again)
    }

    /// An equal read-back: RecordVerified, or (an unproven read, an
    /// Unlisted volume) the hold first.
    fn verified(&mut self, placed: &Placed, proven: bool) -> Step<PlaceAnswer> {
        let why = match (proven, self.kind()) {
            (false, _) => Some(HeldWhy::UnprovenRead),
            (true, DestKind::Unlisted) => Some(HeldWhy::Unlisted),
            _ => None,
        };
        let Some(why) = why else {
            point(PlaceStep::RecordVerified);
            self.log.verified().map_err(unwritable)?;
            return Ok(PlaceAnswer::Placed { path: placed.path.clone(), held: false });
        };
        point(PlaceStep::RecordHolding);
        let nonce = state_random();
        self.log.holding(nonce).map_err(unwritable)?;
        self.hold(nonce, why, placed)
    }

    /// The hold's steps (WriteHeldRecord, HoldLocal, SyncHeld in
    /// `hold_placed`), RecordVerified, then MarkHeld. A resume runs the same
    /// steps: each one already done is passed over.
    fn hold(&mut self, nonce: u64, why: HeldWhy, placed: &Placed) -> Step<PlaceAnswer> {
        let record = HeldRecord {
            nonce,
            why,
            final_path: placed.path.clone(),
            dest: self.target.dest.id.clone(),
            rel: self.target.dest.rel.clone(),
            len: placed.len,
            sha256: placed.sha256,
            placed_boot: state::boot_read(),
            state: HeldState::Holding,
            unseen_boots: 0,
            last_seen: WallTime::now(),
            copy: true,
        };
        let hold_failed = || Next::from(PlaceAnswer::Stopped { why: StopWhy::HoldFailed });
        state::hold_placed(self.dir, self.src, &record).map_err(|_| hold_failed())?;
        point(PlaceStep::RecordVerified);
        self.log.verified().map_err(unwritable)?;
        point(PlaceStep::MarkHeld);
        state::mark_held(self.dir, nonce).map_err(|_| hold_failed())?;
        Ok(PlaceAnswer::Placed { path: placed.path.clone(), held: true })
    }

    // The resumes.

    /// A final placed and not yet verified. At a read-back count of 2 the
    /// final is only read back again. Otherwise it must still be the file
    /// placed: gone with our target back is placed again; gone otherwise,
    /// or changed since, parks `ChangedBeforeCheck` with the local file
    /// kept; as placed, the post-place sync and the check run again.
    fn resume_placed(&mut self, st: &StagedState, placed: &Placed) -> Step<PlaceAnswer> {
        if st.read_back_failed >= 2 && self.checked_kind() { return self.read_back(placed); }
        let changed = PlaceAnswer::ChangedBeforeCheck { folder: self.folder() };
        match open_look(&placed.path) {
            Ok(file) => {
                let id = state::identity_of(&file).map_err(|_| Next::from(PlaceAnswer::FolderMissing))?;
                if id.len != placed.len || id.modified != placed.mtime { return Ok(changed); }
            }
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => {
                let target_back = st.named.as_ref()
                    .is_some_and(|n| n.target != self.src.path() && n.target.exists());
                return if target_back { self.again_or(changed) } else { Ok(changed) };
            }
            Err(_) => return Ok(PlaceAnswer::FolderMissing),
        }
        self.post_and_check(placed)
    }

    /// The renaming record written and nothing placed yet.
    fn resume_renaming(&mut self, st: &StagedState, named: &Named, to: &Path, cap: PlaceCap) -> Step<PlaceAnswer> {
        if cap == PlaceCap::CreateCopy {
            // RenameThenCopy's Rename target, still there.
            let leftover = (named.target != self.src.path() && named.target.exists()).then(|| named.target.clone());
            // A new final from the caller (the next name after a Taken) is
            // a fresh create there.
            if to != self.target.final_path { return self.place_created(named, leftover); }
            return self.resume_created(st, named, to, leftover);
        }
        match open_for_rename(&named.target) {
            Ok(file) => {
                // The target is still there and ours: placed again, onto
                // this call's final (a new name after a judged Taken).
                let id = state::identity_of(&file).ok();
                let ours = named.target == self.src.path()
                    || st.target_id.zip(id).is_some_and(|(want, id)| want.same_file(&id, self.kind()));
                if ours { self.place_renamed(file, named) } else { Err(Next::Again) }
            }
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => self.final_ours(st, named, to),
            Err(_) => Ok(PlaceAnswer::FolderMissing),
        }
    }

    /// The target gone after RecordRenaming: the final is ours when it is
    /// the target's file, or holds the local file's bytes; then it is
    /// recorded as placed. Anything else is a fresh attempt.
    fn final_ours(&mut self, st: &StagedState, named: &Named, to: &Path) -> Step<PlaceAnswer> {
        let file = match open_look_read(to) {
            Ok(file) => file,
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return Err(Next::Again),
            Err(_) => return Ok(PlaceAnswer::FolderMissing),
        };
        let id = state::identity_of(&file).ok();
        let by_id = st.target_id.zip(id).is_some_and(|(want, id)| want.same_file(&id, self.kind()));
        let ours = by_id || (!state::is_dataless(to) && hash_path(to).is_ok_and(|h| h == (named.len, named.sha256)));
        if !ours { return Err(Next::Again); }
        let placed = self.record_placed(to, Some(&file), named.len, named.sha256)?;
        drop(file);
        let old = (st.old_aside.is_some() && !st.old_kept).then(|| self.old_name(named.nonce));
        self.after_place(&placed, old)
    }

    /// The CreateCopy resume, one rule: a final whole and equal to the local
    /// file is placed; a final ours by identity is written again from the
    /// start through its handle; anything else is another file, whose name
    /// the caller passes over (the unfinished-copy words, the next name).
    fn resume_created(&mut self, st: &StagedState, named: &Named, to: &Path, leftover: Option<PathBuf>)
        -> Step<PlaceAnswer> {
        let mut file = match open_for_rewrite(to) {
            Ok(file) => file,
            Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return self.place_created(named, leftover),
            Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => return Ok(PlaceAnswer::Busy { retry_at: later() }),
            Err(_) => return Ok(PlaceAnswer::FolderMissing),
        };
        let whole = !state::is_dataless(to) && hash_open(&mut file, None).ok().flatten() == Some((named.len, named.sha256));
        if whole {
            if let Some(leftover) = leftover { self.delete_listed(&leftover, PlaceStep::DeleteTarget, true)?; }
            let placed = self.record_placed(to, Some(&file), named.len, named.sha256)?;
            drop(file);
            return self.after_place(&placed, None);
        }
        let id = state::identity_of(&file).ok();
        let ours = st.target_id.zip(id).is_some_and(|(want, id)| want.same_file(&id, self.kind()));
        if !ours { return Ok(PlaceAnswer::Taken { target: named.target.clone(), taken: to.to_owned() }); }
        file.set_len(0).and_then(|()| file.rewind()).map_err(|_| Next::from(PlaceAnswer::FolderMissing))?;
        self.fill_final(file, named, leftover)
    }
}

fn answer_of(step: Step<PlaceAnswer>) -> PlaceAnswer {
    match step {
        Ok(answer) | Err(Next::Answer(answer)) => answer,
        Err(Next::Again) => PlaceAnswer::Busy { retry_at: later() },
    }
}

/// A no-replace rename's or a create's failure, as the placement's answer.
fn move_failed(answer: MoveAnswer, folder: &Path) -> PlaceAnswer {
    match answer {
        MoveAnswer::Busy | MoveAnswer::Taken => PlaceAnswer::Busy { retry_at: later() },
        MoveAnswer::Denied { why } => PlaceAnswer::Denied { folder: folder.to_owned(), why },
        MoveAnswer::SourceGone => PlaceAnswer::SourceGone,
        MoveAnswer::Stopped => PlaceAnswer::Stopped { why: StopWhy::Exit },
        MoveAnswer::Moved | MoveAnswer::Unsupported | MoveAnswer::TargetFolderGone | MoveAnswer::Io { .. } =>
            PlaceAnswer::FolderMissing,
    }
}

fn state_random() -> u64 { state::random_u64() }

/// A new file made only if nothing is at `path`, sharing nothing, open to
/// read, write and rename or delete by its handle.
fn create_exclusive(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true)
        .access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0).share_mode(0).open(path)
}

/// An existing file opened to read and to be renamed by its handle,
/// sharing reads only.
fn open_for_rename(path: &Path) -> io::Result<File> {
    OpenOptions::new().access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0).share_mode(1).open(path)
}

/// Our own CreateCopy final, opened to be read and written again, sharing
/// nothing.
fn open_for_rewrite(path: &Path) -> io::Result<File> {
    OpenOptions::new().access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0).share_mode(0).open(path)
}

/// A look at a file's identity, refusing no one.
fn open_look(path: &Path) -> io::Result<File> {
    OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).share_mode(SHARE_ALL).open(path)
}

/// A file opened to read, refusing no one.
fn open_look_read(path: &Path) -> io::Result<File> { OpenOptions::new().read(true).share_mode(SHARE_ALL).open(path) }

/// The length and SHA-256 of the file at `path`.
fn hash_path(path: &Path) -> io::Result<(u64, [u8; 32])> {
    let mut file = OpenOptions::new().read(true).share_mode(1).open(path)?;
    hash_open(&mut file, None).map(|hashed| hashed.unwrap_or_default())
}

/// The length and SHA-256 of an open file from its start; `None` when
/// `exit` was set partway.
fn hash_open(file: &mut File, exit: Option<&ExitFlag>) -> io::Result<Option<(u64, [u8; 32])>> {
    file.rewind()?;
    let mut buf = vec![0u8; READ_CHUNK];
    let mut digest = Sha256::new();
    let mut len = 0u64;
    loop {
        if exit.is_some_and(ExitFlag::is_set) { return Ok(None); }
        let got = file.read(&mut buf)?;
        if got == 0 { break; }
        digest.update(&buf[..got]);
        len += got as u64;
    }
    Ok(Some((len, digest.finalize().into())))
}

/// The SHA-256 of a file's first MiB.
fn head_hash(file: &mut File) -> io::Result<[u8; 32]> {
    file.rewind()?;
    let mut head = Vec::with_capacity(READ_CHUNK);
    io::Read::by_ref(file).take(READ_CHUNK as u64).read_to_end(&mut head)?;
    Ok(Sha256::digest(&head).into())
}

/// The room free to us in `folder`, and on the whole volume: a smaller
/// first figure is a quota.
fn disk_free(folder: &Path) -> Option<(u64, u64)> {
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total_free) = (0u64, 0u64);
    // SAFETY: the name is NUL-ended and the numbers are ours.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, Some(&mut total_free)) }.ok()?;
    Some((free, total_free))
}

/// A placement's log kept in memory: what M's ledger and V's journal write
/// durably, record by record. Put it back's placement keeps one (its held
/// copy stays in `held/` until the placement is verified), and so do the
/// tests.
#[derive(Clone, Debug, Default)]
pub(crate) struct MemoryLog {
    state: StagedState,
    /// A test's record that fails to write.
    #[cfg(test)]
    pub(crate) refuse: Option<&'static str>,
}

impl MemoryLog {
    #[cfg(test)]
    fn write(&self, record: &'static str) -> io::Result<()> {
        if self.refuse == Some(record) { Err(io::Error::other("refused")) } else { Ok(()) }
    }

    #[cfg(not(test))]
    fn write(&self, _record: &'static str) -> io::Result<()> { Ok(()) }
}

impl PlaceLog for MemoryLog {
    fn state(&self) -> StagedState { self.state.clone() }

    fn named(&mut self, named: &Named) -> io::Result<()> {
        self.write("named")?;
        self.state.named = Some(named.clone());
        self.state.target_id = None;
        self.state.renaming = None;
        self.state.old_aside = None;
        self.state.old_kept = false;
        Ok(())
    }

    fn target_id(&mut self, id: FileIdentity) -> io::Result<()> {
        self.write("target_id")?;
        self.state.target_id = Some(id);
        Ok(())
    }

    fn renaming(&mut self, to: &Path, cap: PlaceCap, aside: Option<FileIdentity>, target: Option<FileIdentity>)
        -> io::Result<()> {
        self.write("renaming")?;
        self.state.renaming = Some((to.to_owned(), cap));
        self.state.old_aside = aside.map(|id| (to.to_owned(), id));
        if let Some(target) = target { self.state.target_id = Some(target); }
        Ok(())
    }

    fn old_kept(&mut self, _old: &Path) -> io::Result<()> {
        self.write("old_kept")?;
        self.state.old_kept = true;
        Ok(())
    }

    fn placed(&mut self, placed: &Placed) -> io::Result<()> {
        self.write("placed")?;
        self.state.placed = Some(placed.clone());
        Ok(())
    }

    fn read_back_failed(&mut self, count: u8) -> io::Result<()> {
        self.write("read_back_failed")?;
        self.state.read_back_failed = count;
        Ok(())
    }

    fn holding(&mut self, nonce: u64) -> io::Result<()> {
        self.write("holding")?;
        self.state.holding = Some(nonce);
        Ok(())
    }

    fn verified(&mut self) -> io::Result<()> {
        self.write("verified")?;
        self.state.verified = true;
        Ok(())
    }

    fn try_again(&mut self) -> io::Result<()> {
        self.write("try_again")?;
        self.state.read_back_failed = 1;
        Ok(())
    }
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
