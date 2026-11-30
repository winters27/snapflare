//! Recent captures, as the tray sees them: the `recent` thread
//! (`snapflare_workers::recent`, started by the binary) keeps the last
//! [`KEEP`] pictures that left Snapflare in the app's cache folder; this is
//! the loop's end of it.

use std::sync::mpsc::Sender;

use image::RgbaImage;
use snapflare_platform::jobs::{RecentCmd, RecentReply};
use snapflare_platform::wake::WakingReceiver;

pub use snapflare_platform::jobs::{RecentEntry as Entry, RECENT_KEEP as KEEP, RECENT_THUMB_BOX as THUMB};
pub use snapflare_platform::jobs::RecentReply as Reply;

/// The loop's end of the `recent` thread. Dropping it ends the thread once
/// what was asked is done.
pub struct Recent {
    cmds: Sender<RecentCmd>,
    replies: WakingReceiver<RecentReply>,
}

impl Recent {
    /// The ends of the `recent` thread's two channels.
    pub fn new(cmds: Sender<RecentCmd>, replies: WakingReceiver<RecentReply>) -> Recent { Recent { cmds, replies } }

    /// Keep `img`, the picture of capture `session` (replacing what that
    /// session kept before).
    pub fn record(&self, session: u64, img: RgbaImage) { let _ = self.cmds.send(RecentCmd::Write { session, img }); }

    /// Read a kept picture back, to copy it or to edit it.
    pub fn load(&self, id: &str, edit: bool) { let _ = self.cmds.send(RecentCmd::Load { id: id.to_owned(), edit }); }

    /// Turn keeping on or off; off deletes what is kept.
    pub fn set_enabled(&self, on: bool) { let _ = self.cmds.send(RecentCmd::Enable(on)); }

    /// Delete everything kept.
    #[allow(dead_code)]
    pub fn clear(&self) { let _ = self.cmds.send(RecentCmd::Clear); }

    /// What the thread has said since the last call.
    pub fn poll(&self) -> Vec<Reply> { self.replies.try_iter().collect() }
}
