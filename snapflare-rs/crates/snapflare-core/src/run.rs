//! What one run of Snapflare is called, and what a later launch and the
//! running copy say to each other.
//!
//! The running copy holds `instance.lock` in its state folder and serves a
//! request channel; a later launch finds the lock held, sends one
//! [`LaunchRequest`] and reads one [`LaunchReply`]. Each message is a frame:
//! the 4 bytes `SNFL`, a little-endian `u16` protocol version, a
//! little-endian `u32` length, then that many bytes of JSON. The frame and the
//! reply's `answer` and `holder_build` never change shape, so builds of any
//! age read each other.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod order;
mod place;

pub use crate::record::journal::VolumeId;
pub use order::*;
pub use place::*;

/// This run's name: 64 random bits drawn at start-up, written as 16
/// lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RunToken(u64);

impl RunToken {
    pub const fn from_raw(raw: u64) -> RunToken { RunToken(raw) }

    pub const fn raw(self) -> u64 { self.0 }

    /// 16 hex digits, or `None`.
    pub fn parse(text: &str) -> Option<RunToken> {
        (text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u64::from_str_radix(text, 16).ok().map(RunToken))
            .flatten()
    }
}

impl fmt::Display for RunToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{:016x}", self.0) }
}

impl Serialize for RunToken {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.collect_str(self) }
}

impl<'de> Deserialize<'de> for RunToken {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<RunToken, D::Error> {
        let text = String::deserialize(d)?;
        RunToken::parse(&text).ok_or_else(|| serde::de::Error::custom("not 16 hex digits"))
    }
}

/// A moment on the wall clock, in milliseconds since the Unix epoch.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize)]
pub struct WallTime(pub u64);

impl WallTime {
    /// Now, by the system clock (a clock set before 1970 reads as 0).
    pub fn now() -> WallTime {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        WallTime(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
    }

    /// A Windows FILETIME (100 ns ticks since 1601), or `None` for one
    /// before 1970.
    pub fn from_filetime(ticks: i64) -> Option<WallTime> {
        const EPOCH_GAP: i64 = 116_444_736_000_000_000;
        let since = ticks.checked_sub(EPOCH_GAP).filter(|t| *t >= 0)?;
        Some(WallTime((since / 10_000) as u64))
    }
}

/// A stored per-boot value, compared exactly. A read that fails counts as
/// the same boot, so it releases nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum BootRead {
    Linux { boot_id: [u8; 16] },
    Mac { session: [u8; 16] },
    Windows { boot_id: u32 },
}

/// A state-folder file name whose owner was checked: only `state::own`
/// makes one, so every write into the state folder names its writer.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct OwnPath {
    path: PathBuf,
    owner: RunToken,
}

impl OwnPath {
    /// For `state::own` only.
    #[doc(hidden)]
    pub fn from_parts(path: PathBuf, owner: RunToken) -> OwnPath { OwnPath { path, owner } }

    pub fn path(&self) -> &Path { &self.path }

    /// The run that writes it.
    pub fn owner(&self) -> RunToken { self.owner }
}

/// Why `state::own` refused a name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameError {
    /// Longer than one name may be on the volume.
    TooLong,
    /// A path separator, a character Windows refuses in a name, or a
    /// trailing dot or space.
    BadChar,
    /// Nothing after the owner.
    Empty,
}

/// Which build sent a message.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BuildStamp {
    pub version: String,
    pub build: String,
}

impl BuildStamp {
    /// This build's.
    pub fn this() -> BuildStamp {
        BuildStamp { version: env!("CARGO_PKG_VERSION").to_owned(), build: String::new() }
    }
}

/// What a launch asks for, read once from its command line.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RequestKind {
    /// A plain launch: open the capture overlay.
    Capture,
    /// `--settings`: show the Settings window.
    Settings,
    /// `--login`: started at sign-in; nothing to open.
    SignIn,
    /// Started by the updater; nothing to open.
    Relaunched,
    /// `--resource-mark <label>`: the resource probe takes its baseline and
    /// names the next window close or capture end `label`. Any build and
    /// any session may send it.
    Mark { label: String },
}

/// A later launch's request to the running copy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub kind: RequestKind,
    pub build: BuildStamp,
    /// The sender's own run.
    pub from: RunToken,
}

/// The running copy's answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Answer {
    /// The request went to the running copy's loop.
    Done,
    /// The running copy is in another Windows session of this account.
    OtherSession,
    /// The running copy is another build.
    RefusedBuild,
    /// The running copy is quitting and acts on nothing more: the launch
    /// keeps trying until it is gone, and then starts as the running copy.
    Closing,
}

/// What the running copy sends back.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LaunchReply {
    pub answer: Answer,
    pub holder: RunToken,
    pub holder_build: BuildStamp,
}

/// Why Snapflare has no state folder this launch, which means it does not
/// start.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NoState {
    /// The folder could not be found, made or opened.
    Unavailable { folder: PathBuf, why: String },
}

impl NoState {
    /// The words a refused start shows.
    pub fn words(&self) -> String {
        match self {
            NoState::Unavailable { folder, why } => format!(
                "Snapflare can't start: it needs a folder of its own on this computer's drive, and {} couldn't be opened ({why}).",
                folder.display()),
        }
    }
}

/// The frame's first bytes.
const MAGIC: &[u8; 4] = b"SNFL";
/// The one protocol version so far.
pub const PROTOCOL: u16 = 1;
/// A frame's header: magic, version and length.
pub const HEADER: usize = 10;
/// The largest request frame, header included.
pub const REQUEST_LIMIT: usize = 4096;
/// The largest reply frame, header included.
pub const REPLY_LIMIT: usize = 1024;

/// `body` as a frame, or `None` when it would pass `limit`.
pub fn frame(body: &[u8], limit: usize) -> Option<Vec<u8>> {
    if HEADER + body.len() > limit { return None; }
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&PROTOCOL.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    Some(out)
}

/// The version and the JSON of one whole frame, or `None` when it is broken
/// (a wrong magic, a length that does not match, past `limit`).
pub fn unframe(bytes: &[u8], limit: usize) -> Option<(u16, &[u8])> {
    if bytes.len() < HEADER || bytes.len() > limit || &bytes[..4] != MAGIC { return None; }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    let len = u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]) as usize;
    (bytes.len() == HEADER + len).then(|| (version, &bytes[HEADER..]))
}

impl LaunchRequest {
    pub fn to_frame(&self) -> Option<Vec<u8>> {
        frame(&serde_json::to_vec(self).ok()?, REQUEST_LIMIT)
    }

    /// A request read from one frame. Another protocol version reads as
    /// `Err(version)`, which the holder answers `RefusedBuild`.
    pub fn from_frame(bytes: &[u8]) -> Option<Result<LaunchRequest, u16>> {
        let (version, json) = unframe(bytes, REQUEST_LIMIT)?;
        if version != PROTOCOL { return Some(Err(version)); }
        serde_json::from_slice(json).ok().map(Ok)
    }
}

impl LaunchReply {
    pub fn to_frame(&self) -> Option<Vec<u8>> {
        frame(&serde_json::to_vec(self).ok()?, REPLY_LIMIT)
    }

    pub fn from_frame(bytes: &[u8]) -> Option<LaunchReply> {
        let (_, json) = unframe(bytes, REPLY_LIMIT)?;
        serde_json::from_slice(json).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_16_hex_digits_both_ways() {
        let t = RunToken::from_raw(0x00ab_cdef_0123_4567);
        assert_eq!(t.to_string(), "00abcdef01234567");
        assert_eq!(RunToken::parse("00abcdef01234567"), Some(t));
        for bad in ["", "00abcdef0123456", "00abcdef012345678", "00abcdef0123456g", "+0abcdef01234567"] {
            assert_eq!(RunToken::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_request_and_a_reply_round_trip_through_their_frames() {
        let request = LaunchRequest { kind: RequestKind::Settings, build: BuildStamp::this(), from: RunToken::from_raw(7) };
        let bytes = request.to_frame().unwrap();
        assert_eq!(&bytes[..4], b"SNFL");
        assert_eq!(LaunchRequest::from_frame(&bytes), Some(Ok(request)));
        let mark = LaunchRequest {
            kind: RequestKind::Mark { label: "settings close".into() }, build: BuildStamp::this(), from: RunToken::from_raw(8),
        };
        assert_eq!(LaunchRequest::from_frame(&mark.to_frame().unwrap()), Some(Ok(mark)));
        for answer in [Answer::Done, Answer::Closing] {
            let reply = LaunchReply { answer, holder: RunToken::from_raw(9), holder_build: BuildStamp::this() };
            assert_eq!(LaunchReply::from_frame(&reply.to_frame().unwrap()), Some(reply));
        }
    }

    #[test]
    fn a_broken_frame_or_another_version_is_told_apart() {
        let request = LaunchRequest { kind: RequestKind::Capture, build: BuildStamp::this(), from: RunToken::from_raw(1) };
        let mut bytes = request.to_frame().unwrap();
        assert_eq!(LaunchRequest::from_frame(&bytes[..bytes.len() - 1]), None, "short");
        bytes[4] = 2;
        assert_eq!(LaunchRequest::from_frame(&bytes), Some(Err(2)));
        bytes[0] = b'X';
        assert_eq!(LaunchRequest::from_frame(&bytes), None, "magic");
        assert!(frame(&[0; REPLY_LIMIT], REPLY_LIMIT).is_none(), "past the limit");
    }
}
