//! One recording, start to finished file, on its `RecSession` worker. The
//! session takes the loop's commands on its own channel and says what
//! happened as `SessionEvent`s. Its last word is `Ended`, `Cancelled` or
//! `Failed`, sent after its own clean-up.
//!
//! On Windows the session's decisions are core's `SessionState`, driven by
//! `rec_session_work` over the recording's children; at its end the file
//! goes to the finish queue (`FinishJob::Queue`), so the next recording can
//! start while this one is finished. Off Windows (frozen) the recorder
//! writes the finished file straight away.

#[cfg(not(windows))]
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::sync::mpsc::channel;
#[cfg(not(windows))]
use std::sync::mpsc::{Receiver, RecvTimeoutError};
#[cfg(not(windows))]
use std::time::Duration;

#[cfg(not(windows))]
use chrono::Local;
#[cfg(not(windows))]
use snapflare_core::log;
#[cfg(not(windows))]
use snapflare_core::record::contract::{CaptureKind, EncoderKind, EndWhy, FinishJob, RecId, Source};
use snapflare_core::record::contract::{CancelReason, FailWhy, FfmpegFault, SessionCmd, SessionEvent, StartPhase};
#[cfg(not(windows))]
use snapflare_core::region::CaptureRect;
use snapflare_platform::jobs::SessionJob;
use snapflare_platform::record_link::{RecUpdate, SessionLink};
#[cfg(not(windows))]
use snapflare_platform::recorder::RecordingOptions;
use snapflare_platform::wake::{WakingSender, WorkerToken};

#[cfg(not(windows))]
use crate::recorder::Recorder;

/// A Windows recording through its work file and its session's state.
#[cfg(windows)]
#[path = "rec_session_work.rs"]
pub(crate) mod work;

/// How often the encoder is looked at between commands.
#[cfg(not(windows))]
const HEALTH_EVERY: Duration = Duration::from_millis(100);

/// The recorder as a session drives it off Windows, so the session can be
/// tried with a stand-in.
#[cfg(not(windows))]
trait Rec {
    /// The whole recording straight into `out`.
    fn start(&mut self, out: PathBuf, sound: RecordingOptions, area: Option<CaptureRect>) -> Result<RecordingOptions, String>;
    fn stop(&mut self) -> Result<PathBuf, String>;
    /// `Err` once the encoder has died by itself, the recorder idle again.
    fn health(&mut self) -> Result<(), String>;
}

#[cfg(not(windows))]
impl Rec for Recorder {
    fn start(&mut self, out: PathBuf, sound: RecordingOptions, area: Option<CaptureRect>) -> Result<RecordingOptions, String> {
        self.start_region(out, sound, area).map_err(|e| e.to_string())
    }
    fn stop(&mut self) -> Result<PathBuf, String> { Recorder::stop(self).map_err(|e| e.to_string()) }
    fn health(&mut self) -> Result<(), String> { self.poll_health().map_err(|e| e.to_string()) }
}

/// What a session records through: on Windows its children, elsewhere the
/// recorder.
#[cfg(windows)]
type Rig = dyn crate::record::session_kids::Kids;
#[cfg(not(windows))]
type Rig = dyn Rec;

/// The `RecSession` job. The bundled FFmpeg is checked first; without it
/// the session still says it is launching, then why it can't record.
pub fn run(_t: &WorkerToken, job: SessionJob) {
    #[cfg(windows)]
    {
        let env = crate::record::env().map(|e| work::SessionEnv { state: &e.state, run: e.run, probe: Some(&e.probe) });
        let mic = job.mic.clone();
        match crate::ffmpeg::verify() {
            Ok(ffmpeg) => drive(Ok(&mut crate::record::session_kids::RealKids::new(ffmpeg, mic)), job, env.as_ref()),
            Err(fault) => drive(Err(fault), job, env.as_ref()),
        }
    }
    #[cfg(not(windows))]
    match crate::ffmpeg::verify() {
        Ok(ffmpeg) => drive(Ok(&mut Recorder::new(ffmpeg)), job, None),
        Err(fault) => drive(Err(fault), job, None),
    }
}

/// What a session needs from the run to record through a work file; none
/// off Windows.
#[cfg(windows)]
type Env<'a> = work::SessionEnv<'a>;
#[cfg(not(windows))]
type Env<'a> = std::marker::PhantomData<&'a ()>;

/// The sources a sound choice asks for, beyond the screen.
#[cfg(not(windows))]
fn options_of(sound: snapflare_core::record::contract::Sound) -> RecordingOptions {
    use snapflare_core::record::contract::Sound;
    match sound {
        Sound::None => RecordingOptions::NONE,
        Sound::Mic => RecordingOptions::MIC_ONLY,
        Sound::Pc => RecordingOptions::SYSTEM_ONLY,
        Sound::Both => RecordingOptions::MIC_AND_SYS,
    }
}

/// What the recording holds: the screen, and the sound sources that came on.
#[cfg(not(windows))]
fn sources_of(got: RecordingOptions) -> Vec<Source> {
    let mut sources = vec![Source::Screen];
    if got.mic { sources.push(Source::Mic); }
    if got.system_audio { sources.push(Source::PcSound); }
    sources
}

/// This build's capture and encoder, by OS.
#[cfg(not(windows))]
fn kinds() -> (CaptureKind, EncoderKind) {
    if cfg!(target_os = "macos") {
        (CaptureKind::Avfoundation, EncoderKind::Libx264)
    } else if snapflare_platform::session::is_wayland() {
        (CaptureKind::WaylandPipe, EncoderKind::Libx264)
    } else {
        (CaptureKind::X11grab, EncoderKind::Libx264)
    }
}

/// Whether `path` is a file with something in it.
#[cfg(not(windows))]
fn has_bytes(path: &Path) -> bool { std::fs::metadata(path).is_ok_and(|m| m.len() > 0) }

/// Where a recording is written: a fresh name in `folder` (the recordings
/// folder as it is now), or for a GIF a work file of this run's own. The
/// recorder creates the file itself, so the placeholder a claim makes is
/// removed again.
#[cfg(not(windows))]
fn output_for(job: &SessionJob, folder: &Path) -> Result<PathBuf, String> {
    if job.gif {
        let work = snapflare_core::brand::gif_work_dir();
        let _ = std::fs::create_dir_all(&work);
        return Ok(work.join(format!("{}-{}.mp4", Local::now().timestamp_millis(), std::process::id())));
    }
    let _ = std::fs::create_dir_all(folder);
    let (path, file) = crate::files::claim(folder, &job.pattern, &job.facts, "mp4")
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    drop(file);
    let _ = std::fs::remove_file(&path);
    Ok(path)
}

/// One session's whole life: start, then commands and health checks until
/// it ends. On Windows every recording (a GIF too) goes through its work
/// file and the finish queue, which needs the run's state folder.
fn drive(rec: Result<&mut Rig, FfmpegFault>, job: SessionJob, env: Option<&Env>) {
    let (tx, cmds) = channel();
    let out = Updates { tx: job.updates.clone(), link: Some(SessionLink::new(job.session, tx)) };
    out.send(SessionEvent::Phase { phase: StartPhase::Launching, entry: None });
    std::thread::sleep(job.settle);
    // A command that came during the settle ends the recording before it
    // starts.
    if let Some(cmd) = cmds.try_iter().find(|c| matches!(c, SessionCmd::Stop | SessionCmd::Cancel | SessionCmd::Quit
                                                            | SessionCmd::QuitNow | SessionCmd::SessionEnd)) {
        let reason = match cmd {
            SessionCmd::Stop => CancelReason::BeforeGo,
            SessionCmd::Cancel => CancelReason::Asked,
            _ => CancelReason::QuitBeforeGo,
        };
        return out.send(SessionEvent::Cancelled { reason });
    }
    let rec = match rec {
        Ok(rec) => rec,
        Err(fault) => {
            let words = fault.words();
            return out.send(SessionEvent::Failed { why: FailWhy::NoFfmpeg { fault }, last_words: vec![words] });
        }
    };
    let folder = crate::probe::at_write(&job.folder);
    #[cfg(windows)]
    out.send(match env {
        Some(env) => work::record(rec, &job, &folder, env, &cmds, &|e| out.send(e)),
        None => SessionEvent::Failed { why: FailWhy::Output { folder },
                                       last_words: vec!["Can't record: Snapflare has no state folder this run".into()] },
    });
    #[cfg(not(windows))]
    {
        let _ = env;
        direct(rec, &job, &folder, &cmds, &out);
    }
}

/// A recording straight into its file (off Windows): started, watched,
/// stopped, and a GIF's MP4 handed on for its GIF.
#[cfg(not(windows))]
fn direct(rec: &mut dyn Rec, job: &SessionJob, folder: &Path, cmds: &Receiver<SessionCmd>, out: &Updates) {
    let folder = folder.to_path_buf();
    let file = match output_for(job, &folder) {
        Ok(f) => f,
        Err(e) => return out.send(SessionEvent::Failed { why: FailWhy::Output { folder }, last_words: vec![e] }),
    };
    let asked = if job.gif { RecordingOptions::NONE } else { options_of(job.sound) };
    let got = match rec.start(file.clone(), asked, job.area) {
        Ok(got) => got,
        Err(e) => {
            log!("recorder did not start: {e}");
            // Nothing was recorded, so the claimed name is given back.
            if std::fs::metadata(&file).is_ok_and(|m| m.len() == 0) { let _ = std::fs::remove_file(&file); }
            return out.send(SessionEvent::Failed { why: FailWhy::Unknown, last_words: vec![e] });
        }
    };
    log!("recording to {}", file.display());
    let (capture, encoder) = kinds();
    out.send(SessionEvent::Started {
        id: RecId(u128::from(job.session.0)), go: None, capture, encoder, sources: sources_of(got), dropped: Vec::new(),
        late_by: None, silent_head: None,
    });
    let end = watch(rec, cmds);
    out.send(finish(rec, job, &file, end));
}

/// How the recording came to an end.
#[cfg(not(windows))]
enum End {
    /// Asked to stop, for this reason (the recorder still runs).
    Stop(EndWhy),
    /// The encoder died by itself, for this reason.
    Died(String),
}

/// Commands and health checks until the recording is to end.
#[cfg(not(windows))]
fn watch(rec: &mut dyn Rec, cmds: &Receiver<SessionCmd>) -> End {
    loop {
        match cmds.recv_timeout(HEALTH_EVERY) {
            Ok(SessionCmd::Stop | SessionCmd::Cancel) => return End::Stop(EndWhy::Asked),
            Ok(SessionCmd::Quit | SessionCmd::QuitNow | SessionCmd::SessionEnd) => return End::Stop(EndWhy::Quit),
            Ok(other) => log!("snapflare: the recording ignores {other:?}"),
            // The loop is gone: finish the file as Quit does.
            Err(RecvTimeoutError::Disconnected) => return End::Stop(EndWhy::Quit),
            Err(RecvTimeoutError::Timeout) => {
                if let Err(e) = rec.health() { return End::Died(e); }
            }
        }
    }
}

/// The recording's last word: the file finished (a GIF's MP4 handed on for
/// its GIF, or at Quit kept in the recordings folder), or why there is none.
#[cfg(not(windows))]
fn finish(rec: &mut dyn Rec, job: &SessionJob, file: &Path, end: End) -> SessionEvent {
    let (stopped, why) = match end {
        End::Stop(why) => (rec.stop(), why),
        End::Died(e) => (Err(e), EndWhy::EncoderDied),
    };
    if !job.gif {
        return match stopped {
            Ok(path) => {
                log!("recording saved to {}", path.display());
                SessionEvent::Ended { job: FinishJob::Placed { path }, split: false, why }
            }
            Err(e) => {
                log!("the recording ended with: {e}");
                SessionEvent::Failed { why: FailWhy::Encoder, last_words: vec![e] }
            }
        };
    }
    // A GIF recording: whatever MP4 there is goes on to become the GIF, or
    // at Quit, with no time for that, is kept as an MP4.
    if !has_bytes(file) {
        let _ = std::fs::remove_file(file);
        let e = stopped.err().unwrap_or_else(|| "nothing was recorded".into());
        return SessionEvent::Failed { why: FailWhy::Encoder, last_words: vec![e] };
    }
    if why == EndWhy::Quit {
        let folder = crate::probe::at_write(&job.folder);
        let path = crate::gif_work::keep_gif_mp4(file, &folder, &job.pattern, &job.facts).unwrap_or_else(|| {
            log!("snapflare: the GIF recording stays in {} until the next start", file.display());
            file.to_path_buf()
        });
        return SessionEvent::Ended { job: FinishJob::Placed { path }, split: false, why };
    }
    SessionEvent::Ended { job: FinishJob::Placed { path: file.to_path_buf() }, split: false, why }
}

/// The session's sends: the link rides the first.
struct Updates {
    tx: WakingSender<RecUpdate>,
    link: Option<SessionLink>,
}

impl Updates {
    fn send(&self, event: SessionEvent) {
        let link = self.link.clone();
        let _ = self.tx.send(RecUpdate { link, event });
    }
}

// (test-only: the file is `#![cfg(test)]`)
#[path = "rec_session_tests.rs"]
mod tests;
