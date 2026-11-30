//! The steps of a placement and of a recording's close, in the one order
//! they run, with the tables that say where a step may also run.

/// The steps that run inside a placement, in `RUN_ORDER`'s order. A
/// placement starts at `RecordNamed`. `SyncLinked` and `UnlinkTarget` are
/// the link-then-unlink capability's, which Windows never takes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PlaceStep {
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
    #[cfg(not(windows))] SyncLinked,
    #[cfg(not(windows))] UnlinkTarget,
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
    ReleaseReadBack,
    DeleteHeld,
    DropHeldRecord,
    MarkTold,
    RepeatDeletes,
}

impl PlaceStep {
    /// Every step this build has, in order.
    pub const ALL: &'static [PlaceStep] = &[
        PlaceStep::RecordNamed,
        PlaceStep::DeleteTarget,
        PlaceStep::CreateTarget,
        PlaceStep::RecordTargetId,
        PlaceStep::CopyData,
        PlaceStep::SyncTarget,
        PlaceStep::CheckTarget,
        PlaceStep::RecordRenaming,
        PlaceStep::SetAsideOld,
        PlaceStep::RecordOldKept,
        PlaceStep::PlaceTarget,
        #[cfg(not(windows))] PlaceStep::SyncLinked,
        #[cfg(not(windows))] PlaceStep::UnlinkTarget,
        PlaceStep::RecordPlaced,
        PlaceStep::DeleteOld,
        PlaceStep::WritePlaceRecord,
        PlaceStep::PostPlaceSync,
        PlaceStep::ReadBack,
        PlaceStep::RecordReadBackFailed,
        PlaceStep::RecordHolding,
        PlaceStep::WriteHeldRecord,
        PlaceStep::HoldLocal,
        PlaceStep::SyncHeld,
        PlaceStep::RecordVerified,
        PlaceStep::MarkHeld,
        PlaceStep::ReleaseReadBack,
        PlaceStep::DeleteHeld,
        PlaceStep::DropHeldRecord,
        PlaceStep::MarkTold,
        PlaceStep::RepeatDeletes,
    ];

    /// The step's name as the order tables write it.
    pub fn name(self) -> &'static str {
        match self {
            PlaceStep::RecordNamed => "RecordNamed",
            PlaceStep::DeleteTarget => "DeleteTarget",
            PlaceStep::CreateTarget => "CreateTarget",
            PlaceStep::RecordTargetId => "RecordTargetId",
            PlaceStep::CopyData => "CopyData",
            PlaceStep::SyncTarget => "SyncTarget",
            PlaceStep::CheckTarget => "CheckTarget",
            PlaceStep::RecordRenaming => "RecordRenaming",
            PlaceStep::SetAsideOld => "SetAsideOld",
            PlaceStep::RecordOldKept => "RecordOldKept",
            PlaceStep::PlaceTarget => "PlaceTarget",
            #[cfg(not(windows))]
            PlaceStep::SyncLinked => "SyncLinked",
            #[cfg(not(windows))]
            PlaceStep::UnlinkTarget => "UnlinkTarget",
            PlaceStep::RecordPlaced => "RecordPlaced",
            PlaceStep::DeleteOld => "DeleteOld",
            PlaceStep::WritePlaceRecord => "WritePlaceRecord",
            PlaceStep::PostPlaceSync => "PostPlaceSync",
            PlaceStep::ReadBack => "ReadBack",
            PlaceStep::RecordReadBackFailed => "RecordReadBackFailed",
            PlaceStep::RecordHolding => "RecordHolding",
            PlaceStep::WriteHeldRecord => "WriteHeldRecord",
            PlaceStep::HoldLocal => "HoldLocal",
            PlaceStep::SyncHeld => "SyncHeld",
            PlaceStep::RecordVerified => "RecordVerified",
            PlaceStep::MarkHeld => "MarkHeld",
            PlaceStep::ReleaseReadBack => "ReleaseReadBack",
            PlaceStep::DeleteHeld => "DeleteHeld",
            PlaceStep::DropHeldRecord => "DropHeldRecord",
            PlaceStep::MarkTold => "MarkTold",
            PlaceStep::RepeatDeletes => "RepeatDeletes",
        }
    }
}

/// Every step of a placement and of a recording's close, in the one order
/// they run. A step that runs at more than one point sits at its main point;
/// the others are `OTHER_POINTS`' and `RESTART_POINTS`' rows.
pub const RUN_ORDER: &[&str] = &["ClaimJournal", "MergeJournal", "DeleteClaimed", "ClaimTemp", "DeleteTemp",
    "CountRecoveryStart", "ClaimShared", "RecordLeftAlone", "ParkFolderMissing", "DeleteWorkDeleted", "RetryUndeleted",
    "ParkBusy", "SyncDeletes", "RecordCopyBackName", "CopyBack", "SyncCopyBack", "PlaceCopyBack", "RecordCopyBack",
    "ClearGifReady", "DeleteRoleFile", "CountAttempt", "ScanParts", "PieceStart", "CreatePlaceholder",
    "SyncPlaceholder", "RecordPlaceholderId", "PlacePlaceholder", "RecordFreshStem", "DeletePart", "CreatePart",
    "RecordPartId", "CreateRoleFile", "RecordGifReady", "RunGif", "RecordGifFailed", "RunFinish", "RecordSplit",
    "RecordInterrupted", "RecordFailure", "SyncPart", "RecordPlacing", "DeletePlaceholder", "CheckDel", "UnlinkDel",
    "DeleteChecked", "MovePart", "UnlinkOld", "SyncFolder", "ReturnToRemux", "RecordNamed", "DeleteTarget",
    "CreateTarget", "RecordTargetId", "CopyData", "SyncTarget", "CheckTarget", "RecordRenaming", "SetAsideOld",
    "RecordOldKept", "PlaceTarget", "SyncLinked", "UnlinkTarget", "RecordPlaced", "DeleteOld", "WritePlaceRecord",
    "PostPlaceSync", "ReadBack", "RecordReadBackFailed", "RecordHolding", "WriteHeldRecord", "HoldLocal", "SyncHeld",
    "RecordVerified", "MarkHeld", "ParkNotConfirmed", "RecordTryAgain", "ParkChangedBeforeCheck", "ParkSoundDiffers",
    "DeleteSource", "RecordKeeping", "KeepMove", "KeepFreshTo", "KeepDelete", "KeepNext", "RecordRenamed", "RecordWorkDeleted",
    "DeleteWork", "ClosePiece", "SendAnswer", "RecordDelivered", "ClearEntry", "ReleaseReadBack", "DeleteHeld",
    "DropHeldRecord", "MarkTold", "RepeatDeletes"];

/// Steps a Windows build never takes.
pub const NOT_ON_WINDOWS: &[&str] = &["DeletePlaceholder", "CheckDel", "UnlinkDel", "UnlinkOld", "SyncLinked",
    "UnlinkTarget", "ClaimShared"];

/// Windows' one-step delete of a final name by identity.
pub const WINDOWS_ONLY: &[&str] = &["DeleteChecked"];

/// The capability forms a Windows build runs, each the step order of one
/// form.
pub const FORM_RENAME: &[&str] = &["RecordNamed", "DeleteTarget", "CreateTarget", "RecordTargetId", "CopyData",
    "SyncTarget", "CheckTarget", "RecordRenaming", "SetAsideOld", "RecordOldKept", "PlaceTarget", "RecordPlaced",
    "DeleteOld", "WritePlaceRecord", "PostPlaceSync", "ReadBack", "RecordReadBackFailed", "RecordHolding",
    "WriteHeldRecord", "HoldLocal", "SyncHeld", "RecordVerified", "MarkHeld", "ReleaseReadBack", "DeleteHeld",
    "DropHeldRecord", "MarkTold", "RepeatDeletes"];
pub const FORM_CREATE_COPY: &[&str] = &["RecordNamed", "DeleteTarget", "RecordRenaming", "PlaceTarget",
    "RecordTargetId", "CopyData", "SyncTarget", "RecordPlaced", "DeleteOld", "WritePlaceRecord", "PostPlaceSync",
    "ReadBack", "RecordReadBackFailed", "RecordHolding", "WriteHeldRecord", "HoldLocal", "SyncHeld", "RecordVerified",
    "MarkHeld", "ReleaseReadBack", "DeleteHeld", "DropHeldRecord", "MarkTold", "RepeatDeletes"];
/// Rename's form up to a `PlaceTarget` that answers `Unsupported`, then
/// CreateCopy's from its `RecordRenaming`.
pub const FORM_RENAME_THEN_COPY: &[&str] = &["RecordNamed", "DeleteTarget", "CreateTarget", "RecordTargetId",
    "CopyData", "SyncTarget", "CheckTarget", "RecordRenaming", "PlaceTarget", "RecordRenaming", "PlaceTarget",
    "RecordTargetId", "CopyData", "SyncTarget", "RecordPlaced", "DeleteOld", "WritePlaceRecord", "PostPlaceSync",
    "ReadBack", "RecordReadBackFailed", "RecordHolding", "WriteHeldRecord", "HoldLocal", "SyncHeld", "RecordVerified",
    "MarkHeld", "ReleaseReadBack", "DeleteHeld", "DropHeldRecord", "MarkTold", "RepeatDeletes"];

/// Each row: a step and the steps it may run right before, off its main
/// point. `<end>` is the end of the call.
pub const OTHER_POINTS: &[(&str, &[&str])] = &[
    ("WritePlaceRecord", &["DeleteTarget", "DeleteOld", "DeleteHeld", "RepeatDeletes"]),
    ("DeleteTarget", &["RecordPlaced", "DeleteOld", "WritePlaceRecord", "RepeatDeletes", "<end>"]),
    ("CheckTarget", &["RecordRenaming", "RecordNamed", "WritePlaceRecord"]),
];

/// Each row: a step and the steps right after which a new attempt, pass or
/// piece starts at it.
pub const RESTART_POINTS: &[(&str, &[&str])] = &[
    ("RecordNamed", &["CopyData", "PostPlaceSync", "CheckTarget", "RecordReadBackFailed", "PlaceTarget"]),
    ("PostPlaceSync", &["ReadBack", "RecordReadBackFailed"]),
    ("RecordRenaming", &["CheckTarget", "PlaceTarget"]),
];

/// On the kinds in `MUST_PRECEDE_ON`, each row's step needs one of its steps
/// right before it.
pub const MUST_PRECEDE: &[(&str, &[&str])] = &[
    ("DeleteTarget", &["WritePlaceRecord"]),
    ("DeleteHeld", &["ReleaseReadBack"]),
];
pub const MUST_PRECEDE_ON: &[&str] = &["Network", "Virtual", "Unlisted"];
pub const MUST_PRECEDE_EVERY_KIND: &[&str] = &["DeleteHeld"];
pub const RELEASE_STEPS: &[&str] = &["ReleaseReadBack", "DeleteHeld", "DropHeldRecord", "MarkTold"];
pub const PERSON_STEPS: &[&str] = &["DeleteHeld", "DropHeldRecord", "MarkTold"];

/// Which identity question each record's comparison asks.
pub const IDENTITY_USES: &[(&str, &[&str])] = &[
    ("same_file", &["Placed.id", "StagedState.target_id"]),
    ("same_file_by_id", &[]),
    ("unchanged", &["Deleted.id", "ReplaceConfirmed.identity", "StagedState.old_aside"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_run_in_run_order() {
        let at = |name: &str| RUN_ORDER.iter().position(|s| *s == name).unwrap_or_else(|| panic!("{name}"));
        let places: Vec<usize> = PlaceStep::ALL.iter().map(|s| at(s.name())).collect();
        assert!(places.windows(2).all(|w| w[0] < w[1]), "{places:?}");
    }

    #[cfg(windows)]
    #[test]
    fn the_rename_form_is_every_windows_step() {
        let names: Vec<&str> = PlaceStep::ALL.iter().map(|s| s.name()).collect();
        assert_eq!(names, FORM_RENAME);
        assert!(names.iter().all(|n| !NOT_ON_WINDOWS.contains(n)));
    }
}
