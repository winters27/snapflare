//! A recording session's decisions, with no OS: what each command does in
//! each stage, the start check and its bounds, the sorting of a failed
//! start and the fallback ladder, the sound pumps' hang, death and respawn
//! rules, the stop's order, the overload rule and the disk rule, and the
//! pause: a lock, a sleep or the screen going away ends the part, the
//! session retries until the next part records, and ten minutes paused
//! while unlocked ends the recording with its parts saved. With a
//! countdown FFmpeg records from the press with a forced key frame at go,
//! the session says `Started` at go and the finish cuts the clip there; an
//! end before go keeps nothing, and a part that ends before go starts the
//! count again with the next.
//!
//! The session's driver feeds [`SessionState::step`] every input with its
//! monotonic time in ns, timer turns included, and carries out the actions
//! it answers in order. Nothing here reads a clock or touches a file, so
//! every timed rule is tested by hand-driven times.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use super::contract::{
    CancelReason, CaptureKind, DropReason, EncoderKind, EndWhy, FailWhy, FallbackWhy, FinishJob, PauseReason,
    PumpOpenWhy, PumpReport, RecId, SessionCmd, SessionEvent, Source, StartPhase,
};
use super::contract::words_v;
use super::capture::Identity;

const S: i64 = 1_000_000_000;

/// From an attempt's spawn to FFmpeg's first stderr line (a Defender scan
/// of a first-run FFmpeg fits).
pub const FIRST_LINE_NS: i64 = 15 * S;
/// From that line to the first frame.
pub const FIRST_FRAME_NS: i64 = 5 * S;
/// From `q` to FFmpeg's exit before it is killed.
pub const STOP_NS: i64 = 15 * S;
/// The same at the session's end (logoff): Windows may end us 3 s after it.
pub const SESSION_END_NS: i64 = 2_500_000_000;
/// From `EndPart` to the pumps' `PartEnded`, before `q` goes anyway.
pub const PART_END_NS: i64 = S;
/// A live pump with no tick, or an open device with no beat, this long is
/// hung.
pub const HANG_NS: i64 = 3 * S;
/// A wake-to-wake gap past this (the machine slept) restarts the hang
/// windows.
pub const GAP_NS: i64 = 2 * S;
/// A pump that said `Fatal` and has not exited this long after is killed.
pub const FATAL_KILL_NS: i64 = S;
/// How often the work volume's free space is read.
pub const DISK_EVERY_NS: i64 = 2 * S;
/// Attempts one start may use.
pub const MAX_ATTEMPTS: u8 = 4;
const GB: u64 = 1 << 30;
/// The free space kept on the system volume: filling it breaks the machine.
pub const SYSTEM_FLOOR: u64 = 2 * GB;
/// Anywhere else only the next step's need: FFmpeg's buffers and the
/// journal's margin.
pub const OTHER_FLOOR: u64 = 256 << 20;
/// The early notice's margin beyond what the recording will need.
const DISK_MARGIN: u64 = GB;
/// The window the recording's growth rate is read over.
const GROWTH_NS: i64 = 60 * S;
/// The window repeated and dropped frames are counted over, and how much of
/// it they may fill.
const OVERLOAD_NS: i64 = 5 * S;
const OVERLOAD_PERCENT: u64 = 15;
/// The first seconds of each part, which the overload rule ignores.
const OVERLOAD_SKIP_NS: i64 = 3 * S;
/// FFmpeg's last stderr lines kept for a failure's words (16 at `-v
/// verbose`, whose closing lines would push the error out of fewer).
const KEPT_LINES: usize = 16;
/// The identity lines kept beside them while a ddagrab attempt starts.
const IDENTITY_LINES: usize = 32;
/// Kept with a failure's words when a ddagrab start opened another screen.
const WRONG_SCREEN: &str = "The capture opened another screen than the one asked for";
/// At the sleep notice FFmpeg has this long after `q` before it is killed,
/// inside the 1.5 s the signals thread holds the notice for.
pub const SUSPEND_NS: i64 = S;
/// The retries after a trigger (an unlock, a wake, a desktop or display
/// change, or the screen going away itself), from the trigger.
pub const RETRY_STEPS_NS: [i64; 4] = [100_000_000, 300_000_000, S, 3 * S];
/// After the steps, a retry this often while paused and unlocked: the
/// backstop for a screen that comes back with no notice.
pub const RETRY_EVERY_NS: i64 = 10 * S;
/// Paused this long while unlocked, one pause counted at a time, the
/// recording ends with its parts saved.
pub const PAUSED_TOO_LONG_NS: i64 = 600 * S;
/// A part whose screen went away is told only after this, so the lock or
/// sleep that took it is told instead, and a screen back at the first
/// retry is told nothing.
pub const TELL_AFTER_NS: i64 = S;
/// A recording ends, saved, when its last part would be followed by more
/// than this many (the batch join past 64 parts is not built).
pub const MAX_PARTS: u32 = 64;
/// A later attempt of a counted part gets what is left of the count, but
/// never less than this, so its encoder has spun up by its go.
pub const MIN_GO_NS: i64 = 1_500_000_000;
/// A start this much after its planned moment says so ("Started N s late").
pub const LATE_NS: i64 = S;
/// The same for a start with no countdown, measured from the press, where the
/// normal start cost is part of the time.
pub const LATE_UNCOUNTED_NS: i64 = 1_500_000_000;

/// `go` moved onto the frame grid of `fps`: the time of the first frame at
/// or after it, floored to the ns (so the frame it names stays the same
/// when it is written in whole microseconds).
pub fn go_on_grid(go: Duration, fps: u32) -> Duration {
    let frame = u128::from(super::timeline::go_frame(go, fps));
    Duration::from_nanos(u64::try_from(frame * 1_000_000_000 / u128::from(fps.max(1))).unwrap_or(u64::MAX))
}

/// The person's one toast for a pause, by its reason (a Linux lock latch
/// shares the lock's words).
pub fn pause_words(reason: PauseReason) -> &'static str {
    match reason {
        PauseReason::Locked | PauseReason::LockSignal { .. } => words_v::V_PAUSED_LOCKED,
        PauseReason::SourceLost => words_v::V_PAUSED_LOST,
        PauseReason::Suspended => words_v::V_PAUSED_SLEEP,
        PauseReason::Stalled => words_v::V_PAUSED_STALLED,
    }
}

/// Whether FFmpeg's last lines say the screen went away under a running
/// part: Desktop Duplication lost or refused (a lock, the secure desktop, a
/// display mode change), or GDI's read failed.
pub fn source_lost(lines: &[String]) -> bool {
    lines.iter().any(|l| ["AcquireNextFrame failed", "Desktop duplication", "DDA ", "Failed to capture image"]
        .iter().any(|w| l.contains(w)))
}

/// What a failed start's stderr says went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailClass {
    /// A sound pipe or device would not open.
    InputOpen,
    /// The screen could not be read, or no frame came by the bound.
    Capture,
    /// The encoder would not open.
    Encoder,
    /// The work file could not be opened or written.
    Output,
    Unknown,
}

/// The class of a failed start, from FFmpeg's last stderr lines.
pub fn sort_failure(lines: &[String]) -> FailClass {
    let has = |words: &[&str]| lines.iter().any(|l| words.iter().any(|w| l.contains(w)));
    if has(&["No space left on device", "Permission denied", "Access is denied", "Error opening output"]) {
        FailClass::Output
    } else if lines.iter().any(|l| l.contains(r"pipe\snapflare-rec-")) {
        FailClass::InputOpen
    } else if has(&["Error while opening encoder", "Could not open encoder", "Error initializing output stream",
                    "OpenEncodeSessionEx", "No capable devices found", "MFT"]) {
        FailClass::Encoder
    } else if has(&["[gdigrab", "[ddagrab", "Failed to capture image", "AcquireNextFrame", "desktop:",
                    "Desktop duplication", "DDA "]) {
        FailClass::Capture
    } else {
        FailClass::Unknown
    }
}

/// The next step down the Windows ladder after a failure of `class` on
/// `rung`: an encoder to the next proven one in `steps` (a vendor encoder,
/// then Media Foundation, then the processor, which is always there) with
/// the capture kept; ddagrab to gdigrab with the encoder kept; an unknown
/// failure to the processor with gdigrab. `None` on the row's last step.
pub fn next_rung(class: FailClass, (capture, encoder): (CaptureKind, EncoderKind), steps: &[EncoderKind])
    -> Option<(CaptureKind, EncoderKind, FallbackWhy)> {
    match class {
        FailClass::Encoder if encoder == EncoderKind::Libx264 => None,
        FailClass::Encoder => {
            let next = match steps.iter().position(|&k| k == encoder) {
                Some(at) => steps.get(at + 1).copied(),
                None => steps.first().copied(),
            };
            Some((capture, next.unwrap_or(EncoderKind::Libx264), FallbackWhy::Encoder))
        }
        FailClass::Capture => match capture {
            CaptureKind::Ddagrab | CaptureKind::DdagrabStack => Some((CaptureKind::Gdigrab, encoder, FallbackWhy::Capture)),
            _ => None,
        },
        FailClass::Unknown if (capture, encoder) != (CaptureKind::Gdigrab, EncoderKind::Libx264) =>
            Some((CaptureKind::Gdigrab, EncoderKind::Libx264, FallbackWhy::Unknown)),
        FailClass::Unknown | FailClass::InputOpen | FailClass::Output => None,
    }
}

/// The toast a fallback shows, by what it changed: the slower capture, or
/// the processor's encoder (a vendor encoder's step to Media Foundation
/// shows none).
pub fn fallback_words(why: FallbackWhy, encoder: EncoderKind) -> Option<&'static str> {
    if matches!(why, FallbackWhy::Capture | FallbackWhy::IdentityMismatch) {
        Some(words_v::V_SLOWER_CAPTURE)
    } else {
        (encoder == EncoderKind::Libx264).then_some(words_v::V_WITH_CPU)
    }
}

/// What the person reads for a sound source dropped at the start, by why.
pub fn drop_words(source: Source, why: DropReason) -> String {
    match (source, why) {
        (Source::Mic, DropReason::Blocked) => words_v::V_MIC_BLOCKED.to_owned(),
        (Source::Mic, DropReason::Missing) => words_v::V_MIC_MISSING.to_owned(),
        (_, DropReason::PumpFailed) => words_v::V_SOURCE_FAILED.replace("<source>", source_words(source)),
        _ => words_v::V_SOURCE_DROPPED.replace("<source>", source_words(source)),
    }
}

/// A sound source as the notices name it.
pub fn source_words(source: Source) -> &'static str {
    match source {
        Source::Mic => "microphone",
        Source::PcSound => "PC sound",
        Source::Screen => "screen",
    }
}

/// A pump's first open failure as a drop reason.
pub fn drop_reason(why: PumpOpenWhy) -> DropReason {
    match why {
        PumpOpenWhy::Blocked => DropReason::Blocked,
        PumpOpenWhy::Missing => DropReason::Missing,
        PumpOpenWhy::Other => DropReason::OpenFailed,
    }
}

/// Why a pump did not come up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PumpFail {
    /// A pump of another build: Snapflare was updated in place.
    OtherBuild,
    /// It could not open its device or its pipe: the source goes.
    Drop(DropReason),
}

/// The volume the work file is on: the disk rule's floor and words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkVolume {
    /// The recordings folder the person picked, for the words.
    pub folder: PathBuf,
    /// Its drive as the words name it ("C:").
    pub drive: String,
    /// Whether it holds the system (the floor is 2 GB there).
    pub system: bool,
}

impl WorkVolume {
    pub fn floor(&self) -> u64 { if self.system { SYSTEM_FLOOR } else { OTHER_FLOOR } }
}

/// What a recording asks for as it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub entry: RecId,
    /// The capture rate, for the overload rule.
    pub fps: u32,
    /// The sound sources asked for, each in its own pump.
    pub sound: Vec<Source>,
    /// The first rung of the ladder.
    pub capture: CaptureKind,
    pub encoder: EncoderKind,
    /// The proven encoders below `encoder` an encoder failure steps down
    /// to, best first; the processor's comes after them all.
    pub steps: Vec<EncoderKind>,
    pub volume: WorkVolume,
    /// The countdown's length: FFmpeg records from the press and the clip
    /// is cut at its go. `None` (or zero) counts nothing.
    pub countdown: Option<Duration>,
    /// When the recording was asked for, on the session's clock: a start
    /// with no countdown is late when its first frame comes over 1 s after.
    pub asked_at: i64,
}

/// What the driver tells the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionInput {
    Cmd(SessionCmd),
    /// The launch is done: each asked source's pump opened or not, and the
    /// work volume's first free-space read.
    Launched { pumps: Vec<(Source, Result<(), PumpFail>)>, free: Option<u64> },
    /// The attempt's FFmpeg runs, reading these pipes; for ddagrab, what
    /// its verbose lines must say before its first frame counts.
    Spawned { pipes: Vec<(Source, String)>, expect: Option<Identity> },
    /// The attempt's FFmpeg could not be started.
    SpawnFailed { why: String },
    /// A later part's monitor is not there to map: the attempt fails as the
    /// screen's, so the recording stays paused.
    ScreenGone,
    /// A pump that did not come up for the attempt (its respawn, or its
    /// part's pipe).
    PumpFailed { source: Source, fail: PumpFail },
    /// One stderr line of FFmpeg.
    Line(String),
    /// One `-progress` block: frames out, repeated and dropped so far.
    Progress { frame: u64, dup: u64, drop: u64 },
    /// FFmpeg has exited (by itself, or after the session's `Kill`).
    Exited,
    Pump { source: Source, report: PumpReport },
    /// The pump's process has exited.
    PumpGone { source: Source },
    /// The work volume's free space (`None`: unreadable) and the work
    /// file's size so far.
    Disk { free: Option<u64>, written: u64 },
    /// A timer turn: at least once a second while the session runs.
    Tick,
}

/// What happens to the recording's journal entry and work file at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Journaled for its close, which the finish queue runs.
    Finish,
    /// Journaled as interrupted, kept for the next start.
    Interrupted,
    /// Nothing was recorded: the entry and its files go.
    Drop,
}

/// What the driver does, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Send(SessionEvent),
    /// Start attempt `attempt` of part `part` on this rung: the pumps in
    /// `respawn` started again first, then a part pipe of each pump in
    /// `pumps`, then FFmpeg reading them. A part's first attempt makes its
    /// work file; its later attempts write the same file again.
    /// `go` is the countdown's go on this attempt's own base, on the frame
    /// grid, while the recording counts down.
    Spawn { part: u32, attempt: u8, capture: CaptureKind, encoder: EncoderKind, respawn: Vec<Source>,
            pumps: Vec<Source>, go: Option<Duration> },
    /// `q` on FFmpeg's stdin.
    AskToFinish,
    /// FFmpeg killed and waited for; the driver answers `Exited`.
    Kill,
    /// `EndPart` to every live pump.
    EndParts,
    /// The pump killed by its own handle.
    KillPump(Source),
    /// The session's copy of the pump's part pipe closed, after
    /// `DisconnectNamedPipe` when the pump still runs.
    EndInput { source: Source, disconnect: bool },
    ReadDisk,
    /// The pumps stopped, the entry dealt with, then `answer`: the last word.
    End { keep: Keep, answer: SessionEvent },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Life {
    Live,
    /// Died once: started again at the next part.
    Dead,
    Dropped,
}

#[derive(Clone, Debug)]
struct Pump {
    source: Source,
    life: Life,
    deaths: u8,
    /// The device is open: its beats must advance.
    armed: bool,
    lost: bool,
    tick_at: i64,
    beats: u64,
    beats_at: i64,
    fatal_at: Option<i64>,
    part_ended: bool,
}

/// What a stop ends in once FFmpeg is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// The file goes to the finish queue.
    Queue(EndWhy),
    /// Kept for the next start (the session's end).
    Kept,
    /// The part ends and the recording pauses for this reason; `None` (a
    /// clock step under gdigrab) starts the next part at once, with no word.
    Pause(Option<PauseReason>),
}

impl Then {
    /// A Stop, a Cancel or a Quit that comes while the part ends: a pause's
    /// end becomes the recording's.
    fn stopped(self, quit: bool) -> Then {
        match self {
            Then::Queue(EndWhy::Asked) | Then::Pause(_) if quit => Then::Queue(EndWhy::Quit),
            Then::Pause(_) => Then::Queue(EndWhy::Asked),
            other => other,
        }
    }

    /// The lock or the sleep that comes while a part ends for the screen
    /// going away (or a clock step) is the pause's reason.
    fn raised(self, reason: PauseReason) -> Then {
        match self {
            Then::Pause(None | Some(PauseReason::SourceLost)) => Then::Pause(Some(reason)),
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Launching,
    /// `timed_out`: killed for a capture failure (no line or frame by its
    /// bound, or the wrong screen opened, or a resume the lock or the sleep
    /// cut short).
    Starting { attempt: u8, spawned_at: i64, first_line: Option<i64>, timed_out: bool },
    /// Frames flow and the count goes on to the go; nothing is kept yet.
    /// `first_at`: the attempt's first frame.
    Counting { first_at: i64 },
    Recording { part_at: i64 },
    /// The pumps end their parts, so the sound they hold reaches FFmpeg
    /// before `q`.
    Ending { since: i64, then: Then },
    /// `q` sent: FFmpeg has `bound` to exit.
    Finishing { since: i64, bound: i64, then: Then, killed: bool },
    /// Between two parts, nothing running but the pumps; [`Pause`] says why.
    Paused,
    Over,
}

/// The pause the recording is in, from its part's end until the next part
/// records (its resume attempts included).
#[derive(Clone, Debug)]
struct Pause {
    reason: Option<PauseReason>,
    /// `Paused` was sent (a pause that never was ends with no `Resumed`).
    told: bool,
    since: i64,
    /// Paused time counted while unlocked; a wake-to-wake gap past
    /// [`GAP_NS`] (the machine slept) is not counted.
    unlocked_ns: i64,
    last_tick: i64,
    /// The trigger's retries still due, soonest first.
    retries: VecDeque<i64>,
    /// The next backstop retry.
    backstop: i64,
}

/// One recording session's state.
#[derive(Clone, Debug)]
pub struct SessionState {
    plan: Plan,
    stage: Stage,
    rung: (CaptureKind, EncoderKind),
    attempts: u8,
    pipe_retry: bool,
    pumps: Vec<Pump>,
    dropped: Vec<(Source, DropReason)>,
    pipes: Vec<(Source, String)>,
    lines: VecDeque<String>,
    silent_head: Option<Duration>,
    started: bool,
    frames: VecDeque<(i64, u64)>,
    overloaded: bool,
    disk_at: Option<i64>,
    disk_low: bool,
    growth: VecDeque<(i64, u64)>,
    last_wake: Option<i64>,
    /// What the attempt's ddagrab must have opened, and its lines so far.
    expect: Option<Identity>,
    identity_lines: Vec<String>,
    /// The attempt was killed for opening the wrong screen.
    mismatch: bool,
    /// The part being recorded or tried, from 1, and whether it recorded
    /// (a resume that never got a frame keeps its number for the next try).
    part: u32,
    part_recorded: bool,
    /// The spawns of this part so far: each pump part's own attempt number.
    spawns: u8,
    /// The session is locked (Windows' lock and unlock notices).
    locked: bool,
    pause: Option<Pause>,
    /// While the recording counts down: when the part being tried first
    /// spawned (a part that ends before go starts the count again), the go
    /// of the attempt running on its own base, and that go on the clock.
    count_from: Option<i64>,
    go: Option<Duration>,
    go_at: i64,
}

impl SessionState {
    pub fn new(plan: Plan) -> SessionState {
        let rung = (plan.capture, plan.encoder);
        SessionState {
            plan, stage: Stage::Launching, rung, attempts: 0, pipe_retry: false, pumps: Vec::new(), dropped: Vec::new(),
            pipes: Vec::new(), lines: VecDeque::new(), silent_head: None, started: false, frames: VecDeque::new(),
            overloaded: false, disk_at: None, disk_low: false, growth: VecDeque::new(), last_wake: None, expect: None,
            identity_lines: Vec::new(), mismatch: false, part: 1, part_recorded: false, spawns: 0, locked: false,
            pause: None, count_from: None, go: None, go_at: 0,
        }
    }

    /// The recording counts down to a go it has not reached.
    fn counting(&self) -> bool { !self.started && self.plan.countdown.is_some_and(|c| !c.is_zero()) }

    /// The go of an attempt spawned at `now`, on its own base and the frame
    /// grid: the whole count for a part's first try, else what is left of
    /// the count since that try, at least [`MIN_GO_NS`]. `None` once the
    /// recording went, or with no countdown.
    fn next_go(&self, now: i64) -> Option<Duration> {
        if !self.counting() { return None; }
        let count = i64::try_from(self.plan.countdown?.as_nanos()).unwrap_or(i64::MAX);
        let left = match self.count_from {
            None => count,
            Some(from) => count.saturating_sub(now - from).max(MIN_GO_NS),
        };
        Some(go_on_grid(Duration::from_nanos(left.unsigned_abs()), self.plan.fps))
    }

    /// The session has sent its last word.
    pub fn is_over(&self) -> bool { self.stage == Stage::Over }

    /// `Started` was sent: the recording went.
    pub fn has_started(&self) -> bool { self.started }

    /// The parts that recorded: a last part whose resume never got a frame
    /// is not one of them.
    pub fn recorded_parts(&self) -> u32 { if self.part_recorded { self.part } else { self.part - 1 } }

    /// The recording waits between two parts.
    pub fn is_paused(&self) -> bool { self.pause.is_some() }

    /// FFmpeg's pipe for each sound source of the attempt running now.
    pub fn pipes(&self) -> &[(Source, String)] { &self.pipes }

    /// The sound sources recorded now.
    pub fn recorded(&self) -> Vec<Source> {
        self.pumps.iter().filter(|p| p.life == Life::Live && !p.lost).map(|p| p.source).collect()
    }

    /// The pumps the driver should still have running.
    pub fn live_pumps(&self) -> Vec<Source> {
        self.pumps.iter().filter(|p| p.life == Life::Live).map(|p| p.source).collect()
    }

    /// One input at `now` (ns on the monotonic clock): the actions to take,
    /// in order.
    pub fn step(&mut self, now: i64, input: SessionInput) -> Vec<SessionAction> {
        if self.stage == Stage::Over { return Vec::new(); }
        let mut out = Vec::new();
        match input {
            SessionInput::Cmd(cmd) => self.command(now, cmd, &mut out),
            SessionInput::Launched { pumps, free } => self.launched(now, pumps, free, &mut out),
            SessionInput::Spawned { pipes, expect } => {
                if let Stage::Starting { attempt, timed_out, .. } = self.stage {
                    self.pipes = pipes;
                    self.expect = expect;
                    self.identity_lines.clear();
                    self.stage = Stage::Starting { attempt, spawned_at: now, first_line: None, timed_out };
                }
            }
            SessionInput::SpawnFailed { why } => {
                if matches!(self.stage, Stage::Starting { .. }) {
                    self.keep_line(why);
                    self.attempt_failed(now, FailClass::Unknown, &mut out);
                }
            }
            SessionInput::ScreenGone => {
                if matches!(self.stage, Stage::Starting { .. }) { self.attempt_failed(now, FailClass::Capture, &mut out); }
            }
            SessionInput::PumpFailed { source, fail } => match fail {
                PumpFail::OtherBuild => self.fail(FailWhy::RestartForUpdate, words_v::V_RESTART_UPDATE.to_owned(), &mut out),
                PumpFail::Drop(_) => self.death(source, &mut out),
            },
            SessionInput::Line(line) => {
                if let Stage::Starting { attempt, spawned_at, first_line: None, timed_out } = self.stage {
                    self.stage = Stage::Starting { attempt, spawned_at, first_line: Some(now), timed_out };
                }
                if matches!(self.stage, Stage::Starting { .. }) && self.identity_lines.len() < IDENTITY_LINES
                    && self.expect.as_ref().is_some_and(|e| e.concerns(&line)) {
                    self.identity_lines.push(line.clone());
                }
                self.keep_line(line);
            }
            SessionInput::Progress { frame, dup, drop } => self.progress(now, frame, dup + drop, &mut out),
            SessionInput::Exited => self.exited(now, &mut out),
            SessionInput::Pump { source, report } => self.report(now, source, report, &mut out),
            SessionInput::PumpGone { source } => {
                let Some(p) = self.pump(source) else { return out };
                p.fatal_at = None;
                if p.life == Life::Live {
                    out.push(SessionAction::EndInput { source, disconnect: false });
                    self.death(source, &mut out);
                }
            }
            SessionInput::Disk { free, written } => self.disk(now, free, written, &mut out),
            SessionInput::Tick => self.tick(now, &mut out),
        }
        out
    }

    // ---- commands ----------------------------------------------------------------------------------------------

    fn command(&mut self, now: i64, cmd: SessionCmd, out: &mut Vec<SessionAction>) {
        if let SessionCmd::Lock { locked } = cmd { self.locked = locked; }
        let before_go = |cmd: SessionCmd| match cmd {
            SessionCmd::Stop => Some(CancelReason::BeforeGo),
            SessionCmd::Cancel => Some(CancelReason::Asked),
            SessionCmd::Quit | SessionCmd::QuitNow | SessionCmd::SessionEnd => Some(CancelReason::QuitBeforeGo),
            // (a lock or a sleep before the first frame is left to the
            // start's own bounds and ladder)
            _ => None,
        };
        // What ends a recording that went, whatever its stage.
        let end = |cmd: SessionCmd| match cmd {
            SessionCmd::Stop | SessionCmd::Cancel => Some(Then::Queue(EndWhy::Asked)),
            SessionCmd::Quit => Some(Then::Queue(EndWhy::Quit)),
            SessionCmd::QuitNow | SessionCmd::SessionEnd => Some(Then::Kept),
            _ => None,
        };
        // A part that ended before go kept nothing: an end there is a cancel.
        if !self.started && self.pause.is_some() {
            if let Some(reason) = before_go(cmd) {
                if matches!(self.stage, Stage::Starting { .. }) { out.push(SessionAction::Kill); }
                return self.end(Keep::Drop, SessionEvent::Cancelled { reason }, out);
            }
        }
        match self.stage {
            // A resume being tried: killed, and the recording ends or stays
            // paused.
            Stage::Starting { attempt, spawned_at, first_line, .. } if self.pause.is_some() => match (end(cmd), cmd) {
                (Some(Then::Kept), _) => self.quit_now(out),
                (Some(then), _) => {
                    out.push(SessionAction::Kill);
                    self.end_then(then, out);
                }
                (None, SessionCmd::Lock { locked: true } | SessionCmd::Suspend) => {
                    self.stage = Stage::Starting { attempt, spawned_at, first_line, timed_out: true };
                    self.raise(if cmd == SessionCmd::Suspend { PauseReason::Suspended } else { PauseReason::Locked }, out);
                    out.push(SessionAction::Kill);
                }
                _ => {}
            },
            Stage::Launching | Stage::Starting { .. } => {
                let Some(reason) = before_go(cmd) else { return };
                if matches!(self.stage, Stage::Starting { .. }) { out.push(SessionAction::Kill); }
                self.end(Keep::Drop, SessionEvent::Cancelled { reason }, out);
            }
            // During the count: an end cancels, and a lock, a sleep or a
            // clock step under gdigrab ends the part, whose count starts
            // again with the next.
            Stage::Counting { .. } => match (before_go(cmd), cmd) {
                (Some(reason), _) => {
                    out.push(SessionAction::Kill);
                    self.end(Keep::Drop, SessionEvent::Cancelled { reason }, out);
                }
                (None, SessionCmd::Lock { locked: true }) => self.count_paused(now, Some(PauseReason::Locked), out),
                (None, SessionCmd::Suspend) => self.count_paused(now, Some(PauseReason::Suspended), out),
                (None, SessionCmd::ClockStep) if self.rung.0 == CaptureKind::Gdigrab => self.count_paused(now, None, out),
                _ => {}
            },
            Stage::Recording { .. } => match cmd {
                SessionCmd::Stop | SessionCmd::Cancel => self.begin_stop(now, Then::Queue(EndWhy::Asked), out),
                SessionCmd::Quit => self.begin_stop(now, Then::Queue(EndWhy::Quit), out),
                SessionCmd::SessionEnd => self.begin_stop(now, Then::Kept, out),
                SessionCmd::QuitNow => self.quit_now(out),
                SessionCmd::Lock { locked: true } => self.begin_stop(now, Then::Pause(Some(PauseReason::Locked)), out),
                // FFmpeg must be gone before the machine sleeps: `q` with the
                // pumps' part ends at once, killed at the short bound.
                SessionCmd::Suspend => {
                    if self.pumps.iter().any(|p| p.life == Life::Live) { out.push(SessionAction::EndParts); }
                    self.suspend_finish(now, Then::Pause(Some(PauseReason::Suspended)), out);
                }
                // gdigrab stamps by the wall clock: a new part, a new base.
                SessionCmd::ClockStep if self.rung.0 == CaptureKind::Gdigrab => self.begin_stop(now, Then::Pause(None), out),
                _ => {}
            },
            Stage::Ending { since, then } => match cmd {
                SessionCmd::Stop | SessionCmd::Cancel | SessionCmd::Quit =>
                    self.stage = Stage::Ending { since, then: then.stopped(cmd == SessionCmd::Quit) },
                SessionCmd::QuitNow | SessionCmd::SessionEnd => self.quit_now(out),
                SessionCmd::Lock { locked: true } => self.stage = Stage::Ending { since, then: then.raised(PauseReason::Locked) },
                SessionCmd::Suspend => self.suspend_finish(now, then.raised(PauseReason::Suspended), out),
                _ => {}
            },
            Stage::Finishing { since, bound, then, killed } => match cmd {
                SessionCmd::Stop | SessionCmd::Cancel | SessionCmd::Quit =>
                    self.stage = Stage::Finishing { since, bound, then: then.stopped(cmd == SessionCmd::Quit), killed },
                SessionCmd::QuitNow | SessionCmd::SessionEnd => self.quit_now(out),
                SessionCmd::Lock { locked: true } =>
                    self.stage = Stage::Finishing { since, bound, then: then.raised(PauseReason::Locked), killed },
                SessionCmd::Suspend => {
                    let then = then.raised(PauseReason::Suspended);
                    // the bound left, or the sleep's if that is shorter
                    let (since, bound) = if since + bound - now > SUSPEND_NS { (now, SUSPEND_NS) } else { (since, bound) };
                    self.stage = Stage::Finishing { since, bound, then, killed };
                }
                _ => {}
            },
            Stage::Paused => match (end(cmd), cmd) {
                (Some(Then::Kept), _) => self.quit_now(out),
                (Some(then), _) => self.end_then(then, out),
                (None, SessionCmd::Lock { locked: true }) => self.raise(PauseReason::Locked, out),
                (None, SessionCmd::Suspend) => self.raise(PauseReason::Suspended, out),
                (None, SessionCmd::Lock { locked: false } | SessionCmd::RetrySource) => self.trigger(now),
                _ => {}
            },
            Stage::Over => {}
        }
    }

    /// `q` now with the sleep's short bound (the pumps' parts end with it:
    /// there is no time to wait for them).
    fn suspend_finish(&mut self, now: i64, then: Then, out: &mut Vec<SessionAction>) {
        out.push(SessionAction::AskToFinish);
        self.stage = Stage::Finishing { since: now, bound: SUSPEND_NS, then, killed: false };
    }

    /// Quit now: FFmpeg killed, the entry kept for the next start.
    fn quit_now(&mut self, out: &mut Vec<SessionAction>) {
        out.push(SessionAction::Kill);
        let entry = self.plan.entry;
        self.end(Keep::Interrupted, SessionEvent::Ended { job: FinishJob::Kept { entry }, split: false, why: EndWhy::Quit }, out);
    }

    /// A stop after go: the pumps end their parts first, then `q`.
    fn begin_stop(&mut self, now: i64, then: Then, out: &mut Vec<SessionAction>) {
        if !self.pumps.iter().any(|p| p.life == Life::Live) { return self.ask_finish(now, then, out); }
        for p in &mut self.pumps { p.part_ended = false; }
        out.push(SessionAction::EndParts);
        self.stage = Stage::Ending { since: now, then };
    }

    fn ask_finish(&mut self, now: i64, then: Then, out: &mut Vec<SessionAction>) {
        out.push(SessionAction::AskToFinish);
        let bound = if then == Then::Kept { SESSION_END_NS } else { STOP_NS };
        self.stage = Stage::Finishing { since: now, bound, then, killed: false };
    }

    fn end(&mut self, keep: Keep, answer: SessionEvent, out: &mut Vec<SessionAction>) {
        out.push(SessionAction::End { keep, answer });
        self.stage = Stage::Over;
    }

    /// The count's part ends at once (nothing in it is kept) and the
    /// recording pauses before go; `None` (a clock step) tries the next at
    /// once.
    fn count_paused(&mut self, now: i64, reason: Option<PauseReason>, out: &mut Vec<SessionAction>) {
        if self.pumps.iter().any(|p| p.life == Life::Live) { out.push(SessionAction::EndParts); }
        self.stage = Stage::Finishing { since: now, bound: 0, then: Then::Pause(reason), killed: true };
        out.push(SessionAction::Kill);
    }

    fn end_then(&mut self, then: Then, out: &mut Vec<SessionAction>) {
        let entry = self.plan.entry;
        // Before go nothing was kept: every end is a cancel.
        if !self.started {
            let reason = if matches!(then, Then::Queue(EndWhy::Quit) | Then::Kept) { CancelReason::QuitBeforeGo }
                         else { CancelReason::BeforeGo };
            return self.end(Keep::Drop, SessionEvent::Cancelled { reason }, out);
        }
        match then {
            // (a pause is never an end: what was asked of it is a stop)
            Then::Queue(_) | Then::Pause(_) => {
                let why = if let Then::Queue(why) = then { why } else { EndWhy::Asked };
                self.end(Keep::Finish, SessionEvent::Ended { job: FinishJob::Queue { entry }, split: false, why }, out)
            }
            Then::Kept => self.end(Keep::Interrupted,
                                   SessionEvent::Ended { job: FinishJob::Kept { entry }, split: false, why: EndWhy::Quit }, out),
        }
    }

    // ---- the pause ---------------------------------------------------------------------------------------------

    /// The part has ended (FFmpeg is gone): the recording waits for the next,
    /// or ends saved once its parts are all used.
    fn paused(&mut self, now: i64, reason: Option<PauseReason>, out: &mut Vec<SessionAction>) {
        if self.part >= MAX_PARTS { return self.end_then(Then::Queue(EndWhy::PausedTooLong), out); }
        self.stage = Stage::Paused;
        // A part that ended before go: the next counts the whole count again.
        self.count_from = None;
        let mut pause = Pause { reason, told: false, since: now, unlocked_ns: 0, last_tick: now, retries: VecDeque::new(),
                                backstop: now + RETRY_EVERY_NS };
        match reason {
            // a clock step: the next part at once
            None => pause.retries.push_back(now),
            // no notice will come for a screen that went away by itself
            Some(PauseReason::SourceLost) => pause.retries.extend(RETRY_STEPS_NS.iter().map(|d| now + d)),
            // the unlock or the wake is the trigger
            Some(_) => {}
        }
        if let Some(r) = reason.filter(|r| *r != PauseReason::SourceLost) {
            pause.told = true;
            out.push(SessionAction::Send(SessionEvent::Paused { reason: r, part: self.part }));
        }
        self.pause = Some(pause);
    }

    /// A lock or a sleep during a pause the screen going away began (or a
    /// clock step's) is the pause's reason, told now; a lock's or a sleep's
    /// own pause keeps its reason, so a lid closed (locked, then asleep) is
    /// one toast.
    fn raise(&mut self, reason: PauseReason, out: &mut Vec<SessionAction>) {
        // (the part that ended: a resume being tried has the next number)
        let part = self.recorded_parts();
        let Some(p) = self.pause.as_mut() else { return };
        if !matches!(p.reason, None | Some(PauseReason::SourceLost)) { return; }
        p.reason = Some(reason);
        p.told = true;
        out.push(SessionAction::Send(SessionEvent::Paused { reason, part }));
    }

    /// An unlock, a wake, a desktop or display change: the retry steps from
    /// now.
    fn trigger(&mut self, now: i64) {
        let Some(p) = self.pause.as_mut() else { return };
        p.retries = RETRY_STEPS_NS.iter().map(|d| now + d).collect();
        p.backstop = now + RETRY_STEPS_NS[3] + RETRY_EVERY_NS;
    }

    /// A timer turn while paused: the paused time counted, a source loss
    /// told once it has lasted, the ten minutes' end, and a retry when one
    /// is due and the session is unlocked.
    fn pause_tick(&mut self, now: i64, out: &mut Vec<SessionAction>) {
        let (locked, part) = (self.locked, self.recorded_parts());
        let Some(p) = self.pause.as_mut() else { return };
        let gap = now - p.last_tick;
        p.last_tick = now;
        if !locked && (0..=GAP_NS).contains(&gap) { p.unlocked_ns += gap; }
        if self.stage != Stage::Paused { return; }
        if let Some(reason) = p.reason.filter(|_| !p.told && now - p.since >= TELL_AFTER_NS) {
            p.told = true;
            out.push(SessionAction::Send(SessionEvent::Paused { reason, part }));
        }
        if p.unlocked_ns >= PAUSED_TOO_LONG_NS { return self.end_then(Then::Queue(EndWhy::PausedTooLong), out); }
        if locked { return; }
        let due = match p.retries.front() {
            Some(&at) => at <= now,
            None => now >= p.backstop,
        };
        if !due { return; }
        p.retries.pop_front();
        if p.retries.is_empty() { p.backstop = p.backstop.max(now + RETRY_EVERY_NS); }
        self.resume(now, out);
    }

    /// The next part tried: a fresh start's tries on the rung the recording
    /// is on, its number kept from a try that never got a frame.
    fn resume(&mut self, now: i64, out: &mut Vec<SessionAction>) {
        if self.part_recorded {
            self.part += 1;
            self.part_recorded = false;
            self.spawns = 0;
        }
        self.attempts = 0;
        self.pipe_retry = false;
        self.attempt(now, out);
    }

    /// A resume try that got no frame for a reason of the screen's: still
    /// paused, its tries and the ladder untouched.
    fn still_paused(&mut self) {
        self.stage = Stage::Paused;
        self.expect = None;
    }

    // ---- the start ---------------------------------------------------------------------------------------------

    fn launched(&mut self, now: i64, pumps: Vec<(Source, Result<(), PumpFail>)>, free: Option<u64>,
                out: &mut Vec<SessionAction>) {
        if self.stage != Stage::Launching { return; }
        for (source, opened) in pumps {
            let life = match opened {
                Ok(()) => Life::Live,
                Err(PumpFail::OtherBuild) => {
                    return self.fail(FailWhy::RestartForUpdate, words_v::V_RESTART_UPDATE.to_owned(), out);
                }
                Err(PumpFail::Drop(why)) => {
                    self.dropped.push((source, why));
                    Life::Dropped
                }
            };
            self.pumps.push(Pump { source, life, deaths: 0, armed: life == Life::Live, lost: false, tick_at: now, beats: 0,
                                   beats_at: now, fatal_at: None, part_ended: false });
        }
        let floor = self.plan.volume.floor();
        if let Some(free) = free.filter(|&f| f < floor) {
            let v = &self.plan.volume;
            let words = if v.system { words_v::V_NO_ROOM_SYSTEM } else { words_v::V_NO_ROOM };
            let why = FailWhy::NoRoom { folder: v.folder.clone(), needed: floor, free, held: Vec::new() };
            return self.fail(why, words.replace("<drive>", &v.drive), out);
        }
        self.disk_at = Some(now);
        self.attempt(now, out);
    }

    /// The next attempt on the current rung.
    fn attempt(&mut self, now: i64, out: &mut Vec<SessionAction>) {
        self.attempts += 1;
        let attempt = self.attempts;
        self.lines.clear();
        self.expect = None;
        self.mismatch = false;
        let mut respawn = Vec::new();
        for p in &mut self.pumps {
            if p.life == Life::Dead {
                p.life = Life::Live;
                p.armed = false;
                p.lost = false;
                p.tick_at = now;
                p.beats_at = now;
                respawn.push(p.source);
            }
        }
        let pumps = self.live_pumps();
        // (a resume after go is no start: the loop's start check is not
        // armed for it; one before go re-arms it)
        if !self.started {
            out.push(SessionAction::Send(SessionEvent::Phase { phase: StartPhase::Spawned { attempt }, entry: Some(self.plan.entry) }));
        }
        let go = self.next_go(now);
        if go.is_some() && self.count_from.is_none() { self.count_from = Some(now); }
        self.go = go;
        self.go_at = now.saturating_add(go.map_or(0, |g| i64::try_from(g.as_nanos()).unwrap_or(i64::MAX)));
        self.spawns = self.spawns.saturating_add(1);
        out.push(SessionAction::Spawn { part: self.part, attempt: self.spawns, capture: self.rung.0, encoder: self.rung.1,
                                        respawn, pumps, go });
        self.stage = Stage::Starting { attempt, spawned_at: now, first_line: None, timed_out: false };
    }

    /// The attempt's FFmpeg is gone without a frame: the next rung, the
    /// same rung once more on fresh pipes, or the end with words.
    fn attempt_failed(&mut self, now: i64, class: FailClass, out: &mut Vec<SessionAction>) {
        // A resume the screen refused (still locked away, the secure
        // desktop still up, no frame yet) waits for the next retry; the
        // wrong screen opened steps down the ladder as at the start.
        if self.pause.is_some() && class == FailClass::Capture && !self.mismatch { return self.still_paused(); }
        let tried = self.attempts >= MAX_ATTEMPTS;
        match class {
            FailClass::Output => {
                let folder = self.plan.volume.folder.clone();
                let words = words_v::V_FOLDER_UNWRITABLE.replace("<folder>", &folder.display().to_string());
                self.fail(FailWhy::Output { folder }, words, out);
            }
            FailClass::InputOpen => {
                if tried { return self.fail(FailWhy::AttemptsUsed, words_v::V_ATTEMPTS_USED.to_owned(), out); }
                if !self.pipe_retry {
                    self.pipe_retry = true;
                    return self.attempt(now, out);
                }
                // The second time, the sources whose pipe it named go.
                let named: Vec<Source> = self.pipes.iter()
                    .filter(|(_, pipe)| self.lines.iter().any(|l| l.contains(pipe.trim_start_matches(r"\\.\"))))
                    .map(|(s, _)| *s).collect();
                let gone = if named.is_empty() { self.live_pumps() } else { named };
                if gone.is_empty() { return self.attempt_failed(now, FailClass::Unknown, out); }
                for source in gone {
                    if let Some(p) = self.pump(source) { p.life = Life::Dropped; }
                    self.dropped.push((source, DropReason::PipeRefused));
                }
                self.attempt(now, out);
            }
            _ => {
                if tried { return self.fail(FailWhy::AttemptsUsed, words_v::V_ATTEMPTS_USED.to_owned(), out); }
                match next_rung(class, self.rung, &self.plan.steps) {
                    Some((capture, encoder, why)) => {
                        let why = if std::mem::take(&mut self.mismatch) { FallbackWhy::IdentityMismatch } else { why };
                        self.rung = (capture, encoder);
                        // (the loop holds the count's number to that go)
                        let go = self.next_go(now);
                        out.push(SessionAction::Send(SessionEvent::Fallback { why, capture, encoder, go }));
                        self.attempt(now, out);
                    }
                    None => {
                        let (why, lead) = match class {
                            FailClass::Encoder => (FailWhy::Encoder, words_v::V_ENCODER_FAILED),
                            FailClass::Capture => (FailWhy::Capture, words_v::V_CAPTURE_FAILED),
                            _ => (FailWhy::Unknown, words_v::V_START_FAILED),
                        };
                        self.fail(why, lead.to_owned(), out);
                    }
                }
            }
        }
    }

    /// The start ends with `lead` and FFmpeg's last lines; nothing was
    /// recorded. A resume that cannot start ends the recording with the
    /// parts it has, saved.
    fn fail(&mut self, why: FailWhy, lead: String, out: &mut Vec<SessionAction>) {
        if self.started { return self.end_then(Then::Queue(EndWhy::EncoderDied), out); }
        let mut last_words = vec![lead];
        last_words.extend(self.lines.iter().cloned());
        self.end(Keep::Drop, SessionEvent::Failed { why, last_words }, out);
    }

    fn keep_line(&mut self, line: String) {
        let line = line.trim();
        if line.is_empty() || line.starts_with("frame=") || line.starts_with("size=") { return; }
        if self.lines.len() == KEPT_LINES { self.lines.pop_front(); }
        self.lines.push_back(line.to_owned());
    }

    fn progress(&mut self, now: i64, frame: u64, repeated: u64, out: &mut Vec<SessionAction>) {
        match self.stage {
            // A ddagrab that opened another card or screen than the mapping
            // asked for (the device's silent fallback) is a capture failure:
            // the ladder steps to gdigrab.
            Stage::Starting { attempt, spawned_at, first_line, timed_out: false } if frame >= 1
                && self.expect.as_ref().is_some_and(|e| !e.holds(&self.identity_lines)) => {
                self.stage = Stage::Starting { attempt, spawned_at, first_line, timed_out: true };
                self.mismatch = true;
                self.keep_line(WRONG_SCREEN.to_owned());
                out.push(SessionAction::Kill);
            }
            // Frames flow during a count: it goes on to the go (a pause
            // before go ends here, quietly: the count starts again).
            Stage::Starting { timed_out: false, .. } if frame >= 1 && self.counting() => {
                self.pause = None;
                self.stage = Stage::Counting { first_at: now };
                out.push(SessionAction::Send(SessionEvent::Phase { phase: StartPhase::Counting, entry: Some(self.plan.entry) }));
                if now >= self.go_at { self.went(now, out); }
            }
            Stage::Starting { timed_out: false, .. } if frame >= 1 => self.went(now, out),
            Stage::Counting { .. } if now >= self.go_at => self.went(now, out),
            Stage::Recording { part_at } => {
                if self.overloaded || now - part_at < OVERLOAD_SKIP_NS { return; }
                self.frames.push_back((now, repeated));
                while self.frames.front().is_some_and(|&(at, _)| now - at > OVERLOAD_NS) { self.frames.pop_front(); }
                let first = self.frames.front().map_or(repeated, |&(_, n)| n);
                let allowed = u64::from(self.plan.fps) * (OVERLOAD_NS / S) as u64 * OVERLOAD_PERCENT / 100;
                if repeated.saturating_sub(first) > allowed {
                    self.overloaded = true;
                    out.push(SessionAction::Send(SessionEvent::Overloaded { monitor: None }));
                }
            }
            _ => {}
        }
    }

    /// The part records: its first frame, or with a countdown its go. The
    /// recording's first part starts it, a later one ends the pause.
    fn went(&mut self, now: i64, out: &mut Vec<SessionAction>) {
        let first_at = if let Stage::Counting { first_at } = self.stage { first_at } else { now };
        self.stage = Stage::Recording { part_at: now };
        self.part_recorded = true;
        // each part's first seconds are ignored by the overload rule
        self.frames.clear();
        if let Some(p) = self.pause.take() {
            if p.told { out.push(SessionAction::Send(SessionEvent::Resumed { part: self.part })); }
            return;
        }
        self.started = true;
        // The clip's first moment against the planned one: the count's end
        // from its first spawn, or the press with no count.
        // With no count the press-to-first-frame time includes the normal
        // start (about 0.75 s, up to 1.2 s when the monitor read is slow, on
        // Brandon's PC 2026-11-28), so that start gets its own larger bound.
        let (planned, began, bound) = match (self.go, self.count_from, self.plan.countdown) {
            (Some(_), Some(from), Some(count)) =>
                (from.saturating_add(i64::try_from(count.as_nanos()).unwrap_or(i64::MAX)), self.go_at.max(first_at), LATE_NS),
            _ => (self.plan.asked_at, first_at, LATE_UNCOUNTED_NS),
        };
        let late = began - planned;
        let late_by = (late > bound).then(|| Duration::from_nanos(late.unsigned_abs()));
        let mut sources = vec![Source::Screen];
        sources.extend(self.recorded());
        out.push(SessionAction::Send(SessionEvent::Started {
            id: self.plan.entry, go: self.go, capture: self.rung.0, encoder: self.rung.1, sources,
            dropped: self.dropped.clone(), late_by, silent_head: self.silent_head,
        }));
    }

    fn exited(&mut self, now: i64, out: &mut Vec<SessionAction>) {
        match self.stage {
            Stage::Starting { timed_out, .. } => {
                let lines: Vec<String> = self.lines.iter().cloned().collect();
                let class = if timed_out { FailClass::Capture } else { sort_failure(&lines) };
                self.attempt_failed(now, class, out);
            }
            // During the count: the screen gone (or the session locked)
            // pauses before go; any other end is the attempt's failure, which
            // steps down the ladder as at the start.
            Stage::Counting { .. } => {
                let lines: Vec<String> = self.lines.iter().cloned().collect();
                if self.locked || source_lost(&lines) {
                    if self.pumps.iter().any(|p| p.life == Life::Live) { out.push(SessionAction::EndParts); }
                    let reason = if self.locked { PauseReason::Locked } else { PauseReason::SourceLost };
                    return self.paused(now, Some(reason), out);
                }
                self.attempt_failed(now, sort_failure(&lines), out);
            }
            // The screen went away under the part (or the session is locked):
            // the part ends there and the recording waits for the next. Any
            // other death of the encoder ends it, its parts finished.
            Stage::Recording { .. } => {
                let lines: Vec<String> = self.lines.iter().cloned().collect();
                if !self.locked && !source_lost(&lines) { return self.end_then(Then::Queue(EndWhy::EncoderDied), out); }
                // the pumps stop filling a pipe nobody reads
                if self.pumps.iter().any(|p| p.life == Life::Live) { out.push(SessionAction::EndParts); }
                let reason = if self.locked { PauseReason::Locked } else { PauseReason::SourceLost };
                self.paused(now, Some(reason), out);
            }
            Stage::Ending { then: Then::Pause(reason), .. } | Stage::Finishing { then: Then::Pause(reason), .. } =>
                self.paused(now, reason, out),
            Stage::Ending { then, .. } | Stage::Finishing { then, .. } => self.end_then(then, out),
            Stage::Launching | Stage::Paused | Stage::Over => {}
        }
    }

    // ---- the pumps ---------------------------------------------------------------------------------------------

    fn pump(&mut self, source: Source) -> Option<&mut Pump> { self.pumps.iter_mut().find(|p| p.source == source) }

    fn report(&mut self, now: i64, source: Source, report: PumpReport, out: &mut Vec<SessionAction>) {
        let started = self.started;
        // (between parts a pump's held sound is nobody's loss)
        let recording = matches!(self.stage, Stage::Recording { .. } | Stage::Ending { .. } | Stage::Finishing { .. });
        let Some(p) = self.pump(source) else { return };
        if p.life != Life::Live { return; }
        match report {
            PumpReport::Tick { device_beats, .. } => {
                p.tick_at = now;
                if device_beats != p.beats {
                    p.beats = device_beats;
                    p.beats_at = now;
                }
            }
            PumpReport::Opened { .. } => {
                p.armed = true;
                p.tick_at = now;
                p.beats_at = now;
            }
            PumpReport::DeviceClosed => p.armed = false,
            PumpReport::DeviceLost { .. } | PumpReport::DeviceBack { .. } => {
                p.lost = matches!(report, PumpReport::DeviceLost { .. });
                if started { out.push(self.sound_changed(None)); }
            }
            PumpReport::Overflow { ms, .. } => {
                if started && recording {
                    out.push(self.sound_changed(Some((source, Duration::from_millis(u64::from(ms))))));
                }
            }
            PumpReport::SilentHead { ms, .. } => {
                if !started { self.silent_head = Some(Duration::from_millis(u64::from(ms))); }
            }
            PumpReport::PartEnded { .. } => {
                p.part_ended = true;
                out.push(SessionAction::EndInput { source, disconnect: false });
                if let Stage::Ending { then, .. } = self.stage {
                    if self.pumps.iter().filter(|p| p.life == Life::Live).all(|p| p.part_ended) {
                        self.ask_finish(now, then, out);
                    }
                }
            }
            PumpReport::Fatal { .. } => {
                p.fatal_at = Some(now);
                out.push(SessionAction::EndInput { source, disconnect: true });
                self.death(source, out);
            }
            _ => {}
        }
    }

    fn sound_changed(&self, silenced: Option<(Source, Duration)>) -> SessionAction {
        SessionAction::Send(SessionEvent::SoundChanged { recorded: self.recorded(), silenced })
    }

    /// A pump died: its sound ends here, one respawn at the next part, and
    /// at its second death the source goes for the rest of the recording.
    fn death(&mut self, source: Source, out: &mut Vec<SessionAction>) {
        let started = self.started;
        let Some(p) = self.pump(source) else { return };
        if p.life != Life::Live { return; }
        p.deaths += 1;
        p.armed = false;
        if p.deaths >= 2 {
            p.life = Life::Dropped;
            self.dropped.push((source, DropReason::PumpFailed));
            if started { out.push(SessionAction::Send(SessionEvent::SourceDropped { source, why: DropReason::PumpFailed })); }
        } else {
            p.life = Life::Dead;
            if started { out.push(self.sound_changed(None)); }
        }
    }

    fn tick(&mut self, now: i64, out: &mut Vec<SessionAction>) {
        // The machine slept: no pump is judged by the gap.
        if self.last_wake.is_some_and(|at| now - at > GAP_NS) {
            for p in &mut self.pumps {
                p.tick_at = now;
                p.beats_at = now;
            }
        }
        self.last_wake = Some(now);
        if self.pause.is_some() {
            self.pause_tick(now, out);
            if self.stage == Stage::Over { return; }
        }
        match self.stage {
            Stage::Starting { attempt, spawned_at, first_line, timed_out: false } => {
                let late = match first_line {
                    None => now - spawned_at > FIRST_LINE_NS,
                    Some(at) => now - at > FIRST_FRAME_NS,
                };
                if late {
                    self.stage = Stage::Starting { attempt, spawned_at, first_line, timed_out: true };
                    out.push(SessionAction::Kill);
                    return;
                }
            }
            Stage::Counting { .. } if now >= self.go_at => self.went(now, out),
            Stage::Ending { since, then } if now - since > PART_END_NS => return self.ask_finish(now, then, out),
            Stage::Finishing { since, bound, then, killed: false } if now - since > bound => {
                self.stage = Stage::Finishing { since, bound, then, killed: true };
                out.push(SessionAction::Kill);
                return;
            }
            Stage::Recording { .. } if self.disk_at.is_none_or(|at| now - at >= DISK_EVERY_NS) => {
                self.disk_at = Some(now);
                out.push(SessionAction::ReadDisk);
            }
            _ => {}
        }
        if self.stage == Stage::Launching { return; }
        let mut hung = Vec::new();
        for p in &mut self.pumps {
            if p.fatal_at.is_some_and(|at| now - at > FATAL_KILL_NS) {
                p.fatal_at = None;
                out.push(SessionAction::KillPump(p.source));
            }
            if p.life == Life::Live && (now - p.tick_at > HANG_NS || (p.armed && now - p.beats_at > HANG_NS)) {
                hung.push(p.source);
            }
        }
        for source in hung {
            out.push(SessionAction::KillPump(source));
            out.push(SessionAction::EndInput { source, disconnect: true });
            self.death(source, out);
        }
    }

    // ---- the disk ----------------------------------------------------------------------------------------------

    fn disk(&mut self, now: i64, free: Option<u64>, written: u64, out: &mut Vec<SessionAction>) {
        if !matches!(self.stage, Stage::Recording { .. }) { return; }
        self.growth.push_back((now, written));
        while self.growth.front().is_some_and(|&(at, _)| now - at > GROWTH_NS) { self.growth.pop_front(); }
        let Some(free) = free else { return };
        let floor = self.plan.volume.floor();
        // At the floor it stops cleanly; its answer carries the notice.
        if free <= floor { return self.begin_stop(now, Then::Queue(EndWhy::DiskStop), out); }
        if self.disk_low { return; }
        let growth = match self.growth.front() {
            Some(&(at, first)) if now > at => {
                let rate = written.saturating_sub(first) as f64 / ((now - at) as f64 / S as f64);
                (rate * (GROWTH_NS / S) as f64) as u64
            }
            _ => 0,
        };
        let needed = floor.saturating_add(written).saturating_add(growth).saturating_add(DISK_MARGIN);
        if free < needed {
            self.disk_low = true;
            out.push(SessionAction::Send(SessionEvent::DiskLow { free, needed, held: Vec::new() }));
        }
    }
}

#[cfg(test)]
mod tests;
