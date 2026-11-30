//! The session's side of one `--audio-pump` child: spawned from the
//! running image into our jobs, told its build, its part and its client,
//! and read line by line by its own reader thread.
//!
//! A pump that dies or fails mid-recording ends only its own pipe: FFmpeg
//! reads the end of that input and records on with the rest. The session
//! holds its own copy of each part's pipe server, so it can end that input
//! itself whatever the pump's threads do.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use snapflare_core::log;
use snapflare_core::record::contract::{
    BuildLine, PumpArg, PumpOpen, PumpOpenWhy, PumpReport, PumpRequest, PumpSource, RefusedLine,
};
use snapflare_platform::child_api::KillSlot;
use snapflare_platform::wake::{start_named, Body};
use windows::Win32::Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE};

use super::pump_windows::{created_ns_of, PIPE_PREFIX};

/// Every open, and every part's pipe, has this bound.
const BOUND: Duration = Duration::from_secs(5);
/// How long a stopped pump gets to exit before it is killed.
const EXIT_WAIT: Duration = Duration::from_secs(2);
/// No request line reaches this, so a child's full stdin pipe never holds
/// up the session.
const LINE_MAX: usize = 512;

/// What the reader thread passes on.
enum Seen {
    Report(PumpReport),
    /// A child of another build.
    Refused,
    /// Its stdout ended: the child is gone.
    Gone,
}

/// Why a pump did not get to its part.
#[derive(Debug, PartialEq, Eq)]
pub enum PumpStartError {
    /// A pump of another build: Snapflare was updated in place.
    OtherBuild,
    OpenFailed { why: PumpOpenWhy, hresult: i32 },
    /// It ended, or said nothing, before its open or its pipe.
    NoAnswer,
    /// It could not be started.
    Spawn(String),
}

/// The open every recording asks of a pump: 48 kHz stereo float, 2 s of
/// never-drop queue and a 200 ms engine buffer.
pub fn open_of(source: PumpSource) -> PumpOpen {
    PumpOpen { source, rate: 48_000, channels: 2, queue_ms: 2000, engine_ms: 200 }
}

/// One request line, never long enough to fill a pipe's buffer.
fn line(req: &PumpRequest) -> String {
    let line = serde_json::to_string(req).unwrap_or_default();
    assert!(line.len() < LINE_MAX, "a pump request line of {} bytes", line.len());
    line
}

/// A fresh part pipe name: 128 random bits.
pub fn fresh_pipe() -> String {
    format!("{PIPE_PREFIX}{:016x}{:016x}", crate::state::random_u64(), crate::state::random_u64())
}

/// An FFmpeg's pid and creation time, for the pump's client check.
pub fn client_of(child: &Child) -> (u32, i64) {
    (child.id(), created_ns_of(HANDLE(child.as_raw_handle())).unwrap_or_default())
}

pub struct PumpChild {
    child: Child,
    stdin: Option<ChildStdin>,
    seen: mpsc::Receiver<Seen>,
    /// The part it is feeding.
    part: Option<(u32, u8)>,
    name: &'static str,
    /// Our copy of the part's pipe server.
    server: Option<OwnedHandle>,
    /// Reports read since the session last took them.
    reports: Vec<PumpReport>,
    gone: bool,
}

/// A pump's pipe server copied into this process from the pump's own
/// handle value, so ending the input never waits on the pump.
fn copy_server(pump: &Child, server: u64) -> Option<OwnedHandle> {
    let mut copy = HANDLE::default();
    // SAFETY: the pump's process handle is open while `pump` lives; a
    // stale or foreign value only fails the copy.
    let made = unsafe {
        DuplicateHandle(HANDLE(pump.as_raw_handle()), HANDLE(server as usize as *mut _),
                        windows::Win32::System::Threading::GetCurrentProcess(), &mut copy, 0, false, DUPLICATE_SAME_ACCESS)
    };
    match made {
        // SAFETY: the copy is ours alone from here on.
        Ok(()) => Some(unsafe { OwnedHandle::from_raw_handle(copy.0) }),
        Err(e) => {
            log::push(format!("snapflare: a sound pump's pipe could not be copied ({e}); its own close ends it"));
            None
        }
    }
}

impl PumpChild {
    /// Starts a pump for `source` in `slot`, tells it our build and waits
    /// for its device to open.
    pub fn start(source: PumpSource, slot: &KillSlot) -> Result<PumpChild, PumpStartError> {
        Self::launch(source, slot)?.opened()
    }

    /// Starts a pump for `source` in `slot` and tells it our build, without
    /// waiting for its device: [`PumpChild::opened`] waits, so several
    /// pumps open at once.
    pub fn launch(source: PumpSource, slot: &KillSlot) -> Result<PumpChild, PumpStartError> {
        let name = match source { PumpSource::System => "rec-audio-sys", PumpSource::Mic { .. } => "rec-audio-mic" };
        let arg = serde_json::to_string(&PumpArg::Open(open_of(source))).unwrap_or_default();
        let mut cmd = crate::children::mode_command("--audio-pump");
        cmd.arg(arg).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = crate::children::spawn_child(&mut cmd, slot).map_err(|e| PumpStartError::Spawn(e.to_string()))?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (tell, seen) = mpsc::channel();
        if let Some(stdout) = stdout {
            let reader = Body::new(move |_| {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let seen = match serde_json::from_str::<PumpReport>(line.trim()) {
                        Ok(report) => Seen::Report(report),
                        Err(_) if serde_json::from_str::<RefusedLine>(line.trim()).is_ok() => Seen::Refused,
                        Err(_) => continue,
                    };
                    if tell.send(seen).is_err() { return; }
                }
                let _ = tell.send(Seen::Gone);
            });
            if start_named(name, reader).is_err() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(PumpStartError::Spawn("its reader did not start".into()));
            }
        }
        let mut pump = PumpChild { child, stdin, seen, part: None, name, server: None, reports: Vec::new(), gone: false };
        let build = serde_json::to_string(&BuildLine { build: super::pump::build_id().to_owned() }).unwrap_or_default();
        if !pump.write(&build) { return Err(pump.fail(PumpStartError::NoAnswer)); }
        Ok(pump)
    }

    /// The launched pump once its device has opened, within the bound.
    pub fn opened(mut self) -> Result<PumpChild, PumpStartError> {
        let opened = self.wait_for(|r| match r {
            PumpReport::Opened { .. } => Some(Ok(())),
            PumpReport::OpenFailed { why, hresult } => Some(Err(PumpStartError::OpenFailed { why: *why, hresult: *hresult })),
            PumpReport::Fatal { .. } => Some(Err(PumpStartError::NoAnswer)),
            _ => None,
        });
        match opened {
            Ok(Ok(())) => Ok(self),
            Ok(Err(e)) | Err(e) => Err(self.fail(e)),
        }
    }

    fn write(&mut self, text: &str) -> bool {
        let Some(stdin) = self.stdin.as_mut() else { return false };
        stdin.write_all(text.as_bytes()).and_then(|()| stdin.write_all(b"\n")).and_then(|()| stdin.flush()).is_ok()
    }

    fn send(&mut self, req: &PumpRequest) -> bool { self.write(&line(req)) }

    /// Waits up to the bound for a report `pick` answers, keeping the rest
    /// for the session.
    fn wait_for<T>(&mut self, mut pick: impl FnMut(&PumpReport) -> Option<T>) -> Result<T, PumpStartError> {
        let end = Instant::now() + BOUND;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.seen.recv_timeout(left) {
                Ok(Seen::Report(report)) => {
                    if let Some(answer) = pick(&report) { return Ok(answer); }
                    self.note(&report);
                    self.reports.push(report);
                }
                Ok(Seen::Refused) => return Err(PumpStartError::OtherBuild),
                Ok(Seen::Gone) | Err(_) => return Err(PumpStartError::NoAnswer),
            }
        }
    }

    /// Ends a pump that failed its start and hands back why.
    fn fail(mut self, why: PumpStartError) -> PumpStartError {
        self.stop();
        why
    }

    /// Starts part `part` on base `base_ns`: the pipe's name once the pump
    /// has made it.
    pub fn start_part(&mut self, part: u32, attempt: u8, base_ns: i64) -> Result<String, PumpStartError> {
        self.server = None;
        let pipe = fresh_pipe();
        if !self.send(&PumpRequest::Part { part, attempt, base_ns, pipe: pipe.clone() }) {
            return Err(PumpStartError::NoAnswer);
        }
        self.part = Some((part, attempt));
        let server = self.wait_for(|r| match r {
            PumpReport::PipeReady { part: p, attempt: a, server } if (*p, *a) == (part, attempt) => Some(*server),
            _ => None,
        })?;
        self.server = server.and_then(|s| copy_server(&self.child, s));
        Ok(pipe)
    }

    /// The session's `EndPart`: the pump writes what it holds, closes the
    /// pipe and says `PartEnded`.
    pub fn end_part(&mut self) {
        if let Some((part, attempt)) = self.part.take() {
            self.send(&PumpRequest::EndPart { part, attempt });
        }
    }

    /// Ends FFmpeg's input from this pump: our copy closed, after
    /// `DisconnectNamedPipe` when the pump still runs (what it left in the
    /// pipe goes; a pump done with its part has written all it will).
    pub fn end_input(&mut self, disconnect: bool) {
        let Some(copy) = self.server.take() else { return };
        if disconnect {
            // SAFETY: the copy is open until it drops below.
            unsafe { let _ = windows::Win32::System::Pipes::DisconnectNamedPipe(HANDLE(copy.as_raw_handle())); }
        }
        drop(copy);
    }

    /// Kills this pump alone, by its own handle.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        self.stdin = None;
    }

    /// What it said since the last look, and whether its process has
    /// exited (said once).
    pub fn take(&mut self) -> (Vec<PumpReport>, bool) {
        self.drain();
        let mut reports = std::mem::take(&mut self.reports);
        reports.retain(|r| !matches!(r, PumpReport::PipeReady { .. }));
        let gone = !self.gone && matches!(self.child.try_wait(), Ok(Some(_)));
        if gone {
            self.gone = true;
            self.end_input(false);
        }
        (reports, gone)
    }

    /// Names the part's FFmpeg, which the pump checks its pipe's client against.
    pub fn client(&mut self, pid: u32, created_ns: i64) {
        if let Some((part, attempt)) = self.part {
            self.send(&PumpRequest::Client { part, attempt, pid, created_ns });
        }
    }

    /// Reads what has come in without waiting, logs what matters and keeps
    /// it for the session.
    pub fn drain(&mut self) {
        while let Ok(seen) = self.seen.try_recv() {
            match seen {
                Seen::Report(report) => {
                    self.note(&report);
                    self.reports.push(report);
                }
                Seen::Refused => {}
                Seen::Gone => log::push(format!("{}: the sound pump ended", self.name)),
            }
        }
    }

    fn note(&self, report: &PumpReport) {
        match report {
            PumpReport::Tick { .. } | PumpReport::PipeReady { .. } => {}
            other => log::push(format!("{}: {other:?}", self.name)),
        }
    }

    /// The recording's end: the part ended, stdin closed (the pump's stop),
    /// and the exit waited for, then killed past its bound.
    pub fn stop(&mut self) {
        if let Some((part, attempt)) = self.part.take() {
            self.send(&PumpRequest::EndPart { part, attempt });
        }
        self.end_input(false);
        self.stdin = None;
        let end = Instant::now() + EXIT_WAIT;
        while Instant::now() < end {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                _ => break,
            }
        }
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            log::push(format!("{}: the sound pump did not stop; ended", self.name));
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.drain();
    }
}

impl Drop for PumpChild {
    fn drop(&mut self) {
        if self.stdin.is_some() { self.stop(); }
        self.end_input(false);
    }
}

/// A pump that did not come up, as the session's state machine reads it.
pub fn pump_fail(why: &PumpStartError) -> snapflare_core::record::session::PumpFail {
    use snapflare_core::record::contract::DropReason;
    use snapflare_core::record::session::{drop_reason, PumpFail};
    match why {
        PumpStartError::OtherBuild => PumpFail::OtherBuild,
        PumpStartError::OpenFailed { why, .. } => PumpFail::Drop(drop_reason(*why)),
        PumpStartError::NoAnswer | PumpStartError::Spawn(_) => PumpFail::Drop(DropReason::OpenFailed),
    }
}

/// The start failure in words for the person, for the source `kind`
/// ("microphone" or "system audio").
pub fn start_failure_text(kind: &str, mic: bool, why: &PumpStartError) -> String {
    match why {
        PumpStartError::OtherBuild => RESTART_FOR_UPDATE.to_owned(),
        PumpStartError::OpenFailed { why: PumpOpenWhy::Blocked, .. } if mic => MIC_BLOCKED.to_owned(),
        PumpStartError::OpenFailed { why: PumpOpenWhy::Missing, .. } if mic => MIC_MISSING.to_owned(),
        PumpStartError::OpenFailed { hresult, .. } => {
            format!("recording {kind} failed while opening the device (0x{:08X}).", *hresult as u32)
        }
        PumpStartError::NoAnswer => format!(
            "the {kind} did not begin recording within 5 seconds. Another app may be using the audio device \
             in exclusive mode."
        ),
        PumpStartError::Spawn(e) => format!("recording {kind} couldn't start: {e}"),
    }
}

pub const RESTART_FOR_UPDATE: &str = "Restart Snapflare to finish the update.";

pub const MIC_BLOCKED: &str = "Windows is not letting Snapflare use the microphone.\n\n\
    In Settings, go to Privacy & Security, then Microphone, and switch on both \
    \"Microphone access\" and \"Let desktop apps access your microphone\". \
    Then try again.";

pub const MIC_MISSING: &str = "No microphone was found.\n\n\
    Connect a microphone and make it the default recording device in the \
    Windows Sound settings, then try again. If one is already connected, \
    check that \"Microphone access\" and \"Let desktop apps access your \
    microphone\" are both on, under Settings, Privacy & Security, Microphone.\n\n\
    To record without a microphone, choose system audio only.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_or_missing_microphone_gets_its_advice() {
        let blocked = PumpStartError::OpenFailed { why: PumpOpenWhy::Blocked, hresult: 0x8007_0005_u32 as i32 };
        let missing = PumpStartError::OpenFailed { why: PumpOpenWhy::Missing, hresult: 0x8007_0490_u32 as i32 };
        assert_eq!(start_failure_text("microphone", true, &blocked), MIC_BLOCKED);
        assert!(MIC_BLOCKED.contains("Privacy & Security"));
        assert_eq!(start_failure_text("microphone", true, &missing), MIC_MISSING);
        assert!(MIC_MISSING.ends_with("choose system audio only."));
        assert_eq!(start_failure_text("system audio", false, &blocked),
                   "recording system audio failed while opening the device (0x80070005).");
    }

    #[test]
    fn another_build_asks_for_a_restart() {
        assert_eq!(start_failure_text("microphone", true, &PumpStartError::OtherBuild), "Restart Snapflare to finish the update.");
        assert!(start_failure_text("system audio", false, &PumpStartError::NoAnswer).contains("within 5 seconds"));
    }

    #[test]
    fn request_lines_stay_short_and_pipe_names_are_fresh() {
        let pipe = fresh_pipe();
        assert!(pipe.starts_with(r"\\.\pipe\snapflare-rec-") && pipe.len() == PIPE_PREFIX.len() + 32, "{pipe}");
        assert_ne!(pipe, fresh_pipe());
        let long = line(&PumpRequest::Part { part: u32::MAX, attempt: u8::MAX, base_ns: i64::MIN, pipe });
        assert!(long.len() < LINE_MAX, "{long}");
        let client = line(&PumpRequest::Client { part: u32::MAX, attempt: u8::MAX, pid: u32::MAX, created_ns: i64::MAX });
        assert!(client.len() < LINE_MAX);
        assert_eq!(open_of(PumpSource::System), PumpOpen { source: PumpSource::System, rate: 48_000, channels: 2,
            queue_ms: 2000, engine_ms: 200 });
    }
}
