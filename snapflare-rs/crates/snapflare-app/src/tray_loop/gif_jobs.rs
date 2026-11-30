//! Turning a GIF recording into a GIF. The recorder writes an MP4 into a work
//! folder, a `Gif` job converts it, and the result is named and moved into
//! the recordings folder (`snapflare_workers::gif_work`). Whatever goes
//! wrong, the MP4 is kept.

use std::path::PathBuf;

use snapflare_core::file_name::NameFacts;
use snapflare_core::record::contract::GifEvent;
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::wake::WakingReceiver;


/// A GIF recording under way: where its MP4 is and how its GIF will be named.
pub(super) struct GifPlan {
    pub(super) work: PathBuf,
    pub(super) dir: PathBuf,
    pub(super) pattern: String,
    pub(super) facts: NameFacts,
}

/// A recording being made into a GIF on its `Gif` job: where it answers,
/// and the flag the tray's Cancel sets.
pub(super) struct GifRunning {
    pub(super) rx: WakingReceiver<GifEvent>,
    pub(super) stop: CancelFlag,
}

/// An annotation burn on its `Burn` job: where it answers, and the flag
/// "Quit now" sets.
pub(super) struct BurnRunning {
    pub(super) rx: WakingReceiver<snapflare_platform::jobs::Converted>,
    pub(super) stop: CancelFlag,
}

/// A `Remux` job: the start's recovery, or the finish queue's close of one
/// recording; where it answers, the flag "Quit now" sets, and the one the
/// tray's Cancel GIF sets.
pub(super) struct RemuxRunning {
    pub(super) rx: WakingReceiver<snapflare_platform::jobs::RemuxAnswer>,
    pub(super) exit: snapflare_platform::child_api::ExitFlag,
    pub(super) cancel: CancelFlag,
    /// `Some` for a recording's finish: whether it makes a GIF.
    pub(super) finish: Option<Finishing>,
}

/// A recording on the finish queue, as its notices need it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Finishing {
    pub(super) gif: bool,
}
