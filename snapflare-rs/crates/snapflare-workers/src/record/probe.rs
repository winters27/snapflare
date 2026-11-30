//! The encoder probe's worker side (4.4): the run's one probe cache file
//! and the `RecProbe` job that proves which graphics-card encoders really
//! work on this machine with the bundled FFmpeg.
//!
//! The job sends the cache's `Summary` first, then reads the key (the
//! FFmpeg's stamp, the registry's adapters, drivers and H.264 MFTs, the
//! argument builder's version) and the size class, and probes only when
//! the cached answers are not for them. Each candidate (the cards' vendor
//! encoders, then Media Foundation) runs in the recording's shape on lavfi
//! pictures, every run judged by its output, never its exit code, under
//! the no-I/O watchdog, 60 s per candidate and 5 minutes for the whole
//! probe; a bound hit is "could not tell", which is never cached.

use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use snapflare_core::log;
use snapflare_core::record::args::{Level, ProbeArgs, RecordArgs, ScanArgs, ARGS_VERSION, PROBE_FPS};
use snapflare_core::record::contract::{EncoderKind, KindFacts, ProbeKey, ProbeResult, Proven, ProvenBox};
use snapflare_core::record::probe::{
    candidates, ffmpeg_name, fitted_box, judge_colour, judge_jitter, judge_quality, judge_shape, lists_name, CacheFile,
};
use snapflare_core::record::timeline::Scan;
use snapflare_core::run::{RunToken, WallTime};
use snapflare_core::settings::RecordQuality;
use snapflare_platform::child_api::{StateDir, VerifiedFfmpeg};
use snapflare_platform::jobs::ProbeJob;
use snapflare_platform::wake::{WakingSender, WorkerToken};

use crate::record::probe_key;
use crate::state::StateSub;
use crate::watched::{Look, Watched};

/// The bound on one candidate's runs.
pub const CANDIDATE_BOUND: Duration = Duration::from_secs(60);
/// The bound on the whole probe.
pub const RUN_BOUND: Duration = Duration::from_secs(300);

/// Fewer bytes than this is a run that wrote no video (a header at most).
const WROTE: u64 = 4096;

/// How often a running probe child is looked at.
const LOOK: Duration = Duration::from_millis(20);

/// The run's one probe cache: `<state>/probe/<run>.json`, written only by
/// this run, whole: under one lock the file is read (it is the truth, also
/// after a panic in the middle of a change), changed, and written through a
/// synced temp renamed onto it. Every job that writes it sends the file's
/// `Summary` to the loop on the channel its request carries.
pub struct ProbeCache {
    folder: PathBuf,
    own: RunToken,
    lock: Mutex<()>,
    adopted: AtomicBool,
}

impl ProbeCache {
    /// The run's cache in `state`'s `probe/` folder (nothing is read or
    /// written until a job's first use).
    pub fn create_new(state: &StateDir, own: RunToken) -> ProbeCache {
        ProbeCache::at(state.path().join(StateSub::Probe.folder()), own)
    }

    /// The same in any folder (tests).
    pub(crate) fn at(folder: PathBuf, own: RunToken) -> ProbeCache {
        ProbeCache { folder, own, lock: Mutex::new(()), adopted: AtomicBool::new(false) }
    }

    fn path(&self) -> PathBuf { self.folder.join(format!("{}.json", self.own)) }

    fn guard(&self) -> MutexGuard<'_, ()> { self.lock.lock().unwrap_or_else(PoisonError::into_inner) }

    fn read_file(&self) -> CacheFile {
        std::fs::read(self.path()).map_or_else(|_| CacheFile::empty(), |bytes| CacheFile::parse(&bytes))
    }

    fn write_file(&self, file: &CacheFile) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let bytes = serde_json::to_vec_pretty(file).map_err(std::io::Error::other)?;
        crate::files::write_atomic(&self.path(), &bytes)
    }

    /// What the file says now; an unreadable file is the empty cache.
    pub fn read(&self) -> CacheFile {
        let _held = self.guard();
        self.read_file()
    }

    /// One change, written when it changed anything; then the file's
    /// `Summary` on `sink`. A write that fails is logged, and the file (and
    /// the answer) stay as they were.
    pub fn update(&self, change: impl FnOnce(&mut CacheFile), sink: Option<&WakingSender<ProbeResult>>) -> CacheFile {
        let held = self.guard();
        let before = self.read_file();
        let mut file = before.clone();
        change(&mut file);
        if file != before {
            if let Err(e) = self.write_file(&file) {
                log!("snapflare: the encoder probe's cache {} couldn't be written: {e}", self.path().display());
                file = before;
            }
        }
        drop(held);
        if let Some(sink) = sink { let _ = sink.send(file.summary()); }
        file
    }

    /// Once per run (the start's first probe): when this run has no file
    /// yet, the newest other run's cache (by its last probe, then its name)
    /// becomes this run's first content; then every other run's file is
    /// deleted. One Snapflare runs at a time (the instance lock), so each
    /// is a dead run's.
    pub fn adopt(&self) {
        if self.adopted.swap(true, Ordering::AcqRel) { return; }
        let _held = self.guard();
        let own = format!("{}.json", self.own);
        let mut others: Vec<String> = std::fs::read_dir(&self.folder).map(|dir| {
            dir.filter_map(Result::ok).filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .filter(|n| n != &own && n.strip_suffix(".json").and_then(RunToken::parse).is_some())
                .collect()
        }).unwrap_or_default();
        others.sort();
        if !self.path().exists() {
            let newest = others.iter()
                .map(|n| (std::fs::read(self.folder.join(n)).map_or_else(|_| CacheFile::empty(), |b| CacheFile::parse(&b)), n))
                .filter(|(f, _)| *f != CacheFile::empty())
                .max_by(|(a, an), (b, bn)| (a.last_run, an).cmp(&(b.last_run, bn)));
            if let Some((file, _)) = newest {
                if let Err(e) = self.write_file(&file) { log!("snapflare: the encoder probe's cache couldn't be kept: {e}"); }
            }
        }
        for name in others {
            let _ = std::fs::remove_file(self.folder.join(name));
        }
    }
}

/// The `RecProbe` job.
pub fn run(_t: &WorkerToken, job: ProbeJob) {
    let send = |r: ProbeResult| { let _ = job.answer.send(r); };
    let Some(env) = crate::record::env() else {
        return send(ProbeResult::Done { best: None, reason: Some("Snapflare has no state folder this run".into()) });
    };
    let cache = &env.probe;
    cache.adopt();
    let file = start_from(cache, job.try_again);
    send(file.summary());
    let ffmpeg = match crate::ffmpeg::verify() {
        Ok(f) => f,
        Err(fault) => return send(ProbeResult::Done { best: None, reason: Some(fault.words()) }),
    };
    let Some(stamp) = crate::ffmpeg::stamp() else {
        return send(ProbeResult::Done { best: None, reason: Some(snapflare_core::record::contract::FfmpegFault::NotBuilt.words()) });
    };
    let hw = probe_key::read();
    let key = ProbeKey { stamp: stamp.sha256, area: job.req.area, encoder: job.req.encoder, hardware: hw.text,
                         args_version: ARGS_VERSION };
    let class = probe_key::size_class(job.req.area);
    if !file.needs_probe(&key, class, WallTime::now()) {
        return send(ProbeResult::Done { best: file.best().map(|k| k.facts.kind), reason: None });
    }
    send(ProbeResult::Running);
    let kinds = candidates(&hw.vendors);
    log!("snapflare: probing the encoders {kinds:?} at {}x{}", class.0, class.1);
    let scratch = env.state.path().join(StateSub::RecWork.folder());
    let answers = probe_all(&ffmpeg, &kinds, class, &scratch, env.run, &send);
    let file = cache.update(|f| f.take_run(&key, class, &answers, WallTime::now()), Some(&job.answer));
    log!("snapflare: the encoder probe found {:?}", file.best().map(|k| k.facts.kind));
    send(ProbeResult::Done { best: file.best().map(|k| k.facts.kind), reason: None });
}

/// The cache a job starts from. The Encoder row's Try again writes the
/// rests and the answers' key away first, so the job probes again.
fn start_from(cache: &ProbeCache, try_again: bool) -> CacheFile {
    if try_again { cache.update(CacheFile::try_again, None) } else { cache.read() }
}

/// How one probe child ended.
enum Ran {
    /// It ran to its end: its stdout and stderr.
    Done { out: String, said: String },
    /// A bound or the watchdog ended it, or it could not start.
    Unsure,
}

/// One probe's FFmpeg runs: their files in `rec-work` named
/// `<run>.probe-<role>-<n>.<ext>` and deleted when the probe ends, each run
/// under the watchdog and the candidate's and the whole probe's deadlines.
struct Runner<'a> {
    ffmpeg: &'a VerifiedFfmpeg,
    scratch: &'a Path,
    run: RunToken,
    serial: u32,
    made: Vec<PathBuf>,
    run_end: Instant,
    kind_end: Instant,
}

impl Runner<'_> {
    fn file(&mut self, role: &str, ext: &str) -> PathBuf {
        self.serial += 1;
        let path = self.scratch.join(format!("{}.probe-{role}-{}.{ext}", self.run, self.serial));
        self.made.push(path.clone());
        path
    }

    fn run(&mut self, args: &[OsString]) -> Ran {
        let (out, err) = (self.file("out", "txt"), self.file("err", "txt"));
        let (Ok(o), Ok(e)) = (File::create(&out), File::create(&err)) else { return Ran::Unsure };
        let mut cmd = crate::ffmpeg::quiet(self.ffmpeg);
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::from(o)).stderr(Stdio::from(e));
        let mut child = match Watched::spawn(&mut cmd) {
            Ok(c) => c,
            Err(e) => {
                log!("snapflare: a probe's FFmpeg didn't start: {e}");
                return Ran::Unsure;
            }
        };
        let end = self.run_end.min(self.kind_end);
        loop {
            match child.look() {
                Look::Exited(_) => break,
                Look::Stalled => return Ran::Unsure,
                Look::Running if Instant::now() >= end => {
                    log!("snapflare: a probe's FFmpeg ran past its bound and was ended");
                    child.kill();
                    return Ran::Unsure;
                }
                Look::Running => std::thread::sleep(LOOK),
            }
        }
        Ran::Done { out: std::fs::read_to_string(&out).unwrap_or_default(), said: std::fs::read_to_string(&err).unwrap_or_default() }
    }
}

impl Drop for Runner<'_> {
    fn drop(&mut self) {
        for path in &self.made { let _ = std::fs::remove_file(path); }
    }
}

/// Every answer of `kind` the same.
fn all(kind: EncoderKind, p: Proven) -> KindFacts {
    KindFacts { kind, quality: p, forced_keys: p, vscfr: p, colour: p, jitter: p }
}

fn size_of(path: &Path) -> u64 { std::fs::metadata(path).map_or(0, |m| m.len()) }

/// Each of `kinds` probed at `class`, in order, each `Answer` sent as it
/// comes. The feature probe comes first: FFmpeg's own lists, so a kind the
/// bundled build lacks is a proven no, and a filter or bitstream filter a
/// recording needs that is missing is logged.
pub(crate) fn probe_all(ffmpeg: &VerifiedFfmpeg, kinds: &[EncoderKind], class: (u32, u32), scratch: &Path, run: RunToken,
                        answer: &dyn Fn(ProbeResult)) -> Vec<(KindFacts, Option<ProvenBox>)> {
    let _ = std::fs::create_dir_all(scratch);
    let run_end = Instant::now() + RUN_BOUND;
    let mut r = Runner { ffmpeg, scratch, run, serial: 0, made: Vec::new(), run_end, kind_end: run_end };
    let mut lists = Vec::new();
    for flag in ["-encoders", "-filters", "-bsfs"] {
        match r.run(&ProbeArgs::listing(flag)) {
            Ran::Done { out, .. } => lists.push(out),
            Ran::Unsure => return kinds.iter().map(|&k| (all(k, Proven::CouldNotTell), None)).collect(),
        }
    }
    let wanted = [RecordArgs::names(), ProbeArgs::names()];
    let missing: Vec<&str> = wanted.iter().flat_map(|n| n.filters.iter().map(|f| (f, &lists[1])).chain(n.bsfs.iter().map(|b| (b, &lists[2]))))
        .filter(|(name, list)| !lists_name(list, name)).map(|(name, _)| *name).collect();
    if !missing.is_empty() { log!("snapflare: the bundled FFmpeg lacks {missing:?}"); }
    let mut out = Vec::new();
    for &kind in kinds {
        let listed = lists_name(&lists[0], ffmpeg_name(kind));
        r.kind_end = Instant::now() + CANDIDATE_BOUND;
        let (facts, boxed) = if listed { probe_kind(&mut r, kind, class) } else { (all(kind, Proven::No), None) };
        log!("snapflare: the probe of {kind:?}: {facts:?}, box {boxed:?}");
        answer(ProbeResult::Answer { kind, quality: facts.quality, forced_keys: facts.forced_keys, vscfr: facts.vscfr,
                                     colour: facts.colour, jitter: facts.jitter, box_: boxed.map(|b| b.max) });
        out.push((facts, boxed));
    }
    out
}

/// One candidate: the quality pair (an encoder that writes nothing here is
/// a proven no), the shape run at the class's size or else the fitted box,
/// its scan (forced keys and VSCFR) and headers (colour), and the jitter run.
fn probe_kind(r: &mut Runner, kind: EncoderKind, class: (u32, u32)) -> (KindFacts, Option<ProvenBox>) {
    let unsure = (all(kind, Proven::CouldNotTell), None);
    let no = (all(kind, Proven::No), None);
    let (high, low) = (r.file("high", "mkv"), r.file("low", "mkv"));
    let Ran::Done { .. } = r.run(&ProbeArgs::quality(kind, Level::Setting(RecordQuality::High), &high)) else { return unsure };
    if size_of(&high) < WROTE { return no; }
    let Ran::Done { .. } = r.run(&ProbeArgs::quality(kind, Level::Lowest, &low)) else { return unsure };
    let quality = judge_quality(size_of(&high), size_of(&low));
    let by_quality = quality == Proven::Yes;

    let fitted = fitted_box(class, PROBE_FPS);
    let sizes = if fitted == class { vec![class] } else { vec![class, fitted] };
    let mut shaped = None;
    for size in sizes {
        let shape = r.file("shape", "mkv");
        let Ran::Done { out, .. } = r.run(&ProbeArgs::shape(kind, size, by_quality, &shape)) else { return unsure };
        if size_of(&shape) >= WROTE {
            shaped = Some((size, shape, out));
            break;
        }
    }
    let Some((max, shape, progress)) = shaped else { return no };
    let Ran::Done { out: scan, .. } = r.run(&ScanArgs::build(&shape)) else { return unsure };
    let (forced_keys, vscfr) = match Scan::read(&scan) {
        Ok(scan) => judge_shape(&scan, &progress, PROBE_FPS),
        Err(_) => (Proven::No, Proven::No),
    };
    let Ran::Done { said, .. } = r.run(&ProbeArgs::trace(&shape)) else { return unsure };
    let colour = judge_colour(&said);
    let jittered = r.file("jitter", "mkv");
    let Ran::Done { out: jitter, .. } = r.run(&ProbeArgs::jitter(kind, by_quality, &jittered)) else { return unsure };
    let jitter = judge_jitter(&jitter);
    (KindFacts { kind, quality, forced_keys, vscfr, colour, jitter }, Some(ProvenBox { class, max }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::settings::{RecordArea, RecordEncoder};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-v12-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn key() -> ProbeKey {
        ProbeKey { stamp: [1; 32], area: RecordArea::Monitor, encoder: RecordEncoder::Auto, hardware: "adapter x".into(),
                   args_version: ARGS_VERSION }
    }

    fn proven_file(last_run: u64) -> CacheFile {
        let mut f = CacheFile::empty();
        f.take_run(&key(), (1920, 1080), &[(all(EncoderKind::H264Mf, Proven::Yes),
                                            Some(ProvenBox { class: (1920, 1080), max: (1920, 1080) }))], WallTime(last_run));
        f
    }

    #[test]
    fn two_writers_racing_keep_both_changes() {
        let dir = temp("race");
        let cache = std::sync::Arc::new(ProbeCache::at(dir.clone(), RunToken::from_raw(0xa)));
        let threads: Vec<_> = (0..8).map(|i| {
            let cache = cache.clone();
            std::thread::spawn(move || {
                for _ in 0..10 {
                    cache.update(|f| if i % 2 == 0 { f.failures_in_a_row += 1 } else { f.unsure_in_a_row += 1 }, None);
                }
            })
        }).collect();
        for t in threads { t.join().unwrap(); }
        let f = cache.read();
        assert_eq!((f.failures_in_a_row, f.unsure_in_a_row), (40, 40));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Try again writes the cache: the rests and the key go, so the next
    /// look probes again; a plain start only reads.
    #[test]
    fn try_again_writes_the_rests_and_the_key_away() {
        let dir = temp("tryagain");
        let cache = ProbeCache::at(dir.clone(), RunToken::from_raw(0xd));
        cache.update(|f| {
            *f = proven_file(100);
            f.encoder_failed(WallTime(100));
        }, None);
        let before = start_from(&cache, false);
        assert!(before.key.is_some() && before.failures_in_a_row == 1 && before.cooldown_until.is_some());
        assert_eq!(cache.read(), before, "a plain start writes nothing");
        start_from(&cache, true);
        let after = cache.read();
        assert_eq!((after.key.is_none(), after.failures_in_a_row, after.cooldown_until), (true, 0, None));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_panic_holding_the_lock_leaves_the_file_the_truth() {
        let dir = temp("poison");
        let cache = std::sync::Arc::new(ProbeCache::at(dir.clone(), RunToken::from_raw(0xb)));
        cache.update(|f| f.hdr_seen = Some(true), None);
        let c = cache.clone();
        let died = std::thread::spawn(move || { c.update(|f| { f.failures_in_a_row = 9; panic!("mid-change") }, None); }).join();
        assert!(died.is_err() && cache.lock.is_poisoned());
        let f = cache.update(|f| f.unsure_in_a_row = 1, None);
        assert_eq!((f.hdr_seen, f.failures_in_a_row, f.unsure_in_a_row), (Some(true), 0, 1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_first_probe_starts_from_the_newest_dead_run_and_deletes_the_others() {
        let dir = temp("adopt");
        std::fs::write(dir.join("00000000000000b1.json"), serde_json::to_vec(&proven_file(100)).unwrap()).unwrap();
        std::fs::write(dir.join("00000000000000b2.json"), serde_json::to_vec(&proven_file(200)).unwrap()).unwrap();
        std::fs::write(dir.join("00000000000000b3.json"), b"torn").unwrap();
        std::fs::write(dir.join("notes.txt"), b"not ours").unwrap();
        let cache = ProbeCache::at(dir.clone(), RunToken::from_raw(0xc));
        cache.adopt();
        assert_eq!(cache.read().last_run, Some(WallTime(200)));
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["000000000000000c.json", "notes.txt"]);
        // once per run
        std::fs::write(dir.join("00000000000000b4.json"), serde_json::to_vec(&proven_file(300)).unwrap()).unwrap();
        cache.adopt();
        assert_eq!(cache.read().last_run, Some(WallTime(200)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unreadable_cache_is_empty_and_each_write_sends_the_summary() {
        let dir = temp("summary");
        let cache = ProbeCache::at(dir.clone(), RunToken::from_raw(0xd));
        std::fs::write(cache.path(), b"{ torn").unwrap();
        assert_eq!(cache.read(), CacheFile::empty());
        let waker = snapflare_platform::wake::Waker::new();
        let (tx, rx) = snapflare_platform::wake::waking_channel(&waker);
        cache.update(|f| f.saw_monitors(Some(true), true), Some(&tx));
        let Ok(ProbeResult::Summary { hdr_seen, identical_cards, .. }) = rx.try_recv() else { panic!("a summary") };
        assert_eq!((hdr_seen, identical_cards), (Some(true), Some(true)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Opt-in: the real probe of this PC's encoders on our FFmpeg
    /// (`SNAPFLARE_TEST_FFMPEG`, else the dev build's copy), at this PC's
    /// largest monitor. It prints each answer; every answer is proven and
    /// the probe leaves no file behind.
    #[test]
    #[ignore = "runs the encoder probe on this PC's graphics cards with the local FFmpeg"]
    fn the_real_probe_proves_this_pcs_encoders() {
        let ffmpeg = VerifiedFfmpeg::checked(super::super::lists::ffmpeg().expect("an FFmpeg to probe"));
        let hw = probe_key::read();
        let kinds = candidates(&hw.vendors);
        let class = probe_key::size_class(RecordArea::Monitor);
        let dir = temp("real");
        let started = Instant::now();
        let answers = probe_all(&ffmpeg, &kinds, class, &dir, RunToken::from_raw(0xe), &|r| println!("{r:?}"));
        println!("{} at {}x{} in {:.1} s", ffmpeg.path().display(), class.0, class.1, started.elapsed().as_secs_f32());
        let mut file = CacheFile::empty();
        file.take_run(&key(), class, &answers, WallTime::now());
        println!("best: {:?}", file.best().map(|k| k.facts.kind));
        assert!(answers.iter().all(|(f, _)| [f.quality, f.forced_keys, f.vscfr, f.colour, f.jitter]
                                       .iter().all(|p| *p != Proven::CouldNotTell)), "{answers:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the probe's files are gone");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
