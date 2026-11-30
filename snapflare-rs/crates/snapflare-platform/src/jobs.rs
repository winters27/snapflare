//! The requests the loop's jobs take: one struct per kind, each holding the
//! `WakingSender` its answer comes back through. Plain data only, so a job
//! the loop drops unrun drops nothing that blocks.

use std::path::PathBuf;
use std::time::Duration;

use image::RgbaImage;
use snapflare_core::app_state::AppState;
use snapflare_core::file_name::NameFacts;
use snapflare_core::read::{ReadAnswer, ReadKind, WordBox};
use snapflare_core::record::contract::{GifEvent, GifReq, Sound, StartRoute};
use snapflare_core::record::seam::SessionId;
use snapflare_core::region::CaptureRect;

use crate::record_link::RecUpdate;
use snapflare_core::settings::OutputFrame;
use snapflare_core::settings_store::{Patch, Stamp};
use snapflare_core::AppSettings;

use crate::capture::Captured;
use crate::child_api::CancelFlag;
use crate::wake::WakingSender;
use crate::windows_list::OnScreenWindow;

/// What a `Files` job writes or reads. Every settings write carries the
/// generation the loop gave it, so the loop knows whether a later one is
/// still on its way.
#[derive(Clone, Debug)]
pub enum FilesWhat {
    /// `patch` applied to the settings file as it is on disk now, and the
    /// result written. A file that does not parse is left alone.
    Patch { gen: u64, path: PathBuf, patch: Patch },
    /// The whole settings file replaced by `settings` (Import).
    Replace { gen: u64, path: PathBuf, settings: AppSettings },
    /// Edit as JSON: `settings` written only when there is no file yet, so
    /// there is one to open.
    EnsureJson { path: PathBuf, settings: AppSettings },
    /// The look for a hand edit: the file's stamp, and its settings when the
    /// stamp is not `known`.
    Look { path: PathBuf, known: Option<Stamp> },
    /// `state.json` written.
    SaveState { path: PathBuf, state: AppState },
    /// Export: these settings written to a file the person picked.
    Export { path: PathBuf, settings: AppSettings },
    /// Import: the settings read from a file the person picked.
    Import { path: PathBuf },
    /// A folder made, if it is not there, before the loop opens it.
    MakeFolder { path: PathBuf },
    /// The once-per-user check for a tray icon Windows keeps hidden.
    TrayPromotion,
    /// The sign-in entry turned on or off.
    Autostart { on: bool },
    /// `SNAPFLARE_FRAME_LOG`: one editor session's frame times added to
    /// `snapflare-frames.log` in the temp folder.
    AppendFrameLog { text: String },
}

/// A `Files` job.
pub struct FilesJob {
    pub what: FilesWhat,
    pub answer: WakingSender<FilesAnswer>,
}

/// A settings write that landed: the settings now in the file (with any old
/// value moved to its new form), the keys that were refused, and the stamp
/// of what was written.
#[derive(Debug)]
pub struct Written {
    pub settings: AppSettings,
    pub refused: Vec<String>,
    pub stamp: Stamp,
}

/// A settings write that did not land.
#[derive(Debug)]
pub enum WriteFailed {
    /// The file is there but does not parse (a hand edit under way): nothing
    /// was written. `stamp` is the broken version's.
    Unparsable { why: String, stamp: Option<Stamp> },
    /// The file could not be read or written.
    Io(String),
}

/// What a look at the settings file found.
#[derive(Debug)]
pub enum Looked {
    /// No file, or the one already known.
    Same,
    /// A version other than the known one: its stamp, and its settings or
    /// why they do not parse.
    Changed { stamp: Stamp, read: Result<AppSettings, String> },
    /// The file could not be read.
    Io(String),
}

/// A `Files` job's answer, one per job.
#[derive(Debug)]
pub enum FilesAnswer {
    Settings { gen: u64, result: Result<Written, WriteFailed> },
    Looked(Looked),
    /// The settings file is there to open; `stamp` when this job wrote it.
    JsonReady { path: PathBuf, stamp: Option<Stamp>, result: Result<(), String> },
    StateSaved(Result<(), String>),
    Exported { path: PathBuf, result: Result<(), String> },
    Imported { path: PathBuf, result: Result<AppSettings, String> },
    FolderMade { path: PathBuf, result: Result<(), String> },
    /// The tray icon notice's title and words, when it is due.
    TrayPromotion(Option<(String, String)>),
    Autostart(Result<(), String>),
    FrameLogged(Result<(), String>),
}

impl FilesWhat {
    /// The answer for this job when it could not run, for `why`.
    pub fn failed(self, why: String) -> FilesAnswer {
        match self {
            FilesWhat::Patch { gen, .. } | FilesWhat::Replace { gen, .. } => {
                FilesAnswer::Settings { gen, result: Err(WriteFailed::Io(why)) }
            }
            FilesWhat::EnsureJson { path, .. } => FilesAnswer::JsonReady { path, stamp: None, result: Err(why) },
            FilesWhat::Look { .. } => FilesAnswer::Looked(Looked::Io(why)),
            FilesWhat::SaveState { .. } => FilesAnswer::StateSaved(Err(why)),
            FilesWhat::Export { path, .. } => FilesAnswer::Exported { path, result: Err(why) },
            FilesWhat::Import { path } => FilesAnswer::Imported { path, result: Err(why) },
            FilesWhat::MakeFolder { path } => FilesAnswer::FolderMade { path, result: Err(why) },
            FilesWhat::TrayPromotion => FilesAnswer::TrayPromotion(None),
            FilesWhat::Autostart { .. } => FilesAnswer::Autostart(Err(why)),
            FilesWhat::AppendFrameLog { .. } => FilesAnswer::FrameLogged(Err(why)),
        }
    }
}

/// What start-up read once about the system's own Print Screen shortcut:
/// the Windows Settings page its switch is on (a URI the shell opens), the
/// path to that page in words, and the switch's name as this Windows shows
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemShortcutFacts {
    pub page_uri: &'static str,
    pub page_path: &'static str,
    pub switch_name: String,
}

impl Default for SystemShortcutFacts {
    /// Current Windows 11's page, and the switch's English name.
    fn default() -> Self {
        SystemShortcutFacts {
            page_uri: "ms-settings:devices-keyboard",
            page_path: "Bluetooth & devices > Keyboard",
            switch_name: "Use the Print screen key to open screen capture".to_owned(),
        }
    }
}

/// The two folder settings, as typed in Settings (empty: the system's own
/// folder), which a `Probe` job resolves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderSettings {
    pub screenshots: String,
    pub recordings: String,
}

impl FolderSettings {
    pub fn of(s: &AppSettings) -> FolderSettings {
        FolderSettings {
            screenshots: s.save_directory.clone(),
            recordings: s.recordings_directory.clone(),
        }
    }
}

/// A folder a worker decides at write time: the one Settings names
/// (`setting`, empty for none) when it is a folder then, else `fallback`. A
/// share, mapped drive or USB disk that came up after start is used by the
/// next write, not only after the next `Probe`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteFolder {
    pub setting: String,
    pub fallback: PathBuf,
}

/// Where screenshots and recordings go, as last resolved. The loop keeps
/// this value instead of asking the disk. With them, the system's own
/// Pictures, Videos and Documents folders, where pickers open, and the other
/// screenshot tool running that wants Print Screen too, if any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    pub screenshots: PathBuf,
    pub recordings: PathBuf,
    pub pictures: Option<PathBuf>,
    pub videos: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    pub rival: Option<&'static snapflare_core::rivals::Rival>,
}

/// A `Probe` job: resolve `asked` against the disk.
pub struct FoldersJob {
    pub asked: FolderSettings,
    pub answer: WakingSender<FoldersAnswer>,
}

/// What `asked` resolved to, or why nothing was resolved.
#[derive(Debug)]
pub struct FoldersAnswer {
    pub asked: FolderSettings,
    pub found: Result<Folders, String>,
}

/// The log writer's request: it writes whatever the ring holds.
#[derive(Debug, Default)]
pub struct LogReq;

/// What a `Launch` job starts: a child or a shell open, which returns as
/// soon as it is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// A desktop notification, sent under the toast identity `app_id`
    /// (Windows). `urgent` keeps it up longer where the desktop lets us.
    /// `saved` is the file a "saved" notice is about: on Windows a click
    /// shows it in its folder, and its buttons open it or show it.
    Toast { title: String, body: String, urgent: bool, app_id: &'static str, saved: Option<std::path::PathBuf> },
    /// A link, file, folder or settings page, opened the way a double-click
    /// would.
    Open { target: String },
    /// A desktop's own settings program, started with `args`.
    Program { cmd: &'static str, args: &'static [&'static str] },
}

/// What the loop does when a launch fails. The job has already logged it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnFail {
    /// Nothing more.
    Log,
    /// A link read off a picture that would not open: this text goes on the
    /// clipboard instead, and the person is told.
    CopyLink(String),
    /// The system's shortcuts page, asked for from the welcome window.
    SystemPage,
    /// The same page, asked for from Settings, which shows the reason.
    SystemPageInSettings,
}

/// A `Launch` job. It answers only when the launch fails.
pub struct LaunchJob {
    pub what: Launch,
    pub on_fail: OnFail,
    pub failed: WakingSender<LaunchFailed>,
}

/// A launch that failed, and why.
#[derive(Debug)]
pub struct LaunchFailed {
    pub on_fail: OnFail,
    pub why: String,
}

/// A file type a picker offers: its name and its extensions (no dots).
pub type FileFilter = (String, Vec<String>);

/// What a `Dialog` job asks the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogAsk {
    /// One file to open, starting in `start`.
    Open { title: String, start: PathBuf, filters: Vec<FileFilter> },
    /// Where to save, starting in `start` with `file_name` filled in.
    Save { title: String, start: PathBuf, file_name: String, filters: Vec<FileFilter> },
    /// A folder.
    Folder { title: String, start: PathBuf },
    /// A message with an OK button; `error` shows it as a problem.
    Message { title: String, body: String, error: bool },
}

/// A `Dialog` job: on Windows the `--file-dialog` child runs the dialog.
/// `stop` kills it (the asking window closed); the loop keeps a clone.
pub struct DialogJob {
    pub ask: DialogAsk,
    pub stop: crate::child_api::KillSlot,
    pub events: WakingSender<DialogEvent>,
}

/// What a `Dialog` job says: the child it started, then its one answer.
#[derive(Debug, PartialEq, Eq)]
pub enum DialogEvent {
    Spawned { pid: u32 },
    Done(DialogAnswer),
}

/// How a dialog ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogAnswer {
    /// What the person picked.
    Picked(Vec<PathBuf>),
    /// Closed without a pick, or stopped by the asking window's close.
    Cancelled,
    /// A message's button.
    Button(String),
    /// The dialog could not show, or closed with no answer; the words are
    /// for the person.
    Failed(String),
}

/// A `Grab` job: every screen read at once.
pub struct GrabJob {
    /// Waited out first, for a tray menu to finish leaving the screen.
    pub settle: Duration,
    /// The pointer drawn in where it is, as Settings asks.
    pub cursor: bool,
    /// The windows on screen listed too, right after the screen is read.
    pub windows: bool,
    /// The picture dimmed too, for the capture window's backdrop.
    pub dim: bool,
    pub answer: WakingSender<GrabAnswer>,
}

/// What a grab read: the screens, and the windows on them when asked.
#[derive(Debug)]
pub struct Grabbed {
    pub shot: Captured,
    pub windows: Vec<OnScreenWindow>,
    /// `shot`'s bitmap dimmed, a `0RGB` word a pixel, when asked and where
    /// the read makes it.
    pub dimmed: Option<Vec<u32>>,
}

/// A `Grab` job's answer, one per job: the screens, or why they could not
/// be read.
#[derive(Debug)]
pub struct GrabAnswer(pub Result<Grabbed, String>);

/// Where a finished picture is written.
#[derive(Clone, Debug)]
pub enum SaveTo {
    /// The screenshots folder `folder`, decided as it writes (the fallback
    /// made if it is missing), under a fresh name from `pattern`, never over
    /// a file already there. `first_folder`: Settings names no folder yet,
    /// so the answer gives the one used back to be kept.
    Folder { folder: WriteFolder, pattern: String, facts: NameFacts, first_folder: bool },
    /// Save As: where the person pointed, JPEG for `.jpg` and `.jpeg`, PNG
    /// otherwise (`.png` added to a name with no picture extension).
    Path(PathBuf),
}

/// A `Save` job: `img`, framed as `frame`, written to `to`. `tag` comes
/// back in the answer, so the loop knows which save it was.
pub struct SaveJob {
    pub tag: u64,
    pub img: RgbaImage,
    pub frame: OutputFrame,
    pub to: SaveTo,
    pub answer: WakingSender<SaveAnswer>,
}

/// A picture written: the path it went to, the folder to keep in Settings
/// when it was the first, and for a `SaveTo::Folder` save the folder it
/// used (the setting's, or the fallback when that was not there).
#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub new_folder: Option<PathBuf>,
    pub folder: Option<PathBuf>,
}

/// A `Save` job's answer, one per job; the failure's words are for the
/// person.
#[derive(Debug)]
pub struct SaveAnswer {
    pub tag: u64,
    pub result: Result<Saved, String>,
}

/// What a `Copy` job puts on the clipboard, or hands back.
#[derive(Debug)]
pub enum CopyWhat {
    /// A finished picture, framed as `frame` for the clipboard.
    Picture { img: RgbaImage, frame: OutputFrame },
    Text(String),
    /// The memory of a picture of ours another app has replaced, handed
    /// back to Windows.
    Release,
}

/// A `Copy` job. Every clipboard write and release runs on this one kind,
/// one at a time in the order asked, so a release never falls between a
/// copy's steps; `tag` comes back in the answer.
pub struct CopyJob {
    pub tag: u64,
    pub what: CopyWhat,
    pub answer: WakingSender<CopyAnswer>,
}

/// What a `Copy` job did.
#[derive(Debug, PartialEq, Eq)]
pub enum Copied {
    /// The picture is on the clipboard at this size, frame included.
    Picture((u32, u32)),
    Text,
    Released,
}

/// What a `Read` job reads in its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadWhat {
    /// TEXT or QR mode's reading, copied by the loop.
    Kind(ReadKind),
    /// Every word and where it is, for the editor's Highlight.
    Words,
    /// The editor closed: the text reading child kept for its words ends.
    End,
}

/// A `Read` job. The newest one waiting replaces an older one, whose
/// `answer` is then dropped unsent: its receiver sees the channel close.
pub struct ReadJob {
    pub what: ReadWhat,
    pub img: RgbaImage,
    pub answer: WakingSender<ReadGot>,
}

/// What a `Read` job found.
#[derive(Debug)]
pub enum ReadGot {
    Read(ReadAnswer),
    /// The words, or why they could not be read.
    Words(Result<Vec<WordBox>, String>),
    /// The reading child is gone.
    Ended,
}

impl ReadWhat {
    /// The answer for this read when it could not run, for `why`.
    pub fn failed(self, why: String) -> ReadGot {
        match self {
            ReadWhat::Kind(_) => ReadGot::Read(ReadAnswer::Failed(why)),
            ReadWhat::Words => ReadGot::Words(Err(why)),
            ReadWhat::End => ReadGot::Ended,
        }
    }
}

/// A `Thumb` job: the scrolling editor's page drawn small, at `size`, for
/// its page map. The newest one waiting replaces an older one, whose
/// `answer` is then dropped unsent.
pub struct ThumbJob {
    pub img: RgbaImage,
    pub size: (u32, u32),
    pub answer: WakingSender<Result<RgbaImage, String>>,
}

/// Why a scrolling capture ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollEnd {
    /// Enter, a click, or the capture key: keep it.
    Done,
    /// Esc: throw it away.
    Cancelled,
    /// The picture reached the most one picture holds.
    Cap,
    Failed(String),
}

impl ScrollEnd {
    /// What the notice says, if this end needs one.
    pub fn notice(&self, height: u32) -> Option<String> {
        match self {
            ScrollEnd::Done | ScrollEnd::Cancelled => None,
            ScrollEnd::Cap => Some(format!("Stopped at {height} px, the most one picture holds.")),
            ScrollEnd::Failed(e) => Some(format!("Scrolling capture stopped: {e}")),
        }
    }
}

/// What a `Scroll` job says as it follows the page.
#[derive(Debug)]
pub enum ScrollEvent {
    /// How tall the stitched picture is so far.
    Progress(u32),
    /// The page moved too far to line up (`true`), or lined up again.
    Lost(bool),
    /// The end: the picture, and why.
    Done { img: RgbaImage, end: ScrollEnd },
}

/// A `Scroll` job: follow the page under `area` (desktop pixels) until
/// Enter, a click or Esc, or until `stop` is set (the capture key again),
/// which keeps what is stitched.
pub struct ScrollJob {
    pub area: (i32, i32, i32, i32),
    pub stop: CancelFlag,
    pub events: WakingSender<ScrollEvent>,
}

/// A question for the scroll-part probe: a window's handle and a
/// virtual-screen point in it.
pub type ScrollAsk = (isize, (i32, i32));

/// The job's end of a session's questions. Its reads (`Receiver::iter` and
/// `recv`) wait, so clippy bans them everywhere but workers.
#[expect(clippy::disallowed_types,
         reason = "NOT-BLOCKING: it holds an mpsc::Receiver whose blocking reads are banned where they are written")]
pub struct ScrollAsks(pub std::sync::mpsc::Receiver<ScrollAsk>);

/// A session's question channel: the loop keeps the sender (whose send never
/// waits) and hands the other end to its `ScrollProbe` job.
#[expect(clippy::disallowed_methods, reason = "NOT-BLOCKING: it only makes an mpsc channel")]
pub fn scroll_asks() -> (std::sync::mpsc::Sender<ScrollAsk>, ScrollAsks) {
    let (tx, rx) = std::sync::mpsc::channel();
    (tx, ScrollAsks(rx))
}

/// A `ScrollProbe` job, one per capture session: for each question on
/// `asks`, which part of the window scrolls under the point. It answers
/// with the question and the part, if any, `(x, y, w, h)`, and ends once
/// `asks`' sender is gone.
pub struct ScrollProbeJob {
    pub asks: ScrollAsks,
    pub answer: WakingSender<(ScrollAsk, Option<(i32, i32, i32, i32)>)>,
}

/// A `VideoOpen` job: "Annotate last recording"'s clip found, its first
/// frame taken and its length read.
pub struct VideoOpenJob {
    /// The newest recording this run made, used while it is still there.
    pub last: Option<PathBuf>,
    /// The recordings folder, whose newest clip is used otherwise.
    pub folder: PathBuf,
    pub answer: WakingSender<VideoOpenAnswer>,
}

/// The clip to annotate: its first frame at its own size, and its length
/// (`None` when FFmpeg printed none, so the timeline stays hidden).
#[derive(Debug)]
pub struct VideoOpened {
    pub video: PathBuf,
    pub frame: RgbaImage,
    pub duration: Option<f32>,
}

/// A `VideoOpen` job's answer, one per job.
#[derive(Debug)]
pub enum VideoOpenAnswer {
    Opened(VideoOpened),
    /// No recording this run and none in the folder.
    NoRecording,
    /// The clip was there but gave no frame; the words are for the person.
    Failed(String),
}

/// A `Seek` job: the editor video's frame at `at` seconds. The newest one
/// waiting replaces an older one, whose `answer` is then dropped unsent.
pub struct SeekJob {
    pub video: PathBuf,
    pub at: f32,
    pub answer: WakingSender<Seeked>,
}

/// The frame a `Seek` read, for the time it was asked at.
#[derive(Debug)]
pub struct Seeked {
    pub at: f32,
    pub frame: Result<RgbaImage, String>,
}

/// The kinds of picture Convert image writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureKind {
    Png,
    Jpg,
    Webp,
    Bmp,
}

/// A `ConvertImage` job: `src` read, shrunk by `divisor` on both sides if
/// one is given, and written to `dst` as `kind` (`quality` 0 to 100, JPG's).
pub struct ConvertImageJob {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub kind: PictureKind,
    pub quality: u8,
    pub divisor: Option<u32>,
    pub answer: WakingSender<Converted>,
}

/// A converter's answer, one per job: where the copy went, or why there is
/// none, in words for the person.
#[derive(Debug)]
pub struct Converted(pub Result<PathBuf, String>);

/// Frame rate and size cap for a GIF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GifOpts {
    pub fps: u32,
    /// An FFmpeg `scale=` expression, or `None` for the source size.
    pub scale: Option<&'static str>,
}

/// What GIF recordings use: 15 fps, at most 1280 wide.
pub const GIF_RECORDING: GifOpts = GifOpts { fps: 15, scale: Some("scale='min(1280,iw)':-2:flags=lanczos") };

/// How Convert video makes its copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoPlan {
    /// One FFmpeg run with these arguments.
    Ffmpeg(Vec<String>),
    /// A GIF, in two FFmpeg runs (a palette, then the GIF).
    Gif(GifOpts),
}

/// A `Convert` job: `src` made into `dst` by `plan`. `stop` ends it early,
/// FFmpeg killed and the half-made copy removed.
pub struct ConvertJob {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub plan: VideoPlan,
    pub stop: CancelFlag,
    pub answer: WakingSender<Converted>,
}

/// A `Gif` job: `what` made into a GIF named from `pattern` and `facts` in
/// the recordings folder `folder`, or, failing that, kept there as an MP4.
/// `stop` (the tray's Cancel) ends it early and keeps the MP4.
pub struct GifJob {
    pub what: GifReq,
    pub folder: PathBuf,
    pub pattern: String,
    pub facts: NameFacts,
    pub stop: CancelFlag,
    pub answer: WakingSender<GifEvent>,
}

/// What the editor hands over to burn into a clip: the ink in draw order,
/// each with its time window, and the frame on screen at the finish (the
/// background for runs that start at its moment, and the fallback when a
/// run's own seek fails).
pub struct BurnInk {
    pub annotations: Vec<snapflare_core::annotation::Annotation>,
    pub frame: RgbaImage,
    /// When `frame` was taken from, in clip seconds.
    pub frame_t: f32,
    /// The clip's length, to keep seeks inside it. `None` when FFmpeg's
    /// banner didn't give one.
    pub duration: Option<f32>,
}

/// One overlay for the burn: the ink alone on transparency, and the clip
/// seconds it shows from and until (`None`: to the clip's end).
pub type OverlayGroup = (RgbaImage, f32, Option<f32>);

/// Paints `ink` into its overlays, reading each run's background frame at a
/// clip time through `seek` (the app's painter, handed to the Burn's entry by
/// the binary).
pub type Compose = fn(ink: &BurnInk, seek: &mut dyn FnMut(f32) -> Result<RgbaImage, String>) -> Vec<OverlayGroup>;

/// A `Remux` job at each start: the recordings a dead run left unfinished
/// finished (or kept as MKV, or left alone), the place records' deletes
/// repeated, and the held copies released where their drive is there and
/// counted where it is not. `exit` (Quit now) stops it between steps, every
/// file kept for the next start.
pub struct RemuxJob {
    pub what: RemuxWhat,
    pub exit: crate::child_api::ExitFlag,
    /// The person's Cancel GIF: a GIF's runs end and it is kept as an MP4.
    pub cancel: CancelFlag,
    pub answer: WakingSender<RemuxAnswer>,
}

/// What a `Remux` job is for: the start's recovery, the finish queue's
/// close of one recording its session handed on (`FinishJob::Queue`), or
/// the person's pick on a recording parked on them (`RemuxReq::Act`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemuxWhat {
    AtStart,
    Finish { entry: snapflare_core::record::contract::RecId },
    Act { entry: snapflare_core::record::contract::RecId, action: snapflare_core::record::contract::ParkAction },
}

/// What the start's recovery tells the person: one notice each, a title
/// and its words; and a finish's own answer (a pick's too, when the close
/// ran on from it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemuxAnswer {
    pub notices: Vec<(String, String)>,
    pub finished: Option<FinishAnswer>,
    /// The held copies the start told of, for the person's picks on them
    /// (Put it back, Delete copy, Keep).
    pub held: Vec<snapflare_core::run::HeldNotice>,
    /// The recordings that wait on the person's pick: every one at a start,
    /// and a finish's or a pick's own when it parks on the person.
    pub parked: Vec<ParkedRec>,
    /// The entries the person's pick closed (`RemuxEvent::Closed`).
    pub closed: Vec<(snapflare_core::record::contract::RecId, snapflare_core::record::contract::CloseWhy)>,
}

/// A recording parked on the person (`RemuxEvent::Waiting`): its file's
/// name and drive for the attention row, why it waits (which picks it
/// offers), and its notice's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParkedRec {
    pub entry: snapflare_core::record::contract::RecId,
    pub name: String,
    pub drive: String,
    pub why: snapflare_core::record::contract::WaitWhy,
    pub words: String,
}

/// One `HeldRelease` request: the release pass for a volume, a start's
/// count of the copies whose drive stays away, or the person's pick on a
/// held copy. The job works in the run's state folder, which the workers
/// hold.
pub struct HeldJob {
    pub exit: crate::child_api::ExitFlag,
    pub what: HeldWhat,
    pub answer: WakingSender<HeldAnswer>,
}

/// What the job is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeldWhat {
    /// The release pass for one volume that is there.
    Release { volume: snapflare_core::run::VolumeId },
    /// A start's count of the held copies whose drive is not there.
    Unseen,
    /// The person's pick on a held copy's notice.
    Act(HeldAct),
    /// Delete held copies: every copy not yet told, on one drive or on all.
    DeleteUntold { drive: Option<String> },
    /// The copies held now, for Settings' and the tray's held rows.
    List,
    /// Drives appeared (a unit mask, bit 0 for A:): the release pass for
    /// every volume a held copy on those drive letters names.
    Arrived { drives: u32 },
}

/// The bit of a drive as `HeldCopy::drive` names it (`E:`, or `E:\`) in a
/// Windows unit mask, bit 0 for A:; 0 for a share or anything else.
pub fn drive_bit(drive: &str) -> u32 {
    match drive.trim_end_matches('\\').as_bytes() {
        [.., letter, b':'] if letter.is_ascii_alphabetic() => 1 << (letter.to_ascii_uppercase() - b'A'),
        _ => 0,
    }
}

/// One held copy whose file is there, by its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldCopy {
    pub nonce: u64,
    /// The drive its final is on, as the words name it.
    pub drive: String,
    pub bytes: u64,
    /// Told to the person already (its own row offers its picks).
    pub told: bool,
}

/// A held notice's pick, keyed by the held record's nonce. `PutBack` and
/// `DeleteCopy` count only while the record is `Told`, `Keep` only while
/// its `HELD_UNSEEN` row shows; any other pick is dropped and logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldAct {
    pub nonce: u64,
    pub action: snapflare_core::record::contract::ParkAction,
}

/// Put it back's result: where the copy was placed, and the file left as it
/// was at the final's name, if one was there (`PUT_BACK_NEXT_NAME`'s words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PutBack {
    pub path: PathBuf,
    pub left: Option<PathBuf>,
}

/// The job's one answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeldAnswer {
    Notices(Vec<snapflare_core::run::HeldNotice>),
    /// Put it back placed the copy, or the placement's answer (a park).
    PutBack { nonce: u64, placed: Result<PutBack, snapflare_core::run::PlaceAnswer> },
    Deleted { nonces: Vec<u64> },
    Kept { nonce: u64 },
    /// A pick for no record, or for one in another state (a doubled pick).
    Refused { nonce: u64 },
    Failed { why: String },
    /// The copies held now; `fast_startup` while Windows' Fast Startup is
    /// on, so a shut down is no restart (the `_FAST_STARTUP` words).
    Listed { copies: Vec<HeldCopy>, fast_startup: bool },
}

/// How a queued recording's close ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinishAnswer {
    /// The first piece placed and how it ended (`Gif` for a GIF made), and
    /// the saved notice's extra lines (kept as MKV, saved in two pieces).
    Saved { path: PathBuf, kind: snapflare_core::record::journal::EndKind, more: Option<String> },
    /// Under one frame: nothing kept.
    TooShort,
    /// Not finished in this run, in words; the next start finishes it.
    Kept { words: String },
}

/// A `Burn` job: the ink drawn into a copy of `video` named
/// `<stem>_annotated` beside it (a GIF stays a GIF), named by `facts` when
/// taken. `stop` ends it early, FFmpeg killed and the half-made copy removed.
pub struct BurnJob {
    pub video: PathBuf,
    pub ink: BurnInk,
    pub facts: NameFacts,
    pub stop: CancelFlag,
    pub answer: WakingSender<Converted>,
}

/// One file attached to a release, under GitHub's own field names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

/// A release as GitHub describes it, trimmed to what Snapflare uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GithubRelease {
    pub tag_name: String,
    /// The notes, in markdown.
    pub body: String,
    /// When it went out, ISO-8601.
    pub published: String,
    pub assets: Vec<RawAsset>,
    /// Where the release's `SHA256SUMS` asset is, if it has one.
    pub sums_url: Option<String>,
    /// That file's text (`sha256sum` output), or empty when there is none.
    pub sha256sums: String,
    /// Where the release's `floor.json` asset is, if it has one.
    pub floor_url: Option<String>,
    /// The oldest Windows build it names; `None` when the release has no
    /// `floor.json`, or it is not read (a release no newer than this build).
    pub windows_floor: Option<u32>,
    /// A newer release's `floor.json` could not be read: the release is not
    /// offered at this check, and nothing is shown for it.
    pub floor_unread: bool,
}

/// An `UpdateCheck` job: GitHub asked for the newest release and its
/// checksums. `stop` ends it early (Quit).
pub struct UpdateCheckJob {
    pub stop: CancelFlag,
    pub answer: WakingSender<UpdateChecked>,
}

/// The newest release, or the reason to show after "Couldn't reach
/// GitHub: ".
#[derive(Debug)]
pub struct UpdateChecked(pub Result<GithubRelease, String>);

/// What an update run leaves ready for the loop: everything slow is done,
/// and what is left takes a moment and must happen while nothing else runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handoff {
    /// The checked installer, for msiexec.
    Msi { msi: PathBuf },
    /// The new build copied beside `target` as `beside` (`<target>.new`, on
    /// the same volume), ready to be renamed in.
    Swap { beside: PathBuf, target: PathBuf, appimage: bool },
    /// The new build is already at `program` (a stranded swap put in later,
    /// or one whose start failed): only starting it is left.
    InPlace { program: PathBuf },
}

impl Handoff {
    /// How it installs, as `state.json` records it.
    pub fn kind(&self) -> &'static str {
        match self {
            Handoff::Msi { .. } => "msi",
            Handoff::Swap { appimage: true, .. } => "appimage",
            Handoff::Swap { .. } => "swap",
            Handoff::InPlace { .. } => "in-place",
        }
    }

    /// The program to start again after a spawn that failed.
    pub fn program(&self) -> Option<PathBuf> {
        match self {
            Handoff::Msi { .. } => std::env::current_exe().ok(),
            Handoff::Swap { target, .. } => Some(target.clone()),
            Handoff::InPlace { program } => Some(program.clone()),
        }
    }

    /// The same build, now in place: what is left once it is put in.
    pub fn in_place(&self) -> Option<Handoff> { self.program().map(|program| Handoff::InPlace { program }) }
}

/// How the hand-off went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finish {
    /// The new build (or the installer) is running: exit now.
    Started,
    /// The new build is in place but wouldn't start: keep running and offer
    /// a restart.
    Installed(String),
    /// It didn't go ahead; the reason, and whether the running build is
    /// still where it was (if not, the prepared copy is all there is and
    /// must be kept).
    Failed { why: String, intact: bool },
}

/// An `UpdateDownload` job: `url` downloaded, checked against `sha256`,
/// unpacked and copied beside the build it replaces (`appimage`: the
/// `$APPIMAGE` file this run started from, for an AppImage asset). It never
/// touches the running build. `total` is the asset's size, when known.
pub struct UpdateDownloadJob {
    pub url: String,
    pub sha256: Option<String>,
    pub total: Option<u64>,
    pub appimage: Option<PathBuf>,
    /// The bytes downloaded so far, which the Updates page reads.
    pub got: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub stop: CancelFlag,
    pub events: WakingSender<DownloadEvent>,
}

/// What an `UpdateDownload` job says.
#[derive(Debug)]
pub enum DownloadEvent {
    /// More of the file is in, as [`ProgressGate`] lets through.
    Progress(u64),
    /// The build is ready for the hand-off, or why not.
    Done(Result<Handoff, String>),
}

/// Lets a progress value through at most every 100 ms and only once it
/// moved at least 1 % of the total (any move when the total is unknown),
/// so a running job never floods the loop.
#[derive(Debug, Default)]
pub struct ProgressGate {
    last_at: Option<std::time::Instant>,
    last: u64,
}

impl ProgressGate {
    /// The least time between two values let through.
    pub const EVERY: Duration = Duration::from_millis(100);

    /// Whether `got` (of `total`) at `now` goes to the loop.
    pub fn due(&mut self, now: std::time::Instant, got: u64, total: Option<u64>) -> bool {
        let rested = self.last_at.is_none_or(|t| now.saturating_duration_since(t) >= Self::EVERY);
        let moved = match total {
            Some(t) if t > 0 => got.saturating_sub(self.last).saturating_mul(100) >= t,
            _ => got != self.last,
        };
        if rested && moved {
            self.last_at = Some(now);
            self.last = got;
        }
        rested && moved
    }
}

/// What an `UpdateSwap` job does with a prepared build.
#[derive(Debug, Clone)]
pub enum SwapWhat {
    /// Put it in place without starting it (a stranded build's retry).
    PutIn(Handoff),
    /// Take a build that is not going to be used away.
    Discard(Handoff),
    /// The hand-off: `state` (which records the attempt) written to
    /// `state_path` first, then the build put in and started.
    Finish { handoff: Handoff, state_path: PathBuf, state: AppState },
}

/// An `UpdateSwap` job.
pub struct UpdateSwapJob {
    pub what: SwapWhat,
    pub answer: WakingSender<Swapped>,
}

/// What an `UpdateSwap` job did, with the build it was for.
#[derive(Debug)]
pub enum Swapped {
    PutIn { handoff: Handoff, result: Result<(), String> },
    Discarded,
    Finished { handoff: Handoff, finish: Finish },
}

impl SwapWhat {
    /// The answer for this step when it could not run, for `why`.
    pub fn failed(self, why: String) -> Swapped {
        match self {
            SwapWhat::PutIn(handoff) => Swapped::PutIn { handoff, result: Err(why) },
            SwapWhat::Discard(_) => Swapped::Discarded,
            SwapWhat::Finish { handoff, .. } => Swapped::Finished { handoff, finish: Finish::Failed { why, intact: true } },
        }
    }
}

/// A `RecSession` job: one recording, its worker owning the recorder from
/// start to finished file. It records `area` (with none, on Windows the
/// monitor holding `at` or every monitor, as the profile's area says;
/// elsewhere every screen) with `sound`, after `settle` (a picker's dimmed frame leaving the
/// screen), into `folder` (decided as it writes) under a fresh name from
/// `pattern` and `facts`, made as `profile` says; a `gif` recording goes to
/// the GIF work folder as a silent MP4 instead, and is kept in `folder` as
/// an MP4 when it ends at Quit.
pub struct SessionJob {
    pub session: SessionId,
    pub profile: snapflare_core::record::args::Profile,
    /// The encoders the recording tries, best first (`profile.encoder` is
    /// the first), each with what the probe proved of it; the processor's
    /// is always the last.
    pub ladder: Vec<snapflare_core::record::probe::Rung>,
    /// The loop's probe channel: each probe cache write the session makes
    /// (what it saw of the monitors, an encoder's failure or start) sends
    /// the cache's `Summary` on it.
    pub probe: Option<WakingSender<snapflare_core::record::contract::ProbeResult>>,
    pub folder: WriteFolder,
    pub pattern: String,
    pub facts: NameFacts,
    pub sound: Sound,
    pub route: StartRoute,
    pub area: Option<CaptureRect>,
    /// The point whose monitor a one-monitor recording reads: the pointer
    /// at the hotkey, the tray rule's window at a tray start.
    pub at: Option<(i32, i32)>,
    pub gif: bool,
    pub settle: Duration,
    /// The countdown's length: the clip starts at its go. `None` counts
    /// nothing.
    pub countdown: Option<Duration>,
    /// The chosen microphone's id (Settings' Microphone); `None` records
    /// the default capture device as it is at the start.
    pub mic: Option<String>,
    pub updates: WakingSender<RecUpdate>,
}

/// A `RecMics` job: the microphones Windows lists, read by a pump child in
/// its list mode; one `MicList` answers.
pub struct MicsJob {
    pub answer: WakingSender<snapflare_core::record::contract::MicList>,
}

/// A `RecProbe` job: the probe cache's `Summary` first, then, when the
/// cache's answers are not for this FFmpeg, hardware and choice (or a run
/// could not tell, or the size class is larger), each candidate encoder
/// proven on lavfi pictures, its `Answer`s and the new `Summary`, and
/// last `Done`.
pub struct ProbeJob {
    pub req: snapflare_core::record::contract::ProbeReq,
    /// The Encoder row's Try again: the cache's rests end and its answers
    /// are set aside (`CacheFile::try_again`) before the job decides.
    pub try_again: bool,
    pub answer: WakingSender<snapflare_core::record::contract::ProbeResult>,
}

/// How many recent captures are kept.
pub const RECENT_KEEP: usize = 10;
/// The box a recent capture's thumbnail is drawn in, logical pixels: the
/// picture fits inside it, its shape kept.
pub const RECENT_THUMB_BOX: (u32, u32) = (96, 60);
/// The box a thumbnail is made in: twice the drawn one, so the tray menu
/// shows it sharp (averaged down, never stretched) up to 200 %.
pub const RECENT_THUMB: (u32, u32) = (2 * RECENT_THUMB_BOX.0, 2 * RECENT_THUMB_BOX.1);

/// One kept recent capture.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentEntry {
    /// `<unix ms>-<pid>-<n>`: names its files and orders the list.
    pub id: String,
    /// When it was taken, in Unix milliseconds.
    pub ms: u64,
    /// The full picture's size.
    pub size: (u32, u32),
    pub thumb: RgbaImage,
}

impl RecentEntry {
    /// "11:42  1280 x 720": when (local time) and how big.
    pub fn caption(&self) -> String {
        let when = chrono::DateTime::from_timestamp_millis(self.ms as i64)
            .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default();
        format!("{when}  {} x {}", self.size.0, self.size.1)
    }
}

/// What the loop asks of the `recent` thread, done in the order asked.
#[derive(Debug)]
pub enum RecentCmd {
    /// Keep `img`, the picture of capture `session`, replacing what that
    /// session kept before.
    Write { session: u64, img: RgbaImage },
    /// Delete everything kept.
    Clear,
    /// Read a kept picture back, to copy it (`edit: false`) or edit it.
    Load { id: String, edit: bool },
    /// Keeping on or off; off deletes what is kept.
    Enable(bool),
}

/// What the `recent` thread says back.
#[derive(Debug)]
pub enum RecentReply {
    /// The list now, newest first.
    Changed(Vec<RecentEntry>),
    /// A kept picture, read for copying (`edit: false`) or editing.
    Loaded { img: RgbaImage, edit: bool },
    /// The asked-for item is not kept any more.
    Gone,
}

/// A `Copy` job's answer, one per job that ran. A copy that a later one
/// replaced while it waited never runs and never answers: an answer's tag
/// tells the loop every earlier one is done.
#[derive(Debug)]
pub struct CopyAnswer {
    pub tag: u64,
    pub result: Result<Copied, String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn progress_goes_through_at_most_every_100_ms_and_per_1_percent() {
        let mut gate = ProgressGate::default();
        let t0 = Instant::now();
        let total = Some(10_000);
        assert!(gate.due(t0, 500, total), "the first value goes");
        assert!(!gate.due(t0 + Duration::from_millis(50), 2_000, total), "too soon, however far it moved");
        assert!(!gate.due(t0 + Duration::from_millis(150), 550, total), "rested, but less than 1 %");
        assert!(gate.due(t0 + Duration::from_millis(160), 600, total), "rested and 1 % on");
        // A fast download over 10 s: never more than one value per 100 ms.
        let mut gate = ProgressGate::default();
        let sent = (0..10_000u64).filter(|ms| gate.due(t0 + Duration::from_millis(*ms), ms * 1_000, Some(10_000_000))).count();
        assert!(sent <= 100, "{sent} values in 10 s");
        // Unknown size: any move, still spaced.
        let mut gate = ProgressGate::default();
        assert!(gate.due(t0, 1, None));
        assert!(!gate.due(t0 + Duration::from_millis(200), 1, None), "no move, nothing to say");
        assert!(gate.due(t0 + Duration::from_millis(200), 2, None));
    }
}
