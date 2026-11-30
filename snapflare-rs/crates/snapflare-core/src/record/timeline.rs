//! A recording's timeline, read only from packet scans.
//!
//! Each part is its own file on its own base, so nothing here asks where a
//! file "starts". The packet scan (`ffmpeg -copyts ... -f framecrc`, built by
//! `args::ScanArgs`) is the only source of facts: a part's kept packets, its
//! length in whole frames, the key packet the countdown is cut at and how
//! long its sound runs. The same scan of a finished file is how every
//! output is judged, never FFmpeg's exit code.
//!
//! All the arithmetic is on integers: stamps are counted in each stream's
//! own time base, frames on the 1/F grid, and seconds are only ever text.

use std::collections::BTreeMap;
use std::time::Duration;

/// One stream's time base, `num/den` seconds per tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeBase {
    pub num: i64,
    pub den: i64,
}

impl TimeBase {
    /// The frame on the 1/`fps` grid a stamp falls on: round(t x tb x F),
    /// halves rounded up.
    pub fn frame(self, t: i64, fps: u32) -> i64 {
        let top = i128::from(t) * i128::from(self.num) * i128::from(fps);
        let den = i128::from(self.den);
        // floor((2 x top + den) / (2 x den)) rounds half up, below zero too.
        to_i64((2 * top + den).div_euclid(2 * den))
    }

    /// A stamp in nanoseconds, rounded down.
    pub fn ns(self, t: i64) -> i128 {
        (i128::from(t) * i128::from(self.num) * 1_000_000_000).div_euclid(i128::from(self.den))
    }

    /// A stamp as seconds to 6 decimals (rounded to the nearest
    /// microsecond, halves up), the form a concat list and a graph take.
    pub fn secs_text(self, t: i64) -> String {
        micros_text(round_div(i128::from(t) * i128::from(self.num) * 1_000_000, i128::from(self.den)))
    }
}

fn to_i64(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX })
}

/// `a / b` rounded to the nearest, halves up (`b` above zero).
fn round_div(a: i128, b: i128) -> i128 {
    (2 * a + b).div_euclid(2 * b)
}

/// Microseconds as seconds with 6 decimals: `3016666` is `3.016666`.
pub fn micros_text(us: i128) -> String {
    let sign = if us < 0 { "-" } else { "" };
    let us = us.unsigned_abs();
    format!("{sign}{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// `frames / fps` seconds as text, 6 decimals: a whole-frame length.
pub fn frames_text(frames: u64, fps: u32) -> String {
    micros_text(round_div(i128::from(frames) * 1_000_000, i128::from(fps)))
}

/// The countdown's go on the frame grid: ceil(go x F), the first frame at
/// or after it.
pub fn go_frame(go: Duration, fps: u32) -> u64 {
    let top = go.as_nanos() * u128::from(fps);
    u64::try_from(top.div_ceil(1_000_000_000)).unwrap_or(u64::MAX)
}

/// The go as `-force_key_frames` takes it: the grid time floored to the
/// microsecond, so 181/60 is `3.016666` (the encoder keys the first frame at
/// or above the written time, and `3.016667` would miss frame 181).
pub fn go_key_text(go: Duration, fps: u32) -> String {
    let frame = go_frame(go, fps);
    micros_text((i128::from(frame) * 1_000_000).div_euclid(i128::from(fps)))
}

// ---- The scan ------------------------------------------------------------------

/// What one stream carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Video,
    Audio,
    Other,
}

/// One packet line of a framecrc scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub stream: u32,
    pub dts: i64,
    pub pts: i64,
    pub duration: i64,
    pub size: u64,
    pub crc: u32,
    /// `AV_PKT_FLAG_*`; a line with no `F=` field is a key packet.
    pub flags: u32,
}

/// A key frame.
pub const FLAG_KEY: u32 = 0x1;
/// A packet the demuxer says to drop (an MP4 edit list hides it).
pub const FLAG_DISCARD: u32 = 0x4;

impl Packet {
    pub fn key(&self) -> bool { self.flags & FLAG_KEY != 0 }
    pub fn discard(&self) -> bool { self.flags & FLAG_DISCARD != 0 }
}

/// One line of a scan, by what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// `#tb <s>: <num>/<den>`
    Tb { stream: u32, tb: TimeBase },
    /// `#media_type <s>: video|audio|...`
    Media { stream: u32, media: Media },
    Packet(Packet),
    /// Any other header line, or a blank one.
    Other,
}

/// Why a scan could not be read. The part goes to the raw-MKV end state; a
/// bad line is never a panic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanError {
    /// A line that fits none of the forms, with its number from 1.
    BadLine { line: usize },
    /// A packet of a stream whose time base or media type never came.
    UnknownStream { line: usize, stream: u32 },
}

/// One line of a framecrc scan, by position: stream, dts, pts, duration,
/// size and crc; then an optional `F=0x<hex>`; everything from an `S=`
/// field to the end is side data, skipped (7.1.2 writes `S=1, 10`, 8.1.1
/// `S=1, Skip Samples, 10, 0x00240004`). `None` for a line that fits no form.
pub fn parse_line(line: &str) -> Option<Line> {
    let line = line.trim_end_matches(['\r', '\n']);
    if let Some(head) = line.strip_prefix('#') {
        if let Some(rest) = head.strip_prefix("tb ") {
            let (stream, tb) = rest.split_once(": ")?;
            let (num, den) = tb.trim().split_once('/')?;
            let tb = TimeBase { num: num.parse().ok()?, den: den.parse().ok()? };
            if tb.num <= 0 || tb.den <= 0 { return None; }
            return Some(Line::Tb { stream: stream.parse().ok()?, tb });
        }
        if let Some(rest) = head.strip_prefix("media_type ") {
            let (stream, kind) = rest.split_once(": ")?;
            let media = match kind.trim() { "video" => Media::Video, "audio" => Media::Audio, _ => Media::Other };
            return Some(Line::Media { stream: stream.parse().ok()?, media });
        }
        return Some(Line::Other);
    }
    if line.trim().is_empty() { return Some(Line::Other); }
    let mut fields = line.split(',').map(str::trim);
    let mut next_int = || fields.next().and_then(|f| f.parse::<i64>().ok());
    let stream = u32::try_from(next_int()?).ok()?;
    let dts = next_int()?;
    let pts = next_int()?;
    let duration = next_int()?;
    let size = u64::try_from(next_int()?).ok()?;
    let crc = u32::from_str_radix(fields.next()?.strip_prefix("0x")?, 16).ok()?;
    let mut flags = FLAG_KEY;
    for field in fields {
        if field.starts_with("S=") { break; }
        let hex = field.strip_prefix("F=0x")?;
        flags = u32::from_str_radix(hex, 16).ok()?;
    }
    Some(Line::Packet(Packet { stream, dts, pts, duration, size, crc, flags }))
}

/// One video packet as the timeline keeps it, in decode order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub dts: i64,
    pub pts: i64,
    pub crc: u32,
    pub flags: u32,
}

impl Frame {
    pub fn key(&self) -> bool { self.flags & FLAG_KEY != 0 }
}

/// What an audio stream's packets add up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    pub tb: TimeBase,
    pub count: u64,
    pub first_pts: i64,
    /// The largest pts plus duration.
    pub end: i64,
    /// A packet flagged discard at pts 0 or later (only the AAC priming
    /// packet, below 0, may be).
    pub late_discard: bool,
}

/// A whole scan, read line by line: the first video stream's packets in
/// decode order and each audio stream's totals. Nothing else is kept.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    tbs: BTreeMap<u32, TimeBase>,
    media: BTreeMap<u32, Media>,
    video_stream: Option<u32>,
    pub video_tb: Option<TimeBase>,
    pub video: Vec<Frame>,
    /// Audio streams by stream number, in stream order.
    pub sound: BTreeMap<u32, Sound>,
    lines: usize,
}

impl Scan {
    pub fn new() -> Self { Self::default() }

    /// A whole scan's text.
    pub fn read(text: &str) -> Result<Scan, ScanError> {
        let mut scan = Scan::new();
        for line in text.lines() {
            scan.feed(line)?;
        }
        Ok(scan)
    }

    /// The next line of the scan.
    pub fn feed(&mut self, line: &str) -> Result<(), ScanError> {
        self.lines += 1;
        let at = self.lines;
        match parse_line(line).ok_or(ScanError::BadLine { line: at })? {
            Line::Tb { stream, tb } => { self.tbs.insert(stream, tb); }
            Line::Media { stream, media } => {
                self.media.insert(stream, media);
                if media == Media::Video && self.video_stream.is_none() {
                    self.video_stream = Some(stream);
                }
            }
            Line::Other => {}
            Line::Packet(p) => {
                let unknown = ScanError::UnknownStream { line: at, stream: p.stream };
                let (Some(&tb), Some(&media)) = (self.tbs.get(&p.stream), self.media.get(&p.stream)) else {
                    return Err(unknown);
                };
                if media == Media::Video && self.video_stream == Some(p.stream) {
                    self.video_tb = Some(tb);
                    self.video.push(Frame { dts: p.dts, pts: p.pts, crc: p.crc, flags: p.flags });
                } else if media == Media::Audio {
                    let end = p.pts.saturating_add(p.duration);
                    let s = self.sound.entry(p.stream)
                        .or_insert(Sound { tb, count: 0, first_pts: p.pts, end, late_discard: false });
                    s.count += 1;
                    s.end = s.end.max(end);
                    s.late_discard |= p.discard() && p.pts >= 0;
                }
            }
        }
        Ok(())
    }
}

// ---- A part's facts ---------------------------------------------------------------

/// Why a part's scan gives no usable timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactsError {
    /// The first video packet is not a key frame.
    FirstNotKey,
    /// Two kept packets fall on one frame, or one falls before the first.
    NotOnGrid,
}

/// What a part's scan says, per 4.11 rule 4, with `F` the frame rate and
/// `tb` the video time base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartFacts {
    pub fps: u32,
    pub tb: TimeBase,
    /// E: the kept packets are the first `kept` in decode order.
    pub kept: usize,
    /// P0, the first video packet's pts.
    pub p0: i64,
    /// Pmax, the largest kept pts.
    pub pmax: i64,
    /// N, the part's length in whole frames.
    pub frames: u64,
    /// K, the pts of the key packet the part is cut at (P0 when uncut).
    pub k: i64,
    /// c, the frames cut from the head.
    pub cut: u64,
    /// The first pts of each audio stream, in stream order, with its time
    /// base.
    pub sound: Vec<(TimeBase, i64)>,
}

impl PartFacts {
    /// N - c, the frames the part keeps.
    pub fn kept_frames(&self) -> u64 { self.frames - self.cut }

    /// C: what the cut drops, in the video time base (K - P0).
    pub fn cut_ticks(&self) -> i64 { self.k - self.p0 }

    /// The concat list's `inpoint`: P0 in seconds.
    pub fn inpoint_text(&self) -> String { self.tb.secs_text(self.p0) }

    /// The concat list's `duration`: N / F.
    pub fn duration_text(&self) -> String { frames_text(self.frames, self.fps) }

    /// S, the kept video start in seconds (K).
    pub fn start_text(&self) -> String { self.tb.secs_text(self.k) }

    /// D = (N - c) / F, the kept length in seconds.
    pub fn length_text(&self) -> String { frames_text(self.kept_frames(), self.fps) }

    /// S + D in seconds: where the part's audio trim ends.
    pub fn end_text(&self) -> String {
        let start = round_div(i128::from(self.k) * i128::from(self.tb.num) * 1_000_000, i128::from(self.tb.den));
        let length = round_div(i128::from(self.kept_frames()) * 1_000_000, i128::from(self.fps));
        micros_text(start + length)
    }
}

/// A part's facts from its scan (4.11 rule 4). `go` is the countdown's go
/// on the part's own base (part 1 only), `suspended_at` where a part that
/// ended at a sleep stops counting. `Ok(None)` when nothing is kept: no
/// video packet, or none before the sleep, so the part is dropped from the
/// join.
pub fn part_facts(scan: &Scan, fps: u32, go: Option<Duration>, suspended_at: Option<Duration>)
    -> Result<Option<PartFacts>, FactsError>
{
    let (Some(tb), Some(first)) = (scan.video_tb, scan.video.first()) else { return Ok(None) };
    if !first.key() { return Err(FactsError::FirstNotKey); }
    let video = &scan.video;
    let frame = |f: &Frame| tb.frame(f.pts, fps);

    // E: the first packet at or after the sleep, else every packet.
    let mut kept = match suspended_at {
        Some(at) => {
            let at = i128::try_from(at.as_nanos()).unwrap_or(i128::MAX);
            video.iter().position(|f| tb.ns(f.pts) >= at).unwrap_or(video.len())
        }
        None => video.len(),
    };
    if kept == 0 { return Ok(None); }

    let p0 = first.pts;
    let f0 = frame(first);
    // The kept frames must be f0 to frame(Pmax) once each; a hole moves E
    // back to the first packet at or after the missing frame, and again.
    let pmax = loop {
        let pmax = video[..kept].iter().map(|f| f.pts).max().unwrap_or(p0);
        let span = usize::try_from(tb.frame(pmax, fps) - f0 + 1).map_err(|_| FactsError::NotOnGrid)?;
        let mut seen = vec![false; span];
        for f in &video[..kept] {
            let at = usize::try_from(frame(f) - f0).map_err(|_| FactsError::NotOnGrid)?;
            if std::mem::replace(&mut seen[at], true) { return Err(FactsError::NotOnGrid); }
        }
        let Some(missing) = seen.iter().position(|s| !s) else { break pmax };
        let missing = f0 + i64::try_from(missing).unwrap_or(i64::MAX);
        kept = video[..kept].iter().position(|f| frame(f) >= missing).unwrap_or(kept);
    };
    let frames = u64::try_from(tb.frame(pmax, fps) - f0 + 1).unwrap_or(0);

    // K: the first kept key packet on or after the go frame.
    let k = go.and_then(|go| {
        let go = i64::try_from(go_frame(go, fps)).unwrap_or(i64::MAX);
        video[..kept].iter().find(|f| f.key() && frame(f) >= go).map(|f| f.pts)
    }).unwrap_or(p0);
    let cut = u64::try_from(tb.frame(k, fps) - f0).unwrap_or(0);
    let sound = scan.sound.values().map(|s| (s.tb, s.first_pts)).collect();
    Ok(Some(PartFacts { fps, tb, kept, p0, pmax, frames, k, cut, sound }))
}

// ---- Judging outputs ---------------------------------------------------------------

/// The output rule a file broke (4.11 rule 9, and rule 5 for a cut copy).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// FFmpeg's stderr names an existing file or a timestamp rewrite.
    Stderr(String),
    NoVideo,
    /// The first video packet is not a key at pts 0.
    FirstPacket,
    /// A video packet, or an audio packet at pts 0 or later, is flagged
    /// discard.
    Discard,
    /// The video dts do not strictly increase.
    Dts,
    /// The video packet count is not the parts' kept frames.
    Count { got: u64, want: u64 },
    /// A frame number is outside its part's window, or used twice.
    Window,
    /// The audio ends more than 50 ms from the video.
    AudioEnd,
    /// A GIF's frame count is not within one of its length times its rate.
    GifFrames { got: u64 },
    /// A cut copy's packets are not the part's first `E`.
    CutPackets,
}

/// The lines in FFmpeg's stderr that fail an output whatever the file holds.
fn stderr_rule(stderr: &str) -> Result<(), Broken> {
    match stderr.lines().find(|l| l.contains("already exists") || l.contains("Non-monotonic")) {
        Some(line) => Err(Broken::Stderr(line.trim().to_owned())),
        None => Ok(()),
    }
}

/// The video rules every output shares: a key first at pts 0, nothing
/// flagged discard but the AAC priming, dts strictly increasing.
fn common_rules(scan: &Scan) -> Result<TimeBase, Broken> {
    let (Some(tb), Some(first)) = (scan.video_tb, scan.video.first()) else { return Err(Broken::NoVideo) };
    if !first.key() || first.pts != 0 { return Err(Broken::FirstPacket); }
    if scan.video.iter().any(|f| f.flags & FLAG_DISCARD != 0) || scan.sound.values().any(|s| s.late_discard) {
        return Err(Broken::Discard);
    }
    if scan.video.windows(2).any(|w| w[1].dts <= w[0].dts) { return Err(Broken::Dts); }
    Ok(tb)
}

/// A finish's or a batch's output (rule 9): `parts` holds each part's kept
/// frame count in part order, `fps` the recording's rate.
pub fn judge_output(scan: &Scan, stderr: &str, parts: &[u64], fps: u32) -> Result<(), Broken> {
    stderr_rule(stderr)?;
    let tb = common_rules(scan)?;
    let want: u64 = parts.iter().sum();
    let got = scan.video.len() as u64;
    if got != want { return Err(Broken::Count { got, want }); }
    // Each part's packets land in its own window of frame numbers, and
    // together they cover 0 to want - 1 once each.
    let mut seen = vec![false; scan.video.len()];
    let mut windows = parts.iter().scan(0u64, |start, &n| { let w = (*start, *start + n); *start += n; Some(w) })
        .flat_map(|(start, end)| (start..end).map(move |_| (start, end)));
    for f in &scan.video {
        let (start, end) = windows.next().ok_or(Broken::Window)?;
        let at = u64::try_from(tb.frame(f.pts, fps)).map_err(|_| Broken::Window)?;
        if at < start || at >= end { return Err(Broken::Window); }
        let at = usize::try_from(at).map_err(|_| Broken::Window)?;
        if std::mem::replace(&mut seen[at], true) { return Err(Broken::Window); }
    }
    // The audio ends within 50 ms of the video's last frame.
    let video_end = i128::from(want) * 1_000_000_000 / i128::from(fps);
    if scan.sound.values().any(|s| (s.tb.ns(s.end) - video_end).abs() > 50_000_000) {
        return Err(Broken::AudioEnd);
    }
    Ok(())
}

/// A GIF from the work file (rule 9's GIF rules): its frame count within
/// one of the kept length (`kept` frames at `fps`) times `gif_fps`.
pub fn judge_gif(scan: &Scan, stderr: &str, kept: u64, fps: u32, gif_fps: u32) -> Result<(), Broken> {
    stderr_rule(stderr)?;
    common_rules(scan)?;
    let mut pts: Vec<i64> = scan.video.iter().map(|f| f.pts).collect();
    pts.sort_unstable();
    if pts.windows(2).any(|w| w[0] == w[1]) { return Err(Broken::Window); }
    let got = scan.video.len() as u64;
    let spread = (i128::from(got) * i128::from(fps) - i128::from(kept) * i128::from(gif_fps)).abs();
    if spread > i128::from(fps) { return Err(Broken::GifFrames { got }); }
    Ok(())
}

/// A sleeping part's cut copy (rule 5): exactly `kept` video packets, each
/// equal in dts, pts and CRC to the same packet of the part's scan, the
/// first a key.
pub fn judge_cut(part: &Scan, cut: &Scan, stderr: &str, kept: usize) -> Result<(), Broken> {
    stderr_rule(stderr)?;
    if cut.video.len() != kept || part.video.len() < kept { return Err(Broken::CutPackets); }
    if !cut.video.first().is_some_and(Frame::key) { return Err(Broken::CutPackets); }
    let same = |a: &Frame, b: &Frame| a.dts == b.dts && a.pts == b.pts && a.crc == b.crc;
    if cut.video.iter().zip(&part.video).any(|(a, b)| !same(a, b)) { return Err(Broken::CutPackets); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: TimeBase = TimeBase { num: 1, den: 1000 };

    /// 8.1.1's scan of a 30 fps veryfast part with FLAC sound in an MKV.
    const MKV_8_1_1: &str = "\
#extradata 0:       44, 0x1a720e54
#extradata 1:       34, 0x9c070bd3
#software: Lavf62.12.101
#tb 0: 1/1000
#media_type 0: video
#codec_id 0: h264
#dimensions 0: 160x120
#sar 0: 1/1
#tb 1: 1/1000
#media_type 1: audio
#codec_id 1: flac
#sample_rate 1: 48000
#channel_layout_name 1: mono
0,        -67,          0,       33,     2870, 0xf8f426f7
1,          0,          0,       96,     1260, 0x121d48ea
0,        -34,        133,       33,     1011, 0x0eb0fa5b, F=0x0
0,          0,         67,       33,      424, 0x00bbd216, F=0x0
";

    #[test]
    fn packet_lines_are_read_by_position_from_both_builds() {
        let plain = parse_line("0,        -67,          0,       33,     2870, 0xf8f426f7");
        assert_eq!(plain, Some(Line::Packet(Packet { stream: 0, dts: -67, pts: 0, duration: 33, size: 2870,
                                                     crc: 0xf8f4_26f7, flags: FLAG_KEY })));
        let flagged = parse_line("0,        -34,        133,       33,     1011, 0x0eb0fa5b, F=0x0");
        assert!(matches!(flagged, Some(Line::Packet(p)) if p.flags == 0 && !p.key()));
        // 8.1.1's side data names its type; 7.1.2's does not.
        for line in ["1,      -1024,      -1024,     1024,      212, 0x249f66aa, F=0x5, S=1, Skip Samples,       10, 0x00240004",
                     "1,      -1024,      -1024,     1024,      212, 0x249f66aa, F=0x5, S=1,       10"] {
            let Some(Line::Packet(p)) = parse_line(line) else { panic!("{line}") };
            assert!(p.key() && p.discard() && p.pts == -1024, "{line}");
        }
        assert_eq!(parse_line("#tb 1: 1/48000"), Some(Line::Tb { stream: 1, tb: TimeBase { num: 1, den: 48000 } }));
        assert_eq!(parse_line("#media_type 0: video"), Some(Line::Media { stream: 0, media: Media::Video }));
        assert_eq!(parse_line("#software: Lavf62.12.101"), Some(Line::Other));
        assert_eq!(parse_line(""), Some(Line::Other));
    }

    #[test]
    fn lines_that_fit_no_form_are_errors_never_panics() {
        for bad in ["0, 1, 2", "0, 1, 2, 3, 4, f8f426f7", "x, 1, 2, 3, 4, 0x1", "0, 1, 2, 3, -4, 0x1",
                    "0, 1, 2, 3, 4, 0x1, G=1", "0, 1, 2, 3, 4, 0x1, F=zz", "#tb 0: 1/0", "#tb 0 1/1000",
                    "0,,,,,", "\u{e9}", "0, 1, 2, 3, 4, 0x1ffffffff"] {
            assert_eq!(parse_line(bad), None, "{bad}");
        }
        assert_eq!(Scan::read("0, 0, 0, 1, 1, 0x1").err(), Some(ScanError::UnknownStream { line: 1, stream: 0 }));
        assert_eq!(Scan::read("#tb 0: 1/1000\n#media_type 0: video\nnope").err(), Some(ScanError::BadLine { line: 3 }));
        // Every prefix of a real scan's lines reads or fails cleanly.
        let all: String = MKV_8_1_1.lines().collect::<Vec<_>>().join("\n");
        for cut in 0..all.len() {
            if all.is_char_boundary(cut) { let _ = Scan::read(&all[..cut]); }
        }
    }

    #[test]
    fn a_scan_keeps_the_video_in_decode_order_and_the_sound_totals() {
        let scan = Scan::read(MKV_8_1_1).unwrap();
        assert_eq!(scan.video_tb, Some(MS));
        assert_eq!(scan.video.iter().map(|f| f.pts).collect::<Vec<_>>(), [0, 133, 67]);
        let sound = scan.sound[&1];
        assert_eq!((sound.count, sound.first_pts, sound.end, sound.late_discard), (1, 0, 96, false));
    }

    #[test]
    fn the_grid_and_its_text_are_exact() {
        let us = TimeBase { num: 1, den: 1_000_000 };
        assert_eq!(MS.frame(3017, 60), 181);
        assert_eq!(MS.frame(3008, 60), 180);
        assert_eq!(MS.frame(-17, 30), -1, "half rounds up below zero too");
        assert_eq!(us.frame(800_000, 60), 48);
        assert_eq!(go_frame(Duration::from_millis(3000), 60), 180);
        assert_eq!(go_frame(Duration::from_micros(3_008_300), 60), 181);
        assert_eq!(go_key_text(Duration::from_micros(3_008_300), 60), "3.016666");
        assert_eq!(go_key_text(Duration::from_secs(3), 60), "3.000000");
        assert_eq!(MS.secs_text(800), "0.800000");
        assert_eq!(frames_text(181, 60), "3.016667");
        assert_eq!(micros_text(-21_000), "-0.021000");
    }

    /// A part's video packets at `fps` in a 1/1000 track: frames `from` to
    /// `to` in display order, a key every `gop`, each GOP as I P P.. in
    /// decode order (no B-frames, so decode order is display order).
    fn part(from: i64, to: i64, fps: i64, gop: i64) -> Scan {
        let mut text = String::from("#tb 0: 1/1000\n#media_type 0: video\n");
        for f in from..=to {
            let ms = (f * 1000 + fps / 2) / fps;
            let flags = if (f - from) % gop == 0 { String::new() } else { ", F=0x0".to_owned() };
            text.push_str(&format!("0, {ms}, {ms}, 17, 100, 0x{f:08x}{flags}\n"));
        }
        Scan::read(&text).unwrap()
    }

    #[test]
    fn a_part_is_counted_in_whole_frames_from_its_own_first_packet() {
        // 0.8 s to 6.8 s at 60 fps: 360 frames, first at 800 ms.
        let scan = part(48, 407, 60, 120);
        let facts = part_facts(&scan, 60, None, None).unwrap().unwrap();
        assert_eq!((facts.kept, facts.frames, facts.p0, facts.k, facts.cut), (360, 360, 800, 800, 0));
        assert_eq!((facts.inpoint_text(), facts.duration_text(), facts.length_text()),
                   ("0.800000".to_owned(), "6.000000".to_owned(), "6.000000".to_owned()));
    }

    #[test]
    fn the_cut_is_the_first_key_on_or_after_the_go_frame() {
        // Keys every 60 frames from 0; go 3.0 s at 60 fps is frame 180, a key.
        let scan = part(0, 359, 60, 60);
        let facts = part_facts(&scan, 60, Some(Duration::from_secs(3)), None).unwrap().unwrap();
        assert_eq!((facts.k, facts.cut, facts.kept_frames()), (3000, 180, 180));
        assert_eq!(facts.cut_ticks(), 3000);
        assert_eq!((facts.start_text(), facts.length_text(), facts.end_text()),
                   ("3.000000".to_owned(), "3.000000".to_owned(), "6.000000".to_owned()));
        // A go between keys cuts at the next one, never before the go.
        let facts = part_facts(&scan, 60, Some(Duration::from_millis(3010)), None).unwrap().unwrap();
        assert_eq!(facts.k, 4000);
        // A go past the part keeps it whole.
        let facts = part_facts(&scan, 60, Some(Duration::from_secs(9)), None).unwrap().unwrap();
        assert_eq!(facts.k, facts.p0);
    }

    #[test]
    fn a_part_that_ended_at_a_sleep_keeps_what_came_before_it() {
        let scan = part(0, 299, 60, 60);
        let facts = part_facts(&scan, 60, None, Some(Duration::from_secs(2))).unwrap().unwrap();
        assert_eq!((facts.kept, facts.frames), (120, 120));
        assert_eq!(part_facts(&scan, 60, None, Some(Duration::ZERO)).unwrap(), None, "nothing kept, no part");
        assert_eq!(part_facts(&Scan::new(), 60, None, None).unwrap(), None, "no video, no part");
    }

    #[test]
    fn a_hole_moves_the_end_back_to_it() {
        let mut scan = part(0, 99, 30, 30);
        scan.video.remove(40);
        let facts = part_facts(&scan, 30, None, None).unwrap().unwrap();
        assert_eq!((facts.kept, facts.frames), (40, 40));
        let mut not_key = part(0, 9, 30, 30);
        not_key.video[0].flags = 0;
        assert_eq!(part_facts(&not_key, 30, None, None), Err(FactsError::FirstNotKey));
        let mut twice = part(0, 9, 30, 30);
        twice.video[3].pts = twice.video[2].pts;
        assert_eq!(part_facts(&twice, 30, None, None), Err(FactsError::NotOnGrid));
    }

    /// An output's scan: video frames 0 to `n - 1` at 30 fps in 1/15360,
    /// keys every 30, and one audio stream ending at `audio_end_ms`.
    fn output(n: i64, audio_end_ms: i64) -> String {
        let mut text = String::from("#tb 0: 1/15360\n#media_type 0: video\n#tb 1: 1/48000\n#media_type 1: audio\n");
        text.push_str("1, -1024, -1024, 1024, 10, 0x1, F=0x5, S=1, 10\n");
        for f in 0..n {
            let t = f * 512;
            let flags = if f % 30 == 0 { "" } else { ", F=0x0" };
            text.push_str(&format!("0, {t}, {t}, 512, 100, 0x{f:x}{flags}\n"));
        }
        let last = audio_end_ms * 48 - 1024;
        text.push_str(&format!("1, {last}, {last}, 1024, 10, 0x2\n"));
        text
    }

    #[test]
    fn a_good_output_passes_every_rule() {
        let scan = Scan::read(&output(90, 3000)).unwrap();
        assert_eq!(judge_output(&scan, "", &[60, 30], 30), Ok(()));
        assert_eq!(judge_output(&scan, "", &[90], 30), Ok(()));
    }

    #[test]
    fn each_output_rule_can_fail() {
        let good = output(90, 3000);
        let scan = Scan::read(&good).unwrap();
        assert!(matches!(judge_output(&scan, "File 'x' already exists. Exiting.", &[90], 30), Err(Broken::Stderr(_))));
        assert!(matches!(judge_output(&scan, "[mp4 @ 0x1] Non-monotonic DTS", &[90], 30), Err(Broken::Stderr(_))));
        assert_eq!(judge_output(&scan, "", &[89], 30), Err(Broken::Count { got: 90, want: 89 }));
        assert_eq!(judge_output(&Scan::read(&output(90, 3100)).unwrap(), "", &[90], 30), Err(Broken::AudioEnd));

        let mut late = scan.clone();
        late.video[0].pts = 512;
        assert_eq!(judge_output(&late, "", &[90], 30), Err(Broken::FirstPacket));
        let mut hidden = scan.clone();
        hidden.video[5].flags |= FLAG_DISCARD;
        assert_eq!(judge_output(&hidden, "", &[90], 30), Err(Broken::Discard));
        let mut back = scan.clone();
        back.video[7].dts = back.video[6].dts;
        assert_eq!(judge_output(&back, "", &[90], 30), Err(Broken::Dts));
        // Two packets on one frame: the pts are not unique.
        let mut twice = scan.clone();
        twice.video[8].pts = twice.video[9].pts;
        assert_eq!(judge_output(&twice, "", &[90], 30), Err(Broken::Window));
        // Part 2's packets swapped into part 1's window.
        let mut swapped = scan.clone();
        let (a, b) = (swapped.video[10].pts, swapped.video[70].pts);
        swapped.video[10].pts = b;
        swapped.video[70].pts = a;
        assert_eq!(judge_output(&swapped, "", &[60, 30], 30), Err(Broken::Window));
    }

    #[test]
    fn a_gif_is_judged_by_its_frame_count() {
        // 90 frames at 30 fps kept, 15 fps GIF: 45 frames, give or take one.
        for n in [44, 45, 46] {
            assert_eq!(judge_gif(&Scan::read(&output(n, 0)).unwrap(), "", 90, 30, 15), Ok(()), "{n}");
        }
        assert_eq!(judge_gif(&Scan::read(&output(47, 0)).unwrap(), "", 90, 30, 15), Err(Broken::GifFrames { got: 47 }));
    }

    #[test]
    fn a_cut_copy_must_be_the_parts_first_packets() {
        let whole = part(0, 299, 60, 60);
        let cut = part(0, 119, 60, 60);
        assert_eq!(judge_cut(&whole, &cut, "", 120), Ok(()));
        assert_eq!(judge_cut(&whole, &cut, "", 121), Err(Broken::CutPackets));
        // A rebased copy: the same CRCs, other stamps.
        let mut moved = cut.clone();
        for f in &mut moved.video { f.pts -= 800; f.dts -= 800; }
        assert_eq!(judge_cut(&whole, &moved, "", 120), Err(Broken::CutPackets));
    }
}
