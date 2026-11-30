//! The volumes the crash test runs the close on, in memory: the state
//! folder and the work folder on this computer's own disk, and the
//! destination with the behaviour of its kind.
//!
//! A file's bytes are durable only once flushed, and a create, delete or
//! rename only once its folder is synced, so a power cut can tear the one
//! and undo the other. A Network destination's operations are the server's:
//! our power cut undoes none of them, and a server cut undoes those after the
//! server's last flush and tears what it holds unflushed. A Virtual or
//! Unlisted destination's flushes and folder syncs prove nothing. The
//! destination's other habits (ids a rename or reconnect changes, ids and
//! creation times handed on to the next file, a creation time that moves at
//! the first write, a name that reads taken while its delete is pending)
//! and the other programs' acts inside our steps are the shape's, set in
//! [`Facts`] and [`Adversaries`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use snapflare_core::run::{FileIdentity, MoveAnswer, PlaceCap, WallTime};

use super::Step;

/// How many times a name we just deleted or renamed away on a share that
/// hands its ids on reads taken (Samba's 80 over a LAN, FAT's pending
/// delete).
pub(crate) const SETTLE_HITS: u32 = 2;

/// Which folder a path is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Folder {
    State,
    Work,
    Dest,
}

/// The destination's kind, by its driver.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DestFs {
    Local,
    Network,
    Virtual,
    Unlisted,
}

/// Who made a file or a name operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Maker {
    /// This computer's Snapflare.
    Us,
    /// Another program or another computer.
    Other,
    /// The person.
    Person,
}

/// The destination's habits.
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    pub kind: DestFs,
    /// On the work folder's own volume (a cloud folder on the same disk).
    pub same_volume: bool,
    /// Its ids change at every rename and every reconnect.
    pub composite: bool,
    /// It keeps creation times.
    pub birth: bool,
    /// It stamps a new creation time at a file's first write.
    pub ctime_moves: bool,
    /// It hands a freed id to its next create.
    pub reuse_id: bool,
    /// A new file at a name another just left takes that file's creation
    /// time (NTFS tunnelling).
    pub tunnel: bool,
    /// A freed slot hands its file's creation and modified times on with its
    /// id (a FAT stick behind Samba).
    pub reuse_ctime: bool,
    /// That slot's new file has its own, later modified time.
    pub forge: bool,
    /// Built-in FAT or exFAT: a delete leaves the name pending.
    pub fat: bool,
    /// The capabilities that answer Unsupported at run time.
    pub unsupported: Vec<PlaceCap>,
}

impl Default for Facts {
    fn default() -> Facts {
        Facts { kind: DestFs::Local, same_volume: false, composite: false, birth: true, ctime_moves: false,
            reuse_id: false, tunnel: false, reuse_ctime: false, forge: false, fat: false,
            unsupported: Vec::new() }
    }
}

/// Other programs inside our steps, by the step in hand.
#[derive(Clone, Debug, Default)]
pub(crate) struct Adversaries {
    /// Another maker's file appears at the name the step is about to take,
    /// once per step kind.
    pub race: Vec<Step>,
    /// A holder answers busy once per step kind (`SetAsideOld`: for the rest
    /// of the push).
    pub busy: Vec<Step>,
    /// A holder answers busy for the rest of the push.
    pub busy_push: Vec<Step>,
    /// The step's first flush answers an error.
    pub fail_flush: Vec<Step>,
}

/// A refused operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FakeError {
    NotFound,
    Taken,
    Busy,
    /// The destination is offline.
    Offline,
    /// The removable destination was pulled.
    Unplugged,
    /// A flush or sync answered an error.
    Refused,
    /// A read failed partway.
    ReadFailed,
}

/// A cut between two runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cut {
    /// The process dies; the disks keep everything.
    Crash,
    /// Our own stop.
    Quit,
    /// The power fails: unflushed bytes tear, and of the name operations not
    /// yet durable, the kinds kept stay and the rest are undone.
    Power { deletes: bool, creates: bool, renames: bool },
    /// The process dies and the Network destination's server loses power.
    Server,
    /// The process stops and the computer restarts cleanly.
    Restart,
}

/// One file.
#[derive(Clone, Debug)]
pub(crate) struct FakeFile {
    /// Which file this is, for the test's own bookkeeping; never reused.
    pub uid: u64,
    id: u128,
    pub created: Option<WallTime>,
    pub modified: WallTime,
    pub data: Vec<u8>,
    durable: Vec<u8>,
    pub maker: Maker,
    written: bool,
}

impl FakeFile {
    fn unflushed(&self) -> bool { self.data != self.durable }
}

#[derive(Clone, Debug)]
enum OpKind {
    Create { path: PathBuf, uid: u64 },
    Delete { path: PathBuf, file: Box<FakeFile> },
    Rename { from: PathBuf, to: PathBuf, uid: u64 },
}

/// A name operation not yet durable.
#[derive(Clone, Debug)]
struct Op {
    ours: bool,
    kind: OpKind,
}

impl Op {
    fn path(&self) -> &Path {
        match &self.kind {
            OpKind::Create { path, .. } | OpKind::Delete { path, .. } => path,
            OpKind::Rename { to, .. } => to,
        }
    }
}

/// The three folders and what has happened to them.
pub(crate) struct FakeFs {
    state: PathBuf,
    work: PathBuf,
    dest: PathBuf,
    pub facts: Facts,
    pub adversaries: Adversaries,
    files: BTreeMap<PathBuf, FakeFile>,
    uid: u64,
    next_id: u128,
    clock: u64,
    /// Raised by every power cut and clean restart.
    pub boot: u32,
    step_now: Option<Step>,
    pending: Vec<Op>,
    server_log: Vec<Op>,
    free_ids: Vec<u128>,
    free_meta: HashMap<u128, (Option<WallTime>, WallTime)>,
    tunnelled: HashMap<PathBuf, Option<WallTime>>,
    settle: HashMap<PathBuf, u32>,
    open: BTreeSet<PathBuf>,
    durable_handles: HashMap<PathBuf, u32>,
    race_done: BTreeSet<&'static str>,
    busy_done: BTreeSet<&'static str>,
    busy_push_hit: BTreeSet<&'static str>,
    busy_push_free: BTreeSet<&'static str>,
    flush_failed: BTreeSet<&'static str>,
    away: Option<BTreeMap<PathBuf, FakeFile>>,
    unplugged: bool,
    swapped: bool,
    read_error_once: bool,
    read_wrong: bool,
    vanish: Vec<(Step, PathBuf)>,
}

impl FakeFs {
    pub(crate) fn new(state: &Path, work: &Path, dest: &Path, facts: Facts, adversaries: Adversaries) -> FakeFs {
        FakeFs { state: state.to_path_buf(), work: work.to_path_buf(), dest: dest.to_path_buf(), facts, adversaries,
            files: BTreeMap::new(), uid: 0, next_id: 0, clock: 0, boot: 0, step_now: None, pending: Vec::new(),
            server_log: Vec::new(), free_ids: Vec::new(), free_meta: HashMap::new(), tunnelled: HashMap::new(),
            settle: HashMap::new(), open: BTreeSet::new(), durable_handles: HashMap::new(), race_done: BTreeSet::new(),
            busy_done: BTreeSet::new(), busy_push_hit: BTreeSet::new(), busy_push_free: BTreeSet::new(),
            flush_failed: BTreeSet::new(), away: None, unplugged: false, swapped: false, read_error_once: false,
            read_wrong: false, vanish: Vec::new() }
    }

    /// The folder `path` is in. A path outside all three is a test's own bug.
    pub(crate) fn folder(&self, path: &Path) -> Folder {
        if path.starts_with(&self.state) { return Folder::State; }
        if path.starts_with(&self.work) { return Folder::Work; }
        if path.starts_with(&self.dest) { return Folder::Dest; }
        panic!("{} is in none of the fake folders", path.display())
    }

    /// The step in hand, which the adversaries and injected failures key on.
    pub(crate) fn set_step(&mut self, step: Step) { self.step_now = Some(step); }

    fn now_is(&self, list: &[Step]) -> Option<&'static str> {
        self.step_now.filter(|s| list.contains(s)).map(Step::name)
    }

    fn tick(&mut self) -> WallTime {
        self.clock += 1;
        WallTime(self.clock)
    }

    fn network(&self) -> bool { self.facts.kind == DestFs::Network }

    fn proves_nothing(&self) -> bool { matches!(self.facts.kind, DestFs::Virtual | DestFs::Unlisted) }

    fn is_dest(&self, path: &Path) -> bool { self.folder(path) == Folder::Dest }

    /// A tokened name (`<final>.<token>.snapflare-<kind>-part` and the
    /// state folder's own names) as against a final name.
    fn tokened(path: &Path) -> bool {
        path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".snapflare-"))
    }

    fn reach(&self, path: &Path) -> Result<(), FakeError> {
        if !self.is_dest(path) { return Ok(()); }
        if self.unplugged { return Err(FakeError::Unplugged); }
        if self.away.is_some() && !self.swapped { return Err(FakeError::Offline); }
        Ok(())
    }

    fn fresh_id(&mut self, path: &Path) -> u128 {
        if self.facts.reuse_id && self.is_dest(path) {
            if let Some(id) = self.free_ids.pop() { return id; }
        }
        self.next_id += 1;
        self.next_id
    }

    fn log(&mut self, op: Op) {
        if self.network() && self.is_dest(op.path()) { self.server_log.push(op) } else { self.pending.push(op) }
    }

    /// A file of ours left a destination name (deleted, renamed away, or a
    /// cut undid it there).
    fn left_name(&mut self, path: &Path, file: &FakeFile) {
        if !self.is_dest(path) { return; }
        if self.facts.tunnel && !Self::tokened(path) { self.tunnelled.insert(path.to_path_buf(), file.created); }
        if self.facts.reuse_id && self.facts.reuse_ctime { self.free_meta.insert(file.id, (file.created, file.modified)); }
    }

    /// A pending delete or rename-away answering at `path`: true while it
    /// still reads taken.
    fn pending_at(&mut self, path: &Path) -> bool {
        let Some(hits) = self.settle.get_mut(path) else { return false };
        *hits -= 1;
        if *hits == 0 { self.settle.remove(path); }
        true
    }

    fn make(&mut self, path: &Path, maker: Maker) -> FakeFile {
        self.uid += 1;
        let id = self.fresh_id(path);
        let at = self.tick();
        let created = (self.facts.birth || !self.is_dest(path)).then_some(at);
        FakeFile { uid: self.uid, id, created, modified: at, data: Vec::new(), durable: Vec::new(), maker,
            written: false }
    }

    fn race(&mut self, path: &Path) {
        let Some(step) = self.now_is(&self.adversaries.race.clone()) else { return };
        if self.race_done.contains(step) || self.away.is_some() { return; }
        self.race_done.insert(step);
        if step == Step::DeleteChecked.name() {
            // the person replaced our file with one of their own
            let Some(ours) = self.files.remove(path) else { return };
            self.pending.push(Op { ours: false, kind: OpKind::Delete { path: path.to_path_buf(), file: Box::new(ours) } });
        } else if self.files.contains_key(path) {
            return;
        }
        self.foreign_file(path);
    }

    // ---- what the close calls -------------------------------------------------------------------------------

    pub(crate) fn exists(&self, path: &Path) -> Result<bool, FakeError> {
        self.reach(path)?;
        Ok(self.files.contains_key(path))
    }

    /// An exclusive create: `Taken` when anything is at the name.
    pub(crate) fn create_new(&mut self, path: &Path) -> Result<(), FakeError> {
        self.reach(path)?;
        self.race(path);
        if self.files.contains_key(path) || self.pending_at(path) { return Err(FakeError::Taken); }
        let file = self.make(path, Maker::Us);
        let uid = file.uid;
        self.files.insert(path.to_path_buf(), file);
        self.log(Op { ours: true, kind: OpKind::Create { path: path.to_path_buf(), uid } });
        Ok(())
    }

    /// Writes `bytes` at the end of the file, unflushed.
    pub(crate) fn append(&mut self, path: &Path, bytes: &[u8]) -> Result<(), FakeError> {
        self.reach(path)?;
        let moves = self.facts.ctime_moves && self.is_dest(path);
        let at = self.tick();
        let file = self.files.get_mut(path).ok_or(FakeError::NotFound)?;
        if moves && !file.written { file.created = Some(at); }
        file.written = true;
        file.data.extend_from_slice(bytes);
        file.modified = at;
        Ok(())
    }

    /// Sets the file's length first, its tail unwritten (a preallocating
    /// copy).
    pub(crate) fn set_len(&mut self, path: &Path, len: usize) -> Result<(), FakeError> {
        self.reach(path)?;
        let at = self.tick();
        let file = self.files.get_mut(path).ok_or(FakeError::NotFound)?;
        file.data.resize(len, 0);
        file.modified = at;
        Ok(())
    }

    pub(crate) fn read(&mut self, path: &Path) -> Result<Vec<u8>, FakeError> {
        self.reach(path)?;
        let dest = self.is_dest(path);
        let file = self.files.get(path).ok_or(FakeError::NotFound)?;
        if dest && self.read_error_once {
            self.read_error_once = false;
            return Err(FakeError::ReadFailed);
        }
        let mut data = file.data.clone();
        if dest && self.read_wrong {
            data.push(0xFF);
        }
        Ok(data)
    }

    /// The identity a handle on the file reads: its id (none on a volume
    /// that gives none), its volume, length and times.
    pub(crate) fn identity(&self, path: &Path) -> Result<FileIdentity, FakeError> {
        self.reach(path)?;
        let file = self.files.get(path).ok_or(FakeError::NotFound)?;
        let volume = match self.folder(path) {
            Folder::Dest if self.swapped => 3,
            Folder::Dest if !self.facts.same_volume => 2,
            _ => 1,
        };
        Ok(FileIdentity { file: Some(file.id), volume, len: file.data.len() as u64, modified: file.modified,
            created: file.created })
    }

    /// A delete by name: a missing file is already gone; a name a handle
    /// shares nothing on answers busy.
    pub(crate) fn delete(&mut self, path: &Path) -> Result<(), FakeError> {
        self.reach(path)?;
        if let Some(step) = self.now_is(&self.adversaries.busy_push.clone()) {
            if !self.busy_push_free.contains(step) {
                self.busy_push_hit.insert(step);
                return Err(FakeError::Busy);
            }
        }
        self.race(path);
        if !self.files.contains_key(path) { return Ok(()); }
        if self.open.contains(path) || self.durable_handles.contains_key(path) { return Err(FakeError::Busy); }
        let file = self.files.remove(path).expect("checked above");
        let dest = self.is_dest(path);
        if self.facts.reuse_id && dest { self.free_ids.push(file.id); }
        if dest && ((self.facts.reuse_id && self.network()) || self.facts.fat) {
            self.settle.insert(path.to_path_buf(), SETTLE_HITS);
        }
        self.left_name(path, &file);
        self.log(Op { ours: true, kind: OpKind::Delete { path: path.to_path_buf(), file: Box::new(file) } });
        Ok(())
    }

    /// Windows' one-step delete of a final name: a handle opened by name
    /// with `DELETE`, the identity read on it, the delete set only when it
    /// is still `want`'s file by `ours`. Answers whether ours was there and
    /// is gone; a file someone put at the name inside the step is left.
    pub(crate) fn delete_checked(&mut self, path: &Path, ours: impl Fn(&FileIdentity) -> bool)
        -> Result<bool, FakeError> {
        self.reach(path)?;
        if let Some(step) = self.now_is(&self.adversaries.busy_push.clone()) {
            if !self.busy_push_free.contains(step) {
                self.busy_push_hit.insert(step);
                return Err(FakeError::Busy);
            }
        }
        self.race(path);
        let Ok(seen) = self.identity(path) else { return Ok(true) };
        if !ours(&seen) { return Ok(false); }
        // (the race above acted once for this step kind, so the delete meets none)
        self.delete(path).map(|()| true)
    }

    /// The no-replace rename: `Moved`, `Taken`, `Busy`, `SourceGone` or
    /// `Unsupported`.
    pub(crate) fn rename_no_replace(&mut self, from: &Path, to: &Path) -> MoveAnswer {
        if self.reach(from).is_err() || self.reach(to).is_err() { return MoveAnswer::TargetFolderGone; }
        self.race(to);
        if !self.files.contains_key(from) { return MoveAnswer::SourceGone; }
        if self.files.contains_key(to) || self.pending_at(to) { return MoveAnswer::Taken; }
        if self.is_dest(to) && self.step_now == Some(Step::PlaceTarget) && self.facts.unsupported.contains(&PlaceCap::Rename) {
            return MoveAnswer::Unsupported;
        }
        if self.durable_handles.contains_key(from) || self.durable_handles.contains_key(to) { return MoveAnswer::Busy; }
        if let Some(step) = self.now_is(&self.adversaries.busy_push.clone()) {
            if !self.busy_push_free.contains(step) {
                self.busy_push_hit.insert(step);
                return MoveAnswer::Busy;
            }
        }
        if let Some(step) = self.now_is(&self.adversaries.busy.clone()) {
            if step == Step::SetAsideOld.name() {
                if !self.busy_push_free.contains(step) {
                    self.busy_push_hit.insert(step);
                    return MoveAnswer::Busy;
                }
            } else if self.busy_done.insert(step) {
                return MoveAnswer::Busy;
            }
        }
        let mut file = self.files.remove(from).expect("checked above");
        if self.facts.composite && self.is_dest(to) {
            self.next_id += 1;
            file.id = self.next_id;
        }
        let uid = file.uid;
        self.left_name(from, &file);
        self.files.insert(to.to_path_buf(), file);
        if self.facts.reuse_id && self.network() && self.is_dest(from) {
            self.settle.insert(from.to_path_buf(), SETTLE_HITS);
        }
        self.log(Op { ours: true, kind: OpKind::Rename { from: from.to_path_buf(), to: to.to_path_buf(), uid } });
        MoveAnswer::Moved
    }

    /// A file's flush. On a Network destination the server commits every
    /// operation before it; on a Virtual or Unlisted one it proves nothing.
    pub(crate) fn flush(&mut self, path: &Path) -> Result<(), FakeError> {
        self.reach(path)?;
        if !self.files.contains_key(path) { return Err(FakeError::NotFound); }
        if let Some(step) = self.now_is(&self.adversaries.fail_flush.clone()) {
            if self.flush_failed.insert(step) { return Err(FakeError::Refused); }
        }
        let dest = self.is_dest(path);
        if dest && self.proves_nothing() { return Ok(()); }
        let file = self.files.get_mut(path).expect("checked above");
        file.durable = file.data.clone();
        if dest && self.network() { self.server_log.clear(); }
        Ok(())
    }

    /// A folder sync makes this computer's pending creates, deletes and
    /// renames in it durable. A share refuses the call; a Virtual or
    /// Unlisted destination takes it and proves nothing.
    pub(crate) fn sync_folder(&mut self, folder: Folder) -> Result<(), FakeError> {
        if folder == Folder::Dest {
            if self.unplugged { return Err(FakeError::Unplugged); }
            if self.network() { return Err(FakeError::Refused); }
            if self.proves_nothing() { return Ok(()); }
        }
        let pending = std::mem::take(&mut self.pending);
        self.pending = pending.into_iter().filter(|op| self.folder(op.path()) != folder).collect();
        Ok(())
    }

    /// A handle that shares nothing is open on `path` until the next cut or
    /// `let_go`.
    pub(crate) fn hold(&mut self, path: &Path) { self.open.insert(path.to_path_buf()); }

    pub(crate) fn let_go(&mut self, path: &Path) { self.open.remove(path); }

    // ---- what happens between and around our runs -----------------------------------------------------------

    /// The cut between two runs. Answers the paths whose bytes it tore.
    pub(crate) fn cut(&mut self, cut: Cut) -> Vec<PathBuf> {
        self.open.clear();
        if cut == Cut::Quit { return Vec::new(); }
        // a restart outlasts a delete's pending answers
        self.settle.clear();
        self.unplugged = false;
        let mut torn = Vec::new();
        match cut {
            Cut::Server => torn = self.server_cut(),
            Cut::Restart => {
                self.boot += 1;
                self.pending.clear();
                let network = self.network();
                let dests: Vec<PathBuf> = self.files.keys().filter(|p| self.is_dest(p)).cloned().collect();
                for (path, file) in self.files.iter_mut() {
                    if !(network && dests.contains(path)) { file.durable = file.data.clone(); }
                }
            }
            Cut::Power { deletes, creates, renames } => {
                self.boot += 1;
                for (path, file) in self.files.iter_mut() {
                    if !path.starts_with(&self.state) && file.maker == Maker::Us && file.unflushed() {
                        file.data = file.durable.clone();
                        torn.push(path.clone());
                    }
                }
                let ops = std::mem::take(&mut self.pending);
                for op in ops.into_iter().rev() {
                    let kept = match op.kind {
                        OpKind::Create { .. } => creates,
                        OpKind::Delete { .. } => deletes,
                        OpKind::Rename { .. } => renames,
                    };
                    if !kept { self.undo(op); }
                }
            }
            Cut::Crash | Cut::Quit => {}
        }
        if self.facts.composite {
            let dests: Vec<PathBuf> = self.files.keys().filter(|p| self.is_dest(p)).cloned().collect();
            for path in dests {
                self.next_id += 1;
                let id = self.next_id;
                if let Some(file) = self.files.get_mut(&path) { file.id = id; }
            }
        }
        torn
    }

    fn server_cut(&mut self) -> Vec<PathBuf> {
        let ops = std::mem::take(&mut self.server_log);
        for op in ops.into_iter().rev() { self.undo(op); }
        let mut torn = Vec::new();
        let dests: Vec<PathBuf> = self.files.keys().filter(|p| self.is_dest(p)).cloned().collect();
        for path in dests {
            let file = self.files.get_mut(&path).expect("listed");
            if file.unflushed() {
                file.data = file.durable.clone();
                torn.push(path);
            }
        }
        torn
    }

    fn undo(&mut self, op: Op) {
        match op.kind {
            OpKind::Rename { from, to, uid } => {
                if self.files.get(&to).is_some_and(|f| f.uid == uid) && !self.files.contains_key(&from) {
                    let file = self.files.remove(&to).expect("checked");
                    self.left_name(&to, &file);
                    self.files.insert(from, file);
                }
            }
            OpKind::Create { path, uid } => {
                if self.files.get(&path).is_some_and(|f| f.uid == uid) {
                    let file = self.files.remove(&path).expect("checked");
                    self.left_name(&path, &file);
                    if self.facts.reuse_id && self.is_dest(&path) { self.free_ids.push(file.id); }
                }
            }
            OpKind::Delete { path, file } => {
                self.files.entry(path).or_insert(*file);
            }
        }
    }

    /// Another maker's empty file at `path`: the volume's next id (a freed
    /// one where it hands them on), a creation time tunnelled from the file
    /// that just left the name, or the freed slot's times.
    pub(crate) fn foreign_file(&mut self, path: &Path) {
        let mut file = self.make(path, Maker::Other);
        if self.facts.tunnel {
            if let Some(created) = self.tunnelled.remove(path) { file.created = created; }
        }
        if self.facts.reuse_ctime {
            if let Some((created, modified)) = self.free_meta.remove(&file.id) {
                file.created = created;
                if !self.facts.forge { file.modified = modified; }
            }
        }
        file.durable = file.data.clone();
        self.files.insert(path.to_path_buf(), file);
    }

    /// Another program deletes `path`, durable only once its folder is
    /// synced.
    pub(crate) fn other_deletes(&mut self, path: &Path) {
        let Some(file) = self.files.remove(path) else { return };
        if self.facts.reuse_id && self.is_dest(path) { self.free_ids.push(file.id); }
        self.pending.push(Op { ours: false, kind: OpKind::Delete { path: path.to_path_buf(), file: Box::new(file) } });
    }

    /// The person moves `from` to `to`.
    pub(crate) fn person_moves(&mut self, from: &Path, to: &Path) {
        let Some(mut file) = self.files.remove(from) else { return };
        file.maker = Maker::Person;
        self.files.insert(to.to_path_buf(), file);
    }

    /// The person deletes `path`.
    pub(crate) fn person_deletes(&mut self, path: &Path) {
        if let Some(file) = self.files.remove(path) {
            if self.facts.reuse_id && self.is_dest(path) { self.free_ids.push(file.id); }
            self.left_name(path, &file);
        }
    }

    /// The person edits `path`, keeping its modified time or not.
    pub(crate) fn person_edits(&mut self, path: &Path, keep_modified: bool) {
        let at = self.tick();
        let Some(file) = self.files.get_mut(path) else { return };
        let len = file.data.len();
        file.data = vec![0xE0; len];
        file.durable = file.data.clone();
        file.maker = Maker::Person;
        if !keep_modified { file.modified = at; }
    }

    /// A cut rolled a final back: the drive keeps its id and creation time
    /// and loses its last byte and its last write time.
    pub(crate) fn roll_back(&mut self, path: &Path) {
        let Some(file) = self.files.get_mut(path) else { return };
        file.data.pop();
        file.durable = file.data.clone();
        if let Some(created) = file.created { file.modified = created; }
    }

    /// A dead client's durable handle holds `path` for `pushes` pushes.
    pub(crate) fn durable_handle(&mut self, path: &Path, pushes: u32) {
        self.durable_handles.insert(path.to_path_buf(), pushes);
    }

    /// A push ends: holders met in it let go, and durable handles age.
    pub(crate) fn end_push(&mut self) {
        let hit = std::mem::take(&mut self.busy_push_hit);
        self.busy_push_free.extend(hit);
        self.durable_handles.retain(|_, pushes| {
            *pushes -= 1;
            *pushes > 0
        });
    }

    /// The server or the drive committed these deletes (its commit wait
    /// passed).
    pub(crate) fn commit_deletes(&mut self, paths: &[PathBuf]) {
        let gone = |op: &Op| matches!(&op.kind, OpKind::Delete { path, .. } if paths.contains(path));
        self.server_log.retain(|op| !gone(op));
        self.pending.retain(|op| !gone(op));
    }

    /// The destination goes offline: its files are out of reach until it
    /// comes back.
    pub(crate) fn go_away(&mut self) {
        let dests: Vec<PathBuf> = self.files.keys().filter(|p| self.is_dest(p)).cloned().collect();
        let mut hidden = BTreeMap::new();
        for path in dests {
            let file = self.files.remove(&path).expect("listed");
            hidden.insert(path, file);
        }
        self.away = Some(hidden);
    }

    /// The destination is back (a pulled drive plugged back, the share
    /// online, its own volume at its letter again).
    pub(crate) fn come_back(&mut self) {
        self.unplugged = false;
        if self.swapped {
            let dests: Vec<PathBuf> = self.files.keys().filter(|p| self.is_dest(p)).cloned().collect();
            for path in dests { self.files.remove(&path); }
            self.swapped = false;
        }
        if let Some(hidden) = self.away.take() {
            for (path, file) in hidden { self.files.entry(path).or_insert(file); }
        }
    }

    /// The removable destination is pulled mid-step: its operations not yet
    /// synced are undone, its unflushed bytes torn, and every access to it
    /// fails until it is plugged back.
    pub(crate) fn unplug(&mut self) {
        let ops = std::mem::take(&mut self.pending);
        let (dest, keep): (Vec<Op>, Vec<Op>) = ops.into_iter().partition(|op| self.is_dest(op.path()));
        for op in dest.into_iter().rev() { self.undo(op); }
        self.pending = keep;
        let dests: Vec<PathBuf> = self.files.keys().filter(|p| self.is_dest(p)).cloned().collect();
        for path in dests {
            let file = self.files.get_mut(&path).expect("listed");
            if file.unflushed() { file.data = file.durable.clone(); }
        }
        self.go_away();
        self.unplugged = true;
    }

    /// Another drive answers at the destination's letter, empty.
    pub(crate) fn swap(&mut self) {
        self.go_away();
        self.swapped = true;
    }

    /// The next destination read fails partway.
    pub(crate) fn fail_next_read(&mut self) { self.read_error_once = true; }

    /// Destination reads return other bytes until this is turned off.
    pub(crate) fn read_wrong(&mut self, on: bool) { self.read_wrong = on; }

    /// The destination is offline, pulled or swapped: its own files are out
    /// of reach.
    pub(crate) fn is_away(&self) -> bool { self.away.is_some() }

    /// Every file now at a name, in name order.
    pub(crate) fn files(&self) -> impl Iterator<Item = (&PathBuf, &FakeFile)> { self.files.iter() }

    /// Whether any name operation of ours is not yet durable.
    pub(crate) fn any_pending(&self) -> bool { self.pending.iter().chain(&self.server_log).any(|op| op.ours) }

    /// The folders holding a delete (ours or another program's) that a
    /// folder sync could still make durable, in folder order: never a
    /// share's, whose server holds them, nor a destination whose syncs
    /// prove nothing.
    pub(crate) fn pending_delete_folders(&self) -> Vec<Folder> {
        let mut out: Vec<Folder> = Vec::new();
        for folder in [Folder::State, Folder::Work, Folder::Dest] {
            if folder == Folder::Dest && self.proves_nothing() { continue; }
            let any = self.pending.iter().any(|op| matches!(op.kind, OpKind::Delete { .. }) && self.folder(op.path()) == folder);
            if any { out.push(folder); }
        }
        out
    }

    /// Another program deletes `path` at the next `step` that finds it
    /// there, once.
    pub(crate) fn vanish_on(&mut self, step: Step, path: PathBuf) { self.vanish.push((step, path)); }

    /// The deletes `vanish_on` set for `step`, of the files there now.
    pub(crate) fn vanish_at(&mut self, step: Step) {
        let due: Vec<PathBuf> = self.vanish.iter().filter(|(s, p)| *s == step && self.files.contains_key(p))
            .map(|(_, p)| p.clone()).collect();
        self.vanish.retain(|(s, p)| !(*s == step && due.contains(p)));
        for path in due { self.other_deletes(&path); }
    }

    /// The bytes a file holds now.
    pub(crate) fn data(&self, path: &Path) -> Option<&[u8]> { self.files.get(path).map(|f| f.data.as_slice()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(kind: DestFs) -> FakeFs {
        FakeFs::new(Path::new("S"), Path::new("W"), Path::new("D"), Facts { kind, ..Facts::default() },
            Adversaries::default())
    }

    fn p(s: &str) -> PathBuf { PathBuf::from(s) }

    fn names(fs: &FakeFs) -> Vec<String> { fs.files().map(|(p, _)| p.display().to_string().replace('\\', "/")).collect() }

    #[test]
    fn a_crash_keeps_everything() {
        let mut f = fs(DestFs::Local);
        f.create_new(&p("W/a")).unwrap();
        f.append(&p("W/a"), b"frames").unwrap();
        assert!(f.cut(Cut::Crash).is_empty());
        assert_eq!(f.read(&p("W/a")).unwrap(), b"frames");
    }

    #[test]
    fn a_power_cut_undoes_what_no_sync_made_durable_and_tears_unflushed_bytes() {
        let mut f = fs(DestFs::Local);
        f.create_new(&p("W/a")).unwrap();
        f.append(&p("W/a"), b"one").unwrap();
        f.flush(&p("W/a")).unwrap();
        f.sync_folder(Folder::Work).unwrap();
        f.append(&p("W/a"), b"two").unwrap();
        f.create_new(&p("W/b")).unwrap();
        assert_eq!(f.rename_no_replace(&p("W/a"), &p("D/a")), MoveAnswer::Moved);
        let torn = f.cut(Cut::Power { deletes: false, creates: false, renames: false });
        assert_eq!(torn, [p("D/a")]);
        assert_eq!(names(&f), ["W/a"]);
        assert_eq!(f.read(&p("W/a")).unwrap(), b"one");
        assert_eq!(f.boot, 1);
    }

    #[test]
    fn a_power_cut_keeps_the_kinds_it_keeps() {
        let mut f = fs(DestFs::Local);
        f.create_new(&p("W/a")).unwrap();
        f.create_new(&p("W/b")).unwrap();
        f.sync_folder(Folder::Work).unwrap();
        f.delete(&p("W/a")).unwrap();
        f.create_new(&p("W/c")).unwrap();
        f.cut(Cut::Power { deletes: true, creates: false, renames: false });
        assert_eq!(names(&f), ["W/b"]);
    }

    #[test]
    fn a_share_holds_its_own_operations_until_the_server_is_cut() {
        let mut f = fs(DestFs::Network);
        f.create_new(&p("D/t")).unwrap();
        f.append(&p("D/t"), b"bytes").unwrap();
        f.flush(&p("D/t")).unwrap();
        assert_eq!(f.rename_no_replace(&p("D/t"), &p("D/final")), MoveAnswer::Moved);
        f.cut(Cut::Power { deletes: false, creates: false, renames: false });
        assert_eq!(names(&f), ["D/final"]);
        let torn = f.cut(Cut::Server);
        assert!(torn.is_empty());
        assert_eq!(names(&f), ["D/t"]);
        assert_eq!(f.read(&p("D/t")).unwrap(), b"bytes");
        assert_eq!(f.sync_folder(Folder::Dest), Err(FakeError::Refused));
    }

    #[test]
    fn a_server_cut_tears_what_it_holds_unflushed() {
        let mut f = fs(DestFs::Network);
        f.create_new(&p("D/t")).unwrap();
        f.flush(&p("D/t")).unwrap();
        f.append(&p("D/t"), b"late").unwrap();
        assert_eq!(f.cut(Cut::Server), [p("D/t")]);
        assert!(f.read(&p("D/t")).unwrap().is_empty());
    }

    #[test]
    fn a_drive_whose_syncs_prove_nothing_loses_them_to_a_cut() {
        for kind in [DestFs::Virtual, DestFs::Unlisted] {
            let mut f = fs(kind);
            f.create_new(&p("D/final")).unwrap();
            f.append(&p("D/final"), b"bytes").unwrap();
            f.flush(&p("D/final")).unwrap();
            f.sync_folder(Folder::Dest).unwrap();
            f.cut(Cut::Power { deletes: true, creates: false, renames: true });
            assert!(names(&f).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn a_clean_restart_commits_everything_but_a_share_s_unflushed_bytes() {
        let mut f = fs(DestFs::Local);
        f.create_new(&p("W/a")).unwrap();
        f.append(&p("W/a"), b"kept").unwrap();
        f.cut(Cut::Restart);
        f.cut(Cut::Power { deletes: false, creates: false, renames: false });
        assert_eq!(f.read(&p("W/a")).unwrap(), b"kept");
        assert_eq!(f.boot, 2);
    }

    #[test]
    fn the_no_replace_rename_answers() {
        let mut f = fs(DestFs::Local);
        f.create_new(&p("W/a")).unwrap();
        f.create_new(&p("D/b")).unwrap();
        assert_eq!(f.rename_no_replace(&p("W/a"), &p("D/b")), MoveAnswer::Taken);
        assert_eq!(f.rename_no_replace(&p("W/none"), &p("D/c")), MoveAnswer::SourceGone);
        assert_eq!(f.create_new(&p("D/b")), Err(FakeError::Taken));
        let before = f.identity(&p("W/a")).unwrap();
        assert_eq!(f.rename_no_replace(&p("W/a"), &p("W/c")), MoveAnswer::Moved);
        assert_eq!(f.identity(&p("W/c")).unwrap().file, before.file);
        assert_eq!(f.delete(&p("W/none")), Ok(()));
    }

    #[test]
    fn a_composite_volume_renumbers_at_a_rename_and_a_reconnect() {
        let mut f = fs(DestFs::Network);
        f.facts.composite = true;
        f.create_new(&p("D/t")).unwrap();
        let first = f.identity(&p("D/t")).unwrap().file;
        assert_eq!(f.rename_no_replace(&p("D/t"), &p("D/final")), MoveAnswer::Moved);
        let second = f.identity(&p("D/final")).unwrap().file;
        assert_ne!(first, second);
        f.cut(Cut::Crash);
        assert_ne!(f.identity(&p("D/final")).unwrap().file, second);
    }

    #[test]
    fn a_share_that_hands_ids_on_reads_a_deleted_name_taken_twice() {
        let mut f = fs(DestFs::Network);
        f.facts.reuse_id = true;
        f.create_new(&p("D/final")).unwrap();
        let id = f.identity(&p("D/final")).unwrap().file;
        f.delete(&p("D/final")).unwrap();
        assert_eq!(f.create_new(&p("D/final")), Err(FakeError::Taken));
        assert_eq!(f.create_new(&p("D/final")), Err(FakeError::Taken));
        f.create_new(&p("D/final")).unwrap();
        assert_eq!(f.identity(&p("D/final")).unwrap().file, id);
    }

    #[test]
    fn a_new_file_takes_the_leaver_s_creation_time_where_names_tunnel() {
        let mut f = fs(DestFs::Unlisted);
        f.facts.tunnel = true;
        f.create_new(&p("D/final")).unwrap();
        let created = f.identity(&p("D/final")).unwrap().created;
        f.delete(&p("D/final")).unwrap();
        f.foreign_file(&p("D/final"));
        assert_eq!(f.identity(&p("D/final")).unwrap().created, created);
    }

    #[test]
    fn a_freed_slot_hands_on_its_id_and_times() {
        let mut f = fs(DestFs::Network);
        f.facts.reuse_id = true;
        f.facts.reuse_ctime = true;
        f.create_new(&p("D/final")).unwrap();
        let ours = f.identity(&p("D/final")).unwrap();
        f.person_deletes(&p("D/final"));
        f.foreign_file(&p("D/final"));
        let theirs = f.identity(&p("D/final")).unwrap();
        assert_eq!((theirs.file, theirs.created, theirs.modified), (ours.file, ours.created, ours.modified));
    }

    #[test]
    fn a_creation_time_can_move_at_the_first_write_or_be_missing() {
        let mut f = fs(DestFs::Network);
        f.facts.ctime_moves = true;
        f.create_new(&p("D/t")).unwrap();
        let made = f.identity(&p("D/t")).unwrap().created;
        f.append(&p("D/t"), b"x").unwrap();
        assert_ne!(f.identity(&p("D/t")).unwrap().created, made);
        let mut g = fs(DestFs::Network);
        g.facts.birth = false;
        g.create_new(&p("D/t")).unwrap();
        assert_eq!(g.identity(&p("D/t")).unwrap().created, None);
    }

    #[test]
    fn holders_answer_busy_once_or_for_the_push() {
        let mut f = fs(DestFs::Local);
        f.adversaries.busy = vec![Step::MovePart];
        f.adversaries.busy_push = vec![Step::DeleteChecked];
        f.create_new(&p("W/a")).unwrap();
        f.create_new(&p("D/ph")).unwrap();
        f.set_step(Step::MovePart);
        assert_eq!(f.rename_no_replace(&p("W/a"), &p("W/b")), MoveAnswer::Busy);
        assert_eq!(f.rename_no_replace(&p("W/a"), &p("W/b")), MoveAnswer::Moved);
        f.set_step(Step::DeleteChecked);
        assert_eq!(f.delete(&p("D/ph")), Err(FakeError::Busy));
        assert_eq!(f.delete(&p("D/ph")), Err(FakeError::Busy));
        f.end_push();
        assert_eq!(f.delete(&p("D/ph")), Ok(()));
    }

    #[test]
    fn a_checked_delete_leaves_a_file_put_at_the_name_inside_its_step() {
        let mut f = fs(DestFs::Local);
        f.adversaries.race = vec![Step::DeleteChecked];
        f.create_new(&p("D/final")).unwrap();
        let ours = f.identity(&p("D/final")).unwrap();
        f.set_step(Step::DeleteChecked);
        assert_eq!(f.delete_checked(&p("D/final"), |seen| seen.file == ours.file), Ok(false));
        assert_eq!(f.files().next().map(|(_, f)| f.maker), Some(Maker::Other));
        let theirs = f.identity(&p("D/final")).unwrap();
        assert_eq!(f.delete_checked(&p("D/final"), |seen| seen.file == theirs.file), Ok(true));
        assert_eq!(f.delete_checked(&p("D/final"), |_| true), Ok(true));
    }

    #[test]
    fn a_durable_handle_answers_busy_for_its_pushes() {
        let mut f = fs(DestFs::Network);
        f.create_new(&p("D/t")).unwrap();
        f.durable_handle(&p("D/t"), 1);
        assert_eq!(f.delete(&p("D/t")), Err(FakeError::Busy));
        f.end_push();
        assert_eq!(f.delete(&p("D/t")), Ok(()));
    }

    #[test]
    fn a_name_is_taken_inside_the_step() {
        let mut f = fs(DestFs::Local);
        f.adversaries.race = vec![Step::MovePart];
        f.create_new(&p("W/a")).unwrap();
        f.set_step(Step::MovePart);
        assert_eq!(f.rename_no_replace(&p("W/a"), &p("D/final")), MoveAnswer::Taken);
        assert_eq!(f.files().find(|(p, _)| p.ends_with("final")).map(|(_, f)| f.maker), Some(Maker::Other));
    }

    #[test]
    fn an_unsupported_rename_answers_only_at_the_place() {
        let mut f = fs(DestFs::Network);
        f.facts.unsupported = vec![PlaceCap::Rename];
        f.create_new(&p("D/t")).unwrap();
        f.set_step(Step::PlaceTarget);
        assert_eq!(f.rename_no_replace(&p("D/t"), &p("D/final")), MoveAnswer::Unsupported);
    }

    #[test]
    fn an_offline_pulled_or_swapped_destination() {
        let mut f = fs(DestFs::Local);
        f.create_new(&p("D/final")).unwrap();
        f.sync_folder(Folder::Dest).unwrap();
        f.go_away();
        assert_eq!(f.exists(&p("D/final")), Err(FakeError::Offline));
        f.come_back();
        assert_eq!(f.exists(&p("D/final")), Ok(true));
        f.create_new(&p("D/late")).unwrap();
        f.unplug();
        assert_eq!(f.create_new(&p("D/x")), Err(FakeError::Unplugged));
        f.come_back();
        assert_eq!(names(&f), ["D/final"]);
        f.swap();
        assert_eq!(f.exists(&p("D/final")), Ok(false));
        f.create_new(&p("D/other")).unwrap();
        assert_eq!(f.identity(&p("D/other")).unwrap().volume, 3);
        f.come_back();
        assert_eq!(names(&f), ["D/final"]);
    }

    #[test]
    fn the_person_and_other_programs_act_on_our_files() {
        let mut f = fs(DestFs::Network);
        for name in ["D/moved", "D/edited", "D/rolled", "W/gone", "W/held"] {
            f.create_new(&p(name)).unwrap();
            f.append(&p(name), b"frames").unwrap();
            f.flush(&p(name)).unwrap();
        }
        f.sync_folder(Folder::Work).unwrap();
        f.person_moves(&p("D/moved"), &p("D/elsewhere"));
        let before = f.identity(&p("D/edited")).unwrap();
        f.person_edits(&p("D/edited"), true);
        let after = f.identity(&p("D/edited")).unwrap();
        assert_eq!(after.modified, before.modified);
        assert_ne!(f.read(&p("D/edited")).unwrap(), b"frames");
        f.roll_back(&p("D/rolled"));
        assert_eq!(f.read(&p("D/rolled")).unwrap(), b"frame");
        f.hold(&p("W/held"));
        assert_eq!(f.delete(&p("W/held")), Err(FakeError::Busy));
        f.let_go(&p("W/held"));
        f.set_len(&p("W/held"), 9).unwrap();
        assert_eq!(f.identity(&p("W/held")).unwrap().len, 9);
        f.other_deletes(&p("W/gone"));
        assert!(!f.any_pending());
        f.cut(Cut::Power { deletes: false, creates: false, renames: false });
        assert!(f.exists(&p("W/gone")).unwrap());
        f.delete(&p("D/elsewhere")).unwrap();
        assert!(f.any_pending());
        f.commit_deletes(&[p("D/elsewhere")]);
        assert!(!f.any_pending());
        assert_eq!(f.files().find(|(p, _)| p.ends_with("edited")).map(|(_, f)| f.maker), Some(Maker::Person));
    }

    #[test]
    fn a_read_can_fail_or_read_other_bytes() {
        let mut f = fs(DestFs::Network);
        f.create_new(&p("D/final")).unwrap();
        f.append(&p("D/final"), b"ok").unwrap();
        f.fail_next_read();
        assert_eq!(f.read(&p("D/final")), Err(FakeError::ReadFailed));
        f.read_wrong(true);
        assert_ne!(f.read(&p("D/final")).unwrap(), b"ok");
        f.read_wrong(false);
        assert_eq!(f.read(&p("D/final")).unwrap(), b"ok");
    }

    #[test]
    fn a_step_s_flush_can_fail_once() {
        let mut f = fs(DestFs::Network);
        f.adversaries.fail_flush = vec![Step::PostPlaceSync];
        f.create_new(&p("D/final")).unwrap();
        f.set_step(Step::PostPlaceSync);
        assert_eq!(f.flush(&p("D/final")), Err(FakeError::Refused));
        assert_eq!(f.flush(&p("D/final")), Ok(()));
    }

    /// The fake's answers equal the real calls' on NTFS, in a temp folder.
    #[cfg(windows)]
    #[test]
    fn the_fake_answers_as_ntfs_does() {
        use std::fs::OpenOptions;

        use snapflare_platform::child_api::ExitFlag;

        use crate::state::{identity_of, rename_no_replace, MoveFrom};

        let dir = std::env::temp_dir().join(format!("snapflare-fake-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let real = |name: &str| dir.join(name);
        let exit = ExitFlag::default();
        let mut f = FakeFs::new(Path::new("S"), Path::new("W"), Path::new("D"), Facts::default(), Adversaries::default());

        // an exclusive create onto a taken name
        OpenOptions::new().write(true).create_new(true).open(real("a")).unwrap();
        let taken = OpenOptions::new().write(true).create_new(true).open(real("a")).map(|_| ());
        f.create_new(&p("W/a")).unwrap();
        assert_eq!(taken.map_err(|e| e.kind() == std::io::ErrorKind::AlreadyExists), Err(true));
        assert_eq!(f.create_new(&p("W/a")), Err(FakeError::Taken));

        // the no-replace rename's answers, and the id it keeps
        OpenOptions::new().write(true).create_new(true).open(real("b")).unwrap();
        f.create_new(&p("W/b")).unwrap();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&real("a")), &real("b")),
            f.rename_no_replace(&p("W/a"), &p("W/b")));
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&real("none")), &real("c")),
            f.rename_no_replace(&p("W/none"), &p("W/c")));
        let id = |path: &Path| identity_of(&std::fs::File::open(path).unwrap()).unwrap().file;
        let before = id(&real("a"));
        let fake_before = f.identity(&p("W/a")).unwrap().file;
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&real("a")), &real("c")),
            f.rename_no_replace(&p("W/a"), &p("W/c")));
        assert_eq!(id(&real("c")), before);
        assert_eq!(f.identity(&p("W/c")).unwrap().file, fake_before);

        // a delete of a missing name, and the length after a write
        assert_eq!(std::fs::remove_file(real("none")).map_err(|e| e.kind() == std::io::ErrorKind::NotFound), Err(true));
        assert_eq!(f.delete(&p("W/none")), Ok(()));
        std::fs::write(real("c"), b"twelve bytes").unwrap();
        f.append(&p("W/c"), b"twelve bytes").unwrap();
        let len = identity_of(&std::fs::File::open(real("c")).unwrap()).unwrap().len;
        assert_eq!(f.identity(&p("W/c")).unwrap().len, len);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
