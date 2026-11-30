//! A recording's close and recovery, one named step at a time. Every
//! journal write, file step and send of the close runs through [`step`], so
//! a test build can trace each one and cut the run before any of them, as a
//! crash or a power cut would.
//!
//! [`Step`] is the Windows build's list: core's `RUN_ORDER` less
//! `NOT_ON_WINDOWS`, in the same order. The crash model the close follows
//! (its names: `tests/fixtures/crash-model-steps.txt`) holds the same list as its `STEPS`;
//! the source tests compare all three.

/// The crash hook: the step trace, the cut and a test's action at a step.
#[cfg(any(test, feature = "fail-points"))]
pub mod crash;
/// The close of one recording, step by step.
pub mod drive;
/// The close's FFmpeg work: room, scan and finish.
pub mod finish;
/// The close's file steps, real and fake.
pub mod fs;
/// The recording journal and the staged placement's log.
pub mod journal;
/// The finish queue: one recording's close after its session.
#[cfg(windows)]
pub mod queue;
/// A later start's recovery: dead runs' journals claimed, each entry's
/// close resumed.
pub mod recover;
/// The crash test's cases: every run of one (shape, mode, plan).
#[cfg(test)]
mod case;
/// The close's first run on the fake volumes, against the crash model.
#[cfg(test)]
pub(crate) mod first_run;
/// A real recording's close on our FFmpeg.
#[cfg(all(test, windows))]
mod live;
/// The in-memory volumes the crash test runs the close on.
#[cfg(test)]
pub(crate) mod fake;
/// The crash model's shapes and modes the crash test runs.
#[cfg(test)]
pub(crate) mod shapes;
/// The crash test's harness and the source tests against the model.
#[cfg(test)]
mod gate;

use snapflare_core::run::PlaceStep;

/// Every step of a recording's close and recovery on Windows, in the one
/// order they run. A step that runs at more than one point sits at its main
/// point.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Step {
    // a dead run's state files claimed
    ClaimJournal,
    MergeJournal,
    DeleteClaimed,
    ClaimTemp,
    DeleteTemp,
    // each entry's recovery start
    CountRecoveryStart,
    RecordLeftAlone,
    ParkFolderMissing,
    // every job start
    DeleteWorkDeleted,
    RetryUndeleted,
    ParkBusy,
    SyncDeletes,
    RecordCopyBackName,
    CopyBack,
    SyncCopyBack,
    PlaceCopyBack,
    RecordCopyBack,
    // one attempt of a piece
    ClearGifReady,
    DeleteRoleFile,
    CountAttempt,
    ScanParts,
    PieceStart,
    CreatePlaceholder,
    SyncPlaceholder,
    RecordPlaceholderId,
    PlacePlaceholder,
    RecordFreshStem,
    DeletePart,
    CreatePart,
    RecordPartId,
    CreateRoleFile,
    RecordGifReady,
    RunGif,
    RecordGifFailed,
    RunFinish,
    RecordSplit,
    RecordInterrupted,
    RecordFailure,
    SyncPart,
    RecordPlacing,
    // the placement beside the final name
    DeleteChecked,
    MovePart,
    SyncFolder,
    ReturnToRemux,
    // the placement of a staged file: M's place_staged, V's journal its log
    RecordNamed,
    DeleteTarget,
    CreateTarget,
    RecordTargetId,
    CopyData,
    SyncTarget,
    CheckTarget,
    RecordRenaming,
    SetAsideOld,
    RecordOldKept,
    PlaceTarget,
    RecordPlaced,
    DeleteOld,
    WritePlaceRecord,
    PostPlaceSync,
    ReadBack,
    RecordReadBackFailed,
    RecordHolding,
    WriteHeldRecord,
    HoldLocal,
    SyncHeld,
    RecordVerified,
    MarkHeld,
    ParkNotConfirmed,
    RecordTryAgain,
    ParkChangedBeforeCheck,
    ParkSoundDiffers,
    DeleteSource,
    // a raw end's kept files
    RecordKeeping,
    KeepMove,
    KeepFreshTo,
    KeepDelete,
    KeepNext,
    // the close of a piece
    RecordRenamed,
    RecordWorkDeleted,
    DeleteWork,
    ClosePiece,
    // the final answer
    SendAnswer,
    RecordDelivered,
    ClearEntry,
    // the held copies' release at each start
    ReleaseReadBack,
    DeleteHeld,
    DropHeldRecord,
    MarkTold,
    // the place records' pass at each start
    RepeatDeletes,
}

impl Step {
    /// Every step, in order.
    pub const ALL: &'static [Step] = &[
        Step::ClaimJournal,
        Step::MergeJournal,
        Step::DeleteClaimed,
        Step::ClaimTemp,
        Step::DeleteTemp,
        Step::CountRecoveryStart,
        Step::RecordLeftAlone,
        Step::ParkFolderMissing,
        Step::DeleteWorkDeleted,
        Step::RetryUndeleted,
        Step::ParkBusy,
        Step::SyncDeletes,
        Step::RecordCopyBackName,
        Step::CopyBack,
        Step::SyncCopyBack,
        Step::PlaceCopyBack,
        Step::RecordCopyBack,
        Step::ClearGifReady,
        Step::DeleteRoleFile,
        Step::CountAttempt,
        Step::ScanParts,
        Step::PieceStart,
        Step::CreatePlaceholder,
        Step::SyncPlaceholder,
        Step::RecordPlaceholderId,
        Step::PlacePlaceholder,
        Step::RecordFreshStem,
        Step::DeletePart,
        Step::CreatePart,
        Step::RecordPartId,
        Step::CreateRoleFile,
        Step::RecordGifReady,
        Step::RunGif,
        Step::RecordGifFailed,
        Step::RunFinish,
        Step::RecordSplit,
        Step::RecordInterrupted,
        Step::RecordFailure,
        Step::SyncPart,
        Step::RecordPlacing,
        Step::DeleteChecked,
        Step::MovePart,
        Step::SyncFolder,
        Step::ReturnToRemux,
        Step::RecordNamed,
        Step::DeleteTarget,
        Step::CreateTarget,
        Step::RecordTargetId,
        Step::CopyData,
        Step::SyncTarget,
        Step::CheckTarget,
        Step::RecordRenaming,
        Step::SetAsideOld,
        Step::RecordOldKept,
        Step::PlaceTarget,
        Step::RecordPlaced,
        Step::DeleteOld,
        Step::WritePlaceRecord,
        Step::PostPlaceSync,
        Step::ReadBack,
        Step::RecordReadBackFailed,
        Step::RecordHolding,
        Step::WriteHeldRecord,
        Step::HoldLocal,
        Step::SyncHeld,
        Step::RecordVerified,
        Step::MarkHeld,
        Step::ParkNotConfirmed,
        Step::RecordTryAgain,
        Step::ParkChangedBeforeCheck,
        Step::ParkSoundDiffers,
        Step::DeleteSource,
        Step::RecordKeeping,
        Step::KeepMove,
        Step::KeepFreshTo,
        Step::KeepDelete,
        Step::KeepNext,
        Step::RecordRenamed,
        Step::RecordWorkDeleted,
        Step::DeleteWork,
        Step::ClosePiece,
        Step::SendAnswer,
        Step::RecordDelivered,
        Step::ClearEntry,
        Step::ReleaseReadBack,
        Step::DeleteHeld,
        Step::DropHeldRecord,
        Step::MarkTold,
        Step::RepeatDeletes,
    ];

    /// The step's name as the order tables and the crash model write it.
    pub fn name(self) -> &'static str {
        match self {
            Step::ClaimJournal => "ClaimJournal",
            Step::MergeJournal => "MergeJournal",
            Step::DeleteClaimed => "DeleteClaimed",
            Step::ClaimTemp => "ClaimTemp",
            Step::DeleteTemp => "DeleteTemp",
            Step::CountRecoveryStart => "CountRecoveryStart",
            Step::RecordLeftAlone => "RecordLeftAlone",
            Step::ParkFolderMissing => "ParkFolderMissing",
            Step::DeleteWorkDeleted => "DeleteWorkDeleted",
            Step::RetryUndeleted => "RetryUndeleted",
            Step::ParkBusy => "ParkBusy",
            Step::SyncDeletes => "SyncDeletes",
            Step::RecordCopyBackName => "RecordCopyBackName",
            Step::CopyBack => "CopyBack",
            Step::SyncCopyBack => "SyncCopyBack",
            Step::PlaceCopyBack => "PlaceCopyBack",
            Step::RecordCopyBack => "RecordCopyBack",
            Step::ClearGifReady => "ClearGifReady",
            Step::DeleteRoleFile => "DeleteRoleFile",
            Step::CountAttempt => "CountAttempt",
            Step::ScanParts => "ScanParts",
            Step::PieceStart => "PieceStart",
            Step::CreatePlaceholder => "CreatePlaceholder",
            Step::SyncPlaceholder => "SyncPlaceholder",
            Step::RecordPlaceholderId => "RecordPlaceholderId",
            Step::PlacePlaceholder => "PlacePlaceholder",
            Step::RecordFreshStem => "RecordFreshStem",
            Step::DeletePart => "DeletePart",
            Step::CreatePart => "CreatePart",
            Step::RecordPartId => "RecordPartId",
            Step::CreateRoleFile => "CreateRoleFile",
            Step::RecordGifReady => "RecordGifReady",
            Step::RunGif => "RunGif",
            Step::RecordGifFailed => "RecordGifFailed",
            Step::RunFinish => "RunFinish",
            Step::RecordSplit => "RecordSplit",
            Step::RecordInterrupted => "RecordInterrupted",
            Step::RecordFailure => "RecordFailure",
            Step::SyncPart => "SyncPart",
            Step::RecordPlacing => "RecordPlacing",
            Step::DeleteChecked => "DeleteChecked",
            Step::MovePart => "MovePart",
            Step::SyncFolder => "SyncFolder",
            Step::ReturnToRemux => "ReturnToRemux",
            Step::RecordNamed => "RecordNamed",
            Step::DeleteTarget => "DeleteTarget",
            Step::CreateTarget => "CreateTarget",
            Step::RecordTargetId => "RecordTargetId",
            Step::CopyData => "CopyData",
            Step::SyncTarget => "SyncTarget",
            Step::CheckTarget => "CheckTarget",
            Step::RecordRenaming => "RecordRenaming",
            Step::SetAsideOld => "SetAsideOld",
            Step::RecordOldKept => "RecordOldKept",
            Step::PlaceTarget => "PlaceTarget",
            Step::RecordPlaced => "RecordPlaced",
            Step::DeleteOld => "DeleteOld",
            Step::WritePlaceRecord => "WritePlaceRecord",
            Step::PostPlaceSync => "PostPlaceSync",
            Step::ReadBack => "ReadBack",
            Step::RecordReadBackFailed => "RecordReadBackFailed",
            Step::RecordHolding => "RecordHolding",
            Step::WriteHeldRecord => "WriteHeldRecord",
            Step::HoldLocal => "HoldLocal",
            Step::SyncHeld => "SyncHeld",
            Step::RecordVerified => "RecordVerified",
            Step::MarkHeld => "MarkHeld",
            Step::ParkNotConfirmed => "ParkNotConfirmed",
            Step::RecordTryAgain => "RecordTryAgain",
            Step::ParkChangedBeforeCheck => "ParkChangedBeforeCheck",
            Step::ParkSoundDiffers => "ParkSoundDiffers",
            Step::DeleteSource => "DeleteSource",
            Step::RecordKeeping => "RecordKeeping",
            Step::KeepMove => "KeepMove",
            Step::KeepFreshTo => "KeepFreshTo",
            Step::KeepDelete => "KeepDelete",
            Step::KeepNext => "KeepNext",
            Step::RecordRenamed => "RecordRenamed",
            Step::RecordWorkDeleted => "RecordWorkDeleted",
            Step::DeleteWork => "DeleteWork",
            Step::ClosePiece => "ClosePiece",
            Step::SendAnswer => "SendAnswer",
            Step::RecordDelivered => "RecordDelivered",
            Step::ClearEntry => "ClearEntry",
            Step::ReleaseReadBack => "ReleaseReadBack",
            Step::DeleteHeld => "DeleteHeld",
            Step::DropHeldRecord => "DropHeldRecord",
            Step::MarkTold => "MarkTold",
            Step::RepeatDeletes => "RepeatDeletes",
        }
    }

    /// The step a placement step is in this list, or `None` for one Windows
    /// never takes.
    pub fn of_place(step: PlaceStep) -> Option<Step> { Step::ALL.iter().copied().find(|s| s.name() == step.name()) }
}

/// What a file step acts on, as the crash model's trace names it after the
/// step: a final name, or a tokened file by the kind word in its name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role {
    /// A final name the person sees.
    Final,
    /// A piece's finish part.
    Fin,
    /// A GIF piece's part.
    Gif,
    /// A recorded part.
    Rec,
    /// An attempt's role file (cut, join, loudness copy, concat list).
    Role,
    /// A staged placement's nonce target.
    Place,
    /// A held copy in the state folder.
    Held,
    /// A placeholder's tokened name before its rename.
    Hold,
    /// A replace's set-aside old final.
    Old,
    /// A copied-back part.
    CopyBack,
}

impl Role {
    /// The word the crash model's trace writes after `@`.
    pub fn word(self) -> &'static str {
        match self {
            Role::Final => "final",
            Role::Fin => "fin",
            Role::Gif => "gif",
            Role::Rec => "rec",
            Role::Role => "role",
            Role::Place => "place",
            Role::Held => "held",
            Role::Hold => "hold",
            Role::Old => "old",
            Role::CopyBack => "cbrec",
        }
    }
}

/// The point before each step of the close: in a test build (or under the
/// fail-points feature) the crash hook traces it and may cut the run there;
/// nothing otherwise.
#[inline]
pub fn step(step: Step, role: Option<Role>) {
    #[cfg(any(test, feature = "fail-points"))]
    crash::before(step, role);
    #[cfg(not(any(test, feature = "fail-points")))]
    let _ = (step, role);
}

/// The piece a close has in hand, for a test's crash that strikes once per
/// piece; nothing otherwise.
#[inline]
pub fn piece_in_hand(id: &str, cur: usize) {
    #[cfg(any(test, feature = "fail-points"))]
    crash::piece(id, cur);
    #[cfg(not(any(test, feature = "fail-points")))]
    let _ = (id, cur);
}
