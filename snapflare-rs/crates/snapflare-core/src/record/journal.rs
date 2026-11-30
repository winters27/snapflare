//! What a recording's journal records: the volumes it writes to, and one
//! entry per recording from its stop until its answer is delivered.
//!
//! The entry is the close's whole memory across a crash: every file it
//! names with the identity read when it was made, the piece in hand and its
//! phase, what each piece became, and the final answer. Every write of it is
//! one step of `record::close::Step`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::run::{FileIdentity, IdSource, RunToken, StagedState, StagedTarget, WallTime};

/// Which volume a file is on, as it was read when the entry was made.
/// `Share.serial` matches across host strings only when both strings
/// resolve to address sets that share an address; Linux NFS has no serial.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum VolumeId {
    Windows { guid_path: String, serial: u32 },
    Fs { id: Vec<u8>, source: IdSource },
    Btrfs { fsid: [u8; 16] },
    Apple { vol_uuid: [u8; 16] },
    Share { server: String, share: String, serial: Option<u32> },
    Mount { source: String, fstype: String },
    Unknown,
}

/// V's journal phases.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum JournalPhase {
    Claiming,
    Recording,
    Scanning,
    Remuxing,
    Placing,
    Copying,
    Copied,
    Keeping,
    Renamed,
    LeftAlone,
}

/// What a piece became.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum EndKind {
    Finished,
    RawMkv,
    FreeSpace,
    Gif,
    Direct,
    Missing,
    Damaged,
}

/// One placed piece: its file (none for a piece that went missing) and how
/// it ended.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SavedPiece {
    pub path: Option<PathBuf>,
    pub kind: EndKind,
}

/// The format a recording finishes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FinishFormat {
    Mp4,
    Mkv,
}

impl FinishFormat {
    /// The finished file's extension, with its dot.
    pub fn ext(self) -> &'static str {
        match self {
            FinishFormat::Mp4 => ".mp4",
            FinishFormat::Mkv => ".mkv",
        }
    }
}

/// A GIF recording's own close: the GIF's rate and width, and where the
/// GIF stands. Its piece is made into `<stem>.gif` from the work file; once
/// the GIF fails it finishes to the entry's MP4 instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct GifHand {
    pub fps: u32,
    /// 0 keeps the source's width.
    pub width: u32,
    /// The GIF runs are next: journaled before the GIF part is made, so a
    /// later job that finds it set (and did not set it itself) clears it
    /// with the files it deletes.
    pub ready: bool,
    /// The GIF failed: the piece finishes to the MP4.
    pub failed: bool,
    /// The checked GIF part is being placed.
    pub placing: bool,
}

/// A file the entry names. A tokened name (one of the grammar's work names)
/// is ours by its name; a final name only by the identity journaled for it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct FileRef {
    pub path: PathBuf,
    pub id: Option<FileIdentity>,
    pub tokened: bool,
    /// A part's length at the session's end: a part journaled with bytes is
    /// never empty, even when it is gone.
    #[serde(default)]
    pub len: u64,
}

impl FileRef {
    pub fn tokened(path: PathBuf) -> FileRef { FileRef { path, id: None, tokened: true, len: 0 } }

    pub fn final_name(path: PathBuf, id: Option<FileIdentity>) -> FileRef {
        FileRef { path, id, tokened: false, len: 0 }
    }

    /// The same name, its identity as just read.
    pub fn stamped(&self, id: FileIdentity) -> FileRef { FileRef { id: Some(id), ..self.clone() } }

    /// Whether two refs name the same file as the journal holds it.
    pub fn same(&self, other: &FileRef) -> bool { self.path == other.path && self.id == other.id }
}

/// The final name the piece in hand takes, and its placeholder.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PieceStem {
    /// The stem's path: the final name less its extension.
    pub stem: PathBuf,
    pub claimed_at: WallTime,
    /// The placeholder: tokened until its rename onto the final name.
    pub hold: Option<FileRef>,
}

/// Why an entry waits.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Parked {
    PlacementBusy,
    FolderMissing,
    /// The destination's read-back did not match twice: the local copy is
    /// kept, read back again at the next start or on the person's Try again.
    NotConfirmed,
    /// The placed final was moved, deleted or changed before its check: the
    /// local copy is kept for the person's answer.
    ChangedBeforeCheck,
}

impl Parked {
    /// A park that waits on the person, never on time passing: no push
    /// within the run and no crashed start counted for it.
    pub fn on_person(self) -> bool { matches!(self, Parked::NotConfirmed | Parked::ChangedBeforeCheck) }
}

/// One step of an end state's keeping, done by identity so a redo finds it
/// done.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum KeepStep {
    /// A part moved with no replace onto its own `.mkv` name.
    Move { from: FileRef, to: PathBuf },
    /// A raw part placed by the staged placement onto its own `.mkv` name.
    Copy { from: FileRef, to: PathBuf },
    /// A placeholder deleted by its identity.
    Delete { file: FileRef },
}

/// An end state in hand: its steps in order, the next one, and what each
/// done Move or Copy step kept.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Keeping {
    pub steps: Vec<KeepStep>,
    pub next: usize,
    pub kind: EndKind,
    pub out: Vec<SavedPiece>,
}

/// The recording's final answer, journaled with the last piece's close.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Answer {
    /// Every placed piece in order, and files left that may be ours.
    Saved { pieces: Vec<SavedPiece>, left: Vec<PathBuf> },
    TooShort,
    NoFrames,
    /// Three starts in a row crashed on the same step, or every file it
    /// names is gone: nothing more is done, and the files still there are
    /// named for the person.
    LeftAlone { files: Vec<PathBuf> },
}

/// Where an entry's work files are and how its finished files get to their
/// folder.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum EntryPlace {
    /// Beside the final names, moved onto them with no replace.
    InPlace,
    /// In the local work folder `work`, placed by the staged placement.
    Staged { target: Box<StagedTarget>, work: PathBuf },
}

/// One recording's entry.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Entry {
    /// The recording's id, 32 hex digits.
    pub id: String,
    /// The run that made the entry.
    pub run: RunToken,
    pub format: FinishFormat,
    /// The recording's frame rate, its countdown's go on part 1's base (µs)
    /// and its sound's AAC rate, kbit/s: what the finish reads the parts by.
    pub fps: u32,
    pub go_us: Option<u64>,
    pub kbps: u32,
    /// The reserved stem: the first final name less its extension.
    pub base: PathBuf,
    pub place: EntryPlace,
    pub phase: JournalPhase,
    /// The piece in hand.
    pub cur: usize,
    /// Each piece's parts, in order.
    pub pieces: Vec<Vec<FileRef>>,
    /// The reserved final name's placeholder.
    pub placeholder: Option<FileRef>,
    /// The piece in hand's finish part.
    pub part: Option<FileRef>,
    /// The attempt's role files.
    pub roles: Vec<FileRef>,
    pub final_path: Option<PathBuf>,
    pub final_id: Option<FileIdentity>,
    pub piece_stem: Option<PieceStem>,
    /// The piece in hand's counted attempts.
    pub attempts: u8,
    /// A scan is in progress.
    pub scan: bool,
    /// Our own stop cut the attempt in hand: it is redone under its own
    /// number.
    pub interrupted: bool,
    /// Times another program took the piece in hand's checked output.
    pub redo: u8,
    /// Parts of the piece in hand journaled with bytes and now gone.
    pub gone: u32,
    pub placed: Vec<SavedPiece>,
    /// Files listed for deletion before their deletes.
    pub work_deleted: Vec<FileRef>,
    /// Files whose delete was refused, retried at each job start.
    pub undeleted: Vec<FileRef>,
    pub parked: Option<Parked>,
    pub keeping: Option<Keeping>,
    /// The staged placement's records for the file in hand.
    pub staged: Option<StagedState>,
    /// A piece held video under one frame.
    pub any_video: bool,
    /// Files left that may be ours, named in the answer.
    pub left: Vec<PathBuf>,
    pub answer: Option<Answer>,
    pub delivered: bool,
    /// The entry's write count, so a merge of two journals keeps the later.
    #[serde(default)]
    pub rev: u64,
    /// Starts in a row that crashed before the entry moved on; at three it
    /// is left alone.
    #[serde(default)]
    pub starts: u8,
    /// A GIF recording's GIF; `None` for an MP4 or MKV recording.
    #[serde(default)]
    pub gif: Option<GifHand>,
}

/// An entry's progress: its piece in hand, then its phase's rank. Any step
/// forward ends a run of crashed starts.
pub fn progress(e: &Entry) -> (usize, i8) {
    let rank = match e.phase {
        JournalPhase::Recording => -1,
        JournalPhase::Remuxing => 0,
        JournalPhase::Placing => 1,
        JournalPhase::Copying => 2,
        JournalPhase::Keeping => 4,
        JournalPhase::Renamed => 5,
        JournalPhase::LeftAlone => 6,
        JournalPhase::Claiming | JournalPhase::Scanning | JournalPhase::Copied => 9,
    };
    (e.cur, rank)
}

impl Entry {
    /// The GIF, while it is still to be made.
    pub fn gif_on(&self) -> Option<GifHand> { self.gif.filter(|g| !g.failed) }

    /// The piece in hand's extension, its dot included: `.gif` while the
    /// GIF is still to be made, else the finish's.
    pub fn ext(&self) -> &'static str { if self.gif_on().is_some() { ".gif" } else { self.format.ext() } }

    /// The piece in hand's final name, once its stem is known.
    pub fn final_of(&self, stem: &Path) -> PathBuf { with_ext(stem, self.ext()) }

    /// The piece in hand's stem: its own, else the reserved one while
    /// nothing is placed.
    pub fn stem_in_hand(&self) -> Option<PathBuf> {
        match &self.piece_stem {
            Some(ps) => Some(ps.stem.clone()),
            None if self.placed.is_empty() => Some(self.base.clone()),
            None => None,
        }
    }

    /// Every file the entry names, for the free-stem search.
    pub fn stems(&self) -> Vec<PathBuf> {
        let mut out = vec![self.base.clone()];
        if let Some(ps) = &self.piece_stem { out.push(ps.stem.clone()); }
        if let Some(f) = &self.final_path { out.push(stem_of(f)); }
        for p in self.placed.iter().filter_map(|p| p.path.as_ref()) { out.push(stem_of(p)); }
        if let Some(k) = &self.keeping {
            for s in &k.steps {
                if let KeepStep::Move { to, .. } | KeepStep::Copy { to, .. } = s { out.push(stem_of(to)); }
            }
        }
        for p in &self.left { out.push(stem_of(p)); }
        out
    }
}

/// What a saved recording tells the person beyond "saved": the pieces kept
/// as MKV or missing, by name. `None` when every piece finished.
pub fn saved_notice(answer: &Answer) -> Option<String> {
    use crate::record::contract::words_v;
    let Answer::Saved { pieces, .. } = answer else { return None };
    let names = |kind: EndKind| -> Vec<String> {
        pieces.iter().filter(|p| p.kind == kind)
            .map(|p| p.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            .collect()
    };
    let mut lines = Vec::new();
    let lossless = names(EndKind::FreeSpace);
    if !lossless.is_empty() { lines.push(words_v::V_KEPT_LOSSLESS.replace("<name>", &lossless.join(", "))); }
    let raw = names(EndKind::RawMkv);
    let split = pieces.len() == 2 && pieces[0].kind == EndKind::Finished && pieces[1].kind == EndKind::RawMkv;
    if split {
        lines.push(words_v::V_SPLIT_MKV.replace("<name>", &raw.join(", ")));
    } else if !raw.is_empty() {
        lines.push(words_v::V_KEPT_MKV.replace("<name>", &raw.join(", ")));
    }
    let missing = names(EndKind::Missing);
    if !missing.is_empty() { lines.push(words_v::V_FINAL_MISSING.replace("<name>", &missing.join(", "))); }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// `stem` with `ext` (its dot included) after it.
pub fn with_ext(stem: &Path, ext: &str) -> PathBuf {
    let mut text = stem.as_os_str().to_owned();
    text.push(ext);
    PathBuf::from(text)
}

/// A final name less its extension.
pub fn stem_of(path: &Path) -> PathBuf { path.with_extension("") }

/// A journal file: this run's entries by id.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct JournalFile {
    pub version: u32,
    pub entries: std::collections::BTreeMap<String, Entry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stem_takes_its_extension_after_a_dot_in_its_name() {
        assert_eq!(with_ext(Path::new(r"C:\Rec\clip 1.5"), ".mp4"), PathBuf::from(r"C:\Rec\clip 1.5.mp4"));
        assert_eq!(stem_of(Path::new(r"C:\Rec\clip 1.5.mkv")), PathBuf::from(r"C:\Rec\clip 1.5"));
        assert_eq!(FinishFormat::Mkv.ext(), ".mkv");
    }
}
