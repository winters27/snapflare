//! How the loop talks to a recording session it started: the session makes
//! its command channel and hands the sending end back in its first update,
//! and the loop sends each command through it.

use std::sync::mpsc::Sender;

use snapflare_core::record::contract::{SessionCmd, SessionEvent};
use snapflare_core::record::seam::SessionId;

/// A session's command line, made by the session's worker.
#[derive(Clone, Debug)]
pub struct SessionLink {
    pub id: SessionId,
    cmds: Sender<SessionCmd>,
}

impl SessionLink {
    pub fn new(id: SessionId, cmds: Sender<SessionCmd>) -> SessionLink { SessionLink { id, cmds } }

    /// Sends `cmd` to the session; false when the session has ended.
    pub fn send(&self, cmd: SessionCmd) -> bool { self.cmds.send(cmd).is_ok() }
}

/// What the loop gets from a session: its event, and with its first one the
/// link to send commands through.
#[derive(Debug)]
pub struct RecUpdate {
    pub link: Option<SessionLink>,
    pub event: SessionEvent,
}
