//! The encoder probe with no OS (the recording slice's 4.3 and 4.4): what
//! its cache file holds and what changes it, the ladder of encoders a
//! recording tries, the box a too-large picture is fitted in, and the
//! judgments of each probe run's output.
//!
//! Only proven answers (yes or no) are kept; a "could not tell" run (a
//! timeout, an FFmpeg that died before writing) keeps the last answers and
//! is tried again at a trigger 5 minutes later. The file's I/O is the
//! workers' `record::probe`.

use serde::{Deserialize, Serialize};

use crate::record::args::{fit_into, shape_keys, EncodeFacts, SHAPE_CONTENT_US, SHAPE_START_US};
use crate::record::contract::{words_v, EncoderKind, KindFacts, ProbeKey, ProbeResult, Proven, ProvenBox};
use crate::record::timeline::Scan;
use crate::run::WallTime;
use crate::settings::RecordEncoder;

/// The cache file's version; another reads as empty.
pub const CACHE_VERSION: u32 = 1;

const MINUTE_MS: u64 = 60_000;
/// An encoder that failed at a real recording rests this long (compared at
/// the next start, no timer).
pub const COOLDOWN_MS: u64 = 5 * MINUTE_MS;
/// After this many such failures in a row it rests an hour, then doubling,
/// until a recording on it starts or Try again is pressed.
pub const FAILURES_TO_BACK_OFF: u8 = 3;
pub const BACKOFF_MS: u64 = 60 * MINUTE_MS;
/// A run that could not tell is tried again at the next trigger at least
/// this long after it.
pub const UNSURE_RETRY_MS: u64 = 5 * MINUTE_MS;

/// The box a size class is fitted in when its real size fails: inside
/// 4096 x 4096 and H.264 level 5.2's frame limits at the probe's rate.
const MAX_SIDE: u32 = 4096;
const MAX_MBS_FRAME: u64 = 36_864;
const MAX_MBS_SECOND: u64 = 2_073_600;

/// What the probe proved of one encoder, and the box it took per class.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindRecord {
    pub facts: KindFacts,
    pub boxes: Vec<ProvenBox>,
}

impl KindRecord {
    /// Whether recordings may use it: its colour, its stamps and its frames
    /// are right, and a box was proven.
    pub fn offered(&self) -> bool { offered(&self.facts) && !self.boxes.is_empty() }
}

/// A kind's facts that let a recording use it. (A kind that fails the
/// frame-rate check is not used: the bundled FFmpeg passes it, so the
/// explicit-`fps` chain the design keeps for an FFmpeg that fails it is not
/// built.)
fn offered(f: &KindFacts) -> bool {
    f.colour == Proven::Yes && f.vscfr == Proven::Yes && f.jitter == Proven::Yes
}

/// Whether every answer of a kind is proven, so it may be kept.
fn proven(f: &KindFacts) -> bool {
    [f.quality, f.forced_keys, f.vscfr, f.colour, f.jitter].iter().all(|p| *p != Proven::CouldNotTell)
}

/// The probe cache file, `<state>/probe/<run>.json`: what the probe
/// proved for its key, the real recordings' failures and rests, and what a
/// recording saw of the monitors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheFile {
    pub version: u32,
    pub key: Option<ProbeKey>,
    /// Each encoder tried, in the order a recording tries them.
    pub kinds: Vec<KindRecord>,
    /// The largest size class probed for the key: a larger one probes again.
    pub class: Option<(u32, u32)>,
    pub cooldown_until: Option<WallTime>,
    pub failures_in_a_row: u8,
    pub backoff_until: Option<WallTime>,
    pub unsure_in_a_row: u8,
    pub last_run: Option<WallTime>,
    /// The last recording that read the monitors: whether one in its picture
    /// had HDR on.
    pub hdr_seen: Option<bool>,
    /// The same recording's monitors sat on one of two identical cards.
    pub identical_cards: Option<bool>,
}

impl CacheFile {
    pub fn empty() -> CacheFile { CacheFile { version: CACHE_VERSION, ..CacheFile::default() } }

    /// The file's bytes; anything unreadable, or of another version, is the
    /// empty cache.
    pub fn parse(bytes: &[u8]) -> CacheFile {
        serde_json::from_slice::<CacheFile>(bytes).ok().filter(|f| f.version == CACHE_VERSION).unwrap_or_else(CacheFile::empty)
    }

    /// The first encoder recordings may use.
    pub fn best(&self) -> Option<&KindRecord> { self.kinds.iter().find(|k| k.offered()) }

    /// What the file says, for the loop.
    pub fn summary(&self) -> ProbeResult {
        let best = self.best();
        ProbeResult::Summary {
            per_kind: self.kinds.iter().map(|k| k.facts).collect(),
            best: best.map(|k| k.facts.kind),
            boxes: best.map(|k| k.boxes.clone()).unwrap_or_default(),
            cooldown_until: self.cooldown_until,
            failures_in_a_row: self.failures_in_a_row,
            backoff_until: self.backoff_until,
            unsure_in_a_row: self.unsure_in_a_row,
            last_run: self.last_run,
            hdr_seen: self.hdr_seen,
            identical_cards: self.identical_cards,
            fallback: None,
        }
    }

    /// Whether a trigger at `now` runs the probe for `key` at `class`: a
    /// key the answers are not for, a run that could not tell at least 5
    /// minutes ago, or a size class larger than any probed.
    pub fn needs_probe(&self, key: &ProbeKey, class: (u32, u32), now: WallTime) -> bool {
        if self.key.as_ref() != Some(key) { return true; }
        if self.unsure_in_a_row > 0 && self.last_run.is_none_or(|t| now.0 >= t.0.saturating_add(UNSURE_RETRY_MS)) {
            return true;
        }
        !self.class.is_some_and(|(w, h)| w >= class.0 && h >= class.1)
    }

    /// A run's answers for `key` at `class`, in candidate order: each
    /// proven kind's facts replace its last ones (and its box for the class
    /// joins its others); a kind that could not tell keeps its last answers
    /// and counts the run unsure. A new key starts from nothing.
    pub fn take_run(&mut self, key: &ProbeKey, class: (u32, u32), answers: &[(KindFacts, Option<ProvenBox>)],
                    now: WallTime) {
        if self.key.as_ref() != Some(key) {
            *self = CacheFile { hdr_seen: self.hdr_seen, identical_cards: self.identical_cards, ..CacheFile::empty() };
            self.key = Some(key.clone());
        }
        let mut unsure = false;
        for (facts, boxed) in answers {
            if !proven(facts) {
                unsure = true;
                continue;
            }
            let at = match self.kinds.iter().position(|k| k.facts.kind == facts.kind) {
                Some(at) => at,
                None => {
                    self.kinds.push(KindRecord { facts: *facts, boxes: Vec::new() });
                    self.kinds.len() - 1
                }
            };
            let record = &mut self.kinds[at];
            record.facts = *facts;
            match boxed {
                Some(b) => {
                    record.boxes.retain(|x| x.class != b.class);
                    record.boxes.push(*b);
                }
                None => record.boxes.clear(),
            }
        }
        self.unsure_in_a_row = if unsure { self.unsure_in_a_row.saturating_add(1) } else { 0 };
        self.last_run = Some(now);
        if !unsure {
            self.class = Some(self.class.map_or(class, |(w, h)| (w.max(class.0), h.max(class.1))));
        }
    }

    /// A real recording's encoder failure (sorted as the encoder's): five
    /// minutes' rest, and from the third in a row an hour, doubling.
    pub fn encoder_failed(&mut self, now: WallTime) {
        self.failures_in_a_row = self.failures_in_a_row.saturating_add(1);
        self.cooldown_until = Some(WallTime(now.0.saturating_add(COOLDOWN_MS)));
        if self.failures_in_a_row >= FAILURES_TO_BACK_OFF {
            let doublings = u32::from(self.failures_in_a_row - FAILURES_TO_BACK_OFF).min(16);
            self.backoff_until = Some(WallTime(now.0.saturating_add(BACKOFF_MS << doublings)));
        }
    }

    /// A recording started on the graphics card's encoder: the count and
    /// the rests end.
    pub fn encoder_worked(&mut self) {
        self.failures_in_a_row = 0;
        self.cooldown_until = None;
        self.backoff_until = None;
    }

    /// The Encoder row's Try again: the rests end and the next trigger
    /// probes again.
    pub fn try_again(&mut self) {
        self.encoder_worked();
        self.key = None;
        self.unsure_in_a_row = 0;
    }

    /// What a recording read of the monitors before its first spawn. `hdr`
    /// is `None` when it read no output description, which leaves the last
    /// reading.
    pub fn saw_monitors(&mut self, hdr: Option<bool>, identical_cards: bool) {
        if hdr.is_some() { self.hdr_seen = hdr; }
        self.identical_cards = Some(identical_cards);
    }
}

/// One rung of a recording's encoder ladder: the kind and what the probe
/// proved of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rung {
    pub kind: EncoderKind,
    pub proven: EncodeFacts,
}

/// The processor's encoder: always the last rung.
pub const CPU: Rung = Rung { kind: EncoderKind::Libx264, proven: EncodeFacts { by_quality: false, max: None } };

/// The encoders a recording starting at `now` tries, best first, from the
/// loop's newest `Summary` (none yet, or an encoder resting: the CPU). Auto
/// and Gpu take the proven graphics-card encoders; Cpu, or none proven,
/// the processor. A counted recording (one with a countdown) skips a kind
/// whose forced key frames were not proven. Each takes the best kind's box,
/// the largest picture proven for the largest class.
pub fn ladder(summary: Option<&ProbeResult>, setting: RecordEncoder, counted: bool, now: WallTime) -> Vec<Rung> {
    let Some(ProbeResult::Summary { per_kind, boxes, cooldown_until, backoff_until, .. }) = summary else {
        return vec![CPU];
    };
    let resting = [cooldown_until, backoff_until].iter().any(|t| t.is_some_and(|t| t > now));
    let max = boxes.iter().max_by_key(|b| u64::from(b.class.0) * u64::from(b.class.1)).map(|b| b.max);
    if setting == RecordEncoder::Cpu || resting || max.is_none() { return vec![CPU]; }
    let mut out: Vec<Rung> = per_kind.iter()
        .filter(|f| offered(f) && (!counted || f.forced_keys == Proven::Yes))
        .map(|f| Rung { kind: f.kind, proven: EncodeFacts { by_quality: f.quality == Proven::Yes, max } })
        .collect();
    out.push(CPU);
    out
}

/// The candidates on Windows, in order: each card's vendor encoder (NVIDIA
/// 0x10DE, AMD 0x1002, Intel 0x8086), then Media Foundation.
pub fn candidates(vendors: &[u32]) -> Vec<EncoderKind> {
    let mut out = Vec::new();
    for &vendor in vendors {
        let kind = match vendor {
            0x10DE => EncoderKind::H264Nvenc,
            0x1002 => EncoderKind::H264Amf,
            0x8086 => EncoderKind::H264Qsv,
            _ => continue,
        };
        if !out.contains(&kind) { out.push(kind); }
    }
    out.push(EncoderKind::H264Mf);
    out
}

/// The encoder's name in FFmpeg's `-encoders` list.
pub fn ffmpeg_name(kind: EncoderKind) -> &'static str {
    match kind {
        EncoderKind::Libx264 => "libx264",
        EncoderKind::H264Mf => "h264_mf",
        EncoderKind::H264Nvenc => "h264_nvenc",
        EncoderKind::H264Amf => "h264_amf",
        EncoderKind::H264Qsv => "h264_qsv",
        EncoderKind::H264Vaapi => "h264_vaapi",
        EncoderKind::H264Videotoolbox => "h264_videotoolbox",
    }
}

/// Whether one of FFmpeg's lists holds `name`: `-encoders` and `-filters`
/// put it after the flags (` V....D h264_mf ...`), `-bsfs` alone on its line.
pub fn lists_name(listing: &str, name: &str) -> bool {
    listing.lines().any(|l| {
        let mut words = l.split_whitespace();
        words.next() == Some(name) || words.next() == Some(name)
    })
}

/// Macroblocks a picture of `size` holds.
fn macroblocks((w, h): (u32, u32)) -> u64 { u64::from(w.div_ceil(16)) * u64::from(h.div_ceil(16)) }

/// The box tried when a class's real size fails: fitted by aspect inside
/// 4096 x 4096 and inside level 5.2's macroblocks per frame and per second
/// at `fps` (34,560 per frame at 60 fps).
pub fn fitted_box(class: (u32, u32), fps: u32) -> (u32, u32) {
    let limit = MAX_MBS_FRAME.min(MAX_MBS_SECOND / u64::from(fps.max(1)));
    let mut size = fit_into(class, (MAX_SIDE, MAX_SIDE)).unwrap_or(class);
    while macroblocks(size) > limit && size.0 > 16 && size.1 > 16 {
        let narrower = if size.0 >= size.1 { (size.0 - 16, size.1) } else { (size.0, size.1 - 16) };
        size = fit_into(size, narrower).unwrap_or(narrower);
    }
    size
}

/// The last value of `key=` in FFmpeg's `-progress` text.
pub fn progress_value(text: &str, key: &str) -> Option<u64> {
    text.lines().rev().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=')?.trim().parse().ok())
}

/// The quality test: High at least twice the lowest setting's size.
pub fn judge_quality(high: u64, lowest: u64) -> Proven {
    if high > 0 && lowest > 0 && high >= 2 * lowest { Proven::Yes } else { Proven::No }
}

/// The shape run's scan and `-progress` at `fps`: forced key frames (a key
/// packet on each go frame, in frame units) and VSCFR (the first packet at
/// 0.5 s within a frame, a packet on every frame of the content to within
/// one, none missing across the gap, and at least F - 1 duplicates there).
pub fn judge_shape(scan: &Scan, progress: &str, fps: u32) -> (Proven, Proven) {
    let Some(tb) = scan.video_tb else { return (Proven::No, Proven::No) };
    let mut frames: Vec<(i64, bool)> = scan.video.iter().map(|f| (tb.frame(f.pts, fps), f.key())).collect();
    frames.sort_unstable();
    let keys = shape_keys(fps).iter().all(|&k| frames.iter().any(|&(at, key)| key && at == k as i64));
    let f = i64::from(fps);
    let start = SHAPE_START_US * f / 1_000_000;
    let content = SHAPE_CONTENT_US * f / 1_000_000;
    let first_ok = frames.first().is_some_and(|&(at, _)| (at - start).abs() <= 1);
    let count_ok = (frames.len() as i64 - content).abs() <= 1;
    let whole = frames.windows(2).all(|w| w[1].0 - w[0].0 <= 1);
    let dups = progress_value(progress, "dup_frames").unwrap_or(0);
    let vscfr = first_ok && count_ok && whole && dups + 1 >= u64::from(fps);
    let yes = |b: bool| if b { Proven::Yes } else { Proven::No };
    (yes(keys), yes(vscfr))
}

/// The colour read's `trace_headers` lines: BT.709 primaries, transfer and
/// matrix, limited range.
pub fn judge_colour(said: &str) -> Proven {
    // `[trace_headers @ ..] <bit>  <name>  <bits> = <value>`
    let value = |name: &str| said.lines()
        .find(|l| l.split_whitespace().any(|w| w == name))
        .and_then(|l| l.rsplit('=').next()?.trim().parse::<u32>().ok());
    let want = [("colour_primaries", 1), ("transfer_characteristics", 1), ("matrix_coefficients", 1),
                ("video_full_range_flag", 0)];
    if want.iter().all(|&(name, v)| value(name) == Some(v)) { Proven::Yes } else { Proven::No }
}

/// The jitter run's `-progress`: frames out and none dropped.
pub fn judge_jitter(progress: &str) -> Proven {
    let ok = progress_value(progress, "frame").is_some_and(|f| f > 0) && progress_value(progress, "drop_frames") == Some(0);
    if ok { Proven::Yes } else { Proven::No }
}

/// The encoder's name as the Encoder row shows it.
pub fn kind_words(kind: EncoderKind) -> &'static str {
    match kind {
        EncoderKind::H264Nvenc => "NVIDIA",
        EncoderKind::H264Amf => "AMD",
        EncoderKind::H264Qsv => "Intel",
        EncoderKind::H264Mf => "Windows Media Foundation",
        EncoderKind::H264Vaapi => "VA-API",
        EncoderKind::H264Videotoolbox => "VideoToolbox",
        EncoderKind::Libx264 => "CPU",
    }
}

/// The Encoder row's subline: checking while the probe runs, the proven
/// graphics card's encoder, or the CPU.
pub fn encoder_line(summary: Option<&ProbeResult>, running: bool) -> String {
    match summary {
        _ if running => words_v::V_GPU_CHECKING.to_owned(),
        Some(ProbeResult::Summary { best: Some(kind), .. }) => words_v::V_GPU_KIND.replace("<kind>", kind_words(*kind)),
        _ => words_v::V_GPU_UNAVAILABLE.to_owned(),
    }
}

/// The Resolution row's note: what a recording larger than the best
/// encoder's box is scaled down to fit.
pub fn resolution_note(summary: Option<&ProbeResult>) -> Option<String> {
    let Some(ProbeResult::Summary { boxes, .. }) = summary else { return None };
    let b = boxes.iter().max_by_key(|b| u64::from(b.class.0) * u64::from(b.class.1))?;
    (b.max != b.class).then(|| words_v::V_SCALED_TO_BOX.replace("<w>", &b.max.0.to_string()).replace("<h>", &b.max.1.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::RecordArea;

    fn key(hardware: &str) -> ProbeKey {
        ProbeKey { stamp: [7; 32], area: RecordArea::Monitor, encoder: RecordEncoder::Auto, hardware: hardware.into(),
                   args_version: crate::record::args::ARGS_VERSION }
    }

    fn facts(kind: EncoderKind, all: Proven) -> KindFacts {
        KindFacts { kind, quality: all, forced_keys: all, vscfr: all, colour: all, jitter: all }
    }

    const CLASS: (u32, u32) = (2560, 1440);
    const T: WallTime = WallTime(1_000_000);

    fn proven_mf() -> CacheFile {
        let mut c = CacheFile::empty();
        c.take_run(&key("nvidia 1"), CLASS, &[(facts(EncoderKind::H264Nvenc, Proven::No), None),
                                              (facts(EncoderKind::H264Mf, Proven::Yes), Some(ProvenBox { class: CLASS, max: CLASS }))], T);
        c
    }

    #[test]
    fn only_proven_answers_are_kept_and_the_best_is_the_first_offered() {
        let c = proven_mf();
        assert_eq!(c.best().map(|k| k.facts.kind), Some(EncoderKind::H264Mf));
        assert_eq!(c.kinds.len(), 2, "a proven no is kept too");
        assert!(!c.needs_probe(&key("nvidia 1"), CLASS, T));
        // a run that could not tell keeps the last answers and retries 5 minutes on
        let mut later = c.clone();
        later.take_run(&key("nvidia 1"), CLASS, &[(facts(EncoderKind::H264Mf, Proven::CouldNotTell), None)], T);
        assert_eq!(later.kinds, c.kinds);
        assert_eq!(later.unsure_in_a_row, 1);
        assert!(!later.needs_probe(&key("nvidia 1"), CLASS, WallTime(T.0 + UNSURE_RETRY_MS - 1)));
        assert!(later.needs_probe(&key("nvidia 1"), CLASS, WallTime(T.0 + UNSURE_RETRY_MS)));
        // any proven answer resets the count
        later.take_run(&key("nvidia 1"), CLASS, &[(facts(EncoderKind::H264Mf, Proven::Yes), Some(ProvenBox { class: CLASS, max: CLASS }))], T);
        assert_eq!(later.unsure_in_a_row, 0);
    }

    #[test]
    fn a_new_key_or_a_larger_class_probes_again_and_a_smaller_one_does_not() {
        let c = proven_mf();
        assert!(c.needs_probe(&key("nvidia 2, a new driver"), CLASS, T));
        let mut other_stamp = key("nvidia 1");
        other_stamp.stamp = [8; 32];
        assert!(c.needs_probe(&other_stamp, CLASS, T), "a new bundled FFmpeg");
        let mut builder = key("nvidia 1");
        builder.args_version += 1;
        assert!(c.needs_probe(&builder, CLASS, T), "a new argument builder");
        assert!(c.needs_probe(&key("nvidia 1"), (3640, 2241), T), "All monitors' desktop");
        assert!(!c.needs_probe(&key("nvidia 1"), (1920, 1080), T));
        // a new key keeps what recordings saw, nothing else
        let mut c = c;
        c.saw_monitors(Some(true), false);
        c.encoder_failed(T);
        c.take_run(&key("nvidia 2"), CLASS, &[], T);
        assert_eq!((c.kinds.len(), c.hdr_seen, c.failures_in_a_row), (0, Some(true), 0));
    }

    #[test]
    fn an_unreadable_or_older_cache_is_empty_and_the_file_round_trips() {
        assert_eq!(CacheFile::parse(b"{ not json"), CacheFile::empty());
        assert_eq!(CacheFile::parse(br#"{"version":99}"#), CacheFile::empty());
        let c = proven_mf();
        assert_eq!(CacheFile::parse(&serde_json::to_vec(&c).unwrap()), c);
    }

    #[test]
    fn the_ladder_takes_proven_encoders_then_the_cpu() {
        let c = proven_mf();
        let summary = c.summary();
        let rungs = ladder(Some(&summary), RecordEncoder::Auto, false, T);
        assert_eq!(rungs, [Rung { kind: EncoderKind::H264Mf, proven: EncodeFacts { by_quality: true, max: Some(CLASS) } }, CPU]);
        assert_eq!(ladder(Some(&summary), RecordEncoder::Gpu, false, T)[0].kind, EncoderKind::H264Mf);
        assert_eq!(ladder(Some(&summary), RecordEncoder::Cpu, false, T), [CPU]);
        assert_eq!(ladder(None, RecordEncoder::Auto, false, T), [CPU], "no answer yet");
        // a kind without proven forced keys: a counted recording uses the CPU
        let mut no_keys = c.clone();
        no_keys.kinds[1].facts.forced_keys = Proven::No;
        let s = no_keys.summary();
        assert_eq!(ladder(Some(&s), RecordEncoder::Auto, true, T), [CPU]);
        assert_eq!(ladder(Some(&s), RecordEncoder::Auto, false, T).len(), 2);
        // quality not proven: by the bitrate table
        let mut by_rate = c.clone();
        by_rate.kinds[1].facts.quality = Proven::No;
        assert!(!ladder(Some(&by_rate.summary()), RecordEncoder::Auto, false, T)[0].proven.by_quality);
        // wrong colour: never offered
        let mut grey = c;
        grey.kinds[1].facts.colour = Proven::No;
        assert_eq!(grey.best(), None);
        assert_eq!(ladder(Some(&grey.summary()), RecordEncoder::Auto, false, T), [CPU]);
    }

    #[test]
    fn encoder_failures_rest_five_minutes_then_back_off_doubling_until_a_start_works() {
        let mut c = proven_mf();
        c.encoder_failed(T);
        let s = c.summary();
        assert_eq!(ladder(Some(&s), RecordEncoder::Auto, false, WallTime(T.0 + COOLDOWN_MS - 1)), [CPU]);
        assert_eq!(ladder(Some(&s), RecordEncoder::Auto, false, WallTime(T.0 + COOLDOWN_MS)).len(), 2);
        c.encoder_failed(T);
        assert_eq!(c.backoff_until, None);
        c.encoder_failed(T);
        assert_eq!(c.backoff_until, Some(WallTime(T.0 + BACKOFF_MS)));
        c.encoder_failed(T);
        assert_eq!(c.backoff_until, Some(WallTime(T.0 + 2 * BACKOFF_MS)));
        c.encoder_worked();
        assert_eq!((c.failures_in_a_row, c.cooldown_until, c.backoff_until), (0, None, None));
        c.encoder_failed(T);
        c.try_again();
        assert!(c.needs_probe(&key("nvidia 1"), CLASS, T) && c.cooldown_until.is_none());
    }

    #[test]
    fn hdr_seen_is_left_by_a_recording_that_read_no_monitors() {
        let mut c = CacheFile::empty();
        c.saw_monitors(Some(true), false);
        c.saw_monitors(None, true);
        let ProbeResult::Summary { hdr_seen, identical_cards, .. } = c.summary() else { panic!() };
        assert_eq!((hdr_seen, identical_cards), (Some(true), Some(true)));
    }

    #[test]
    fn candidates_follow_the_cards_vendors_then_media_foundation() {
        assert_eq!(candidates(&[0x10DE]), [EncoderKind::H264Nvenc, EncoderKind::H264Mf]);
        assert_eq!(candidates(&[0x8086, 0x10DE, 0x10DE, 0x1414]),
                   [EncoderKind::H264Qsv, EncoderKind::H264Nvenc, EncoderKind::H264Mf]);
        assert_eq!(candidates(&[]), [EncoderKind::H264Mf]);
        let listing = " V....D libx264              libx264 H.264\n V....D h264_mf              H264 via MediaFoundation";
        assert!(lists_name(listing, "h264_mf") && !lists_name(listing, "h264_nvenc"));
        assert!(lists_name("Bitstream filters:\nh264_metadata\nnoise\n", "noise"));
        assert!(lists_name(" TS. noise             V->V       (null)", "noise"));
        assert!(!lists_name(" TS. noise             V->V       (null)", "V->V"));
    }

    #[test]
    fn the_fitted_box_keeps_inside_4096_and_level_5_2() {
        assert_eq!(fitted_box((3640, 2241), 60), (3640, 2241), "fits already");
        assert_eq!(fitted_box((5120, 1440), 60), (4096, 1152));
        let square = fitted_box((4096, 4096), 60);
        assert!(macroblocks(square) <= 34_560 && square.0 == square.1, "{square:?}");
        let tall = fitted_box((1080, 5760), 60);
        assert!(tall.1 <= 4096 && macroblocks(tall) <= 34_560, "{tall:?}");
        assert!(macroblocks(fitted_box((8192, 8192), 30)) <= 36_864);
    }

    #[test]
    fn the_runs_are_judged_by_their_output() {
        use crate::record::timeline::Scan;
        assert_eq!(judge_quality(24_732_583, 451_644), Proven::Yes);
        assert_eq!(judge_quality(4_000_000, 2_500_000), Proven::No);
        assert_eq!(judge_quality(0, 0), Proven::No);
        assert_eq!(judge_jitter("frame=1199\ndup_frames=0\ndrop_frames=0\nprogress=end\n"), Proven::Yes);
        assert_eq!(judge_jitter("frame=1199\ndrop_frames=3\n"), Proven::No);
        // the colour lines as 7.1.2's trace_headers prints them
        let good = "[trace_headers @ 0000018c363e23c0] 98          video_full_range_flag                                       0 = 0\n\
                    [trace_headers @ 0000018c363e23c0] 100         colour_primaries                                     00000001 = 1\n\
                    [trace_headers @ 0000018c363e23c0] 108         transfer_characteristics                             00000001 = 1\n\
                    [trace_headers @ 0000018c363e23c0] 116         matrix_coefficients                                  00000001 = 1";
        assert_eq!(judge_colour(good), Proven::Yes);
        let bt601 = good.replace("colour_primaries                                     00000001 = 1",
                                 "colour_primaries                                     00000110 = 6");
        assert_eq!(judge_colour(&bt601), Proven::No);
        assert_eq!(judge_colour("video_signal_type_present_flag 0 = 0"), Proven::No);
        // a shape run as h264_mf wrote it: 0.5 s late, the gap filled, keys on 60, 121 and 182
        let mut text = String::from("#tb 0: 1/1000\n#media_type 0: video\n");
        for n in 30..299u64 {
            let ms = (n * 1000 + 30) / 60;
            let key = n == 30 || shape_keys(60).contains(&n);
            text.push_str(&format!("0, {ms}, {ms}, 16, 100, 0x1{}\n", if key { "" } else { ", F=0x0" }));
        }
        let scan = Scan::read(&text).unwrap();
        assert_eq!(judge_shape(&scan, "dup_frames=59\n", 60), (Proven::Yes, Proven::Yes));
        assert_eq!(judge_shape(&scan, "dup_frames=10\n", 60).1, Proven::No, "the gap was not filled");
        let late: String = text.lines().filter(|l| !l.starts_with("0, 1000,")).map(|l| format!("{l}\n")).collect();
        let late = Scan::read(&late).unwrap();
        assert_eq!(judge_shape(&late, "dup_frames=59\n", 60), (Proven::No, Proven::No), "the key on frame 60 missing");
    }

    #[test]
    fn the_rows_say_what_the_summary_says() {
        let c = proven_mf();
        assert_eq!(encoder_line(Some(&c.summary()), false), "Graphics card (Windows Media Foundation)");
        assert_eq!(encoder_line(Some(&c.summary()), true), "Checking the graphics card...");
        assert_eq!(encoder_line(None, false), "Graphics card unavailable here, using CPU");
        assert_eq!(resolution_note(Some(&c.summary())), None, "the real size was proven");
        let mut fitted = c;
        fitted.kinds[1].boxes = vec![ProvenBox { class: (5120, 1440), max: (4096, 1152) }];
        assert_eq!(resolution_note(Some(&fitted.summary())).as_deref(),
                   Some("Recordings larger than 4096 x 1152 are scaled down to fit the graphics card's encoder"));
    }
}
