//! What the close asks of FFmpeg: whether there is room to finish, what the
//! parts hold, and the finish itself, judged by its packets (4.11).

use std::path::{Path, PathBuf};
use std::time::Duration;

use snapflare_core::record::journal::{FinishFormat, GifHand};

use super::fs::CloseFs;

/// What a piece's parts hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scanned {
    /// At least one whole frame to keep.
    Frames,
    /// Video, but under one frame.
    Short,
    /// No video at all.
    NoFrames,
    /// A part with bytes the scan could not read: kept as recorded.
    Unreadable,
    /// Our own Quit now ended the scan.
    Stopped,
}

/// How a finish ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finished {
    /// The output passed every rule.
    Done,
    Failed(String),
    /// Our own Quit now ended it.
    Stopped,
}

/// The close's FFmpeg work.
pub trait Finisher {
    /// The recording whose close comes next: what its finish reads the
    /// parts by.
    fn begin(&mut self, _entry: &snapflare_core::record::journal::Entry) {}
    /// Whether the folder holding `out_folder` has room to finish `parts`.
    fn room(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], out_folder: &Path) -> bool;
    /// Every part read, packet by packet. `go` is the countdown's go on the
    /// first part's base: only the recording's first piece has one, so a
    /// later piece keeps its start.
    fn scan(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], go: Option<Duration>) -> Scanned;
    /// The last scan's parts joined, cut and finished into `out` (already
    /// made, empty), its concat list in `role`.
    fn finish(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], role: &Path, out: &Path, format: FinishFormat)
        -> Finished;
    /// The last scan's parts joined and cut, made into a GIF in `out`
    /// (already made, empty) by two runs, the palette then the GIF, its
    /// concat list in `role`.
    fn gif(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], role: &Path, out: &Path, gif: GifHand) -> Finished;
}

/// The room a finish needs beyond its parts: 5 % of them for the finished
/// file's own growth, and 1 GB; 2 GB more on the system drive.
fn needed(parts: u64, system: bool) -> u64 {
    const GB: u64 = 1 << 30;
    parts + parts / 20 + GB + if system { 2 * GB } else { 0 }
}

/// Whether `folder` is on the system drive.
fn on_system_drive(folder: &Path) -> bool {
    let Ok(system) = std::env::var("SystemDrive") else { return false };
    folder.to_string_lossy().to_ascii_lowercase().trim_start_matches(r"\\?\").starts_with(&system.to_ascii_lowercase())
}

#[cfg(windows)]
pub use real::FfmpegFinisher;

#[cfg(windows)]
mod real {
    use std::fs::{File, OpenOptions};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::Stdio;
    use std::time::Duration;

    use crate::watched::{Look, Watched};

    use snapflare_core::log;
    use snapflare_core::record::args::{
        concat_list, Container, Finish, FinishArgs, GifArgs, JoinPart, ScanArgs, Track,
    };
    use snapflare_core::record::journal::{FinishFormat, GifHand};
    use snapflare_core::record::timeline::{go_frame, judge_gif, judge_output, part_facts, PartFacts, Scan};
    use snapflare_platform::child_api::VerifiedFfmpeg;

    use super::{needed, on_system_drive, CloseFs, Finished, Finisher, Scanned};

    /// How often a running FFmpeg is looked at.
    const TICK: Duration = Duration::from_millis(100);

    /// A GIF the person cancelled fails with these words.
    const CANCELLED: &str = "cancelled";
    /// A run the watchdog ended.
    const STALLED: &str = "ffmpeg stopped reading and writing for 30 s and was ended";

    fn never() -> bool { false }

    /// The concat list every join reads, written whole and flushed.
    fn write_list(role: &Path, joined: &[JoinPart]) -> Result<(), String> {
        OpenOptions::new().write(true).truncate(true).open(role)
            .and_then(|mut f| f.write_all(concat_list(joined).as_bytes()).and_then(|()| f.sync_all()))
            .map_err(|e| format!("{}: {e}", role.display()))
    }

    /// The bundled FFmpeg's finish of one recording.
    pub struct FfmpegFinisher<'a> {
        pub ffmpeg: VerifiedFfmpeg,
        pub fps: u32,
        pub kbps: u32,
        /// Where the scans, graphs and FFmpeg's words go: `rec-work`, with
        /// this name before each file's own.
        pub scratch: PathBuf,
        /// True once our own Quit now asks every FFmpeg to end.
        pub stop: &'a dyn Fn() -> bool,
        /// True once the person cancels the GIF: its runs end, and the GIF
        /// fails to the MP4.
        pub cancel: &'a dyn Fn() -> bool,
        /// The last scan's kept parts and their facts.
        facts: Vec<(PathBuf, PartFacts)>,
        serial: u32,
    }

    impl<'a> FfmpegFinisher<'a> {
        pub fn new(ffmpeg: VerifiedFfmpeg, fps: u32, kbps: u32, scratch: PathBuf, stop: &'a dyn Fn() -> bool)
            -> FfmpegFinisher<'a> {
            FfmpegFinisher { ffmpeg, fps, kbps, scratch, stop, cancel: &never, facts: Vec::new(), serial: 0 }
        }

        /// The same finish, its GIF runs ended once `cancel` answers true.
        pub fn cancelled_by(self, cancel: &'a dyn Fn() -> bool) -> FfmpegFinisher<'a> { FfmpegFinisher { cancel, ..self } }

        /// A scratch file of this finish, never used twice.
        fn scratch_file(&mut self, what: &str, ext: &str) -> PathBuf {
            self.serial += 1;
            let mut name = self.scratch.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            name.push(format!("-{what}-{}.{ext}", self.serial));
            self.scratch.with_file_name(name)
        }

        /// Runs FFmpeg to its end with stdout and stderr into files; `None`
        /// when our Quit now ended it, [`CANCELLED`] when the person's
        /// cancel did (a `cancellable` run only).
        fn run(&self, args: &[std::ffi::OsString], stdout: Option<&Path>, stderr: &Path, cancellable: bool)
            -> Option<Result<(), String>> {
            let open = |p: &Path| File::create(p).map(Stdio::from);
            let out = match stdout.map(open) {
                Some(Ok(s)) => s,
                Some(Err(e)) => return Some(Err(format!("{}: {e}", stdout.unwrap_or(Path::new("")).display()))),
                None => Stdio::null(),
            };
            let err = match open(stderr) {
                Ok(s) => s,
                Err(e) => return Some(Err(format!("{}: {e}", stderr.display()))),
            };
            let mut cmd = std::process::Command::new(self.ffmpeg.path());
            cmd.args(args).stdin(Stdio::null()).stdout(out).stderr(err);
            // in its own kill slot, under the no-I/O watchdog
            let mut child = match Watched::spawn(&mut cmd) {
                Ok(c) => c,
                Err(e) => return Some(Err(format!("ffmpeg couldn't start: {e}"))),
            };
            loop {
                if (self.stop)() {
                    child.kill();
                    return None;
                }
                if cancellable && (self.cancel)() {
                    child.kill();
                    return Some(Err(CANCELLED.to_owned()));
                }
                match child.look() {
                    Look::Exited(_) => return Some(Ok(())),
                    Look::Running => std::thread::sleep(TICK),
                    Look::Stalled => return Some(Err(STALLED.to_owned())),
                }
            }
        }

        /// One file's packet scan.
        fn scan_one(&mut self, file: &Path) -> Option<Result<Scan, String>> {
            let (out, err) = (self.scratch_file("scan", "txt"), self.scratch_file("scan-err", "txt"));
            let ran = self.run(&ScanArgs::build(file), Some(&out), &err, false);
            let text = std::fs::read_to_string(&out).unwrap_or_default();
            let said = std::fs::read_to_string(&err).unwrap_or_default();
            let _ = std::fs::remove_file(&out);
            let _ = std::fs::remove_file(&err);
            Some(ran?.and_then(|()| Scan::read(&text).map_err(|e| format!("{e:?}: {}", said.trim()))))
        }

        /// One FFmpeg run with its words in a scratch file: `Err` when it
        /// did not run to its end, else what it said.
        fn run_said(&mut self, what: &str, args: &[std::ffi::OsString], cancellable: bool) -> Result<String, Finished> {
            let err = self.scratch_file(what, "txt");
            let ran = self.run(args, None, &err, cancellable);
            let said = std::fs::read_to_string(&err).unwrap_or_default();
            let _ = std::fs::remove_file(&err);
            match ran {
                None => Err(Finished::Stopped),
                Some(Err(why)) => Err(Finished::Failed(why)),
                Some(Ok(())) => Ok(said),
            }
        }

        /// The GIF's two runs from the concat list `list`: the palette,
        /// judged by its one frame, then the GIF into `out`. FFmpeg streams
        /// both, so a long GIF costs no more memory than a short one. The
        /// answer is run 2's words.
        fn gif_runs(&mut self, list: &Path, palette: &Path, cut: i64, gif: GifHand, out: &Path) -> Result<String, Finished> {
            let said = self.run_said("palette-err", &GifArgs::palette(list, cut, gif.fps, gif.width, palette), true)?;
            match self.scan_one(palette) {
                None => return Err(Finished::Stopped),
                Some(Ok(scan)) if scan.video.len() == 1 => {}
                Some(Ok(scan)) => {
                    return Err(Finished::Failed(format!("the GIF's palette has {} frames; {}", scan.video.len(), said.trim())));
                }
                Some(Err(why)) => return Err(Finished::Failed(format!("the GIF's palette could not be read: {why}"))),
            }
            self.run_said("gif-err", &GifArgs::gif(list, palette, cut, gif.fps, gif.width, out), true)
        }
    }

    /// The tracks the parts hold, by the first part with sound: the mix
    /// alone, or the mix with the microphone and the computer's sound.
    fn tracks_of(facts: &[(PathBuf, PartFacts)]) -> &'static [Track] {
        match facts.iter().map(|(_, f)| f.sound.len()).max().unwrap_or(0) {
            0 => &[],
            1 | 2 => &[Track::Mix],
            _ => &[Track::Mix, Track::Mic, Track::Sys],
        }
    }

    impl Finisher for FfmpegFinisher<'_> {
        fn begin(&mut self, entry: &snapflare_core::record::journal::Entry) {
            self.fps = entry.fps;
            self.kbps = entry.kbps;
            self.scratch = self.scratch.with_file_name(format!("{}.{}", entry.run, entry.id));
            self.facts.clear();
        }

        fn room(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], out_folder: &Path) -> bool {
            let total: u64 = parts.iter().filter_map(|p| fs.identity(p).ok()).map(|i| i.len).sum();
            match fs.free_space(&out_folder.join("x")) {
                Some(free) => free >= needed(total, on_system_drive(out_folder)),
                None => true,
            }
        }

        fn scan(&mut self, _fs: &mut dyn CloseFs, parts: &[PathBuf], go: Option<Duration>) -> Scanned {
            self.facts.clear();
            let mut any_video = false;
            for (n, part) in parts.iter().enumerate() {
                let scan = match self.scan_one(part) {
                    None => return Scanned::Stopped,
                    Some(Ok(scan)) => scan,
                    Some(Err(why)) => {
                        log!("snapflare: {} could not be scanned: {why}", part.display());
                        return Scanned::Unreadable;
                    }
                };
                let go = if n == 0 { go } else { None };
                match part_facts(&scan, self.fps, go, None) {
                    Ok(Some(facts)) => {
                        any_video = true;
                        // A cut past go: the encoder kept no key frame there.
                        if let Some(go) = go {
                            let late = facts.tb.frame(facts.k, self.fps)
                                - i64::try_from(go_frame(go, self.fps)).unwrap_or(i64::MAX);
                            if late > 1 { log!("snapflare: {} is cut {late} frames after its go", part.display()); }
                        }
                        if facts.kept_frames() > 0 { self.facts.push((part.clone(), facts)); }
                    }
                    Ok(None) => {}
                    Err(why) => {
                        log!("snapflare: {} has no usable timeline: {why:?}", part.display());
                        return Scanned::Unreadable;
                    }
                }
            }
            match (self.facts.is_empty(), any_video) {
                (false, _) => Scanned::Frames,
                (true, true) => Scanned::Short,
                (true, false) => Scanned::NoFrames,
            }
        }

        fn finish(&mut self, _fs: &mut dyn CloseFs, _parts: &[PathBuf], role: &Path, out: &Path, format: FinishFormat)
            -> Finished {
            let facts = self.facts.clone();
            let joined: Vec<JoinPart> = facts.iter().map(|(p, f)| JoinPart { video: p, audio: p, facts: f }).collect();
            if let Err(why) = write_list(role, &joined) { return Finished::Failed(why); }
            let graph = self.scratch_file("graph", "txt");
            let container = match format { FinishFormat::Mp4 => Container::Mp4, FinishFormat::Mkv => Container::Mkv };
            let finish = Finish { parts: &joined, tracks: tracks_of(&facts), container, kbps: self.kbps, list: role,
                                  graph: &graph, out };
            if let Err(e) = std::fs::write(&graph, FinishArgs::graph(&finish)) {
                return Finished::Failed(format!("{}: {e}", graph.display()));
            }
            let err = self.scratch_file("finish-err", "txt");
            let ran = self.run(&FinishArgs::build(&finish), None, &err, false);
            let said = std::fs::read_to_string(&err).unwrap_or_default();
            let _ = std::fs::remove_file(&err);
            let _ = std::fs::remove_file(&graph);
            match ran {
                None => return Finished::Stopped,
                Some(Err(why)) => return Finished::Failed(why),
                Some(Ok(())) => {}
            }
            let made = match self.scan_one(out) {
                None => return Finished::Stopped,
                Some(Ok(scan)) => scan,
                Some(Err(why)) => return Finished::Failed(format!("the finished file could not be read: {why}")),
            };
            let kept: Vec<u64> = facts.iter().map(|(_, f)| f.kept_frames()).collect();
            match judge_output(&made, &said, &kept, self.fps) {
                Ok(()) => Finished::Done,
                Err(broken) => Finished::Failed(format!("the finished file broke a rule: {broken:?}; {}", said.trim())),
            }
        }

        fn gif(&mut self, _fs: &mut dyn CloseFs, _parts: &[PathBuf], role: &Path, out: &Path, gif: GifHand) -> Finished {
            let facts = self.facts.clone();
            let joined: Vec<JoinPart> = facts.iter().map(|(p, f)| JoinPart { video: p, audio: p, facts: f }).collect();
            if let Err(why) = write_list(role, &joined) { return Finished::Failed(why); }
            let cut = joined.first().map_or(0, |p| p.facts.cut_ticks());
            let palette = self.scratch_file("palette", "png");
            let ran = self.gif_runs(role, &palette, cut, gif, out);
            let _ = std::fs::remove_file(&palette);
            let said = match ran {
                Ok(said) => said,
                Err(ended) => return ended,
            };
            let made = match self.scan_one(out) {
                None => return Finished::Stopped,
                Some(Ok(scan)) => scan,
                Some(Err(why)) => return Finished::Failed(format!("the GIF could not be read: {why}")),
            };
            let kept: u64 = facts.iter().map(|(_, f)| f.kept_frames()).sum();
            match judge_gif(&made, &said, kept, self.fps, gif.fps) {
                Ok(()) => Finished::Done,
                Err(broken) => Finished::Failed(format!("the GIF broke a rule: {broken:?}; {}", said.trim())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finish_needs_its_parts_and_a_margin_more_on_the_system_drive() {
        assert_eq!(needed(0, false), 1 << 30);
        assert_eq!(needed(2000, false), 2100 + (1 << 30));
        assert_eq!(needed(0, true), 3 << 30);
    }
}
