//! What a destination volume is, and what placing a finished file there
//! says: the work place a save or a recording is written through, the
//! identity of a file read on its own handle, and the records and answers
//! of a placement.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{BootRead, VolumeId, WallTime};

/// Where a save or a recording is written: straight into the destination
/// folder, or first on this computer and then copied there.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum WorkPlace {
    InPlace { dest: DestVolume, cap: PlaceCap },
    Staged { dest: DestVolume, why: StagedWhy, cap: PlaceCap, same_volume: bool },
}

impl WorkPlace {
    pub fn dest(&self) -> &DestVolume {
        match self {
            WorkPlace::InPlace { dest, .. } | WorkPlace::Staged { dest, .. } => dest,
        }
    }
}

/// The destination folder's volume.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DestVolume {
    pub kind: DestKind,
    pub id: VolumeId,
    /// The drive as the person knows it, for the words.
    pub label: String,
    /// The folder's path below its volume's root.
    pub rel: PathBuf,
    /// The largest file the volume holds, when its format sets one.
    pub max_file: Option<u64>,
    /// The longest name the volume takes, at most 255.
    pub name_max: u16,
}

/// What kind of volume a destination is, by its driver. Anything not
/// positively `Local`, `Network` or `Memory` is `Virtual`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DestKind {
    Local,
    Network { protocol: NetProtocol },
    Virtual,
    Unlisted,
    Memory,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum NetProtocol {
    Smb,
    Nfs,
    NineP,
    WebDav,
    Afp,
}

/// How a finished file is put at its final name on that volume.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PlaceCap {
    Rename,
    LinkUnlink,
    CreateCopy,
}

/// Why a destination is written through this computer first.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StagedWhy {
    Cloud { client: CloudClient },
    ClientUnreadable { client: CloudClient },
    Network,
    Virtual,
    Unlisted,
    NoRename,
    Late,
    CopiedBack,
}

/// A sync client's shown name, as cloud detection found it.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct CloudClient(pub String);

/// Why a destination's volume could not be read.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum VolumeReadError {
    TimedOut,
    Io { why: String },
}

/// Where a volume's `VolumeId::Fs` id came from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum IdSource {
    FsIoc,
    ByUuid,
}

/// A staged file's destination: its final name and the volume's answer.
/// `item` is the caller's stable id for the placement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct StagedTarget {
    pub final_path: PathBuf,
    pub dest: DestVolume,
    pub cap: PlaceCap,
    pub same_volume: bool,
    pub item: u32,
}

/// What a placement says.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PlaceAnswer {
    /// `held`: the local copy now lives in held/, so the caller deletes no
    /// source.
    Placed { path: PathBuf, held: bool },
    Taken { target: PathBuf, taken: PathBuf },
    Busy { retry_at: WallTime },
    FolderMissing,
    NoRoom { needed: u64, free: u64, quota: bool },
    SourceGone,
    TooLarge { limit: u64, why: TooLargeWhy },
    Denied { folder: PathBuf, why: DeniedWhy },
    NotConfirmed { folder: PathBuf },
    ChangedBeforeCheck { folder: PathBuf },
    /// Stopped before its next step, no attempt counted.
    Stopped { why: StopWhy },
}

/// Why a placement stopped before its next step.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StopWhy {
    /// The exit flag (Quit).
    Exit,
    /// A placement, held or place record failed to write.
    StateUnwritable,
    /// The local copy could not be moved into held/; it stays where it is.
    HoldFailed,
}

/// Which of Windows error 5's meanings a refused write had.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DeniedWhy {
    /// The folder refuses new files.
    Folder,
    /// The source refuses a delete open.
    NoDelete,
    /// Controlled folder access protects the folder.
    ControlledFolder,
}

/// A replace the person confirmed in the Save As dialog. Put it back passes
/// none: it always places at the next free name.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Replace {
    Person(ReplaceConfirmed),
}

/// The Save As dialog's Replace: the target's identity read at the answer,
/// compared by `unchanged`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReplaceConfirmed {
    pub identity: Option<FileIdentity>,
}

/// What a placement's log holds so far.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct StagedState {
    pub named: Option<Named>,
    pub target_id: Option<FileIdentity>,
    pub renaming: Option<(PathBuf, PlaceCap)>,
    pub placed: Option<Placed>,
    pub old_aside: Option<(PathBuf, FileIdentity)>,
    pub old_kept: bool,
    pub read_back_failed: u8,
    pub holding: Option<u64>,
    pub verified: bool,
}

/// The target a placement copies into, and what the final must hold.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Named {
    pub target: PathBuf,
    pub final_path: PathBuf,
    pub len: u64,
    pub sha256: [u8; 32],
    pub nonce: u64,
}

/// A final placed: `sha256` is what it must hold, and `id` its identity
/// read on the place's own handle after its last write.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Placed {
    pub path: PathBuf,
    pub mtime: WallTime,
    pub len: u64,
    pub sha256: [u8; 32],
    pub id: Option<FileIdentity>,
}

/// An adopt judge's answer on a final that is not ours by identity.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AdoptAnswer {
    Same { len: u64, sha256: [u8; 32] },
    Different,
    Busy,
    Stopped,
}

/// Names this placement deleted on a Network, Virtual or Unlisted
/// destination, repeated until two passes find every one gone.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PlaceRecord {
    pub dest: VolumeId,
    pub folder_rel: PathBuf,
    pub deleted: Vec<Deleted>,
    pub written: WallTime,
    pub boot: BootRead,
    pub clean_passes: u8,
}

/// One name a place record lists, with the identity read on the delete's
/// own handle.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Deleted {
    pub path: PathBuf,
    pub id: FileIdentity,
}

/// A file's identity, read on its own handle: the file id (`None` when
/// neither id read gave one), the volume serial, the length and the two
/// times. Compared only through `IdentityMatch`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct FileIdentity {
    pub file: Option<u128>,
    pub volume: u64,
    pub len: u64,
    pub modified: WallTime,
    pub created: Option<WallTime>,
}

/// The two questions asked of two identities.
pub trait IdentityMatch {
    /// Which file: the file id and volume, plus the creation time when both
    /// sides have one. With no file id on either side it is false. On a
    /// Network destination it is false unless both sides have a creation
    /// time.
    fn same_file(&self, other: &FileIdentity, on: &DestKind) -> bool;
    /// Unchanged since read: every field present on both sides is equal.
    fn unchanged(&self, other: &FileIdentity) -> bool;
}

/// A creation time of zero or all ones counts as none.
fn real_time(t: Option<WallTime>) -> Option<WallTime> { t.filter(|t| t.0 != 0 && t.0 != u64::MAX) }

impl IdentityMatch for FileIdentity {
    fn same_file(&self, other: &FileIdentity, on: &DestKind) -> bool {
        let (Some(a), Some(b)) = (self.file, other.file) else { return false };
        if a != b || self.volume != other.volume { return false; }
        match (real_time(self.created), real_time(other.created)) {
            (Some(x), Some(y)) => x == y,
            _ => !matches!(on, DestKind::Network { .. }),
        }
    }

    fn unchanged(&self, other: &FileIdentity) -> bool {
        let file = match (self.file, other.file) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        let created = match (real_time(self.created), real_time(other.created)) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        };
        file && created && self.volume == other.volume && self.len == other.len && self.modified == other.modified
    }
}

/// A held copy's record, `held/<A>.<nonce>.json` beside its held file.
/// `copy` is false when another program deleted the local file before the
/// hold: the record is still written so the later boot's release reads the
/// final back and tells the person.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct HeldRecord {
    pub nonce: u64,
    pub why: HeldWhy,
    pub final_path: PathBuf,
    pub dest: VolumeId,
    pub rel: PathBuf,
    pub len: u64,
    pub sha256: [u8; 32],
    pub placed_boot: BootRead,
    pub state: HeldState,
    pub unseen_boots: u8,
    pub last_seen: WallTime,
    pub copy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum HeldWhy {
    Unlisted,
    UnprovenRead,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum HeldState {
    Holding,
    Held,
    Told,
}

/// Held bytes per destination drive, for the room words.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct HeldOn {
    pub drive: String,
    pub bytes: u64,
}

/// Why a file is larger than its destination takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TooLargeWhy {
    Fat32,
    StoppedAt { free: u64 },
    /// Windows' WebDAV redirector answered 223.
    WebDavLimit { limit: u64 },
}

/// What a no-replace rename answered.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MoveAnswer {
    Moved,
    Taken,
    Busy,
    SourceGone,
    /// The next capability is needed.
    Unsupported,
    TargetFolderGone,
    Denied { why: DeniedWhy },
    Io { why: String },
    Stopped,
}

/// What a release pass tells the loop.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum HeldNotice {
    Gone { nonce: u64, name: String, drive: String },
    NotWhole { nonce: u64, name: String, drive: String, copy: bool },
    Unseen { drive: String, bytes: u64, since: WallTime },
}

impl HeldNotice {
    /// The notice's words, as the start tells it and its attention row
    /// tells it again.
    pub fn words(&self) -> String {
        use crate::record::contract::words;
        match self {
            HeldNotice::Gone { name, drive, .. } => words::HELD_GONE.replace("<name>", name).replace("<drive>", drive),
            HeldNotice::NotWhole { name, drive, copy: true, .. } =>
                words::HELD_NOT_WHOLE.replace("<name>", name).replace("<drive>", drive),
            HeldNotice::NotWhole { name, drive, copy: false, .. } =>
                words::HELD_NOT_WHOLE_NO_COPY.replace("<name>", name).replace("<drive>", drive),
            HeldNotice::Unseen { drive, bytes, since } => {
                let date = chrono::DateTime::from_timestamp_millis(i64::try_from(since.0).unwrap_or(0))
                    .map(|d| d.with_timezone(&chrono::Local).format("%-d %B %Y").to_string()).unwrap_or_default();
                words::HELD_UNSEEN.replace("<size>", &size_words(*bytes)).replace("<drive>", drive).replace("<date>", &date)
            }
        }
    }
}

/// A size as the notices say it: whole MB, or GB to one place.
pub fn size_words(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{:.0} MB", mb.max(1.0)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(file: Option<u128>, created: Option<u64>) -> FileIdentity {
        FileIdentity { file, volume: 7, len: 10, modified: WallTime(5), created: created.map(WallTime) }
    }

    #[test]
    fn same_file_needs_the_id_and_a_matching_creation_time() {
        let local = DestKind::Local;
        let smb = DestKind::Network { protocol: NetProtocol::Smb };
        assert!(id(Some(1), Some(9)).same_file(&id(Some(1), Some(9)), &local));
        assert!(!id(Some(1), Some(9)).same_file(&id(Some(1), Some(8)), &local), "a freed id reused");
        assert!(!id(Some(1), Some(9)).same_file(&id(Some(2), Some(9)), &local), "a tunnelled creation time");
        assert!(!id(None, Some(9)).same_file(&id(None, Some(9)), &local), "no id: the name rules");
        assert!(id(Some(1), None).same_file(&id(Some(1), Some(9)), &local));
        assert!(!id(Some(1), None).same_file(&id(Some(1), Some(9)), &smb), "Network needs both times");
        assert!(!id(Some(1), Some(0)).same_file(&id(Some(1), Some(0)), &smb), "zero is no time");
        assert!(id(Some(1), Some(9)).same_file(&id(Some(1), Some(9)), &smb));
        let mut other_volume = id(Some(1), Some(9));
        other_volume.volume = 8;
        assert!(!id(Some(1), Some(9)).same_file(&other_volume, &local));
    }

    #[test]
    fn unchanged_compares_every_field_both_sides_have() {
        let a = id(Some(1), Some(9));
        assert!(a.unchanged(&a));
        assert!(a.unchanged(&id(None, None)), "missing fields are not compared");
        let mut longer = a;
        longer.len = 11;
        assert!(!a.unchanged(&longer));
        let mut touched = a;
        touched.modified = WallTime(6);
        assert!(!a.unchanged(&touched));
        assert!(!a.unchanged(&id(Some(2), Some(9))));
    }

    #[test]
    fn an_identity_survives_its_json() {
        let a = FileIdentity { file: Some(u128::MAX - 3), volume: u64::MAX, len: 1, modified: WallTime(2), created: None };
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<FileIdentity>(&text).unwrap(), a);
    }

    #[test]
    fn filetimes_read_as_wall_time() {
        assert_eq!(WallTime::from_filetime(116_444_736_000_000_000), Some(WallTime(0)));
        assert_eq!(WallTime::from_filetime(116_444_736_000_000_000 + 12_340_000), Some(WallTime(1234)));
        assert_eq!(WallTime::from_filetime(0), None);
    }
}
