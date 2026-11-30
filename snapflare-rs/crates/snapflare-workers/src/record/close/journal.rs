//! The recording journal: this run's entries in `journal/<run>.json` in the
//! state folder, the whole file written again at every write (a temp, its
//! flush, the replacing rename), and the staged placement's log as journal
//! writes of the entry in hand.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use snapflare_core::record::journal::{Entry, JournalFile};
use snapflare_core::run::{FileIdentity, Named, PlaceCap, Placed, StagedState};

/// Where this run's entries are journaled.
pub trait JournalStore {
    /// The entry `id` written as `entry`, or removed with `None`.
    fn put(&mut self, id: &str, entry: Option<&Entry>) -> io::Result<()>;
    /// The stems every other journaled entry holds, in this run's journal
    /// and in every other journal file still there.
    fn other_stems(&self, id: &str) -> Vec<PathBuf>;
    /// The entry `id` as journaled now.
    fn get(&self, id: &str) -> Option<Entry>;
    /// This run's entry ids, in order.
    fn ids(&self) -> Vec<String>;
    /// A dead run's entries merged in by one write: an entry this run
    /// already holds is kept unless the other's write count is higher.
    fn merge(&mut self, entries: Vec<Entry>) -> io::Result<()>;
}

/// Folds `entries` into `into` by the merge rule.
fn merge_into(into: &mut BTreeMap<String, Entry>, entries: Vec<Entry>) {
    for e in entries {
        match into.get(&e.id) {
            Some(have) if have.rev >= e.rev => {}
            _ => { into.insert(e.id.clone(), e); }
        }
    }
}

/// A journal file as a claim reads it.
#[derive(Clone, Debug)]
pub enum Loaded {
    File(JournalFile),
    /// A later build's journal: claimed and kept unread.
    Newer,
    /// Torn or not a journal.
    Unreadable,
}

/// The journal folder as a later start's recovery sees it: every run's
/// files by name, each claimed by a no-replace rename to `<own>~<name>`
/// before it is read.
pub trait JournalDir {
    /// The file names in the folder, in name order.
    fn names(&mut self) -> Vec<String>;
    fn load(&mut self, name: &str) -> Loaded;
    /// False when `from` is gone or `to` is taken.
    fn rename_no_replace(&mut self, from: &str, to: &str) -> bool;
    fn remove(&mut self, name: &str);
    /// Whether the run that wrote `owner`'s files still lives.
    fn writer_live(&mut self, owner: &str) -> bool;
    /// This run's own journal.
    fn own(&mut self) -> &mut dyn JournalStore;
    /// The folder as itself, for a test's acts between pushes.
    #[cfg(test)]
    fn as_any(&mut self) -> Option<&mut dyn std::any::Any> { None }
}

/// The journal file's version.
const VERSION: u32 = 1;

/// This process's entries, by journal file, as each file holds them.
static FILES: Mutex<BTreeMap<PathBuf, JournalFile>> = Mutex::new(BTreeMap::new());

/// The entries `path` holds: this process's copy, read from the file at
/// the first touch.
fn file_at<'a>(files: &'a mut BTreeMap<PathBuf, JournalFile>, path: &Path) -> &'a mut JournalFile {
    files.entry(path.to_path_buf()).or_insert_with(|| {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<JournalFile>(&b).ok())
            .filter(|f| f.version == VERSION)
            .unwrap_or(JournalFile { version: VERSION, ..JournalFile::default() })
    })
}

/// This run's journal file.
pub struct RealJournal {
    path: PathBuf,
}

impl RealJournal {
    /// The journal at `path` (`<state>/journal/<run>.json`), its folder made.
    pub fn at(path: PathBuf) -> io::Result<RealJournal> {
        if let Some(folder) = path.parent() { std::fs::create_dir_all(folder)?; }
        Ok(RealJournal { path })
    }

    pub fn path(&self) -> &Path { &self.path }

    fn write(&self, file: &JournalFile) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(file).map_err(io::Error::other)?;
        crate::files::write_atomic(&self.path, &text)
    }
}

impl JournalStore for RealJournal {
    fn put(&mut self, id: &str, entry: Option<&Entry>) -> io::Result<()> {
        let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let file = file_at(&mut files, &self.path);
        let mut next = file.clone();
        match entry {
            Some(e) => { next.entries.insert(id.to_owned(), e.clone()); }
            None => { next.entries.remove(id); }
        }
        // The file still holds the last write when this one fails: so does
        // memory.
        self.write(&next)?;
        *file = next;
        Ok(())
    }

    fn other_stems(&self, id: &str) -> Vec<PathBuf> {
        let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let file = file_at(&mut files, &self.path);
        file.entries.iter().filter(|(k, _)| *k != id).flat_map(|(_, e)| e.stems()).collect()
    }

    fn get(&self, id: &str) -> Option<Entry> {
        let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        file_at(&mut files, &self.path).entries.get(id).cloned()
    }

    fn ids(&self) -> Vec<String> {
        let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        file_at(&mut files, &self.path).entries.keys().cloned().collect()
    }

    fn merge(&mut self, entries: Vec<Entry>) -> io::Result<()> {
        let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let file = file_at(&mut files, &self.path);
        let mut next = file.clone();
        merge_into(&mut next.entries, entries);
        self.write(&next)?;
        *file = next;
        Ok(())
    }
}

/// The real journal folder: one Snapflare runs at a time (the instance
/// lock), and a dead run's recorder children die with it in their job, so
/// every other run's files are a dead writer's.
#[cfg(windows)]
pub struct RealJournalDir {
    folder: PathBuf,
    own: RealJournal,
}

#[cfg(windows)]
impl RealJournalDir {
    /// `<state>/journal`, with this run's own file in it.
    pub fn at(folder: PathBuf, run: snapflare_core::run::RunToken) -> io::Result<RealJournalDir> {
        let own = RealJournal::at(folder.join(format!("{run}.json")))?;
        Ok(RealJournalDir { folder, own })
    }
}

#[cfg(windows)]
impl JournalDir for RealJournalDir {
    fn names(&mut self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.folder).map(|dir| {
            dir.filter_map(Result::ok).filter_map(|e| e.file_name().to_str().map(str::to_owned)).collect()
        }).unwrap_or_default();
        out.sort();
        out
    }

    fn load(&mut self, name: &str) -> Loaded {
        let Ok(bytes) = std::fs::read(self.folder.join(name)) else { return Loaded::Unreadable };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Loaded::Unreadable };
        match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(v) if v > u64::from(VERSION) => Loaded::Newer,
            _ => serde_json::from_value(value).map_or(Loaded::Unreadable, Loaded::File),
        }
    }

    fn rename_no_replace(&mut self, from: &str, to: &str) -> bool {
        let exit = snapflare_platform::child_api::ExitFlag::default();
        matches!(crate::state::rename_no_replace(&exit, crate::state::MoveFrom::Path(&self.folder.join(from)),
                                                 &self.folder.join(to)),
                 snapflare_core::run::MoveAnswer::Moved)
    }

    fn remove(&mut self, name: &str) { let _ = std::fs::remove_file(self.folder.join(name)); }

    fn writer_live(&mut self, _owner: &str) -> bool { false }

    fn own(&mut self) -> &mut dyn JournalStore { &mut self.own }
}

/// A journal kept in memory, for the tests: every write lands.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryJournal {
    pub entries: BTreeMap<String, Entry>,
    pub writes: usize,
}

#[cfg(test)]
impl JournalStore for MemoryJournal {
    fn put(&mut self, id: &str, entry: Option<&Entry>) -> io::Result<()> {
        self.writes += 1;
        match entry {
            Some(e) => { self.entries.insert(id.to_owned(), e.clone()); }
            None => { self.entries.remove(id); }
        }
        Ok(())
    }

    fn other_stems(&self, id: &str) -> Vec<PathBuf> {
        self.entries.iter().filter(|(k, _)| *k != id).flat_map(|(_, e)| e.stems()).collect()
    }

    fn get(&self, id: &str) -> Option<Entry> { self.entries.get(id).cloned() }

    fn ids(&self) -> Vec<String> { self.entries.keys().cloned().collect() }

    fn merge(&mut self, entries: Vec<Entry>) -> io::Result<()> {
        self.writes += 1;
        merge_into(&mut self.entries, entries);
        Ok(())
    }
}

/// The staged placement's log: each record one journal write of the entry
/// in hand. A failed write fails the placement's step before its I/O.
#[cfg_attr(not(windows), allow(dead_code, reason = "the staged placement is Windows'"))]
pub(crate) struct EntryLog<'a> {
    pub entry: &'a mut Entry,
    pub journal: &'a mut dyn JournalStore,
    /// The first write that failed, for the close to stop on.
    pub failed: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code, reason = "the staged placement is Windows'"))]
impl EntryLog<'_> {
    fn write(&mut self, change: impl FnOnce(&mut StagedState)) -> io::Result<()> {
        let mut next = self.entry.clone();
        next.rev += 1;
        change(next.staged.get_or_insert_with(StagedState::default));
        match self.journal.put(&next.id, Some(&next)) {
            Ok(()) => {
                *self.entry = next;
                Ok(())
            }
            Err(e) => {
                self.failed.get_or_insert_with(|| e.to_string());
                Err(e)
            }
        }
    }
}

#[cfg(windows)]
impl crate::files::PlaceLog for EntryLog<'_> {
    fn state(&self) -> StagedState { self.entry.staged.clone().unwrap_or_default() }

    fn named(&mut self, named: &Named) -> io::Result<()> {
        let named = named.clone();
        self.write(|s| {
            // A new target starts its own records; what was placed or held
            // before stays.
            s.named = Some(named);
            s.target_id = None;
            s.renaming = None;
            s.old_aside = None;
            s.old_kept = false;
        })
    }

    fn target_id(&mut self, id: FileIdentity) -> io::Result<()> { self.write(|s| s.target_id = Some(id)) }

    fn renaming(&mut self, to: &Path, cap: PlaceCap, aside: Option<FileIdentity>, target: Option<FileIdentity>)
        -> io::Result<()> {
        let to = to.to_path_buf();
        self.write(|s| {
            s.renaming = Some((to.clone(), cap));
            s.old_aside = aside.map(|id| (to, id));
            if let Some(target) = target { s.target_id = Some(target); }
        })
    }

    fn old_kept(&mut self, _old: &Path) -> io::Result<()> { self.write(|s| s.old_kept = true) }

    fn placed(&mut self, placed: &Placed) -> io::Result<()> {
        let placed = placed.clone();
        self.write(|s| s.placed = Some(placed))
    }

    fn read_back_failed(&mut self, count: u8) -> io::Result<()> { self.write(|s| s.read_back_failed = count) }

    fn holding(&mut self, nonce: u64) -> io::Result<()> { self.write(|s| s.holding = Some(nonce)) }

    fn verified(&mut self) -> io::Result<()> { self.write(|s| s.verified = true) }

    fn try_again(&mut self) -> io::Result<()> { self.write(|s| s.read_back_failed = 1) }
}

#[cfg(all(test, windows))]
mod tests {
    use std::path::Path;

    use snapflare_core::run::{FileIdentity, Named, PlaceCap, WallTime};

    use super::*;
    use crate::files::PlaceLog as _;

    fn entry() -> Entry {
        serde_json::from_value(serde_json::json!({
            "id": "01", "run": "000000000000000a", "format": "Mp4", "fps": 30, "go_us": null, "kbps": 160,
            "base": "D/S", "place": "InPlace", "phase": "Placing", "cur": 0, "pieces": [[]], "placeholder": null,
            "part": null, "roles": [], "final_path": null, "final_id": null, "piece_stem": null, "attempts": 1,
            "scan": false, "interrupted": false, "redo": 0, "gone": 0, "placed": [], "work_deleted": [],
            "undeleted": [], "parked": null, "keeping": null, "staged": null, "any_video": false, "left": [],
            "answer": null, "delivered": false
        })).unwrap()
    }

    fn id(n: u128) -> FileIdentity { FileIdentity { file: Some(n), volume: 1, len: 0, modified: WallTime(1), created: None } }

    #[test]
    fn each_placement_record_is_one_journal_write_of_the_entry() {
        let mut e = entry();
        let mut journal = MemoryJournal::default();
        let mut log = EntryLog { entry: &mut e, journal: &mut journal, failed: None };
        let named = Named { target: "D/S.mp4.t.snapflare-place-part".into(), final_path: "D/S.mp4".into(), len: 3,
                            sha256: [7; 32], nonce: 9 };
        log.named(&named).unwrap();
        log.target_id(id(1)).unwrap();
        log.renaming(Path::new("D/S.mp4"), PlaceCap::Rename, Some(id(2)), Some(id(3))).unwrap();
        // a new target starts its own records again
        log.named(&named).unwrap();
        let state = log.state();
        assert_eq!((state.named, state.target_id, state.renaming, state.old_aside), (Some(named), None, None, None));
        log.read_back_failed(2).unwrap();
        log.try_again().unwrap();
        log.verified().unwrap();
        assert_eq!(journal.writes, 7);
        let kept = journal.entries["01"].staged.clone().unwrap();
        assert!(kept.verified && kept.read_back_failed == 1);
    }
}
