//! The children of one Windows recording as its session drives them: a
//! sound pump per source and each attempt's FFmpeg, every one in the
//! session's own job (its `KillSlot`, nested in the app's kill-on-close
//! job), FFmpeg's `-progress` and stderr read by their helper threads.
//! A single FFmpeg or pump is killed by its own handle, so the rest go on;
//! Quit now kills the whole job.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use snapflare_core::log;
use snapflare_core::record::contract::{PumpSource, Source};
use snapflare_core::record::session::{PumpFail, SessionInput};
use snapflare_platform::child_api::{KillSlot, VerifiedFfmpeg};
use snapflare_platform::wake::{start_named, Body};

use super::pump_client::{client_of, pump_fail, start_failure_text, PumpChild};

/// What a recording session asks of its children; a test drives a fake.
pub(crate) trait Kids {
    /// The pump for `source`, its device open.
    fn start_pump(&mut self, source: Source) -> Result<(), PumpFail> {
        self.launch_pump(source)?;
        self.await_pump(source)
    }
    /// The pump for `source` started, its device still opening, so the
    /// start's other work (and the other pump) goes on meanwhile.
    fn launch_pump(&mut self, source: Source) -> Result<(), PumpFail>;
    /// The launched pump for `source` once its device is open.
    fn await_pump(&mut self, _source: Source) -> Result<(), PumpFail> { Ok(()) }
    /// `source`'s pipe for part `part`, attempt `attempt`, on `base_ns`.
    fn start_part(&mut self, source: Source, part: u32, attempt: u8, base_ns: i64) -> Result<String, PumpFail>;
    /// FFmpeg on `args`; every pump with a part learns it as its client.
    fn spawn(&mut self, args: &[OsString]) -> Result<(), String>;
    /// `q` on FFmpeg's stdin.
    fn ask_to_finish(&mut self);
    /// FFmpeg killed by its own handle and waited for.
    fn kill(&mut self);
    /// `EndPart` to every pump with a part.
    fn end_parts(&mut self);
    fn kill_pump(&mut self, source: Source);
    fn end_input(&mut self, source: Source, disconnect: bool);
    /// Every pump not in `keep` stopped and let go.
    fn keep_pumps(&mut self, keep: &[Source]);
    /// What came since the last look, as the session's inputs.
    fn poll(&mut self) -> Vec<SessionInput>;
    /// The recording's end: FFmpeg killed if it still runs, each pump's
    /// stdin closed and its exit waited for (killed past its bound).
    fn stop_all(&mut self);
    /// Quit now: the session's job killed, every child at once.
    fn kill_all(&mut self);
    /// The cards and monitors as DXGI describes them now, for the capture.
    fn displays(&mut self) -> snapflare_core::record::capture::DisplayMap;
}

/// What FFmpeg's helper threads pass on.
enum FfSeen {
    Line(String),
    Progress { frame: u64, dup: u64, drop: u64 },
    /// Its stderr ended.
    Closed,
}

/// The attempt's FFmpeg.
struct Ff {
    child: Child,
    stdin: Option<ChildStdin>,
    seen: mpsc::Receiver<FfSeen>,
    /// Its last progress block: frames, repeated, dropped.
    #[cfg(feature = "soak")]
    last: Option<(u64, u64, u64)>,
}

pub(crate) struct RealKids {
    ffmpeg: VerifiedFfmpeg,
    slot: KillSlot,
    pumps: Vec<(Source, PumpChild)>,
    /// Pumps started whose devices are still opening.
    launched: Vec<(Source, PumpChild)>,
    ff: Option<Ff>,
    /// The chosen microphone's id; `None` for the default.
    mic: Option<String>,
}

impl RealKids {
    pub(crate) fn new(ffmpeg: VerifiedFfmpeg, mic: Option<String>) -> RealKids {
        RealKids { ffmpeg, slot: KillSlot::new(), pumps: Vec::new(), launched: Vec::new(), ff: None, mic }
    }

    /// A pump that did not come up, logged in its words.
    fn failed(source: Source, why: &super::pump_client::PumpStartError) -> PumpFail {
        let kind = if source == Source::Mic { "microphone" } else { "system audio" };
        log!("snapflare: {}", start_failure_text(kind, source == Source::Mic, why));
        pump_fail(why)
    }

    fn pump(&mut self, source: Source) -> Option<&mut PumpChild> {
        self.pumps.iter_mut().find(|(s, _)| *s == source).map(|(_, p)| p)
    }
}

/// Reads FFmpeg's stderr line by line (a line ends at `\n` or `\r`, since
/// FFmpeg redraws its status line with a carriage return), each cut at
/// 512 bytes.
fn read_lines(mut pipe: impl Read, tell: &mpsc::Sender<FfSeen>) {
    const LONGEST: usize = 512;
    let mut chunk = [0u8; 8192];
    let mut line = Vec::with_capacity(LONGEST);
    let send = |line: &mut Vec<u8>| {
        if !line.is_empty() {
            let _ = tell.send(FfSeen::Line(String::from_utf8_lossy(line).into_owned()));
            line.clear();
        }
    };
    while let Some(n) = pipe.read(&mut chunk).ok().filter(|&n| n > 0) {
        for &byte in &chunk[..n] {
            match byte {
                b'\n' | b'\r' => send(&mut line),
                _ if line.len() < LONGEST => line.push(byte),
                _ => {}
            }
        }
    }
    send(&mut line);
}

/// Reads `-progress` blocks: each ends at its `progress=` line.
fn read_progress(pipe: impl Read, tell: &mpsc::Sender<FfSeen>) {
    let (mut frame, mut dup, mut drop) = (0, 0, 0);
    for line in BufReader::new(pipe).lines() {
        let Ok(line) = line else { break };
        let Some((key, value)) = line.trim().split_once('=') else { continue };
        let n = || value.trim().parse::<u64>().unwrap_or(0);
        match key {
            "frame" => frame = n(),
            "dup_frames" => dup = n(),
            "drop_frames" => drop = n(),
            "progress" => if tell.send(FfSeen::Progress { frame, dup, drop }).is_err() { return },
            _ => {}
        }
    }
}

/// How long FFmpeg's last stderr lines are waited for after its exit.
const LAST_WORDS: Duration = Duration::from_millis(500);

impl Kids for RealKids {
    fn launch_pump(&mut self, source: Source) -> Result<(), PumpFail> {
        let pump_source = match source {
            Source::Mic => PumpSource::Mic { id: self.mic.clone() },
            _ => PumpSource::System,
        };
        // Only an earlier pump of this source goes, opened or still opening.
        let keep: Vec<Source> = self.pumps.iter().chain(&self.launched).map(|(s, _)| *s).filter(|s| *s != source).collect();
        self.keep_pumps(&keep);
        let pump = PumpChild::launch(pump_source, &self.slot).map_err(|why| Self::failed(source, &why))?;
        self.launched.push((source, pump));
        Ok(())
    }

    fn await_pump(&mut self, source: Source) -> Result<(), PumpFail> {
        let Some(at) = self.launched.iter().position(|(s, _)| *s == source) else {
            return Err(PumpFail::Drop(snapflare_core::record::contract::DropReason::OpenFailed));
        };
        let (_, pump) = self.launched.remove(at);
        let pump = pump.opened().map_err(|why| Self::failed(source, &why))?;
        self.pumps.push((source, pump));
        Ok(())
    }

    fn start_part(&mut self, source: Source, part: u32, attempt: u8, base_ns: i64) -> Result<String, PumpFail> {
        let Some(pump) = self.pump(source) else { return Err(PumpFail::Drop(snapflare_core::record::contract::DropReason::OpenFailed)) };
        pump.start_part(part, attempt, base_ns).map_err(|why| {
            log!("snapflare: a sound pump's part did not start: {why:?}");
            pump_fail(&why)
        })
    }

    fn spawn(&mut self, args: &[OsString]) -> Result<(), String> {
        self.kill();
        let mut cmd = Command::new(self.ffmpeg.path());
        cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = crate::children::spawn_child(&mut cmd, &self.slot).map_err(|e| format!("ffmpeg couldn't start: {e}"))?;
        // Each pump writes only to this FFmpeg.
        let (pid, created_ns) = client_of(&child);
        for (_, pump) in &mut self.pumps { pump.client(pid, created_ns); }
        let (tell, seen) = mpsc::channel();
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let mut started = true;
        if let Some(pipe) = stdout {
            let tell = tell.clone();
            started &= start_named("rec-progress", Body::new(move |_| read_progress(pipe, &tell))).is_ok();
        }
        if let Some(pipe) = stderr {
            started &= start_named("rec-stderr", Body::new(move |_| {
                read_lines(pipe, &tell);
                let _ = tell.send(FfSeen::Closed);
            })).is_ok();
        }
        let stdin = child.stdin.take();
        self.ff = Some(Ff {
            child, stdin, seen,
            #[cfg(feature = "soak")]
            last: None,
        });
        if !started {
            self.kill();
            return Err("ffmpeg's output couldn't be read".to_owned());
        }
        Ok(())
    }

    fn ask_to_finish(&mut self) {
        if let Some(mut stdin) = self.ff.as_mut().and_then(|f| f.stdin.take()) {
            let _ = stdin.write_all(b"q\n");
        }
    }

    fn kill(&mut self) {
        if let Some(mut ff) = self.ff.take() {
            let _ = ff.child.kill();
            let _ = ff.child.wait();
        }
    }

    fn end_parts(&mut self) {
        for (_, pump) in &mut self.pumps { pump.end_part(); }
    }

    fn kill_pump(&mut self, source: Source) {
        if let Some(pump) = self.pump(source) { pump.kill(); }
    }

    fn end_input(&mut self, source: Source, disconnect: bool) {
        if let Some(pump) = self.pump(source) { pump.end_input(disconnect); }
    }

    fn keep_pumps(&mut self, keep: &[Source]) {
        for (source, pump) in &mut self.pumps {
            if !keep.contains(source) { pump.stop(); }
        }
        self.pumps.retain(|(s, _)| keep.contains(s));
        // (a dropped pump that is still opening is stopped by its drop)
        self.launched.retain(|(s, _)| keep.contains(s));
    }

    fn poll(&mut self) -> Vec<SessionInput> {
        let mut out = Vec::new();
        for (source, pump) in &mut self.pumps {
            let (reports, gone) = pump.take();
            out.extend(reports.into_iter().map(|report| SessionInput::Pump { source: *source, report }));
            if gone { out.push(SessionInput::PumpGone { source: *source }); }
        }
        let Some(ff) = self.ff.as_mut() else { return out };
        let exited = matches!(ff.child.try_wait(), Ok(Some(_)) | Err(_));
        // true once its stderr ended
        let take = |seen: FfSeen, out: &mut Vec<SessionInput>| match seen {
            FfSeen::Line(l) => { out.push(SessionInput::Line(l)); false }
            FfSeen::Progress { frame, dup, drop } => { out.push(SessionInput::Progress { frame, dup, drop }); false }
            FfSeen::Closed => true,
        };
        let mut closed = false;
        while let Ok(seen) = ff.seen.try_recv() { closed |= take(seen, &mut out); }
        if exited {
            // its last lines say why it ended
            let end = Instant::now() + LAST_WORDS;
            while !closed {
                match ff.seen.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Ok(seen) => closed = take(seen, &mut out),
                    Err(_) => break,
                }
            }
            let _ = ff.child.wait();
            #[cfg(feature = "soak")]
            if let Some((frame, dup, drop)) = last_progress(&out).or(ff.last) { crate::soak::part_ended(frame, dup, drop); }
            self.ff = None;
            out.push(SessionInput::Exited);
            return out;
        }
        #[cfg(feature = "soak")]
        if let Some(last) = last_progress(&out) { ff.last = Some(last); }
        out
    }

    fn stop_all(&mut self) {
        self.kill();
        for (_, pump) in self.pumps.iter_mut().chain(&mut self.launched) { pump.stop(); }
        self.pumps.clear();
        self.launched.clear();
    }

    fn kill_all(&mut self) {
        self.slot.kill_all();
        self.kill();
        self.pumps.clear();
        self.launched.clear();
    }

    fn displays(&mut self) -> snapflare_core::record::capture::DisplayMap { super::display_map::read() }
}

/// The last progress block among `inputs`: frames, repeated, dropped.
#[cfg(feature = "soak")]
fn last_progress(inputs: &[SessionInput]) -> Option<(u64, u64, u64)> {
    inputs.iter().rev().find_map(|i| match i {
        SessionInput::Progress { frame, dup, drop } => Some((*frame, *dup, *drop)),
        _ => None,
    })
}

impl Drop for RealKids {
    fn drop(&mut self) { self.stop_all(); }
}

/// The virtual desktop's size in pixels: what gdigrab's `desktop` reads.
pub(crate) fn virtual_desktop() -> (u32, u32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN};
    // SAFETY: plain metric reads.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    (u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_blocks_and_stderr_lines_are_read_as_they_come() {
        let (tx, rx) = mpsc::channel();
        read_progress(&b"frame=12\nfps=30.0\ndup_frames=3\ndrop_frames=1\nprogress=continue\nframe=20\nprogress=end\n"[..], &tx);
        let got: Vec<(u64, u64, u64)> = rx.try_iter().filter_map(|s| match s {
            FfSeen::Progress { frame, dup, drop } => Some((frame, dup, drop)),
            _ => None,
        }).collect();
        assert_eq!(got, [(12, 3, 1), (20, 3, 1)]);
        read_lines(&b"Input #0, gdigrab\rframe=  1\nlast words"[..], &tx);
        let lines: Vec<String> = rx.try_iter().filter_map(|s| match s { FfSeen::Line(l) => Some(l), _ => None }).collect();
        assert_eq!(lines, ["Input #0, gdigrab", "frame=  1", "last words"]);
    }
}
