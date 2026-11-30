//! A Windows recording through its work files: the final name reserved (a
//! tokened placeholder renamed onto it with no replace) where the folder's
//! volume is proven durable, else nothing on the destination; each part
//! (a pause ends one, its resume starts the next) recorded into a Matroska
//! work file of its own beside it or in `rec-work`, journaled from before
//! its FFmpeg starts; and at the end the entry handed to the finish queue,
//! whose close joins the parts, finishes them to MP4 or MKV and places
//! them. A crash at any point leaves the work files, which play as they are.
//!
//! What the session does at each input is core's `SessionState`; this file
//! carries out its actions over the recording's children and the journal.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use snapflare_core::file_name;
use snapflare_core::log;
use snapflare_core::record::args::{Profile, RecordArgs, Run, SoundIn, Sources, Track};
use snapflare_core::record::capture::{self, CapturePlan, GdiWhy, Target};
use snapflare_core::record::contract::{
    words_v, CaptureKind, EncoderKind, FailWhy, FallbackWhy, ProbeResult, RecId, SessionCmd, SessionEvent, Sound, Source,
    StartPhase,
};
use snapflare_core::record::probe::Rung;
use snapflare_platform::wake::WakingSender;
use snapflare_core::record::journal::{with_ext, Entry, EntryPlace, FileRef, FinishFormat, GifHand, JournalPhase};
use snapflare_core::record::session::{Keep, Plan, PumpFail, SessionAction, SessionInput, SessionState, WorkVolume};
use snapflare_core::run::{RunToken, StagedTarget, WorkPlace};
use snapflare_core::settings::RecordFormat;
use snapflare_platform::child_api::{ExitFlag, StateDir};
use snapflare_platform::jobs::SessionJob;

use crate::record::awake::Awake;
use crate::record::close::fs::{CloseFs, RealFs};
use crate::record::close::journal::{JournalStore, RealJournal};
use crate::record::probe::ProbeCache;
use crate::record::session_kids::{virtual_desktop, Kids};
use crate::state::StateSub;

/// What a session needs from the run to record through a work file, and
/// the run's probe cache it writes what it saw to.
pub(crate) struct SessionEnv<'a> {
    pub state: &'a StateDir,
    pub run: RunToken,
    pub probe: Option<&'a ProbeCache>,
}

/// The session's turn: commands are read this often, and every child's
/// news with them.
const TURN: Duration = Duration::from_millis(100);

/// Part `n`'s work file in the one grammar: beside the final name where the
/// folder is in place, else in the local `rec-work` folder.
fn part_file(place: &EntryPlace, base: &Path, ext: &str, run: RunToken, ids: &str, n: u32) -> PathBuf {
    match place {
        EntryPlace::InPlace => {
            let mut name = with_ext(base, ext).into_os_string();
            name.push(format!(".{run}.snapflare-rec{n}-part.mkv"));
            PathBuf::from(name)
        }
        EntryPlace::Staged { work, .. } => work.join(format!("{run}.{ids}-rec{n}.mkv")),
    }
}

/// The words when the session's last journal write failed: the work file
/// stays for the next start.
fn kept_words(work: &Path, why: &str) -> String {
    format!("{} ({why}). What it recorded is kept as {}, which plays as it is.", words_v::V_NOTES_UNWRITABLE,
            work.display())
}

/// A recording made ready to record: its entry journaled, its work file
/// made.
struct Ready {
    entry: Entry,
    journal: RealJournal,
    work: PathBuf,
    graph: PathBuf,
}

/// Why a recording could not be made ready.
enum NotReady {
    /// The recordings folder refused its names or its work file.
    Folder(String),
    /// The journal could not be written.
    Notes(String),
}

/// The final name a recording reserves, from the pattern: a stem whose
/// `.mp4`, `.mkv` and `.gif` are all free. Where the folder is `InPlace` the
/// final name is taken by a tokened placeholder renamed onto it with no
/// replace, its identity read after; a `Staged` folder gets nothing before
/// the final step.
fn reserve(fs: &mut dyn CloseFs, job: &SessionJob, folder: &Path, ext: &str, run: RunToken, in_place: bool)
    -> Result<(PathBuf, Option<FileRef>), String> {
    for i in 1..=file_name::CLAIM_TRIES {
        let stem = folder.join(file_name::candidate(&job.pattern, &job.facts, i));
        let final_path = with_ext(&stem, ext);
        let taken = |fs: &mut dyn CloseFs, p: &Path| fs.exists(p).map_err(|e| format!("{}: {e}", p.display()));
        if taken(fs, &final_path)? || taken(fs, &with_ext(&stem, ".mkv"))? || taken(fs, &with_ext(&stem, ".mp4"))?
            || taken(fs, &with_ext(&stem, ".gif"))? {
            continue;
        }
        if !in_place { return Ok((stem, None)); }
        let mut hold = final_path.as_os_str().to_owned();
        hold.push(format!(".{run}.snapflare-hold-part"));
        let hold = PathBuf::from(hold);
        match fs.create_new(&hold) {
            Ok(_) => {}
            Err(crate::record::close::fs::FsError::Taken) => continue,
            Err(e) => return Err(format!("{}: {e}", hold.display())),
        }
        match fs.move_no_replace(&hold, &final_path) {
            snapflare_core::run::MoveAnswer::Moved => {
                let id = fs.identity(&final_path).map_err(|e| format!("{}: {e}", final_path.display()))?;
                return Ok((stem, Some(FileRef::final_name(final_path, Some(id)))));
            }
            _ => {
                let _ = fs.delete(&hold);
            }
        }
    }
    Err(format!("no free file name in {}", folder.display()))
}

/// A fresh recording id from the system's random source.
fn new_id() -> RecId { RecId((u128::from(crate::state::random_u64()) << 64) | u128::from(crate::state::random_u64())) }

/// The journal entry and work file of a recording about to start.
fn ready(fs: &mut dyn CloseFs, env: &SessionEnv, job: &SessionJob, folder: &Path) -> Result<Ready, NotReady> {
    let at = |e: &dyn std::fmt::Display| NotReady::Folder(format!("{}: {e}", folder.display()));
    std::fs::create_dir_all(folder).map_err(|e| at(&e))?;
    let place = crate::state::work_place(env.state, folder).map_err(|e| at(&format!("{e:?}")))?;
    let id = new_id();
    let ids = format!("{:032x}", id.0);
    // A GIF is made from the same work file; if it fails, the piece
    // finishes to an MP4 instead.
    let format = if job.profile.format == RecordFormat::Mkv { FinishFormat::Mkv } else { FinishFormat::Mp4 };
    let gif = (job.profile.format == RecordFormat::Gif)
        .then_some(GifHand { fps: job.profile.gif_fps, width: job.profile.gif_width, ..GifHand::default() });
    let ext = if gif.is_some() { ".gif" } else { format.ext() };
    let in_place = matches!(place, WorkPlace::InPlace { .. });
    let (base, placeholder) = reserve(fs, job, folder, ext, env.run, in_place).map_err(NotReady::Folder)?;
    let rec_work = env.state.path().join(StateSub::RecWork.folder());
    std::fs::create_dir_all(&rec_work).map_err(|e| NotReady::Folder(format!("{}: {e}", rec_work.display())))?;
    let entry_place = match place {
        WorkPlace::InPlace { .. } => EntryPlace::InPlace,
        WorkPlace::Staged { dest, cap, same_volume, .. } => {
            let target = StagedTarget { final_path: with_ext(&base, ext), dest, cap, same_volume, item: 0 };
            EntryPlace::Staged { target: Box::new(target), work: rec_work.clone() }
        }
    };
    let work = part_file(&entry_place, &base, ext, env.run, &ids, 1);
    let made = fs.create_new(&work).map_err(|e| NotReady::Folder(format!("{}: {e}", work.display())))?;
    let mut part = FileRef::tokened(work.clone());
    part.id = Some(made);
    let entry = Entry {
        id: ids.clone(), run: env.run, format, fps: job.profile.capture_fps(), go_us: None, kbps: job.profile.kbps,
        base, place: entry_place, phase: JournalPhase::Recording, cur: 0, pieces: vec![vec![part]], placeholder,
        part: None, roles: Vec::new(), final_path: None, final_id: None, piece_stem: None, attempts: 0, scan: false,
        interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(), undeleted: Vec::new(),
        parked: None, keeping: None, staged: None, any_video: false, left: Vec::new(), answer: None, delivered: false,
        rev: 0, starts: 0, gif,
    };
    let mut journal = RealJournal::at(env.state.path().join(StateSub::Journal.folder()).join(format!("{}.json", env.run)))
        .map_err(|e| NotReady::Notes(e.to_string()))?;
    if let Err(e) = journal.put(&ids, Some(&entry)) {
        drop_unrecorded(fs, &entry, &work);
        return Err(NotReady::Notes(e.to_string()));
    }
    let graph = rec_work.join(format!("{}.{ids}-graph-1.txt", env.run));
    Ok(Ready { entry, journal, work, graph })
}

/// A start that recorded nothing gives its names back.
fn drop_unrecorded(fs: &mut dyn CloseFs, entry: &Entry, work: &Path) {
    let _ = fs.delete(work);
    if let Some(ph) = &entry.placeholder {
        if let Some(id) = ph.id { let _ = fs.delete_checked(&ph.path, &id); }
    }
}

/// A recording that could not be made ready, in words: Controlled folder
/// access named when it is what refused the folder.
fn not_ready(folder: &Path, why: NotReady) -> SessionEvent {
    match why {
        NotReady::Folder(e) => {
            let cfa = matches!(crate::state::create_denied(folder),
                               snapflare_core::run::MoveAnswer::Denied { why: snapflare_core::run::DeniedWhy::ControlledFolder });
            let words = if cfa { words_v::V_CFA_RECORD } else { words_v::V_FOLDER_UNWRITABLE };
            let words = words.replace("<folder>", &folder.display().to_string());
            SessionEvent::Failed { why: FailWhy::Output { folder: folder.to_path_buf() }, last_words: vec![words, e] }
        }
        NotReady::Notes(e) => SessionEvent::Failed {
            why: FailWhy::JournalWrite, last_words: vec![format!("{} ({e})", words_v::V_NOTES_UNWRITABLE)],
        },
    }
}

/// The sound sources a press asked for, each in its own pump.
fn sources(sound: Sound) -> Vec<Source> {
    match sound {
        Sound::None => Vec::new(),
        Sound::Mic => vec![Source::Mic],
        Sound::Pc => vec![Source::PcSound],
        Sound::Both => vec![Source::Mic, Source::PcSound],
    }
}

fn track_of(source: Source) -> Track { if source == Source::Mic { Track::Mic } else { Track::Sys } }

/// The volume the work file is on, as the disk rule reads it.
fn volume_of(folder: &Path, work: &Path) -> WorkVolume {
    let text = work.to_string_lossy();
    let text = text.trim_start_matches(r"\\?\");
    let drive = match text.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => format!("{}:", char::from(*letter).to_ascii_uppercase()),
        _ => work.parent().map_or_else(String::new, |p| p.display().to_string()),
    };
    let system = std::env::var("SystemDrive").is_ok_and(|s| s.eq_ignore_ascii_case(&drive));
    WorkVolume { folder: folder.to_path_buf(), drive, system }
}

/// The whole recording through its work file. Every event goes out through
/// `out` as it happens; the answer is the last word.
pub(crate) fn record(kids: &mut dyn Kids, job: &SessionJob, folder: &Path, env: &SessionEnv, cmds: &Receiver<SessionCmd>,
                     out: &dyn Fn(SessionEvent)) -> SessionEvent {
    // A start with no count is late against this moment.
    let asked_at = snapflare_platform::time::qpc_now();
    let exit = ExitFlag::default();
    let mut fs = RealFs::new(&exit);
    let Ready { entry, journal, work, graph } = match ready(&mut fs, env, job, folder) {
        Ok(ready) => ready,
        Err(why) => {
            let answer = not_ready(folder, why);
            log!("snapflare: the recording could not be made ready: {answer:?}");
            return answer;
        }
    };
    let id = RecId(u128::from_str_radix(&entry.id, 16).unwrap_or(0));
    out(SessionEvent::Phase { phase: StartPhase::Launching, entry: Some(id) });
    // A GIF has no sound.
    let sound = if job.gif { Vec::new() } else { sources(job.sound) };
    // The pumps open their devices while the monitors are read (each can
    // take about half a second the first time), awaited in `run`.
    let launched: Vec<(Source, Result<(), PumpFail>)> = sound.iter().map(|&s| (s, kids.launch_pump(s))).collect();
    let target = Target::of(job.profile.area, job.area, job.at);
    let (capture, read_outputs, monitor) = plan_capture(kids, target);
    // What it saw of the monitors goes through the probe cache before the
    // first spawn, so its Summary reaches the loop ahead of `Started`: the
    // start notice's HDR line, and the Capture area row's two-cards line.
    if let Some(cache) = env.probe {
        let identical = capture.why_gdi == Some(GdiWhy::IdenticalCards);
        cache.update(|f| f.saw_monitors(read_outputs.then_some(capture.hdr), identical), job.probe.as_ref());
    }
    let steps = job.ladder.iter().map(|r| r.kind).filter(|&k| k != job.profile.encoder).collect();
    let plan = Plan { entry: id, fps: job.profile.capture_fps(), sound: sound.clone(), capture: capture.first.kind(),
                      encoder: job.profile.encoder, steps, volume: volume_of(folder, &work), countdown: job.countdown,
                      asked_at };
    log!("recording to {}", work.display());
    let mut d = Driver { kids, state: SessionState::new(plan), out, profile: job.profile, ladder: job.ladder.clone(),
                         encoder: job.profile.encoder, probe: env.probe, sink: job.probe.clone(), capture, target,
                         monitor, fs, journal, entry, work, graph, id, parts: 1, piece_encoders: vec![job.profile.encoder],
                         pin: None, awake: Awake::new() };
    d.run(cmds, launched)
}

/// The capture for `target` on the monitors mapped now; whether any
/// monitor's description was read; and for one monitor, its name, by which
/// a later part finds it again.
fn plan_capture(kids: &mut dyn Kids, target: Target) -> (CapturePlan, bool, Option<String>) {
    let map = kids.displays();
    let plan = capture::plan(&map, target, virtual_desktop());
    log!("snapflare: the recording captures with {:?} (gdigrab first: {:?}; HDR on: {}) over {map:?}",
         plan.first.kind(), plan.why_gdi, plan.hdr);
    let monitor = match target {
        Target::Monitor { at } => map.monitor_at(at).map(|o| o.device.clone()),
        _ => None,
    };
    (plan, !map.outputs.is_empty(), monitor)
}

/// One recording's driver: the state's actions carried out.
struct Driver<'a> {
    kids: &'a mut dyn Kids,
    state: SessionState,
    out: &'a dyn Fn(SessionEvent),
    profile: Profile,
    /// The encoders the loop chose, each with what the probe proved of it.
    ladder: Vec<Rung>,
    /// The encoder of the rung tried now, which an encoder fallback blames.
    encoder: EncoderKind,
    probe: Option<&'a ProbeCache>,
    sink: Option<WakingSender<ProbeResult>>,
    /// The ddagrab capture and its gdigrab step down, mapped again for each
    /// later part.
    capture: CapturePlan,
    /// What the recording reads, and for one monitor that monitor's name.
    target: Target,
    monitor: Option<String>,
    fs: RealFs<'a>,
    journal: RealJournal,
    entry: Entry,
    /// The newest part's work file.
    work: PathBuf,
    graph: PathBuf,
    id: RecId,
    /// The parts made so far, and each piece's encoder: a part that needed
    /// another encoder than its piece's starts a piece of its own.
    parts: u32,
    piece_encoders: Vec<EncoderKind>,
    /// The size the piece in hand's first part is encoded at.
    pin: Option<(u32, u32)>,
    awake: Awake,
}

impl Driver<'_> {
    fn run(&mut self, cmds: &Receiver<SessionCmd>, launched: Vec<(Source, Result<(), PumpFail>)>) -> SessionEvent {
        // A command during the claim, or between two pump opens, is
        // answered before the next.
        if let Some(end) = self.commands(cmds) { return end; }
        let some_sound = !launched.is_empty();
        let mut pumps = Vec::new();
        for (source, started) in launched {
            pumps.push((source, started.and_then(|()| self.kids.await_pump(source))));
            if let Some(end) = self.commands(cmds) { return end; }
        }
        if some_sound { (self.out)(SessionEvent::Phase { phase: StartPhase::Launching, entry: Some(self.id) }); }
        let free = self.fs.free_space(&self.work);
        if let Some(end) = self.input(SessionInput::Launched { pumps, free }) { return end; }
        let mut loop_gone = false;
        loop {
            let cmd = if loop_gone {
                std::thread::sleep(TURN);
                None
            } else {
                match cmds.recv_timeout(TURN) {
                    Ok(cmd) => Some(cmd),
                    Err(RecvTimeoutError::Timeout) => None,
                    // The loop is gone: the file is finished as Quit does.
                    Err(RecvTimeoutError::Disconnected) => {
                        loop_gone = true;
                        Some(SessionCmd::Quit)
                    }
                }
            };
            if let Some(cmd) = cmd {
                if let Some(end) = self.input(SessionInput::Cmd(cmd)) { return end; }
            }
            for input in self.kids.poll() {
                if let Some(end) = self.input(input) { return end; }
            }
            if let Some(end) = self.input(SessionInput::Tick) { return end; }
        }
    }

    /// The commands waiting now, each answered.
    fn commands(&mut self, cmds: &Receiver<SessionCmd>) -> Option<SessionEvent> {
        while let Ok(cmd) = cmds.try_recv() {
            if let Some(end) = self.input(SessionInput::Cmd(cmd)) { return Some(end); }
        }
        None
    }

    /// One input, its actions carried out; the answer once the session
    /// ended.
    fn input(&mut self, input: SessionInput) -> Option<SessionEvent> {
        let now = snapflare_platform::time::qpc_now();
        if input == SessionInput::Exited { self.awake.part_ended(); }
        for action in self.state.step(now, input) {
            if let Some(end) = self.act(action) { return Some(end); }
        }
        None
    }

    fn act(&mut self, action: SessionAction) -> Option<SessionEvent> {
        match action {
            SessionAction::Send(event) => {
                self.note_encoder(&event);
                (self.out)(event)
            }
            SessionAction::Spawn { part, attempt, capture, encoder, respawn, pumps, go } => {
                return self.spawn(part, attempt, capture, encoder, &respawn, &pumps, go);
            }
            SessionAction::AskToFinish => self.kids.ask_to_finish(),
            SessionAction::Kill => {
                self.kids.kill();
                return self.input(SessionInput::Exited);
            }
            SessionAction::EndParts => self.kids.end_parts(),
            SessionAction::KillPump(source) => self.kids.kill_pump(source),
            SessionAction::EndInput { source, disconnect } => self.kids.end_input(source, disconnect),
            SessionAction::ReadDisk => {
                let free = self.fs.free_space(&self.work);
                let written = std::fs::metadata(&self.work).map_or(0, |m| m.len());
                return self.input(SessionInput::Disk { free, written });
            }
            SessionAction::End { keep, answer } => return Some(self.end(keep, answer)),
        }
        None
    }

    /// A later part's capture, mapped on the monitors as they are now: one
    /// monitor found again by its name (`false` when it is gone, so the
    /// recording stays paused), a region or all monitors as asked.
    fn remap(&mut self) -> bool {
        let map = self.kids.displays();
        let target = match (self.target, &self.monitor) {
            (Target::Monitor { .. }, Some(name)) => match map.outputs.iter().find(|o| &o.device == name) {
                Some(o) => Target::Monitor { at: (o.desktop.left, o.desktop.top) },
                None => {
                    log!("snapflare: {name}, which the recording records, is gone; it stays paused");
                    return false;
                }
            },
            (target, _) => target,
        };
        self.capture = capture::plan(&map, target, virtual_desktop());
        true
    }

    /// Part `part`'s work file, made and journaled at its first attempt; a
    /// part whose encoder is not its piece's starts a piece of its own (the
    /// close saves it as a clip of its own), journaled before its FFmpeg.
    /// A counted first part journals its attempt's go, where the close cuts
    /// it.
    fn place_part(&mut self, part: u32, encoder: EncoderKind, go: Option<Duration>) -> Result<(), String> {
        let mut changed = false;
        if part == 1 {
            let go_us = go.map(|g| u64::try_from(g.as_micros()).unwrap_or(u64::MAX));
            changed = self.entry.go_us != go_us;
            self.entry.go_us = go_us;
        }
        if part > self.parts {
            let e = &self.entry;
            let path = part_file(&e.place, &e.base, e.ext(), e.run, &e.id, part);
            let made = self.fs.create_new(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut r = FileRef::tokened(path.clone());
            r.id = Some(made);
            if let Some(piece) = self.entry.pieces.last_mut() { piece.push(r); }
            (self.parts, self.work, changed) = (part, path, true);
        }
        let last = self.entry.pieces.len() - 1;
        if self.piece_encoders[last] != encoder {
            if self.entry.pieces[last].len() == 1 {
                self.piece_encoders[last] = encoder;
            } else if let Some(r) = self.entry.pieces[last].pop() {
                self.entry.pieces.push(vec![r]);
                self.piece_encoders.push(encoder);
                changed = true;
            }
        }
        if changed { self.journal.put(&self.entry.id, Some(&self.entry)).map_err(|e| e.to_string())?; }
        Ok(())
    }

    /// One attempt: the dead pumps started again, each pump's part pipe,
    /// then FFmpeg on the recording builder's list.
    #[allow(clippy::too_many_arguments)]
    fn spawn(&mut self, part: u32, attempt: u8, capture: CaptureKind, encoder: EncoderKind, respawn: &[Source],
             pumps: &[Source], go: Option<Duration>) -> Option<SessionEvent> {
        if part > 1 && !self.remap() { return self.input(SessionInput::ScreenGone); }
        if let Err(why) = self.place_part(part, encoder, go) {
            log!("snapflare: part {part}'s work file could not be made ready: {why}");
            return self.input(SessionInput::SpawnFailed { why });
        }
        // the sources the session dropped let their pumps go
        self.kids.keep_pumps(pumps);
        for &source in respawn {
            if let Err(fail) = self.kids.start_pump(source) {
                if let Some(end) = self.input(SessionInput::PumpFailed { source, fail }) { return Some(end); }
            }
        }
        // The part's base: sample 0 of every pipe, and its wall-clock twin
        // the graph moves the video's stamps back by, read together.
        let base_ns = snapflare_platform::time::qpc_now();
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let base_wall_us = u64::try_from(wall.as_micros()).unwrap_or(u64::MAX);
        let (mut sound, mut pipes) = (Vec::new(), Vec::new());
        for source in self.state.live_pumps() {
            match self.kids.start_part(source, part, attempt, base_ns) {
                Ok(pipe) => {
                    sound.push(SoundIn { track: track_of(source), pipe: pipe.clone() });
                    pipes.push((source, pipe));
                }
                Err(fail) => {
                    self.kids.kill_pump(source);
                    if let Some(end) = self.input(SessionInput::PumpFailed { source, fail }) { return Some(end); }
                }
            }
        }
        let picture = match capture {
            CaptureKind::Ddagrab | CaptureKind::DdagrabStack => self.capture.first.clone(),
            CaptureKind::Gdigrab => self.capture.gdi.clone(),
            other => return self.input(SessionInput::SpawnFailed { why: format!("Windows has no {other:?} capture") }),
        };
        let proven = self.ladder.iter().find(|r| r.kind == encoder).map_or_else(Default::default, |r| r.proven);
        let profile = Profile { encoder, proven, ..self.profile };
        let sources = Sources { capture: picture, sound };
        // A piece's first part sets its size; its later parts are fitted in.
        let first_of_piece = self.entry.pieces.last().is_none_or(|p| p.len() == 1);
        let size = if first_of_piece {
            self.pin = Some(RecordArgs::out_size(&profile, &sources));
            None
        } else {
            self.pin
        };
        let run = Run { id: self.id, part, base_wall_us, go, work: self.work.clone(), graph: self.graph.clone(), size };
        for (path, graph) in RecordArgs::graphs(&profile, &run, &sources) {
            if let Err(e) = std::fs::write(&path, graph) {
                return self.input(SessionInput::SpawnFailed { why: format!("{}: {e}", path.display()) });
            }
        }
        // What ddagrab's lines must name before its first frame counts.
        let expect = RecordArgs::identity(&profile, &run, &sources);
        match self.kids.spawn(&RecordArgs::build(&profile, &run, &sources)) {
            Ok(()) => {
                self.awake.part_started();
                self.input(SessionInput::Spawned { pipes, expect })
            }
            Err(why) => {
                log!("snapflare: the recording's FFmpeg did not start: {why}");
                self.input(SessionInput::SpawnFailed { why })
            }
        }
    }

    /// A graphics-card encoder's start at a real recording, through the
    /// probe cache: a fallback sorted as the encoder's counts against it (it
    /// rests, then backs off), a start on one ends the count.
    fn note_encoder(&mut self, event: &SessionEvent) {
        let now = snapflare_core::run::WallTime::now();
        match event {
            SessionEvent::Fallback { why: FallbackWhy::Encoder, encoder, .. } => {
                let failed = std::mem::replace(&mut self.encoder, *encoder);
                if failed != EncoderKind::Libx264 { self.write_probe(|f| f.encoder_failed(now)); }
            }
            SessionEvent::Fallback { encoder, .. } => self.encoder = *encoder,
            SessionEvent::Started { encoder, .. } if *encoder != EncoderKind::Libx264 => {
                self.write_probe(|f| f.encoder_worked());
            }
            _ => {}
        }
    }

    fn write_probe(&self, change: impl FnOnce(&mut snapflare_core::record::probe::CacheFile)) {
        if let Some(cache) = self.probe { cache.update(change, self.sink.as_ref()); }
    }

    /// The session's end: its children ended, then its entry finished to
    /// the queue, kept for the next start or given back.
    fn end(&mut self, keep: Keep, answer: SessionEvent) -> SessionEvent {
        if keep == Keep::Interrupted { self.kids.kill_all(); } else { self.kids.stop_all(); }
        let _ = std::fs::remove_file(&self.graph);
        let _ = std::fs::remove_file(self.graph.with_extension("sound.txt"));
        if keep == Keep::Drop {
            drop_unrecorded(&mut self.fs, &self.entry, &self.work);
            let _ = self.journal.put(&self.entry.id, None);
            return answer;
        }
        // A last part whose resume never got a frame is no part: its file goes.
        if self.parts > self.state.recorded_parts() {
            if let Some(r) = self.entry.pieces.last_mut().and_then(Vec::pop) { let _ = self.fs.delete(&r.path); }
            if self.entry.pieces.len() > 1 && self.entry.pieces.last().is_some_and(Vec::is_empty) {
                self.entry.pieces.pop();
            }
        }
        // Each part's length at the end: a part journaled with bytes is never
        // judged empty.
        for piece in &mut self.entry.pieces {
            for r in piece { r.len = self.fs.identity(&r.path).map_or(0, |i| i.len); }
        }
        self.entry.phase = JournalPhase::Remuxing;
        if keep == Keep::Interrupted { self.entry.interrupted = true; }
        match self.journal.put(&self.entry.id, Some(&self.entry)) {
            Ok(()) => answer,
            Err(e) => SessionEvent::Failed { why: FailWhy::JournalWrite, last_words: vec![kept_words(&self.work, &e.to_string())] },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_volume_is_named_by_its_drive() {
        let v = volume_of(Path::new(r"D:\Clips"), Path::new(r"D:\Clips\a.mkv.0011.snapflare-rec1-part.mkv"));
        assert_eq!((v.drive.as_str(), v.folder.as_path()), ("D:", Path::new(r"D:\Clips")));
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(volume_of(Path::new("x"), &Path::new(&format!(r"\\?\{system}\x")).join("a.mkv")).system);
        assert_eq!(sources(Sound::Both), [Source::Mic, Source::PcSound]);
        assert_eq!(track_of(Source::PcSound), Track::Sys);
    }
}
