//! The recording answers and commands slice M's build sends and reads, by
//! their contract names. Only the variants this build emits are here; the
//! journaled ones join with the recording slice.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::run::{DeniedWhy, HeldOn, TooLargeWhy, WallTime};
use crate::settings::{RecordArea, RecordEncoder};

/// How long a Wayland screen share may take to send its first picture once
/// it was answered; the loop's start check for `WaitingForShare` counts it.
pub const WAYLAND_FIRST_FRAME: Duration = Duration::from_secs(10);

/// Where a recording's start has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPhase {
    Launching,
    Spawned { attempt: u8 },
    WaitingForShare,
    Counting,
}

/// How the screen is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    Ddagrab,
    DdagrabStack,
    Gdigrab,
    X11grab,
    WaylandPipe,
    Avfoundation,
    Screencapture,
}

/// How the video is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderKind {
    Libx264,
    H264Mf,
    H264Nvenc,
    H264Amf,
    H264Qsv,
    H264Vaapi,
    H264Videotoolbox,
}

/// What goes into a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Screen,
    Mic,
    PcSound,
}

/// Why a source asked for is not recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropReason {
    Blocked,
    Missing,
    PipeRefused,
    OpenFailed,
    PumpFailed,
}

/// The finished file and what becomes of it. This build sends `Placed`:
/// the session finished the file itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinishJob {
    Queue { entry: RecId },
    Placed { path: PathBuf },
    Kept { entry: RecId },
}

/// Why a recording that went ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndWhy {
    Asked,
    DiskStop,
    PausedTooLong,
    EncoderDied,
    Quit,
    SourceEnded,
}

/// Why a recording ended before it went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelReason {
    Asked,
    TooShort,
    BeforeGo,
    QuitBeforeGo,
    DiskStop,
}

/// Why a mounted folder can't run programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoExecWhy {
    Mount,
    Policy,
}

/// What is wrong with FFmpeg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FfmpegFault {
    Missing,
    Damaged { why: String },
    NotBuilt,
    Updated,
    Removed { path: PathBuf },
    NoExec { folder: PathBuf, why: NoExecWhy },
    CannotRun { why: String },
    ReinstallUnfinished { code: u32 },
    /// The portable exe could not write its embedded FFmpeg into `folder`;
    /// the next job that needs FFmpeg tries again.
    Unpack { folder: PathBuf, why: String },
}

impl FfmpegFault {
    /// What a job that met this fault tells the person; the log names the
    /// fault itself.
    pub fn words(&self) -> String {
        match self {
            FfmpegFault::Missing | FfmpegFault::Damaged { .. } => words_v::V_FFMPEG_MISSING.to_owned(),
            FfmpegFault::NotBuilt => words_v::V_FFMPEG_NOT_BUILT.to_owned(),
            FfmpegFault::Updated => words_v::V_FFMPEG_UPDATED.to_owned(),
            FfmpegFault::Removed { path } => words::REMOVED.replace("<path>", &path.display().to_string()),
            FfmpegFault::NoExec { folder, .. } => words::POLICY_WINDOWS.replace("<folder>", &folder.display().to_string()),
            FfmpegFault::CannotRun { why } => words_v::V_FFMPEG_CANNOT_RUN.replace("<why>", why),
            FfmpegFault::ReinstallUnfinished { .. } => words::REINSTALL_UNFINISHED.to_owned(),
            FfmpegFault::Unpack { folder, why } => {
                words::FFMPEG_UNPACK.replace("<folder>", &folder.display().to_string()).replace("<why>", why)
            }
        }
    }
}

/// Why a recording failed; `SessionEvent::Failed`'s `last_words` carries
/// the reason in words, then the encoder's own lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailWhy {
    Output { folder: PathBuf },
    NoFfmpeg { fault: FfmpegFault },
    /// Below the work volume's floor at the start.
    NoRoom { folder: PathBuf, needed: u64, free: u64, held: Vec<HeldOn> },
    JournalWrite,
    AttemptsUsed,
    Encoder,
    Capture,
    Unknown,
    PortalCancelled,
    Panicked,
    HelperRefused,
    /// A pump child of another build: Snapflare was updated in place.
    RestartForUpdate,
}

/// Why a start moved down the fallback ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackWhy {
    Encoder,
    Capture,
    Unknown,
    IdentityMismatch,
}

/// A monitor's shown name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorName(pub String);

/// Why a recording is paused between two parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    Locked,
    SourceLost,
    Suspended,
    Stalled,
    /// A Linux pause held by logind's `Lock` latch alone (frozen: never
    /// sent on Windows).
    LockSignal { latch_seq: u32 },
}

/// What a recording session says as it goes. The last one a session sends
/// is `Ended`, `Cancelled` or `Failed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    Phase { phase: StartPhase, entry: Option<RecId> },
    Started { id: RecId, go: Option<Duration>, capture: CaptureKind, encoder: EncoderKind, sources: Vec<Source>,
        dropped: Vec<(Source, DropReason)>, late_by: Option<Duration>, silent_head: Option<Duration> },
    Fallback { why: FallbackWhy, capture: CaptureKind, encoder: EncoderKind, go: Option<Duration> },
    SourceDropped { source: Source, why: DropReason },
    SoundChanged { recorded: Vec<Source>, silenced: Option<(Source, Duration)> },
    Overloaded { monitor: Option<MonitorName> },
    /// Part `part` ended and the recording waits for its next.
    Paused { reason: PauseReason, part: u32 },
    /// Part `part` records: the pause is over.
    Resumed { part: u32 },
    DiskLow { free: u64, needed: u64, held: Vec<HeldOn> },
    Ended { job: FinishJob, split: bool, why: EndWhy },
    Cancelled { reason: CancelReason },
    Failed { why: FailWhy, last_words: Vec<String> },
}

impl SessionEvent {
    /// Whether this is the session's last word.
    pub fn is_terminal(&self) -> bool {
        matches!(self, SessionEvent::Ended { .. } | SessionEvent::Cancelled { .. } | SessionEvent::Failed { .. })
    }
}

/// What the loop asks of a recording session. `Resume` (a Linux latch's
/// button) is never sent on Windows; the session ignores a command that
/// means nothing in its stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionCmd {
    Stop,
    Cancel,
    RetrySource,
    Lock { locked: bool },
    Suspend,
    ClockStep,
    Resume { latch_seq: u32 },
    Quit,
    QuitNow,
    SessionEnd,
}

/// The sound a recording press asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    None,
    Mic,
    Pc,
    Both,
}

/// Where a recording press came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartRoute {
    Hotkey,
    TrayScreen,
    TrayRegion,
    CaptureWindow,
}

impl Sound {
    /// The tray's Sound as `settings.json` stores it (`RecordSound`): `Mic`,
    /// `PC` (or `System`), `Both`, in any case; anything else is none.
    pub fn from_setting(word: &str) -> Sound {
        match word.trim().to_ascii_lowercase().as_str() {
            "mic" => Sound::Mic,
            "pc" | "system" => Sound::Pc,
            "both" => Sound::Both,
            _ => Sound::None,
        }
    }

    /// The sources it asks for besides the screen.
    pub fn sources(self) -> Vec<Source> {
        match self {
            Sound::None => Vec::new(),
            Sound::Mic => vec![Source::Mic],
            Sound::Pc => vec![Source::PcSound],
            Sound::Both => vec![Source::Mic, Source::PcSound],
        }
    }
}

/// The sound a recording takes by where it was started: the tray's Sound
/// everywhere, but the record hotkey takes none while
/// `RecordHotkeyFollowsSound` is off (an upgrader whose hotkey recorded
/// silently keeps it so until they pick a Sound). The record picker keeps
/// what this gave at its press (the tray's Record, `TrayRegion`, or the
/// hotkey) until its pick is confirmed; `TrayScreen` no longer starts one.
pub fn start_sound(route: StartRoute, s: &crate::settings::AppSettings) -> Sound {
    match route {
        StartRoute::Hotkey if !s.hotkey_follows_sound() => Sound::None,
        _ => Sound::from_setting(&s.record_sound),
    }
}

/// The sound a recording takes, in the words the REC panel and the
/// countdown show: what it records, and what it asked for and lost
/// ("PC sound (mic unavailable)").
pub fn sound_words(asked: &[Source], recorded: &[Source]) -> String {
    let (mic, pc) = (recorded.contains(&Source::Mic), recorded.contains(&Source::PcSound));
    let base = match (mic, pc) {
        (true, true) => "Mic and PC sound",
        (true, false) => "Mic",
        (false, true) => "PC sound",
        (false, false) => "No sound",
    };
    let lost_mic = asked.contains(&Source::Mic) && !mic;
    let lost_pc = asked.contains(&Source::PcSound) && !pc;
    match (lost_mic, lost_pc) {
        (true, true) => format!("{base} (mic and PC sound unavailable)"),
        (true, false) => format!("{base} (mic unavailable)"),
        (false, true) => format!("{base} (PC sound unavailable)"),
        (false, false) => base.to_owned(),
    }
}

/// One journal entry. This build journals nothing, so its answers carry
/// `entry: None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RecId(pub u128);

/// What a `Gif` job makes its GIF from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GifReq {
    /// A finished recording's MP4.
    FromMp4 { mp4: PathBuf },
}

/// A command on a `Gif` job's own channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifCmd {
    QuitNow,
}

/// Why a GIF was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GifFailWhy {
    /// FFmpeg's reason (or "cancelled"), and where the recording was kept
    /// as an MP4: `None` when it stayed in the work folder for the next
    /// start's sweep.
    Error { text: String, kept: Option<PathBuf> },
}

/// Why a save or recording is parked, waiting for a retry or the person.
/// Every reason that retries carries its retry time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitWhy {
    PlacementBusy { folder: PathBuf, retry_at: WallTime },
    JournalWrite { retry_at: WallTime },
    FolderMissing { folder: PathBuf, retry_at: WallTime },
    NoRoom { folder: PathBuf, needed: u64, retry_at: WallTime, held: Vec<HeldOn> },
    WriterLive { retry_at: WallTime },
    CloudOnly { file: PathBuf, retry_at: WallTime },
    NoFfmpeg { fault: FfmpegFault, retry_at: WallTime },
    DestFull { folder: PathBuf, needed: u64, free: u64, quota: bool, retry_at: WallTime },
    NotConfirmed { folder: PathBuf },
    ChangedBeforeCheck { folder: PathBuf },
    Denied { folder: PathBuf, why: DeniedWhy },
    SoundDiffers { folder: PathBuf, host: String },
    HoldFailed { folder: PathBuf, retry_at: WallTime },
    TooLarge { folder: PathBuf, limit: u64, why: TooLargeWhy },
}

/// A `Gif` job's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GifEvent {
    Saved { entry: Option<RecId>, path: PathBuf, recovered: bool, left: Vec<PathBuf> },
    Failed { entry: Option<RecId>, why: GifFailWhy },
    /// A GIF parked for a retry or the person; slice V's, never sent here.
    Waiting { entry: RecId, why: WaitWhy },
    Stopped { entry: Option<RecId> },
}

/// The person's pick on a parked save or recording, or on a held copy's
/// notice. `PutBack` always places at the next free name; `Keep` answers a
/// held copy whose drive has not been seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParkAction {
    TryAgain,
    SaveElsewhere(PathBuf),
    Discard { delete_unconfirmed: bool },
    PutBack,
    DeleteCopy,
    KeepBoth,
    UseOther,
    Keep,
}

/// Why the person closed a parked recording: Discard, or Use the other
/// copy. Sent after the close's journal write, so the attention row drops
/// the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseWhy {
    Discarded,
    UsedOther,
}

/// The one argument of a `--audio-pump` child: `{"open":{..}}`,
/// `{"list":"mics"}` or `{"soak":"idle"}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PumpArg {
    Open(PumpOpen),
    List(ListWhat),
    /// The soak build's idle pump: opens nothing, ends at stdin's end.
    Soak(SoakWhat),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListWhat {
    Mics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoakWhat {
    Idle,
}

/// What one pump child records, and how.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PumpOpen {
    pub source: PumpSource,
    pub rate: u32,
    pub channels: u16,
    /// The never-drop queue's real sound, in ms.
    pub queue_ms: u32,
    /// The audio engine's buffer, in ms.
    pub engine_ms: u32,
}

/// The device a pump opens: a microphone by its id (`None`: the default
/// capture device at the open), or what the speakers play.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpSource {
    Mic { id: Option<String> },
    System,
}

/// The session's first line to every pump child: its build. A child of
/// another build answers [`RefusedLine`] and exits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildLine {
    pub build: String,
}

/// A pump child's refusal: `{"refused":"build"}` or `{"refused":"soak"}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedLine {
    pub refused: RefusedWhat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefusedWhat {
    Build,
    Soak,
}

/// The session's lines to a pump child after the build line. Every time is
/// in ns on the machine's monotonic clock (QPC on Windows).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpRequest {
    /// A part starts: sample 0 of `pipe` is `base_ns`.
    Part { part: u32, attempt: u8, base_ns: i64, pipe: String },
    /// The FFmpeg that will read the part's pipe, by its pid and creation
    /// time (ns since 1970).
    Client { part: u32, attempt: u8, pid: u32, created_ns: i64 },
    /// That part's FFmpeg is stopped or gone.
    EndPart { part: u32, attempt: u8 },
}

/// What a pump child says, one JSON line each on its stdout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpReport {
    Opened { device_id: String, name: String, buffer_frames: u32 },
    /// The first open failed; the child exits 3.
    OpenFailed { why: PumpOpenWhy, hresult: i32 },
    /// The part's pipe exists; `server` is its handle's value in the pump.
    PipeReady { part: u32, attempt: u8, server: Option<u64> },
    Connected { part: u32, attempt: u8, client_image: PathBuf },
    Refused { part: u32, attempt: u8, client_pid: u32 },
    /// Zeros counted before the first real sample after the connect.
    SilentHead { part: u32, attempt: u8, ms: u32 },
    /// A mid-part run of real sound replaced by zeros.
    Overflow { part: u32, attempt: u8, ms: u32 },
    DeviceLost { part: u32, attempt: u8, at_ms: u64 },
    DeviceBack { part: u32, attempt: u8, at_ms: u64 },
    /// The pump's own wake-to-wake gap passed 2 s.
    Stall { part: u32, attempt: u8, start_ns: i64, end_ns: i64 },
    /// Once a second for the child's whole life: the samples written to the
    /// part's pipe so far, and the device thread's wake count.
    Tick { part: u32, attempt: u8, samples: u64, device_beats: u64 },
    PartEnded { part: u32, attempt: u8, samples: u64, why: PartEndWhy },
    /// The device closed after 30 s with no part.
    DeviceClosed,
    /// Written before a non-zero exit.
    Fatal { why: String },
}

/// Why a first open failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpOpenWhy {
    /// Windows' privacy settings keep the microphone from desktop apps.
    Blocked,
    /// No such device.
    Missing,
    Other,
}

/// Why a part's pipe ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartEndWhy {
    /// The session's `EndPart`.
    Asked,
    /// FFmpeg closed its end.
    BrokenPipe,
}

/// The microphones the list mode found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MicList {
    Mics { devices: Vec<Mic>, default_id: Option<String> },
    Failed { why: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mic {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// What saves and recordings tell the person. `<...>` is filled from the
/// answer's fields; each comment names the buttons shown with it. The
/// Windows floor check's words join with that check.
pub mod words {
    pub const NOT_CONFIRMED_M: &str = "Snapflare couldn't confirm <name> on <drive>, so it kept the file on this computer."; // Try again, Save to another folder, Discard
    pub const NOT_CONFIRMED_V: &str = "Snapflare couldn't confirm <name> on <drive>, so it kept the recording on this computer."; // Try again, Save to another folder, Discard
    pub const DISCARD_UNCONFIRMED: &str = "Also delete the unconfirmed <name> on <drive>?"; // Delete it, Keep it
    pub const CHANGED_BEFORE_CHECK: &str = "Snapflare saved <name> to <drive>, but before it finished checking the file, it was moved, deleted or changed there. Snapflare kept its copy on this computer."; // Put it back, Discard
    pub const DENIED: &str = "Snapflare isn't allowed to save in <folder>."; // Save to another folder, Discard
    pub const DEST_FULL_M: &str = "<destination> needs <needed> free to save <name>; it has <free>. Free space there and Snapflare will save it."; // Save to another folder, Discard
    pub const DEST_FULL_V: &str = "<destination> needs <needed> free to finish <name>; it has <free>. Free space there and Snapflare will finish it."; // Save to another folder, Discard
    pub const FOLDER_MISSING: &str = "Snapflare can't reach <folder> right now. It will save <name> there as soon as it can."; // Save to another folder, Discard
    pub const QUOTA_CLAUSE: &str = " (your space on <drive> may be limited)";
    pub const HELD_ROOM_CLAUSE: &str = "<size> is kept on this computer for files saved to <drive> until the next restart."; // Delete held copies
    pub const HELD_ROOM_CLAUSE_FAST_STARTUP: &str = "<size> is kept on this computer for files saved to <drive> until Windows restarts (choose Restart, not Shut down)."; // Delete held copies
    pub const HELD_SETTINGS_ROW: &str = "Kept on this computer until a restart: <n> files, <size>"; // Delete
    pub const HELD_SETTINGS_ROW_FAST_STARTUP: &str = "<n> files, <size>, kept until Windows restarts (use Restart, not Shut down)"; // Delete
    pub const HELD_TRAY_ROW: &str = "<n> files kept on this computer until a restart"; // opens Settings' row
    pub const HELD_TRAY_ROW_FAST_STARTUP: &str = "<n> files kept on this computer until Windows restarts (Restart, not Shut down)"; // opens Settings' row
    pub const HELD_GONE: &str = "After the restart, Snapflare couldn't find <name> on <drive>. If you moved or deleted it, choose Delete copy. Snapflare kept a copy on this computer."; // Put it back, Delete copy
    pub const HELD_NOT_WHOLE: &str = "After the restart, <name> on <drive> isn't the file Snapflare saved: it was changed, or it didn't finish saving. If you changed it yourself, choose Delete copy. Snapflare kept its copy on this computer."; // Put it back, Delete copy
    pub const HELD_UNSEEN: &str = "Snapflare is keeping <size> for <drive>, which it hasn't seen since <date>."; // Keep, Delete copy
    pub const HELP_LINE: &str = "Snapflare saves here through <client or drive>. Once a file is saved, keeping it is up to that drive."; // Network and Virtual folders only
    pub const HELP_LINE_UNPROVEN: &str = "Snapflare can't read files back from <drive> directly, so it keeps a copy of each until the next restart.";
    pub const HELP_LINE_UNPROVEN_FAST_STARTUP: &str = "Snapflare can't read files back from <drive> directly, so it keeps a copy of each until Windows restarts (choose Restart, not Shut down).";
    pub const POLICY_WINDOWS: &str = "Windows' security policy blocks Snapflare's FFmpeg in <folder>. Ask your administrator to allow Snapflare.";
    pub const POLICY_LINUX: &str = "Snapflare can't run its FFmpeg: this system's security policy blocks programs in <folder> and programs run from memory. Ask your administrator to allow Snapflare's FFmpeg.";
    pub const REMOVED: &str = "Snapflare's FFmpeg (<path>) keeps being removed or changed, often by antivirus software. Allow it there to record and make videos.";
    pub const FFMPEG_UNPACK: &str = "Snapflare couldn't write its FFmpeg to <folder> (<why>), so it can't record or make videos yet.";
    pub const VAAPI_INIT: &str = "Snapflare records with the processor: the graphics driver for <node> didn't start (<why>).";
    pub const VAAPI_NO_H264: &str = "Snapflare records with the processor: the graphics driver for <node> has no H.264 encoder.";
    pub const NO_PIPEWIRE: &str = "Recording on Wayland needs PipeWire 0.3.48 or later.";
    pub const PLACEMENT_BUSY: &str = "Another program is using <name> in <folder>, so Snapflare will try again in a moment."; // no buttons
    pub const STILL_CLOSING: &str = "Snapflare is still closing while it waits for <drive> to answer. Try again in a minute."; // no buttons
    pub const SOUND_DIFFERS: &str = "Another copy of Snapflare saved <name>, but its sound differs from this recording."; // Keep both, Use the other copy
    pub const HELD_NOT_WHOLE_NO_COPY: &str = "After the restart, <name> wasn't whole on <drive>, and Snapflare had no copy of it on this computer."; // Delete
    pub const DENIED_NO_DELETE: &str = "Snapflare can save in <folder> but isn't allowed to rename or delete files there."; // Save to another folder, Discard
    pub const DENIED_CFA: &str = "Windows Security's Controlled folder access blocked Snapflare from saving in <folder>. Allow Snapflare there, or save to another folder."; // Open Windows Security, Save to another folder, Discard
    pub const TOO_LARGE_WEBDAV: &str = "<drive> (a WebDAV folder) accepts files up to <limit>, and <name> is larger."; // Save to another folder, Discard
    pub const TOO_LARGE: &str = "<drive> holds files up to <limit>, and <name> is larger."; // Save to another folder, Discard
    pub const REINSTALL_UNFINISHED: &str = "The reinstall didn't finish. Choose Reinstall to try again (Windows asks for permission)."; // Reinstall
    pub const STATE_WRITE: &str = "Snapflare couldn't write its own records on this computer, so it is waiting to save <name>. Free some space on <drive>."; // none; retried at retry_at
    pub const HOLD_FAILED: &str = "Snapflare saved <name> to <drive> but couldn't keep its copy on this computer yet, so it kept the file where it was."; // none; retried at retry_at
    pub const ATTENTION_ROW: &str = "<n> saves need your attention"; // opens the rows
    pub const PUT_BACK_NEXT_NAME: &str = "Snapflare saved its copy as <new name> and left <old name> as it was."; // Dismiss
}

/// What a `RecProbe` job is asked: the choices its answers are proven for.
/// The job reads the FFmpeg, the hardware and the size class itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeReq {
    pub area: RecordArea,
    pub encoder: RecordEncoder,
}

/// What the probe's answers hold for: the bundled FFmpeg (its stamp), the
/// area and encoder choices, this machine's graphics cards, their drivers
/// and the H.264 encoders Windows lists (one text, read from the registry),
/// and the argument builder's version. Any change probes again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeKey {
    pub stamp: [u8; 32],
    pub area: RecordArea,
    pub encoder: RecordEncoder,
    pub hardware: String,
    pub args_version: u32,
}

/// Why the probe's best answer is the CPU on Linux (frozen: never built on
/// Windows).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeFallback {
    VaapiInit { node: String, why: String },
    VaapiNoH264 { node: String },
}

/// One probe question's answer. "Could not tell" (a run that timed out or
/// died before writing) is never cached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Proven {
    Yes,
    No,
    CouldNotTell,
}

/// What the probe proved of one graphics-card encoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindFacts {
    pub kind: EncoderKind,
    /// High and the lowest setting differ by 2x or more in size: it
    /// records by quality, else by the bitrate table.
    pub quality: Proven,
    /// A key frame lands on each asked go frame.
    pub forced_keys: Proven,
    /// `-copyts -r F` neither pads the start nor leaves a gap unfilled.
    pub vscfr: Proven,
    /// The bitstream carries BT.709 limited range.
    pub colour: Proven,
    /// A jittered 59.94 fps source through the grid snap drops nothing.
    pub jitter: Proven,
}

/// The largest picture an encoder was proven to take for a size class
/// (the largest frame asked for: the largest monitor, or the whole desktop).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenBox {
    pub class: (u32, u32),
    pub max: (u32, u32),
}

/// What a `RecProbe` job, and every probe cache write, tells the loop.
/// `Summary` is what the cache file says now; the loop keeps the newest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeResult {
    Running,
    Answer { kind: EncoderKind, quality: Proven, forced_keys: Proven, vscfr: Proven, colour: Proven, jitter: Proven,
        box_: Option<(u32, u32)> },
    Done { best: Option<EncoderKind>, reason: Option<String> },
    Summary { per_kind: Vec<KindFacts>, best: Option<EncoderKind>, boxes: Vec<ProvenBox>,
        cooldown_until: Option<WallTime>, failures_in_a_row: u8, backoff_until: Option<WallTime>, unsure_in_a_row: u8,
        last_run: Option<WallTime>, hdr_seen: Option<bool>, identical_cards: Option<bool>,
        fallback: Option<ProbeFallback> },
}

/// Recording's own words, filled the same way.
pub mod words_v {
    pub const V_LEFT_FILES: &str = "Snapflare left <files>: this recording was finished by another copy of Snapflare, or its files were removed.";
    pub const V_FFMPEG_MISSING: &str = "Snapflare's FFmpeg is missing or damaged. Reinstall Snapflare to record and make videos.";
    pub const V_FFMPEG_NOT_BUILT: &str = "This Snapflare build has no FFmpeg (set SNAPFLARE_FFMPEG when building it).";
    pub const V_FFMPEG_UPDATED: &str = "Snapflare was updated while it was running. Quit Snapflare and open it again to record.";
    pub const V_FFMPEG_CANNOT_RUN: &str = "Snapflare's FFmpeg can't run on this version of Windows (<why>).";
    pub const V_FFMPEG_PATH_DROPPED: &str = "Snapflare now always uses its own FFmpeg, so the FFmpeg you chose in Settings (<path>) isn't used any more.";
    pub const V_SPLIT_MKV: &str = "Saved in two pieces; the second was kept as MKV: <name>";
    pub const V_KEPT_MKV: &str = "Kept as MKV (couldn't finish): <name>";
    pub const V_KEPT_LOSSLESS: &str = "Kept as MKV, uncut, with lossless sound: <name>";
    pub const V_FINAL_MISSING: &str = "A recording's finished file went missing before it was saved: <name>";
    pub const V_RESTART_UPDATE: &str = "Restart Snapflare to finish the update";
    pub const V_FOLDER_UNWRITABLE: &str = "Can't record: Snapflare can't write to <folder>";
    pub const V_CFA_RECORD: &str = "Windows Security blocked Snapflare from writing to <folder>. Allow it under Ransomware protection, or pick another folder in Settings, Files.";
    pub const V_NOTES_UNWRITABLE: &str = "Can't record: Snapflare couldn't write its recording notes";
    pub const V_SILENCE: &str = "N s of <source> were replaced by silence: the computer was too busy";
    // The session's own (4.9).
    pub const V_SLOWER_CAPTURE: &str = "Recording with the slower capture";
    // The capture's (4.2): HDR until a real HDR display proves the look, and
    // the Capture area row's line for two identical cards.
    pub const V_HDR_WASHED: &str = "Colors may look washed out while HDR is on";
    pub const V_IDENTICAL_CARDS: &str = "Monitors on two identical graphics cards record at a lower frame rate";
    pub const V_WITH_CPU: &str = "Recording with the CPU";
    // The encoder probe's (4.4): the Encoder row's sublines and the
    // Resolution row's note (its words are this build's: the design says
    // only that the row tells it).
    pub const V_GPU_KIND: &str = "Graphics card (<kind>)";
    pub const V_GPU_CHECKING: &str = "Checking the graphics card...";
    pub const V_GPU_UNAVAILABLE: &str = "Graphics card unavailable here, using CPU";
    pub const V_COUNTED_CPU: &str = "Counted recordings use the CPU on this graphics card";
    pub const V_SCALED_TO_BOX: &str = "Recordings larger than <w> x <h> are scaled down to fit the graphics card's encoder";
    pub const V_NO_ROOM_SYSTEM: &str = "Not recording: less than 2 GB free on <drive>";
    pub const V_NO_ROOM: &str = "Not recording: <drive> is full";
    pub const V_DISK_LOW: &str = "The disk is filling: this recording will be kept as MKV unless space is freed";
    pub const V_DISK_STOP: &str = "Stopped so it can be saved: the disk is almost full";
    // The session's words the design leaves to the build (the reason first,
    // FFmpeg's own last lines after it).
    pub const V_ENCODER_FAILED: &str = "Can't record: the video encoder wouldn't start.";
    pub const V_CAPTURE_FAILED: &str = "Can't record: Snapflare couldn't read the screen.";
    pub const V_START_FAILED: &str = "The recording couldn't start.";
    pub const V_ATTEMPTS_USED: &str = "The recording couldn't start after four tries.";
    pub const V_OVERLOADED: &str = "The computer can't keep up with this recording, so some frames are repeated or dropped. A lower frame rate or size may help.";
    pub const V_SOURCE_DROPPED: &str = "Recording without the <source>: it couldn't be opened.";
    pub const V_SOURCE_FAILED: &str = "Recording goes on without the <source>: its sound stopped twice.";
    pub const V_ENCODER_DIED: &str = "The recording stopped by itself; what it recorded is being saved.";
    // The pause's one toast per reason (4.9), and the end of a pause that
    // lasted too long (its words are this build's: the design gives none).
    pub const V_PAUSED_LOCKED: &str = "Paused: the screen was locked";
    pub const V_PAUSED_LOST: &str = "Paused: the screen went away";
    pub const V_PAUSED_SLEEP: &str = "Paused: the computer went to sleep";
    pub const V_PAUSED_STALLED: &str = "Paused for a moment: the computer stopped responding";
    pub const V_PAUSED_TOO_LONG: &str = "The recording stopped after being paused too long or too often; what it recorded is being saved.";
    pub const V_MIC_BLOCKED: &str = "Recording without the microphone: Windows is not letting Snapflare use it. In Settings, go to Privacy & Security, then Microphone, and switch on both \"Microphone access\" and \"Let desktop apps access your microphone\".";
    pub const V_MIC_MISSING: &str = "Recording without the microphone: none was found. Connect one and make it the default recording device in the Windows Sound settings.";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
        let line = serde_json::to_string(&value).unwrap();
        assert!(!line.contains('\n'), "{line}");
        let back: T = serde_json::from_str(&line).unwrap();
        assert_eq!(back, value, "{line}");
    }

    #[test]
    fn the_pump_arguments_have_their_literal_forms() {
        assert_eq!(serde_json::to_string(&PumpArg::List(ListWhat::Mics)).unwrap(), r#"{"list":"mics"}"#);
        assert_eq!(serde_json::to_string(&PumpArg::Soak(SoakWhat::Idle)).unwrap(), r#"{"soak":"idle"}"#);
        let open = PumpArg::Open(PumpOpen { source: PumpSource::System, rate: 48000, channels: 2, queue_ms: 2000, engine_ms: 200 });
        let line = serde_json::to_string(&open).unwrap();
        assert!(line.starts_with(r#"{"open":{"source":"System","rate":48000"#), "{line}");
        for arg in [open, PumpArg::List(ListWhat::Mics), PumpArg::Soak(SoakWhat::Idle),
                    PumpArg::Open(PumpOpen { source: PumpSource::Mic { id: Some("{0.0.1}.{x}".into()) }, rate: 48000,
                        channels: 2, queue_ms: 2000, engine_ms: 200 }),
                    PumpArg::Open(PumpOpen { source: PumpSource::Mic { id: None }, rate: 48000, channels: 2,
                        queue_ms: 2000, engine_ms: 200 })] {
            round_trip(arg);
        }
        assert_eq!(serde_json::to_string(&RefusedLine { refused: RefusedWhat::Build }).unwrap(), r#"{"refused":"build"}"#);
        assert_eq!(serde_json::to_string(&RefusedLine { refused: RefusedWhat::Soak }).unwrap(), r#"{"refused":"soak"}"#);
        round_trip(BuildLine { build: "0.1.0".into() });
    }

    #[test]
    fn every_pump_request_and_report_round_trips() {
        let (part, attempt) = (3, 2);
        for request in [
            PumpRequest::Part { part, attempt, base_ns: 1_234_567_890_123, pipe: r"\\.\pipe\snapflare-rec-ab".into() },
            PumpRequest::Client { part, attempt, pid: 4120, created_ns: 1_735_689_600_000_000_000 },
            PumpRequest::EndPart { part, attempt },
        ] {
            round_trip(request);
        }
        for report in [
            PumpReport::Opened { device_id: "{0.0.0.00000000}.{guid}".into(), name: "Speakers".into(), buffer_frames: 9600 },
            PumpReport::OpenFailed { why: PumpOpenWhy::Blocked, hresult: 0x8007_0005_u32 as i32 },
            PumpReport::OpenFailed { why: PumpOpenWhy::Missing, hresult: 0 },
            PumpReport::OpenFailed { why: PumpOpenWhy::Other, hresult: -1 },
            PumpReport::PipeReady { part, attempt, server: Some(0x2a4) },
            PumpReport::PipeReady { part, attempt, server: None },
            PumpReport::Connected { part, attempt, client_image: PathBuf::from(r"C:\ffmpeg\ffmpeg.exe") },
            PumpReport::Refused { part, attempt, client_pid: 77 },
            PumpReport::SilentHead { part, attempt, ms: 8000 },
            PumpReport::Overflow { part, attempt, ms: 250 },
            PumpReport::DeviceLost { part, attempt, at_ms: 10_000 },
            PumpReport::DeviceBack { part, attempt, at_ms: 15_000 },
            PumpReport::Stall { part, attempt, start_ns: 5, end_ns: 3_000_000_005 },
            PumpReport::Tick { part, attempt, samples: 480_000, device_beats: 500 },
            PumpReport::PartEnded { part, attempt, samples: 480_000, why: PartEndWhy::Asked },
            PumpReport::PartEnded { part, attempt, samples: 0, why: PartEndWhy::BrokenPipe },
            PumpReport::DeviceClosed,
            PumpReport::Fatal { why: "pump-open stuck".into() },
        ] {
            round_trip(report);
        }
        round_trip(MicList::Mics {
            devices: vec![Mic { id: "a".into(), name: "Headset".into(), is_default: true }],
            default_id: Some("a".into()),
        });
        round_trip(MicList::Failed { why: "Restart Snapflare to finish the update".into() });
    }

    #[test]
    fn every_start_route_takes_the_trays_sound_and_the_hotkey_follows_it_only_when_asked() {
        use crate::settings::AppSettings;
        for (word, sound) in [("Both", Sound::Both), ("mic", Sound::Mic), (" PC ", Sound::Pc), ("System", Sound::Pc),
                              ("None", Sound::None), ("loud", Sound::None)] {
            for follows in [Some(true), Some(false)] {
                let s = AppSettings { record_sound: word.into(), record_hotkey_follows_sound: follows, ..AppSettings::default() };
                let hotkey = if follows == Some(true) { sound } else { Sound::None };
                assert_eq!(start_sound(StartRoute::Hotkey, &s), hotkey, "{word} {follows:?}");
                for route in [StartRoute::TrayScreen, StartRoute::TrayRegion, StartRoute::CaptureWindow] {
                    assert_eq!(start_sound(route, &s), sound, "{route:?} {word} {follows:?}");
                }
            }
        }
        // the hotkey and the tray's Record row record alike once it follows
        let s = AppSettings { record_sound: "Both".into(), ..AppSettings::default() };
        assert_eq!(start_sound(StartRoute::Hotkey, &s), start_sound(StartRoute::TrayRegion, &s));
        assert_eq!(Sound::Both.sources(), [Source::Mic, Source::PcSound]);
    }

    #[test]
    fn the_sound_recorded_is_named_with_what_it_lost() {
        let (mic, pc) = (Source::Mic, Source::PcSound);
        assert_eq!(sound_words(&[mic, pc], &[mic, pc]), "Mic and PC sound");
        assert_eq!(sound_words(&[pc], &[pc]), "PC sound");
        assert_eq!(sound_words(&[mic], &[mic]), "Mic");
        assert_eq!(sound_words(&[], &[]), "No sound");
        assert_eq!(sound_words(&[mic, pc], &[pc]), "PC sound (mic unavailable)");
        assert_eq!(sound_words(&[mic, pc], &[mic]), "Mic (PC sound unavailable)");
        assert_eq!(sound_words(&[mic], &[]), "No sound (mic unavailable)");
        assert_eq!(sound_words(&[mic, pc], &[]), "No sound (mic and PC sound unavailable)");
    }

    #[test]
    fn an_ffmpeg_fault_says_what_to_do_and_fills_its_fields() {
        assert_eq!(FfmpegFault::Missing.words(), words_v::V_FFMPEG_MISSING);
        assert_eq!(FfmpegFault::Damaged { why: "size 3, not 9".into() }.words(), words_v::V_FFMPEG_MISSING);
        assert!(FfmpegFault::NotBuilt.words().contains("SNAPFLARE_FFMPEG"));
        let removed = FfmpegFault::Removed { path: PathBuf::from(r"C:\Snapflare\ffmpeg.exe") }.words();
        assert!(removed.contains(r"(C:\Snapflare\ffmpeg.exe)") && !removed.contains('<'), "{removed}");
        let cannot = FfmpegFault::CannotRun { why: "error 216".into() }.words();
        assert!(cannot.ends_with("(error 216).") && !cannot.contains('<'), "{cannot}");
        let unpack = FfmpegFault::Unpack { folder: PathBuf::from(r"C:\Users\me\AppData\Local\Snapflare\ffmpeg\0011"), why: "the disk is full".into() }.words();
        assert_eq!(unpack, r"Snapflare couldn't write its FFmpeg to C:\Users\me\AppData\Local\Snapflare\ffmpeg\0011 (the disk is full), so it can't record or make videos yet.");
        assert!(!unpack.contains("Reinstall"));
    }
}
