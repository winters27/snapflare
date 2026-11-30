//! Every FFmpeg argument list a recording runs, from one profile.
//!
//! Plain data in, argv out, so each list can be pinned in tests on any
//! machine. `RecordArgs` records one part into its work file, `ScanArgs`
//! reads a file's packets, `CutArgs` copies a sleeping part's kept video,
//! `FinishArgs` joins the parts into the MP4 or MKV, and `GifArgs` makes a
//! GIF from the same join in two runs; `BurnArgs` draws the editor's ink
//! into a copy of a clip. Each builder also names what it can
//! ask FFmpeg for (`names()`), so the FFmpeg build can be checked to have it.
//!
//! The rules every list keeps (the recording slice's 4.1 and 4.11):
//!
//! - Every list that reads a part reads it on its own stamps: `-copyts` comes
//!   before its first `-i`.
//! - A recording is a labelled video graph ending in `[v]` and, with sound, a
//!   labelled sound graph ending in the sound labels, each passed as its own
//!   file; outputs map only those labels. The video graph never reads a sound
//!   input: FFmpeg runs a graph with an input only when that input brings
//!   something, so a `ddagrab` inside the sound's graph was pulled at the
//!   pipe's packet rate (about 6 frames a second; the rest repeated by
//!   `-r`). `-vf`, `-af`, `-map 0:v`,
//!   `-fps_mode`, `-ss` and `-n` never appear in a recording list.
//! - Every list carries `-nostdin` but the recording's, which reads `q` on
//!   its stdin.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use crate::record::capture::Capture;
use crate::record::capture::{Identity, IdentityInput};
use crate::record::contract::{EncoderKind, RecId};
use crate::record::timeline::{go_key_text, micros_text, PartFacts};
use crate::settings::{AppSettings, RecordArea, RecordFormat, RecordQuality, RecordSize};

/// The argument builder's version: raised with every change to what a
/// recording or probe list asks FFmpeg for, so the probe's answers (keyed
/// by it) are proven again.
pub const ARGS_VERSION: u32 = 2;

/// What the probe proved of the encoder a part uses: whether it records by
/// quality (else by the bitrate table), and the largest picture it was
/// proven to take (a larger one is scaled down to fit). The processor's
/// encoder needs neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EncodeFacts {
    pub by_quality: bool,
    pub max: Option<(u32, u32)>,
}

/// What a recording is made as: plain data from the settings, and the
/// probe's facts for the chosen encoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// One monitor or all of them, when no region was picked.
    pub area: RecordArea,
    pub fps: u32,
    pub size: RecordSize,
    pub quality: RecordQuality,
    pub encoder: EncoderKind,
    pub proven: EncodeFacts,
    pub format: RecordFormat,
    /// The microphone and the computer's sound as their own tracks beside
    /// the mix (Sound Both only).
    pub tracks: bool,
    /// The finished file's AAC rate, kbit/s.
    pub kbps: u32,
    pub cursor: bool,
    pub gif_fps: u32,
    /// A GIF's width; 0 keeps the source's.
    pub gif_width: u32,
}

impl Profile {
    /// The settings' recording choices, encoded by `encoder` as the probe
    /// proved it.
    pub fn from_settings(s: &AppSettings, encoder: EncoderKind, proven: EncodeFacts) -> Profile {
        Profile {
            area: s.record_area(),
            fps: s.record_fps,
            size: s.record_size(),
            quality: s.record_quality(),
            encoder,
            proven,
            format: s.record_format(),
            tracks: s.record_tracks,
            kbps: s.record_audio_kbps,
            cursor: s.record_cursor,
            gif_fps: s.record_gif_fps,
            gif_width: s.record_gif_width,
        }
    }

    /// The rate the screen is captured at: a GIF recording captures at the
    /// GIF's rate.
    pub fn capture_fps(&self) -> u32 {
        if self.format == RecordFormat::Gif { self.gif_fps } else { self.fps }
    }
}

/// One FFmpeg process, one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The recording's id, also its `snapflare_rec_id` tag.
    pub id: RecId,
    /// The part's number, from 1.
    pub part: u32,
    /// The part's base on the wall clock, microseconds since 1970: the
    /// instant every stream of the part counts from.
    pub base_wall_us: u64,
    /// The countdown's go on the part's base (part 1 with a countdown only).
    pub go: Option<Duration>,
    /// The part's work file, made a moment before FFmpeg starts.
    pub work: PathBuf,
    /// Where the part's video graph file is written.
    pub graph: PathBuf,
    /// The size the first part of its piece was encoded at: a later part
    /// (whose monitors changed between the two) is scaled into it with its
    /// aspect kept and padded, so the parts join. `None` for a piece's first.
    pub size: Option<(u32, u32)>,
}

impl Run {
    /// Where the part's sound graph file is written: beside the video
    /// graph's, `<name>.sound.txt`.
    pub fn sound_graph(&self) -> PathBuf { self.graph.with_extension("sound.txt") }
}

/// A sound track of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Mix,
    Mic,
    Sys,
}

impl Track {
    /// The track's title in the file.
    pub fn title(self) -> &'static str {
        match self { Track::Mix => "Mix", Track::Mic => "Microphone", Track::Sys => "PC sound" }
    }

    fn label(self) -> &'static str {
        match self { Track::Mix => "mix", Track::Mic => "mic", Track::Sys => "sys" }
    }
}

/// One sound input: a pump's named pipe of 48 kHz stereo float, sample 0 at
/// the part's base. `track` is `Mic` or `Sys`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundIn {
    pub track: Track,
    pub pipe: String,
}

/// What a part reads: the capture and the sound inputs, in input order.
#[derive(Clone, Debug, PartialEq)]
pub struct Sources {
    pub capture: Capture,
    pub sound: Vec<SoundIn>,
}

/// The FFmpeg pieces a builder can ask for, by kind, for the FFmpeg
/// build's check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub encoders: &'static [&'static str],
    pub filters: &'static [&'static str],
    pub bsfs: &'static [&'static str],
    pub muxers: &'static [&'static str],
    pub demuxers: &'static [&'static str],
    pub devices: &'static [&'static str],
    pub protocols: &'static [&'static str],
}

/// An argument list being put together.
#[derive(Default)]
struct Argv(Vec<OsString>);

impl Argv {
    fn words(&mut self, words: &[&str]) -> &mut Self {
        self.0.extend(words.iter().map(OsString::from));
        self
    }

    fn opt(&mut self, flag: &str, value: impl Into<OsString>) -> &mut Self {
        self.0.push(flag.into());
        self.0.push(value.into());
        self
    }

    fn path(&mut self, flag: &str, path: &Path) -> &mut Self {
        self.opt(flag, path.as_os_str())
    }

    fn done(&mut self, out: &Path) -> Vec<OsString> {
        self.0.push(out.as_os_str().to_owned());
        std::mem::take(&mut self.0)
    }
}

/// Rounds the picture up to even sides, which 4:2:0 H.264 needs.
const EVEN_PAD: &str = "pad=ceil(iw/2)*2:ceil(ih/2)*2";

/// The colour description written into the bitstream as well as the
/// container, on every encoder kind.
const H264_COLOUR: &str =
    "h264_metadata=colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1:video_full_range_flag=0";

/// The limiter after a mix of two sources, so the mix itself never clips.
const LIMITER: &str = "alimiter=limit=0.97:level=0:latency=1";

/// The size a picture of `size` is scaled down to so its short side is at
/// most `short` (even sides, aspect kept); `None` when it already fits.
fn scaled_box((w, h): (u32, u32), short: Option<u32>) -> Option<(u32, u32)> {
    let short = short?;
    let (small, large) = (w.min(h), w.max(h));
    if small <= short { return None; }
    let long = u32::try_from(u64::from(large) * u64::from(short) / u64::from(small)).unwrap_or(large) & !1;
    Some(if w >= h { (long, short & !1) } else { (short & !1, long) })
}

/// The size a picture of `size` is scaled down to so it fits inside `max`
/// (aspect kept, even sides); `None` when it already fits.
pub fn fit_into((w, h): (u32, u32), (mw, mh): (u32, u32)) -> Option<(u32, u32)> {
    if w <= mw && h <= mh { return None; }
    let (w64, h64, mw64, mh64) = (u64::from(w), u64::from(h), u64::from(mw), u64::from(mh));
    // the side that overshoots more sets the scale
    let (nw, nh) = if w64 * mh64 >= h64 * mw64 { (mw64, h64 * mw64 / w64) } else { (w64 * mh64 / h64, mh64) };
    let even = |v: u64| (u32::try_from(v).unwrap_or(u32::MAX) & !1).max(2);
    Some((even(nw), even(nh)))
}

/// The size a part's picture is encoded at, when it is not its own: scaled
/// down by its short side to the size setting, then to fit the encoder's
/// proven box.
fn out_scale(profile: &Profile, size: (u32, u32)) -> Option<(u32, u32)> {
    let sized = scaled_box(size, profile.size.short_side()).unwrap_or(size);
    let fitted = profile.proven.max.and_then(|max| fit_into(sized, max)).unwrap_or(sized);
    (fitted != size).then_some(fitted)
}

/// The pixel format an encoder takes: `h264_mf` refuses yuv420p, and every
/// graphics-card encoder takes nv12.
fn pixel_format(encoder: EncoderKind) -> &'static str {
    if encoder == EncoderKind::Libx264 { "yuv420p" } else { "nv12" }
}

/// The recording builder: one part into its Matroska work file, H.264 video
/// and FLAC sound, on the part's base.
pub struct RecordArgs;

impl RecordArgs {
    /// The part's argument list. Its graphs (`RecordArgs::graphs`) are
    /// written first.
    pub fn build(profile: &Profile, run: &Run, sources: &Sources) -> Vec<OsString> {
        let fps = profile.capture_fps();
        let mut a = Argv::default();
        // The session reads its frames, repeats and drops from stdout, and
        // the verbose lines say which card and screens ddagrab opened.
        a.words(&["-y", "-v", "verbose", "-copyts", "-progress", "pipe:1", "-stats_period", "0.25"]);
        match &sources.capture {
            Capture::Gdigrab { region, .. } => {
                a.opt("-f", "gdigrab").opt("-framerate", fps.to_string())
                    .opt("-draw_mouse", if profile.cursor { "1" } else { "0" });
                // Our FFmpeg's gdigrab reads its offsets on the virtual
                // desktop as the primary monitor counts them (a monitor left
                // of it is negative), never from the desktop's corner.
                if let Some(r) = region {
                    a.opt("-offset_x", r.x.to_string()).opt("-offset_y", r.y.to_string()).opt("-video_size", r.video_size());
                }
                a.opt("-i", "desktop");
            }
            // ddagrab is a source inside the graph, on this card's device.
            Capture::Ddagrab { adapter, .. } => {
                a.opt("-init_hw_device", format!("d3d11va=dda:{adapter}")).opt("-filter_hw_device", "dda");
            }
        }
        // A pipe's format is all in its WAV header, so its stream info is
        // read from its first packet: by default FFmpeg 7.1.2 reads about 4 s
        // of a live pipe that way, which the sound only fills in real time,
        // before it opens the next input, and the first frame waits that
        // long. Packets of at most 4096 bytes (about 11 ms) keep the sound
        // within FFmpeg's 100 ms of the picture (`wav_head` in the pump).
        for input in &sources.sound {
            a.opt("-thread_queue_size", "1024").opt("-probesize", "32").opt("-f", "wav").opt("-max_size", "4096")
                .opt("-i", input.pipe.as_str());
        }
        a.path("-/filter_complex", &run.graph);
        if !sources.sound.is_empty() {
            a.path("-/filter_complex", &run.sound_graph());
        }
        a.opt("-map", "[v]");
        let (w, h) = run.size.unwrap_or_else(|| RecordArgs::out_size(profile, sources));
        video_encode(&mut a, profile, run.go, fps, w.min(h));
        let tracks = out_tracks(profile, sources);
        for track in &tracks {
            a.opt("-map", format!("[{}]", track.label()));
        }
        if !tracks.is_empty() {
            a.opt("-c:a", "flac").opt("-compression_level", "0").opt("-sample_fmt", "s16");
            for (i, track) in tracks.iter().enumerate() {
                a.opt(&format!("-metadata:s:a:{i}"), format!("title={}", track.title()));
            }
        }
        let go = run.go.map_or_else(|| micros_text(0), |go| go_key_text(go, fps));
        a.opt("-metadata", format!("snapflare_rec_id={:032x}", run.id.0))
            .opt("-metadata", format!("snapflare_part={}", run.part))
            .opt("-metadata", format!("snapflare_fps={fps}"))
            .opt("-metadata", format!("snapflare_go={go}"))
            .opt("-metadata", format!("snapflare_base_wall={}", micros_text(i128::from(run.base_wall_us))));
        a.words(&["-f", "matroska", "-flush_packets", "1", "-cluster_time_limit", "1000"]);
        a.done(&run.work)
    }

    /// Every graph file the part reads, with its text: the video graph at
    /// `run.graph` and, with sound, the sound graph at `run.sound_graph()`.
    pub fn graphs(profile: &Profile, run: &Run, sources: &Sources) -> Vec<(PathBuf, String)> {
        let mut out = vec![(run.graph.clone(), Self::graph(profile, run, sources))];
        out.extend(Self::sound_graph(sources, profile).map(|g| (run.sound_graph(), g)));
        out
    }

    /// The part's video graph: the video chain ending in `[v]`, which never
    /// reads a sound input.
    pub fn graph(profile: &Profile, run: &Run, sources: &Sources) -> String {
        video_chain(profile, run, sources).0
    }

    /// The part's sound graph: each sound chain ending in its track's label;
    /// `None` with no sound.
    pub fn sound_graph(sources: &Sources, profile: &Profile) -> Option<String> {
        let mut chains = Vec::new();
        let first = sources.capture.real_inputs();
        let inputs: Vec<(usize, Track)> = sources.sound.iter().enumerate().map(|(i, s)| (i + first, s.track)).collect();
        match inputs.as_slice() {
            [] => {}
            [(n, _)] => chains.push(format!("[{n}:a]anull[mix]")),
            several => {
                let separate = out_tracks(profile, sources).len() > 1;
                let mut mixed = String::new();
                for &(n, track) in several {
                    if separate {
                        chains.push(format!("[{n}:a]asplit=2[{}][in{n}]", track.label()));
                        mixed.push_str(&format!("[in{n}]"));
                    } else {
                        mixed.push_str(&format!("[{n}:a]"));
                    }
                }
                chains.push(format!(
                    "{mixed}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,{LIMITER}[mix]",
                    several.len()));
            }
        }
        (!chains.is_empty()).then(|| chains.join(";\n"))
    }

    /// What a ddagrab part's verbose lines must say for its start to count
    /// (the instance names the graph gave its filters); `None` for gdigrab.
    pub fn identity(profile: &Profile, run: &Run, sources: &Sources) -> Option<Identity> {
        video_chain(profile, run, sources).1
    }

    /// The size a piece's first part is encoded at (before the even pad),
    /// which its later parts are scaled into.
    pub fn out_size(profile: &Profile, sources: &Sources) -> (u32, u32) {
        let size = sources.capture.size();
        out_scale(profile, size).unwrap_or(size)
    }

    pub fn names() -> Names {
        Names {
            encoders: &["libx264", "flac", "h264_mf", "h264_nvenc", "h264_amf", "h264_qsv"],
            filters: &["setpts", "scale", "pad", "format", "anull", "asplit", "amix", "alimiter", "ddagrab", "hwdownload",
                       "crop", "transpose", "xstack"],
            bsfs: &["h264_metadata"],
            muxers: &["matroska"],
            demuxers: &["wav"],
            devices: &["gdigrab"],
            protocols: &["file"],
        }
    }
}

/// The part's video chain ending in `[v]`, and for ddagrab the identity its
/// lines must show.
///
/// gdigrab stamps by the wall clock: the part's base moves to 0, then every
/// frame is snapped to the 1/F grid. Each ddagrab stamps from its own first
/// grab, so each is rebased on its first frame's wall time and snapped in
/// one expression (several live clocks into one `xstack` would double its
/// frames). After `hwdownload`, the identity `crop` (its verbose line is the
/// texture size check), then the turns that set a rotated monitor upright.
/// FFmpeg names each filter `Parsed_<name>_<n>`, counting every filter of the
/// graph from 0 in order, and the video chains come first.
fn video_chain(profile: &Profile, run: &Run, sources: &Sources) -> (String, Option<Identity>) {
    let fps = profile.capture_fps();
    let base = micros_text(i128::from(run.base_wall_us));
    let mut tail = String::new();
    match run.size.filter(|&pin| pin != RecordArgs::out_size(profile, sources)) {
        Some((w, h)) => tail.push_str(&format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,")),
        None => if let Some((w, h)) = out_scale(profile, sources.capture.size()) {
            tail.push_str(&format!("scale={w}:{h}:force_original_aspect_ratio=decrease,"));
        },
    }
    tail.push_str(&format!("{EVEN_PAD},format={}[v]", pixel_format(profile.encoder)));
    let (ids, inputs, crop) = match &sources.capture {
        Capture::Gdigrab { .. } => {
            return (format!("[0:v]setpts=PTS-{base}/TB,setpts=round(PTS*TB*{fps})/{fps}/TB,{tail}"), None);
        }
        Capture::Ddagrab { ids, inputs, crop, .. } => (*ids, inputs, *crop),
    };
    let mouse = if profile.cursor { 1 } else { 0 };
    let mut counted = 0;
    let mut chains = Vec::new();
    let mut seen = Vec::new();
    for input in inputs {
        let mut grab = format!("ddagrab=output_idx={}:framerate={fps}:draw_mouse={mouse}", input.output);
        if let Some((x, y, w, h)) = input.grab {
            grab.push_str(&format!(":offset_x={x}:offset_y={y}:video_size={w}x{h}"));
        }
        let mut filters = vec![grab, "hwdownload".into(), "format=bgra".into(), "crop=iw:ih:0:0".into(),
            format!("setpts='if(eq(N\\,0)\\,st(0\\,RTCTIME/1000000-{base}-PTS*TB)\\,0)*0+round((PTS*TB+ld(0))*{fps})/{fps}/TB'")];
        filters.extend(input.rotation.transposes().iter().map(|t| format!("transpose={t}")));
        seen.push(IdentityInput {
            ddagrab: format!("Parsed_ddagrab_{counted}"), output: input.output, opened: input.opened,
            crop: format!("Parsed_crop_{}", counted + 3), texture: input.texture,
        });
        counted += filters.len();
        chains.push(filters.join(","));
    }
    let crop = crop.map_or_else(String::new, |(x, y, w, h)| format!("crop={w}:{h}:{x}:{y},"));
    let graph = if let [one] = chains.as_slice() {
        format!("{one},{crop}{tail}")
    } else {
        let mut stack: Vec<String> = chains.iter().enumerate().map(|(i, c)| format!("{c}[s{i}]")).collect();
        let labels: String = (0..chains.len()).map(|i| format!("[s{i}]")).collect();
        let layout: Vec<String> = inputs.iter().map(|i| format!("{}_{}", i.at.0, i.at.1)).collect();
        stack.push(format!("{labels}xstack=inputs={}:layout={}:fill=black,{crop}{tail}", chains.len(), layout.join("|")));
        stack.join(";\n")
    };
    (graph, Some(Identity { ids, inputs: seen }))
}

/// The tracks a part writes, in output order: none, the mix alone, or
/// (separate tracks with two sources, never a GIF) the mix, the mic and the
/// computer's sound.
fn out_tracks(profile: &Profile, sources: &Sources) -> Vec<Track> {
    let separate = profile.tracks && sources.sound.len() > 1 && profile.format != RecordFormat::Gif;
    match sources.sound.len() {
        0 => Vec::new(),
        _ if separate => std::iter::once(Track::Mix).chain(sources.sound.iter().map(|s| s.track)).collect(),
        _ => vec![Track::Mix],
    }
}

/// The video encoder's options: H.264 at `fps` under `-copyts` (VSCFR, so
/// no `-fps_mode`), a key frame every 2 s, one forced at the go, and the
/// BT.709 limited-range colour tags in the container and the bitstream.
/// `short` is the encoded picture's short side.
fn video_encode(a: &mut Argv, profile: &Profile, go: Option<Duration>, fps: u32, short: u32) {
    encoder_opts(a, profile.encoder, Level::Setting(profile.quality), profile.proven.by_quality, short, fps);
    let keys = go.map(|go| go_key_text(go, fps));
    encode_tail(a, fps, keys.as_deref());
}

/// `-r F`, `-g 2F`, the forced key frames, and the colour tags written into
/// the container and (by `h264_metadata`) the bitstream.
fn encode_tail(a: &mut Argv, fps: u32, keys: Option<&str>) {
    a.opt("-r", fps.to_string()).opt("-g", (2 * fps).to_string());
    if let Some(keys) = keys {
        a.opt("-force_key_frames", keys);
    }
    a.words(&["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
    a.opt("-bsf:v", H264_COLOUR);
}

/// An encoder setting: one of the three qualities, or the lowest the
/// probe's quality test compares High with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Setting(RecordQuality),
    Lowest,
}

impl Level {
    fn index(self) -> usize {
        match self {
            Level::Setting(RecordQuality::High) => 0,
            Level::Setting(RecordQuality::Balanced) => 1,
            Level::Setting(RecordQuality::Small) => 2,
            Level::Lowest => 3,
        }
    }
}

/// The bitrate table (4.3), kbit/s at 60 fps for High, Balanced and Small,
/// by the picture's short side; 30 fps and below take 0.6 of it.
const BITRATES: [(u32, [u32; 3]); 4] = [
    (2160, [40_000, 25_000, 14_000]),
    (1440, [24_000, 15_000, 9_000]),
    (1080, [14_000, 9_000, 5_000]),
    (720, [7_000, 4_500, 2_500]),
];

/// The table's rate for a picture of short side `short` at `fps`, kbit/s:
/// the row at or below it (the 720 row below 720).
pub fn table_kbps(short: u32, fps: u32, quality: RecordQuality) -> u32 {
    let row = BITRATES.iter().find(|(side, _)| short >= *side).unwrap_or(&BITRATES[3]);
    let rate = row.1[Level::Setting(quality).index()];
    if fps > 30 { rate } else { rate * 3 / 5 }
}

/// Each kind's options at `level` (4.3): by quality where the probe proved
/// it moves the size, else at the bitrate table's rate. The processor's
/// `libx264` is `ultrafast` at 60 fps or above 1440p, else `veryfast`.
fn encoder_opts(a: &mut Argv, encoder: EncoderKind, level: Level, by_quality: bool, short: u32, fps: u32) {
    let i = level.index();
    let rate = || {
        let quality = [RecordQuality::High, RecordQuality::Balanced, RecordQuality::Small][i.min(2)];
        format!("{}k", table_kbps(short, fps, quality))
    };
    match encoder {
        EncoderKind::H264Mf => {
            a.words(&["-c:v", "h264_mf", "-hw_encoding", "1", "-profile:v", "100"]);
            if by_quality {
                a.opt("-rate_control", "quality").opt("-quality", [80, 65, 50, 20][i].to_string());
            } else {
                a.opt("-rate_control", "u_vbr").opt("-b:v", rate());
            }
        }
        EncoderKind::H264Nvenc => {
            a.words(&["-c:v", "h264_nvenc", "-preset", "p4"]);
            if by_quality {
                a.opt("-rc", "vbr").opt("-cq", [19, 23, 28, 51][i].to_string()).opt("-b:v", "0");
            } else {
                a.opt("-b:v", rate());
            }
        }
        EncoderKind::H264Amf => {
            a.opt("-c:v", "h264_amf");
            if by_quality {
                let qp = [20, 24, 28, 51][i].to_string();
                a.opt("-rc", "cqp").opt("-qp_i", qp.clone()).opt("-qp_p", qp);
            } else {
                a.opt("-b:v", rate());
            }
        }
        EncoderKind::H264Qsv => {
            a.opt("-c:v", "h264_qsv");
            if by_quality {
                a.opt("-global_quality", [20, 24, 28, 51][i].to_string());
            } else {
                a.opt("-b:v", rate());
            }
        }
        // The processor's (VA-API and VideoToolbox are frozen with their
        // OSes and never chosen on Windows).
        EncoderKind::Libx264 | EncoderKind::H264Vaapi | EncoderKind::H264Videotoolbox => {
            let fast = fps >= 60 || short > 1440;
            a.opt("-c:v", "libx264").opt("-preset", if fast { "ultrafast" } else { "veryfast" })
                .opt("-crf", [18, 23, 28, 51][i].to_string());
        }
    }
}

/// The encoder probe's lists (4.4): a graphics-card encoder run in the
/// recording's own shape (pixel format, profile, rate control, `-g`,
/// `-copyts -r F`, `h264_metadata`) on lavfi pictures, never the screen.
/// Every run is at `-v warning` but the colour read, whose header lines
/// FFmpeg prints at `info`; `-progress` goes to stdout, which the runner
/// sends to a file.
pub struct ProbeArgs;

/// The rate the probe proves at: the highest a recording asks for.
pub const PROBE_FPS: u32 = 60;

/// The quality runs' temporal noise, a fixed strength, so the 2x rule
/// measures rate control rather than a flat picture.
pub const PROBE_NOISE: &str = "noise=alls=8:allf=t";

/// The quality runs' picture.
pub const QUALITY_SIZE: (u32, u32) = (1280, 720);

/// The jitter run's picture and length, seconds.
pub const JITTER_SIZE: (u32, u32) = (640, 360);
pub const JITTER_SECS: u32 = 20;

/// The shape run: its input starts 0.5 s late, runs 4.5 s of content with
/// a 1 s gap from 3.5 s on the output's clock.
pub const SHAPE_START_US: i64 = 500_000;
pub const SHAPE_CONTENT_US: i64 = 4_500_000;

/// The go frames the shape run forces key frames on, one per phase of the
/// microsecond rounding (at 60 fps 60, 121 and 182: 1.000000, 2.016666 and
/// 3.033333), all before the gap.
pub fn shape_keys(fps: u32) -> [u64; 3] {
    let f = u64::from(fps);
    [f, 2 * f + 1, 3 * f + 2]
}

impl ProbeArgs {
    /// One of FFmpeg's lists (`-encoders`, `-filters`, `-bsfs`), on stdout.
    pub fn listing(flag: &str) -> Vec<OsString> {
        ["-nostdin", "-hide_banner", flag].iter().map(OsString::from).collect()
    }

    /// The shape run at `size` (the size class, or the box fitted inside
    /// the limits): the late start, the gap and the three forced keys, at
    /// Balanced.
    pub fn shape(encoder: EncoderKind, (w, h): (u32, u32), by_quality: bool, out: &Path) -> Vec<OsString> {
        let f = PROBE_FPS;
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-progress", "pipe:1", "-f", "lavfi"])
            .opt("-i", format!("testsrc2=s={w}x{h}:r={f}:d={}", micros_text(i128::from(SHAPE_CONTENT_US))))
            .opt("-filter_complex", format!("[0:v]select='lt(t\\,3)+gte(t\\,4)',setpts=PTS+{}/TB,{EVEN_PAD},format={}[v]",
                                            micros_text(i128::from(SHAPE_START_US)), pixel_format(encoder)))
            .opt("-map", "[v]");
        encoder_opts(&mut a, encoder, Level::Setting(RecordQuality::Balanced), by_quality, w.min(h), f);
        let keys: Vec<String> = shape_keys(f).iter()
            .map(|&k| micros_text((i128::from(k) * 1_000_000).div_euclid(i128::from(f)))).collect();
        encode_tail(&mut a, f, Some(&keys.join(",")));
        a.words(&["-f", "matroska"]);
        a.done(out)
    }

    /// A quality run: 2 s of noisy pictures by quality at `level`.
    pub fn quality(encoder: EncoderKind, level: Level, out: &Path) -> Vec<OsString> {
        let (f, (w, h)) = (PROBE_FPS, QUALITY_SIZE);
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-f", "lavfi"])
            .opt("-i", format!("testsrc2=s={w}x{h}:r={f}:d=2"))
            .opt("-filter_complex", format!("[0:v]{PROBE_NOISE},format={}[v]", pixel_format(encoder)))
            .opt("-map", "[v]");
        encoder_opts(&mut a, encoder, level, true, h, f);
        encode_tail(&mut a, f, None);
        a.words(&["-f", "matroska"]);
        a.done(out)
    }

    /// The jitter run: a 59.94 fps source with 2 to 4 ms of jitter added as
    /// a filter (inside the source both builds round it away), through the
    /// recording's grid snap.
    pub fn jitter(encoder: EncoderKind, by_quality: bool, out: &Path) -> Vec<OsString> {
        let (f, (w, h)) = (PROBE_FPS, JITTER_SIZE);
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-progress", "pipe:1", "-f", "lavfi"])
            .opt("-i", format!("testsrc2=s={w}x{h}:r=60000/1001:d={JITTER_SECS}"))
            .opt("-filter_complex", format!(
                "[0:v]settb=1/1000000,setpts=PTS+2000+floor(random(0)*2000),setpts=round(PTS*TB*{f})/{f}/TB,format={}[v]",
                pixel_format(encoder)))
            .opt("-map", "[v]");
        encoder_opts(&mut a, encoder, Level::Setting(RecordQuality::Balanced), by_quality, h, f);
        encode_tail(&mut a, f, None);
        a.words(&["-f", "matroska"]);
        a.done(out)
    }

    /// The colour read: the first frame's headers, on stderr.
    pub fn trace(file: &Path) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "info", "-copyts"]).path("-i", file)
            .words(&["-map", "0:v:0", "-c", "copy", "-bsf:v", "trace_headers", "-frames:v", "1", "-f", "null"]);
        a.done(Path::new("-"))
    }

    pub fn names() -> Names {
        Names {
            encoders: &["h264_mf", "h264_nvenc", "h264_amf", "h264_qsv"],
            filters: &["testsrc2", "select", "setpts", "settb", "noise", "pad", "format"],
            bsfs: &["h264_metadata", "trace_headers"],
            muxers: &["matroska", "null"],
            demuxers: &["matroska"],
            devices: &["lavfi"],
            protocols: &["file", "pipe"],
        }
    }
}

/// The packet scan: every packet of `file` on its own stamps, as framecrc
/// lines on stdout (the caller sends stdout to a file). No decode.
pub struct ScanArgs;

impl ScanArgs {
    pub fn build(file: &Path) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "error", "-copyts"]).path("-i", file)
            .words(&["-map", "0", "-c", "copy", "-f", "framecrc"]);
        a.done(Path::new("-"))
    }

    pub fn names() -> Names {
        Names { muxers: &["framecrc"], demuxers: &["matroska"], protocols: &["file", "pipe"], ..Names::default() }
    }
}

/// A sleeping part's cut copy: its first `kept` video packets, stamps kept,
/// into a Matroska role file (4.11 rule 5).
pub struct CutArgs;

impl CutArgs {
    pub fn build(part: &Path, kept: usize, out: &Path) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts"]).path("-i", part)
            .words(&["-map", "0:v:0", "-c", "copy"]).opt("-frames:v", kept.to_string())
            .words(&["-map_metadata", "-1", "-f", "matroska"]);
        a.done(out)
    }

    pub fn names() -> Names {
        Names { muxers: &["matroska"], demuxers: &["matroska"], protocols: &["file"], ..Names::default() }
    }
}

/// One part of a join: the file its video is read from (the part, or its
/// cut copy), the part itself for its sound, and its facts.
#[derive(Clone, Copy, Debug)]
pub struct JoinPart<'a> {
    pub video: &'a Path,
    pub audio: &'a Path,
    pub facts: &'a PartFacts,
}

/// `'` written `'\''` inside a concat list's quotes.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// The concat list every join reads (UTF-8 without a BOM): each part's
/// video file with its own first packet as `inpoint` and its whole-frame
/// length as `duration`.
pub fn concat_list(parts: &[JoinPart]) -> String {
    let mut list = String::from("ffconcat version 1.0\n");
    for p in parts {
        list.push_str(&format!("file {}\ninpoint {}\nduration {}\n",
                               quoted(p.video), p.facts.inpoint_text(), p.facts.duration_text()));
    }
    list
}

/// The `noise` and `setts` filters that drop every video packet before the
/// cut and move the rest back by it, `cut` in the video time base.
fn cut_bsf(cut: i64) -> String {
    format!(r"noise=amount=0:drop=lt(pts\,{cut}),setts=pts=PTS-{cut}:dts=DTS-{cut}")
}

/// What a finish writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mkv,
}

/// The finish: the parts joined into the MP4 or MKV, video copied with the
/// cut applied, each sound track trimmed to its part's kept video and
/// encoded to AAC (4.11 rule 6).
pub struct Finish<'a> {
    pub parts: &'a [JoinPart<'a>],
    /// The tracks every part holds, in stream order.
    pub tracks: &'a [Track],
    pub container: Container,
    pub kbps: u32,
    pub list: &'a Path,
    pub graph: &'a Path,
    pub out: &'a Path,
}

pub struct FinishArgs;

impl FinishArgs {
    pub fn build(f: &Finish) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-f", "concat", "-safe", "0"]).path("-i", f.list);
        let sound = !f.tracks.is_empty();
        if sound {
            for p in f.parts.iter().filter(|p| !p.facts.sound.is_empty()) {
                a.path("-i", p.audio);
            }
            a.path("-/filter_complex", f.graph);
        }
        let cut = f.parts.first().map_or(0, |p| p.facts.cut_ticks());
        a.words(&["-map", "0:v:0", "-c:v", "copy"]).opt("-bsf:v", cut_bsf(cut));
        if sound {
            for track in f.tracks {
                a.opt("-map", format!("[out_{}]", track.label()));
            }
            a.opt("-c:a", "aac").opt("-b:a", format!("{}k", f.kbps));
            for (i, track) in f.tracks.iter().enumerate() {
                a.opt(&format!("-metadata:s:a:{i}"), format!("title={}", track.title()))
                    .opt(&format!("-metadata:s:a:{i}"), format!("handler_name={}", track.title()))
                    .opt(&format!("-disposition:a:{i}"), if i == 0 { "default" } else { "0" });
            }
        }
        match f.container {
            Container::Mp4 => {
                let fps = f.parts.first().map_or(0, |p| p.facts.fps);
                a.words(&["-f", "mp4", "-movflags", "+faststart"]).opt("-video_track_timescale", fps.to_string());
            }
            Container::Mkv => { a.words(&["-f", "matroska"]); }
        }
        a.done(f.out)
    }

    /// The finish's graph: per part and track, the part's sound from its
    /// kept video start S for D seconds, shifted by S itself, holes filled,
    /// padded to exactly D; then the parts joined per track. A part with no
    /// sound gives D seconds of silence. A part with fewer sound streams
    /// than the tracks (separate tracks, and one source lost before it
    /// began) holds only its mix: that is its Mix track, and its Mic and
    /// PC sound tracks are silence.
    pub fn graph(f: &Finish) -> String {
        let mut chains = Vec::new();
        for (n, track) in f.tracks.iter().enumerate() {
            // Each track reads the same sound inputs, numbered from 1.
            let mut input = 0;
            let mut joined = String::new();
            for (i, p) in f.parts.iter().enumerate() {
                let label = format!("t{}_{}", i + 1, track.label());
                let (start, length, end) = (p.facts.start_text(), p.facts.length_text(), p.facts.end_text());
                let streams = p.facts.sound.len();
                if streams > 0 { input += 1; }
                let stream = match (streams, *track) {
                    (0, _) => None,
                    (s, _) if s >= f.tracks.len() => Some(n),
                    (_, Track::Mix) => Some(0),
                    _ => None,
                };
                if let Some(stream) = stream {
                    chains.push(format!(
                        "[{input}:a:{stream}]atrim=start={start}:end={end},asetpts=PTS-{start}/TB,\
                         aresample=async=1:min_hard_comp=0.001:first_pts=0,apad,atrim=end={length}[{label}]"));
                } else {
                    chains.push(format!("anullsrc=r=48000:cl=stereo:d={length}[{label}]"));
                }
                joined.push_str(&format!("[{label}]"));
            }
            chains.push(format!("{joined}concat=n={}:v=0:a=1[out_{}]", f.parts.len(), track.label()));
        }
        chains.join(";\n")
    }

    pub fn names() -> Names {
        Names {
            encoders: &["aac"],
            filters: &["atrim", "asetpts", "aresample", "apad", "anullsrc", "concat"],
            bsfs: &["noise", "setts"],
            muxers: &["mp4", "matroska"],
            demuxers: &["concat", "matroska"],
            protocols: &["file"],
            ..Names::default()
        }
    }
}

/// A GIF from the join, in two runs: the palette, then the GIF with it. One
/// run with `split` holds every frame until the palette exists.
pub struct GifArgs;

impl GifArgs {
    /// The shared head of both graphs: the cut, then the GIF's rate and
    /// width.
    fn chain(cut: i64, gif_fps: u32, width: u32) -> String {
        let width = if width == 0 { "iw".to_owned() } else { width.to_string() };
        format!("[0:v:0]trim=start_pts={cut},setpts=PTS-STARTPTS,fps={gif_fps},scale={width}:-2:flags=lanczos")
    }

    /// Run 1: the palette, one PNG frame.
    pub fn palette(list: &Path, cut: i64, gif_fps: u32, width: u32, out: &Path) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-f", "concat", "-safe", "0"]).path("-i", list)
            .opt("-filter_complex", format!("{},palettegen=stats_mode=diff", Self::chain(cut, gif_fps, width)))
            .words(&["-frames:v", "1", "-update", "1", "-c:v", "png", "-f", "image2"]);
        a.done(out)
    }

    /// Run 2: the GIF, with run 1's palette.
    pub fn gif(list: &Path, palette: &Path, cut: i64, gif_fps: u32, width: u32, out: &Path) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-f", "concat", "-safe", "0"]).path("-i", list)
            .path("-i", palette)
            .opt("-filter_complex", format!("{}[x];[x][1:v]paletteuse=dither=sierra2_4a", Self::chain(cut, gif_fps, width)))
            .words(&["-f", "gif"]);
        a.done(out)
    }

    pub fn names() -> Names {
        Names {
            encoders: &["png", "gif"],
            filters: &["trim", "setpts", "fps", "scale", "palettegen", "paletteuse"],
            muxers: &["image2", "gif"],
            demuxers: &["concat", "matroska", "png_pipe"],
            protocols: &["file"],
            ..Names::default()
        }
    }
}

/// The annotation burn: one transparent PNG per run of ink laid over the
/// clip by its own `overlay`, each shown only during its window, every
/// sound track copied through untouched (`-map 0:a?`), encoded like a
/// recording (libx264 ultrafast, yuv420p) into an MP4.
pub struct BurnArgs;

impl BurnArgs {
    /// `pngs[i]` is shown during `windows[i]`, (start, end) clip seconds with
    /// `None` running to the clip's end.
    pub fn build(video: &Path, pngs: &[PathBuf], windows: &[(f32, Option<f32>)], out: &Path) -> Vec<OsString> {
        let mut a = Argv::default();
        a.words(&["-nostdin", "-y"]).path("-i", video);
        for png in pngs {
            a.path("-i", png);
        }
        a.opt("-filter_complex", Self::graph(windows))
            .words(&["-map", "[v]", "-map", "0:a?", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                     "-c:a", "copy", "-f", "mp4", "-movflags", "+faststart"]);
        a.done(out)
    }

    /// One `overlay` per window, chained, the last link labelled `[v]`:
    /// `[0:v][1:v]overlay=0:0:enable='...'[v0];[v0][2:v]overlay=...[v]`.
    ///
    /// The commas inside `gte(t,..)` and `lt(t,..)` sit in single quotes, or
    /// FFmpeg's graph parser would end the filter's options at them.
    pub fn graph(windows: &[(f32, Option<f32>)]) -> String {
        let last = windows.len().saturating_sub(1);
        let mut input = "0:v".to_owned();
        let mut links = Vec::with_capacity(windows.len());
        for (i, &(start, end)) in windows.iter().enumerate() {
            let output = if i == last { "v".to_owned() } else { format!("v{i}") };
            links.push(format!("[{input}][{}:v]overlay=0:0{}[{output}]", i + 1, enable_clause(start, end)));
            input = output;
        }
        links.join(";")
    }

    pub fn names() -> Names {
        Names {
            encoders: &["libx264"],
            filters: &["overlay"],
            muxers: &["mp4"],
            demuxers: &["mov", "gif", "png_pipe"],
            protocols: &["file"],
            ..Names::default()
        }
    }
}

/// The `enable=` option that shows an overlay only while it should be up;
/// a whole-clip overlay needs none. The end is exclusive: `between()`
/// includes both ends, and a frame landing exactly on the end is the usual
/// case (the 3, 5 and 10 second presets sit on the 30 fps grid), so it
/// would burn a frame the preview shows clean.
fn enable_clause(start: f32, end: Option<f32>) -> String {
    match end {
        Some(end) => format!(":enable='gte(t,{start:.3})*lt(t,{end:.3})'"),
        None if start == 0.0 => String::new(),
        // "Until the clip ends" without trusting a parsed duration.
        None => format!(":enable='gte(t,{start:.3})'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::capture::{DdaInput, Rotation};
    use crate::record::timeline::TimeBase;

    #[test]
    fn the_burn_list_is_exact() {
        let pngs = [PathBuf::from("o0.png"), PathBuf::from("o1.png")];
        assert_eq!(BurnArgs::build(Path::new("clip.mp4"), &pngs, &[(0.0, None), (1.5, Some(4.5))], Path::new("a.mp4")),
                   words(&["-nostdin", "-y", "-i", "clip.mp4", "-i", "o0.png", "-i", "o1.png", "-filter_complex",
                           "[0:v][1:v]overlay=0:0[v0];[v0][2:v]overlay=0:0:enable='gte(t,1.500)*lt(t,4.500)'[v]",
                           "-map", "[v]", "-map", "0:a?", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                           "-c:a", "copy", "-f", "mp4", "-movflags", "+faststart", "a.mp4"]));
    }

    #[test]
    fn a_whole_clip_overlay_is_the_plain_graph() {
        assert_eq!(BurnArgs::graph(&[(0.0, None)]), "[0:v][1:v]overlay=0:0[v]");
        assert_eq!(BurnArgs::graph(&[]), "");
    }

    #[test]
    fn timed_overlays_are_gated_and_chained() {
        assert_eq!(
            BurnArgs::graph(&[(0.0, None), (1.5, Some(4.5)), (2.0, None)]),
            "[0:v][1:v]overlay=0:0[v0];\
             [v0][2:v]overlay=0:0:enable='gte(t,1.500)*lt(t,4.500)'[v1];\
             [v1][3:v]overlay=0:0:enable='gte(t,2.000)'[v]"
        );
    }

    #[test]
    fn an_overlay_ends_before_the_frame_on_its_end_time() {
        assert_eq!(enable_clause(0.0, Some(3.0)), ":enable='gte(t,0.000)*lt(t,3.000)'");
        assert_eq!(enable_clause(0.0, None), "");
    }
    use crate::region::{record_rect_from_selection, DesktopBounds};

    fn words(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn profile() -> Profile {
        Profile {
            area: RecordArea::Monitor,
            fps: 60, size: RecordSize::Source, quality: RecordQuality::Balanced, encoder: EncoderKind::Libx264,
            proven: EncodeFacts::default(),
            format: RecordFormat::Mp4, tracks: false, kbps: 160, cursor: true, gif_fps: 15, gif_width: 1280,
        }
    }

    fn run(go: Option<Duration>) -> Run {
        Run { id: RecId(0xabc), part: 1, base_wall_us: 1_764_000_000_250_000, go,
              work: PathBuf::from(r"C:\Rec\clip.mkv"), graph: PathBuf::from(r"C:\State\g-1.txt"), size: None }
    }

    fn desktop() -> Capture {
        Capture::Gdigrab { region: None, desktop: (2560, 1440) }
    }

    fn pipe(track: Track, end: &str) -> SoundIn {
        SoundIn { track, pipe: format!(r"\\.\pipe\snapflare-rec-{end}") }
    }

    const BASE: &str = "[0:v]setpts=PTS-1764000000.250000/TB,setpts=round(PTS*TB*60)/60/TB,";
    const TAGS: [&str; 10] = ["-metadata", "snapflare_rec_id=00000000000000000000000000000abc",
                              "-metadata", "snapflare_part=1", "-metadata", "snapflare_fps=60",
                              "-metadata", "snapflare_go=0.000000",
                              "-metadata", "snapflare_base_wall=1764000000.250000"];
    const ENCODE: [&str; 20] = ["-c:v", "libx264", "-preset", "ultrafast", "-crf", "23", "-r", "60", "-g", "120",
                                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
                                "-color_range", "tv", "-bsf:v", H264_COLOUR];

    #[test]
    fn a_silent_desktop_recording_is_exact() {
        let sources = Sources { capture: desktop(), sound: Vec::new() };
        let mut want = words(&["-y", "-v", "verbose", "-copyts", "-progress", "pipe:1", "-stats_period", "0.25",
                               "-f", "gdigrab", "-framerate", "60", "-draw_mouse", "1",
                               "-i", "desktop", "-/filter_complex", r"C:\State\g-1.txt", "-map", "[v]"]);
        want.extend(words(&ENCODE));
        want.extend(words(&TAGS));
        want.extend(words(&["-f", "matroska", "-flush_packets", "1", "-cluster_time_limit", "1000", r"C:\Rec\clip.mkv"]));
        assert_eq!(RecordArgs::build(&profile(), &run(None), &sources), want);
        assert_eq!(RecordArgs::graph(&profile(), &run(None), &sources),
                   format!("{BASE}pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p[v]"));
    }

    #[test]
    fn a_region_with_both_sounds_on_separate_tracks_is_exact() {
        let area = record_rect_from_selection((320, 180, 640, 480), DesktopBounds::new(0, 0, 1920, 1080)).unwrap();
        let sources = Sources { capture: Capture::Gdigrab { region: Some(area), desktop: (1920, 1080) },
                                sound: vec![pipe(Track::Mic, "a"), pipe(Track::Sys, "b")] };
        let p = Profile { tracks: true, cursor: false, fps: 30, size: RecordSize::P720, quality: RecordQuality::High, ..profile() };
        let go = Some(Duration::from_micros(3_008_300));
        let mut want = words(&["-y", "-v", "verbose", "-copyts", "-progress", "pipe:1", "-stats_period", "0.25",
                               "-f", "gdigrab", "-framerate", "30", "-draw_mouse", "0",
                               "-offset_x", "320", "-offset_y", "180", "-video_size", "640x480", "-i", "desktop",
                               "-thread_queue_size", "1024", "-probesize", "32", "-f", "wav", "-max_size", "4096",
                               "-i", r"\\.\pipe\snapflare-rec-a",
                               "-thread_queue_size", "1024", "-probesize", "32", "-f", "wav", "-max_size", "4096",
                               "-i", r"\\.\pipe\snapflare-rec-b",
                               "-/filter_complex", r"C:\State\g-1.txt", "-/filter_complex", r"C:\State\g-1.sound.txt",
                               "-map", "[v]",
                               "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-r", "30", "-g", "60",
                               "-force_key_frames", "3.033333"]);
        want.extend(words(&ENCODE[10..20]));
        want.extend(words(&["-map", "[mix]", "-map", "[mic]", "-map", "[sys]",
                            "-c:a", "flac", "-compression_level", "0", "-sample_fmt", "s16",
                            "-metadata:s:a:0", "title=Mix", "-metadata:s:a:1", "title=Microphone",
                            "-metadata:s:a:2", "title=PC sound"]));
        let mut tags = TAGS.map(str::to_owned);
        tags[5] = "snapflare_fps=30".into();
        tags[7] = "snapflare_go=3.033333".into();
        want.extend(tags.iter().map(OsString::from));
        want.extend(words(&["-f", "matroska", "-flush_packets", "1", "-cluster_time_limit", "1000", r"C:\Rec\clip.mkv"]));
        assert_eq!(RecordArgs::build(&p, &run(go), &sources), want);
        // 640 x 480 fits 720: no scale.
        let video = "[0:v]setpts=PTS-1764000000.250000/TB,setpts=round(PTS*TB*30)/30/TB,pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p[v]";
        let sound = [
            "[1:a]asplit=2[mic][in1]",
            "[2:a]asplit=2[sys][in2]",
            "[in1][in2]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.97:level=0:latency=1[mix]",
        ].join(";\n");
        assert_eq!(RecordArgs::graph(&p, &run(go), &sources), video);
        assert_eq!(RecordArgs::sound_graph(&sources, &p), Some(sound.clone()));
        assert_eq!(RecordArgs::graphs(&p, &run(go), &sources), vec![
            (PathBuf::from(r"C:\State\g-1.txt"), video.to_owned()), (PathBuf::from(r"C:\State\g-1.sound.txt"), sound)]);
    }

    /// The video graph never reads a sound input, so a ddagrab in it runs on
    /// its own clock: in the sound's graph FFmpeg pulled it only when a pipe
    /// packet came (about 6 frames a second, live 2026-11-28).
    #[test]
    fn the_video_graph_never_reads_a_sound_input() {
        for (args, graph, _) in matrix() {
            assert!(!graph.contains(":a]"), "{graph}");
            let graphs = args.windows(2).filter(|w| w[0] == "-/filter_complex").count();
            let sounds = args.windows(2).filter(|w| w[0] == "-f" && w[1] == "wav").count();
            assert_eq!(graphs, if sounds == 0 { 1 } else { 2 }, "{args:?}");
        }
        let silent = Sources { capture: desktop(), sound: Vec::new() };
        assert_eq!(RecordArgs::sound_graph(&silent, &profile()), None);
        assert_eq!(RecordArgs::graphs(&profile(), &run(None), &silent).len(), 1);
    }

    #[test]
    fn one_source_is_the_mix_and_two_are_limited() {
        let one = Sources { capture: desktop(), sound: vec![pipe(Track::Sys, "a")] };
        assert_eq!(RecordArgs::sound_graph(&one, &profile()).as_deref(), Some("[1:a]anull[mix]"));
        let args = RecordArgs::build(&Profile { tracks: true, ..profile() }, &run(None), &one);
        assert_eq!(args.iter().filter(|a| a.to_str().is_some_and(|a| a.starts_with('['))).count(), 2, "[v] and [mix]");
        let two = Sources { capture: desktop(), sound: vec![pipe(Track::Mic, "a"), pipe(Track::Sys, "b")] };
        let graph = RecordArgs::sound_graph(&two, &profile()).unwrap();
        assert!(graph.ends_with("[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0,\
                                 alimiter=limit=0.97:level=0:latency=1[mix]"), "{graph}");
        // A GIF never writes separate tracks.
        let gif = Profile { tracks: true, format: RecordFormat::Gif, ..profile() };
        assert!(!RecordArgs::sound_graph(&two, &gif).unwrap().contains("asplit"));
    }

    #[test]
    fn the_picture_is_scaled_down_by_its_short_side_only() {
        assert_eq!(scaled_box((2560, 1440), Some(1080)), Some((1920, 1080)));
        assert_eq!(scaled_box((1080, 1920), Some(720)), Some((720, 1280)));
        assert_eq!(scaled_box((3641, 2241), Some(1080)), Some((1754, 1080)), "even sides");
        assert_eq!(scaled_box((1920, 1080), Some(1080)), None, "never up, nor to the same size");
        assert_eq!(scaled_box((1920, 1080), None), None);
        let p = Profile { size: RecordSize::P1080, ..profile() };
        let graph = RecordArgs::graph(&p, &run(None), &Sources { capture: desktop(), sound: Vec::new() });
        assert!(graph.contains("setpts=round(PTS*TB*60)/60/TB,scale=1920:1080:force_original_aspect_ratio=decrease,pad="),
                "{graph}");
    }

    #[test]
    fn a_later_part_is_scaled_and_padded_into_its_pieces_first_size() {
        let sources = Sources { capture: desktop(), sound: Vec::new() };
        let later = Run { part: 2, size: Some((1920, 1200)), ..run(None) };
        let graph = RecordArgs::graph(&profile(), &later, &sources);
        assert_eq!(graph, format!("{BASE}scale=1920:1200:force_original_aspect_ratio=decrease,\
                                   pad=1920:1200:(ow-iw)/2:(oh-ih)/2,{EVEN_PAD},format=yuv420p[v]"));
        let args = RecordArgs::build(&profile(), &later, &sources);
        assert!(args.contains(&OsString::from("snapflare_part=2")), "{args:?}");
        // the same size as the first part's needs nothing
        let same = Run { size: Some((2560, 1440)), ..run(None) };
        assert_eq!(RecordArgs::graph(&profile(), &same, &sources), RecordArgs::graph(&profile(), &run(None), &sources));
        assert_eq!(RecordArgs::out_size(&Profile { size: RecordSize::P1080, ..profile() }, &sources), (1920, 1080));
    }

    #[test]
    fn a_gif_recording_captures_at_the_gif_rate() {
        let p = Profile { format: RecordFormat::Gif, ..profile() };
        let args = RecordArgs::build(&p, &run(None), &Sources { capture: desktop(), sound: Vec::new() });
        let at = args.iter().position(|a| a == "-framerate").unwrap();
        assert_eq!(args[at + 1], "15");
        assert!(args.windows(2).any(|w| w[0] == "-r" && w[1] == "15"));
    }

    /// The video options of a silent desktop part of `p`, from `-c:v` to
    /// before `-r`.
    fn encoder_words(p: &Profile, desktop: (u32, u32)) -> Vec<String> {
        let args = RecordArgs::build(p, &run(None), &Sources { capture: Capture::Gdigrab { region: None, desktop }, sound: Vec::new() });
        let words: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let from = words.iter().position(|w| w == "-c:v").unwrap();
        let to = words.iter().position(|w| w == "-r").unwrap();
        words[from..to].to_vec()
    }

    #[test]
    fn high_balanced_and_small_differ_on_every_kind() {
        let by_quality = EncodeFacts { by_quality: true, max: None };
        let cases: [(EncoderKind, [&str; 3], &[&str]); 4] = [
            (EncoderKind::H264Mf, ["80", "65", "50"], &["-c:v", "h264_mf", "-hw_encoding", "1", "-profile:v", "100", "-rate_control", "quality", "-quality"]),
            (EncoderKind::H264Nvenc, ["19", "23", "28"], &["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq"]),
            (EncoderKind::H264Qsv, ["20", "24", "28"], &["-c:v", "h264_qsv", "-global_quality"]),
            (EncoderKind::Libx264, ["18", "23", "28"], &["-c:v", "libx264", "-preset", "ultrafast", "-crf"]),
        ];
        for (encoder, values, head) in cases {
            for (quality, value) in RecordQuality::ALL.into_iter().zip(values) {
                let got = encoder_words(&Profile { encoder, quality, proven: by_quality, ..profile() }, (2560, 1440));
                let mut want: Vec<String> = head.iter().map(|w| w.to_string()).collect();
                want.push(value.to_owned());
                if encoder == EncoderKind::H264Nvenc { want.extend(["-b:v".to_owned(), "0".to_owned()]); }
                assert_eq!(got, want, "{encoder:?} {quality:?}");
            }
        }
        let amf = encoder_words(&Profile { encoder: EncoderKind::H264Amf, quality: RecordQuality::Small, proven: by_quality, ..profile() }, (1920, 1080));
        assert_eq!(amf, ["-c:v", "h264_amf", "-rc", "cqp", "-qp_i", "28", "-qp_p", "28"]);
    }

    #[test]
    fn an_unproven_quality_mode_records_by_the_bitrate_table() {
        let p = Profile { encoder: EncoderKind::H264Mf, quality: RecordQuality::High, ..profile() };
        assert_eq!(encoder_words(&p, (2560, 1440)),
                   ["-c:v", "h264_mf", "-hw_encoding", "1", "-profile:v", "100", "-rate_control", "u_vbr", "-b:v", "24000k"]);
        let nvenc = Profile { encoder: EncoderKind::H264Nvenc, quality: RecordQuality::Small, fps: 30, ..profile() };
        assert_eq!(encoder_words(&nvenc, (1920, 1080)), ["-c:v", "h264_nvenc", "-preset", "p4", "-b:v", "3000k"]);
        // the rows, by the short side at or below
        assert_eq!(table_kbps(2160, 60, RecordQuality::Balanced), 25_000);
        assert_eq!(table_kbps(1600, 60, RecordQuality::Balanced), 15_000);
        assert_eq!(table_kbps(1080, 60, RecordQuality::High), 14_000);
        assert_eq!(table_kbps(480, 60, RecordQuality::Small), 2_500);
        assert_eq!(table_kbps(720, 30, RecordQuality::Balanced), 2_700);
    }

    #[test]
    fn a_graphics_card_part_takes_nv12_and_is_fitted_to_its_box() {
        let sources = Sources { capture: Capture::Gdigrab { region: None, desktop: (5120, 1440) }, sound: Vec::new() };
        let mf = Profile { encoder: EncoderKind::H264Mf, proven: EncodeFacts { by_quality: true, max: Some((4096, 1152)) },
                           ..profile() };
        assert_eq!(RecordArgs::graph(&mf, &run(None), &sources),
                   format!("{BASE}scale=4096:1152:force_original_aspect_ratio=decrease,pad=ceil(iw/2)*2:ceil(ih/2)*2,format=nv12[v]"));
        // the size setting first, then the box: 1440 short side fits
        let small = Profile { size: RecordSize::P720, ..mf };
        assert!(RecordArgs::graph(&small, &run(None), &sources).contains("scale=2560:720:"));
        // the CPU has no box
        let cpu = Profile { encoder: EncoderKind::Libx264, proven: EncodeFacts::default(), ..mf };
        assert!(RecordArgs::graph(&cpu, &run(None), &sources).ends_with(",format=yuv420p[v]"));
        assert_eq!(fit_into((3640, 2241), (2560, 1440)), Some((2338, 1440)));
        assert_eq!(fit_into((1080, 5760), (4096, 4096)), Some((768, 4096)));
        assert_eq!(fit_into((1920, 1080), (1920, 1080)), None);
    }

    #[test]
    fn the_probe_lists_are_exact() {
        let shape = ProbeArgs::shape(EncoderKind::H264Mf, (2560, 1440), true, Path::new("s.mkv"));
        let mut want = words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-progress", "pipe:1", "-f", "lavfi",
            "-i", "testsrc2=s=2560x1440:r=60:d=4.500000", "-filter_complex",
            "[0:v]select='lt(t\\,3)+gte(t\\,4)',setpts=PTS+0.500000/TB,pad=ceil(iw/2)*2:ceil(ih/2)*2,format=nv12[v]",
            "-map", "[v]", "-c:v", "h264_mf", "-hw_encoding", "1", "-profile:v", "100", "-rate_control", "quality",
            "-quality", "65", "-r", "60", "-g", "120", "-force_key_frames", "1.000000,2.016666,3.033333"]);
        want.extend(words(&ENCODE[10..20]));
        want.extend(words(&["-f", "matroska", "s.mkv"]));
        assert_eq!(shape, want);
        let low = ProbeArgs::quality(EncoderKind::H264Mf, Level::Lowest, Path::new("q.mkv"));
        assert!(low.windows(2).any(|w| w[0] == "-quality" && w[1] == "20"), "{low:?}");
        assert!(low.iter().any(|a| a == "[0:v]noise=alls=8:allf=t,format=nv12[v]"), "{low:?}");
        let low = ProbeArgs::quality(EncoderKind::H264Nvenc, Level::Lowest, Path::new("q.mkv"));
        assert!(low.windows(2).any(|w| w[0] == "-cq" && w[1] == "51"), "{low:?}");
        let jitter = ProbeArgs::jitter(EncoderKind::H264Mf, true, Path::new("j.mkv"));
        assert!(jitter.iter().any(|a| a == "testsrc2=s=640x360:r=60000/1001:d=20"), "{jitter:?}");
        assert!(jitter.iter().any(|a| a.to_string_lossy().contains("setpts=PTS+2000+floor(random(0)*2000),setpts=round(PTS*TB*60)/60/TB")));
        assert_eq!(ProbeArgs::trace(Path::new("s.mkv")), words(&["-nostdin", "-v", "info", "-copyts", "-i", "s.mkv",
            "-map", "0:v:0", "-c", "copy", "-bsf:v", "trace_headers", "-frames:v", "1", "-f", "null", "-"]));
        assert_eq!(shape_keys(30), [30, 61, 92]);
    }

    const SETPTS_60: &str = "setpts='if(eq(N\\,0)\\,st(0\\,RTCTIME/1000000-1764000000.250000-PTS*TB)\\,0)*0+\
                             round((PTS*TB+ld(0))*60)/60/TB'";

    fn input(output: u32, rotation: Rotation, grab: Option<(u32, u32, u32, u32)>, texture: (u32, u32),
             opened: (u32, u32), at: (u32, u32)) -> DdaInput {
        DdaInput { output, rotation, grab, texture, opened, at }
    }

    /// Brandon's primary monitor by ddagrab.
    fn primary() -> Capture {
        Capture::Ddagrab { adapter: 0, ids: (0x10de, 0x2208), crop: None,
                           inputs: vec![input(0, Rotation::Rotate0, None, (2560, 1440), (2560, 1440), (0, 0))] }
    }

    /// Both of Brandon's monitors: the portrait DISPLAY2 up and to the left.
    fn both(crop: Option<(u32, u32, u32, u32)>) -> Capture {
        Capture::Ddagrab { adapter: 0, ids: (0x10de, 0x2208), crop, inputs: vec![
            input(0, Rotation::Rotate0, None, (2560, 1440), (2560, 1440), (1080, 801)),
            input(1, Rotation::Rotate270, None, (1920, 1080), (1080, 1920), (0, 0)),
        ] }
    }

    #[test]
    fn a_monitor_by_ddagrab_is_exact() {
        let sources = Sources { capture: primary(), sound: vec![pipe(Track::Sys, "a")] };
        let mut want = words(&["-y", "-v", "verbose", "-copyts", "-progress", "pipe:1", "-stats_period", "0.25",
                               "-init_hw_device", "d3d11va=dda:0", "-filter_hw_device", "dda",
                               "-thread_queue_size", "1024", "-probesize", "32", "-f", "wav", "-max_size", "4096",
                               "-i", r"\\.\pipe\snapflare-rec-a", "-/filter_complex", r"C:\State\g-1.txt",
                               "-/filter_complex", r"C:\State\g-1.sound.txt", "-map", "[v]"]);
        want.extend(words(&ENCODE));
        want.extend(words(&["-map", "[mix]", "-c:a", "flac", "-compression_level", "0", "-sample_fmt", "s16",
                            "-metadata:s:a:0", "title=Mix"]));
        want.extend(words(&TAGS));
        want.extend(words(&["-f", "matroska", "-flush_packets", "1", "-cluster_time_limit", "1000", r"C:\Rec\clip.mkv"]));
        assert_eq!(RecordArgs::build(&profile(), &run(None), &sources), want);
        // ddagrab adds no input: the sound is input 0
        assert_eq!(RecordArgs::graph(&profile(), &run(None), &sources), format!(
            "ddagrab=output_idx=0:framerate=60:draw_mouse=1,hwdownload,format=bgra,crop=iw:ih:0:0,{SETPTS_60},\
             pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p[v]"));
        assert_eq!(RecordArgs::sound_graph(&sources, &profile()).as_deref(), Some("[0:a]anull[mix]"));
        assert_eq!(RecordArgs::identity(&profile(), &run(None), &sources), Some(Identity {
            ids: (0x10de, 0x2208),
            inputs: vec![IdentityInput { ddagrab: "Parsed_ddagrab_0".into(), output: 0, opened: (2560, 1440),
                                         crop: "Parsed_crop_3".into(), texture: (2560, 1440) }],
        }));
        assert_eq!(RecordArgs::identity(&profile(), &run(None), &Sources { capture: desktop(), sound: Vec::new() }), None);
    }

    #[test]
    fn a_region_on_a_rotated_monitor_is_grabbed_in_texture_space_and_turned_upright() {
        let capture = Capture::Ddagrab { adapter: 1, ids: (0x10de, 0x2208), crop: None, inputs: vec![
            input(1, Rotation::Rotate270, Some((1420, 100, 200, 400)), (200, 400), (1080, 1920), (0, 0))] };
        let sources = Sources { capture, sound: Vec::new() };
        let p = Profile { cursor: false, ..profile() };
        let args = RecordArgs::build(&p, &run(None), &sources);
        assert!(args.windows(2).any(|w| w[0] == "-init_hw_device" && w[1] == "d3d11va=dda:1"), "{args:?}");
        assert!(!args.iter().any(|a| a == "-i"), "no input at all: {args:?}");
        assert_eq!(RecordArgs::graph(&p, &run(None), &sources), format!(
            "ddagrab=output_idx=1:framerate=60:draw_mouse=0:offset_x=1420:offset_y=100:video_size=200x400,hwdownload,\
             format=bgra,crop=iw:ih:0:0,{SETPTS_60},transpose=cclock,pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p[v]"));
        let id = RecordArgs::identity(&p, &run(None), &sources).unwrap();
        assert_eq!((id.inputs[0].opened, id.inputs[0].texture), ((1080, 1920), (200, 400)));
        // a half turn is two
        let half = Capture::Ddagrab { adapter: 0, ids: (1, 2), crop: None,
                                      inputs: vec![input(0, Rotation::Rotate180, None, (1920, 1080), (1920, 1080), (0, 0))] };
        let graph = RecordArgs::graph(&p, &run(None), &Sources { capture: half, sound: Vec::new() });
        assert!(graph.contains(",transpose=clock,transpose=clock,pad="), "{graph}");
    }

    #[test]
    fn all_monitors_are_stacked_where_the_desktop_has_them() {
        let sources = Sources { capture: both(None), sound: vec![pipe(Track::Mic, "a")] };
        let graph = RecordArgs::graph(&profile(), &run(None), &sources);
        assert_eq!(graph, format!(
            "ddagrab=output_idx=0:framerate=60:draw_mouse=1,hwdownload,format=bgra,crop=iw:ih:0:0,{SETPTS_60}[s0];\n\
             ddagrab=output_idx=1:framerate=60:draw_mouse=1,hwdownload,format=bgra,crop=iw:ih:0:0,{SETPTS_60},transpose=cclock[s1];\n\
             [s0][s1]xstack=inputs=2:layout=1080_801|0_0:fill=black,pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p[v]"));
        // each input by its own instances: the first chain holds five filters
        let id = RecordArgs::identity(&profile(), &run(None), &sources).unwrap();
        let names: Vec<(&str, &str)> = id.inputs.iter().map(|i| (i.ddagrab.as_str(), i.crop.as_str())).collect();
        assert_eq!(names, [("Parsed_ddagrab_0", "Parsed_crop_3"), ("Parsed_ddagrab_5", "Parsed_crop_8")]);
        assert_eq!(sources.capture.size(), (3640, 2241));
        // a region across both: cropped from the stack, then scaled by its own size
        let p = Profile { size: RecordSize::P720, ..profile() };
        let cropped = Sources { capture: both(Some((880, 801, 1600, 900))), sound: Vec::new() };
        assert!(RecordArgs::graph(&p, &run(None), &cropped)
                    .ends_with("fill=black,crop=1600:900:880:801,scale=1280:720:force_original_aspect_ratio=decrease,\
                                pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p[v]"));
    }

    #[test]
    fn gdigrab_reads_a_region_by_its_place_on_the_desktop() {
        // a region on a monitor left of the primary: negative, as gdigrab
        // counts it, not from the desktop's corner
        let area = record_rect_from_selection((-1000, -700, 400, 300), DesktopBounds::new(-1080, -801, 3640, 2241)).unwrap();
        let args = RecordArgs::build(&profile(), &run(None), &Sources {
            capture: Capture::Gdigrab { region: Some(area), desktop: (3640, 2241) }, sound: Vec::new() });
        let at = args.iter().position(|a| a == "-offset_x").unwrap();
        assert_eq!(args[at..at + 6], words(&["-offset_x", "-1000", "-offset_y", "-700", "-video_size", "400x300"]));
    }

    /// Every recording list of the matrix, with its video graph and all its
    /// graphs' text joined.
    fn matrix() -> Vec<(Vec<OsString>, String, String)> {
        let area = record_rect_from_selection((10, 10, 400, 300), DesktopBounds::new(0, 0, 1920, 1080)).unwrap();
        let rotated = Capture::Ddagrab { adapter: 0, ids: (1, 2), crop: None,
                                         inputs: vec![input(1, Rotation::Rotate90, Some((8, 16, 300, 400)), (300, 400),
                                                            (1080, 1920), (0, 0))] };
        let captures = [Capture::Gdigrab { region: None, desktop: (3840, 2160) },
                        Capture::Gdigrab { region: Some(area), desktop: (3840, 2160) },
                        primary(), rotated, both(None), both(Some((0, 0, 640, 480)))];
        let mut out = Vec::new();
        for format in RecordFormat::ALL {
            for fps in [30, 60] {
                for size in RecordSize::ALL {
                    for quality in RecordQuality::ALL {
                        for (tracks, sound) in [(false, 0), (false, 1), (false, 2), (true, 2)] {
                            for capture in &captures {
                                for go in [None, Some(Duration::from_secs(3))] {
                                    // each kind and both rate controls in turn
                                    let n = out.len();
                                    let encoder = [EncoderKind::Libx264, EncoderKind::H264Mf, EncoderKind::H264Nvenc,
                                                   EncoderKind::H264Amf, EncoderKind::H264Qsv][n % 5];
                                    let proven = EncodeFacts { by_quality: n % 2 == 0, max: Some((2560, 1440)) };
                                    let p = Profile { format, fps, size, quality, tracks, encoder, proven, ..profile() };
                                    let s = Sources {
                                        capture: capture.clone(),
                                        sound: [pipe(Track::Mic, "a"), pipe(Track::Sys, "b")][..sound].to_vec(),
                                    };
                                    let all: Vec<String> = RecordArgs::graphs(&p, &run(go), &s).into_iter().map(|(_, g)| g).collect();
                                    out.push((RecordArgs::build(&p, &run(go), &s), RecordArgs::graph(&p, &run(go), &s),
                                              all.join(";\n")));
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// The filter names of a graph, split at `,` `;` `[` `]` and taken up to
    /// their `=`, with quoted option text (a `setpts` expression) left out.
    fn filter_names(graph: &str) -> Vec<String> {
        let unquoted: String = graph.split('\'').step_by(2).collect();
        unquoted.split([',', ';', '[', ']', '\n'])
            .map(|f| f.split('=').next().unwrap_or("").trim().to_owned())
            .filter(|f| !f.is_empty())
            .collect()
    }

    #[test]
    fn no_recording_list_carries_a_banned_flag_or_filter() {
        const FLAGS: [&str; 7] = ["-vf", "-af", "-fps_mode", "-ss", "-n", "-nostdin", "-filter_complex"];
        const FILTERS: [&str; 3] = ["fps", "aresample", "trim"];
        // Look-alikes that must pass the same checks.
        let corpus = ["-nostdinx", "snapflare_fps=60", r"C:\clips -ss\a.mkv", "-map"];
        for word in corpus {
            assert!(!FLAGS.contains(&word), "{word}");
        }
        assert_eq!(filter_names("[0:v]setpts=round(PTS*TB*60)/60/TB,pad=ceil(iw/2)*2[v]"), ["0:v", "setpts", "pad", "v"]);
        for (args, _, graph) in matrix() {
            for a in &args {
                let a = a.to_string_lossy();
                assert!(!FLAGS.contains(&a.as_ref()), "{a} in {args:?}");
            }
            assert!(!args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:v"), "{args:?}");
            for name in filter_names(&graph) {
                assert!(!FILTERS.contains(&name.as_str()), "{name} in {graph}");
            }
            // (ddagrab with no sound has no input at all)
            let copyts = args.iter().position(|a| a == "-copyts").unwrap();
            assert!(args.iter().position(|a| a == "-i").is_none_or(|i| copyts < i), "{args:?}");
        }
    }

    #[test]
    fn every_name_a_recording_emits_is_named() {
        let named = RecordArgs::names();
        for (args, _, graph) in matrix() {
            let stack_label = |n: &str| n.strip_prefix('s').is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()));
            for name in filter_names(&graph).iter().filter(|n| !n.contains(':') && !["v", "mix", "mic", "sys"].contains(&n.as_str())
                                                             && !n.starts_with("in") && !stack_label(n)) {
                assert!(named.filters.contains(&name.as_str()), "{name} in {graph}");
            }
            let after = |flag: &str| args.windows(2).filter(|w| w[0] == flag).map(|w| w[1].to_string_lossy().into_owned()).collect::<Vec<_>>();
            for e in after("-c:v").iter().chain(&after("-c:a")) { assert!(named.encoders.contains(&e.as_str()), "{e}"); }
            for f in after("-f") { assert!(named.muxers.contains(&f.as_str()) || named.demuxers.contains(&f.as_str()) || named.devices.contains(&f.as_str()), "{f}"); }
            for b in after("-bsf:v") { assert!(named.bsfs.iter().any(|n| b.starts_with(n)), "{b}"); }
        }
    }

    fn facts(p0: i64, frames: u64, k: i64, cut: u64, sound: bool) -> PartFacts {
        let ms = TimeBase { num: 1, den: 1000 };
        PartFacts { fps: 60, tb: ms, kept: usize::try_from(frames).unwrap(), p0, pmax: p0 + 1000, frames, k, cut,
                    sound: if sound { vec![(ms, 0)] } else { Vec::new() } }
    }

    #[test]
    fn the_scan_and_the_cut_copy_are_exact() {
        assert_eq!(ScanArgs::build(Path::new(r"C:\Rec\a b's\p.mkv")),
                   words(&["-nostdin", "-v", "error", "-copyts", "-i", r"C:\Rec\a b's\p.mkv",
                           "-map", "0", "-c", "copy", "-f", "framecrc", "-"]));
        assert_eq!(CutArgs::build(Path::new("p.mkv"), 252, Path::new("cut1.mkv")),
                   words(&["-nostdin", "-v", "warning", "-y", "-copyts", "-i", "p.mkv", "-map", "0:v:0", "-c", "copy",
                           "-frames:v", "252", "-map_metadata", "-1", "-f", "matroska", "cut1.mkv"]));
    }

    #[test]
    fn a_two_part_finish_is_exact() {
        let (mut one, mut two) = (facts(800, 360, 3000, 132, true), facts(600, 240, 600, 0, true));
        // a stream per track
        one.sound = vec![one.sound[0]; 2];
        two.sound = vec![two.sound[0]; 2];
        let parts = [
            JoinPart { video: Path::new(r"C:\Rec\it's é\p1.mkv"), audio: Path::new(r"C:\Rec\it's é\p1.mkv"), facts: &one },
            JoinPart { video: Path::new(r"C:\Rec\cut2.mkv"), audio: Path::new(r"C:\Rec\p2.mkv"), facts: &two },
        ];
        assert_eq!(concat_list(&parts), "ffconcat version 1.0\n\
            file 'C:\\Rec\\it'\\''s é\\p1.mkv'\ninpoint 0.800000\nduration 6.000000\n\
            file 'C:\\Rec\\cut2.mkv'\ninpoint 0.600000\nduration 4.000000\n");
        let f = Finish { parts: &parts, tracks: &[Track::Mix, Track::Mic], container: Container::Mp4, kbps: 160,
                         list: Path::new("l.txt"), graph: Path::new("g.txt"), out: Path::new("o.mp4.snapflare-part") };
        assert_eq!(FinishArgs::build(&f), words(&[
            "-nostdin", "-v", "warning", "-y", "-copyts", "-f", "concat", "-safe", "0", "-i", "l.txt",
            "-i", r"C:\Rec\it's é\p1.mkv", "-i", r"C:\Rec\p2.mkv", "-/filter_complex", "g.txt",
            "-map", "0:v:0", "-c:v", "copy", "-bsf:v", r"noise=amount=0:drop=lt(pts\,2200),setts=pts=PTS-2200:dts=DTS-2200",
            "-map", "[out_mix]", "-map", "[out_mic]", "-c:a", "aac", "-b:a", "160k",
            "-metadata:s:a:0", "title=Mix", "-metadata:s:a:0", "handler_name=Mix", "-disposition:a:0", "default",
            "-metadata:s:a:1", "title=Microphone", "-metadata:s:a:1", "handler_name=Microphone", "-disposition:a:1", "0",
            "-f", "mp4", "-movflags", "+faststart", "-video_track_timescale", "60", "o.mp4.snapflare-part"]));
        let graph = FinishArgs::graph(&f);
        assert_eq!(graph.lines().next(), Some("[1:a:0]atrim=start=3.000000:end=6.800000,asetpts=PTS-3.000000/TB,\
            aresample=async=1:min_hard_comp=0.001:first_pts=0,apad,atrim=end=3.800000[t1_mix];"));
        assert!(graph.contains("[2:a:1]atrim=start=0.600000:end=4.600000,"), "{graph}");
        assert!(graph.contains("[t1_mix][t2_mix]concat=n=2:v=0:a=1[out_mix];"), "{graph}");
        assert!(graph.ends_with("[t1_mic][t2_mic]concat=n=2:v=0:a=1[out_mic]"), "{graph}");
    }

    #[test]
    fn a_silent_or_soundless_part_still_joins() {
        let (one, two) = (facts(0, 120, 0, 0, true), facts(0, 60, 0, 0, false));
        let parts = [JoinPart { video: Path::new("1.mkv"), audio: Path::new("1.mkv"), facts: &one },
                     JoinPart { video: Path::new("2.mkv"), audio: Path::new("2.mkv"), facts: &two }];
        let f = Finish { parts: &parts, tracks: &[Track::Mix], container: Container::Mkv, kbps: 128,
                         list: Path::new("l"), graph: Path::new("g"), out: Path::new("o") };
        let args = FinishArgs::build(&f);
        assert_eq!(args.iter().filter(|a| *a == "-i").count(), 2, "the list and part 1's sound");
        assert!(FinishArgs::graph(&f).contains("anullsrc=r=48000:cl=stereo:d=1.000000[t2_mix]"));
        assert!(args.ends_with(&words(&["-f", "matroska", "o"])));
        // Separate tracks with a part that lost a source before it began:
        // its one stream is the mix, its mic and PC sound are silence.
        let mut three = facts(0, 120, 0, 0, true);
        three.sound = vec![three.sound[0]; 3];
        let lone = facts(0, 60, 0, 0, true);
        let parts = [JoinPart { video: Path::new("1.mkv"), audio: Path::new("1.mkv"), facts: &three },
                     JoinPart { video: Path::new("2.mkv"), audio: Path::new("2.mkv"), facts: &lone }];
        let split = Finish { parts: &parts, tracks: &[Track::Mix, Track::Mic, Track::Sys], ..f };
        let graph = FinishArgs::graph(&split);
        for want in ["[1:a:0]", "[1:a:1]", "[1:a:2]", "[2:a:0]atrim", "anullsrc=r=48000:cl=stereo:d=1.000000[t2_mic]",
                     "anullsrc=r=48000:cl=stereo:d=1.000000[t2_sys]"] {
            assert!(graph.contains(want), "{want}: {graph}");
        }
        assert!(!graph.contains("[2:a:1]") && !graph.contains("[2:a:2]"), "{graph}");
        // No sound at all: the video alone, no graph.
        let silent = Finish { tracks: &[], ..f };
        let args = FinishArgs::build(&silent);
        assert!(!args.iter().any(|a| a == "-/filter_complex" || a == "-c:a"), "{args:?}");
    }

    #[test]
    fn both_gif_runs_are_exact() {
        assert_eq!(GifArgs::palette(Path::new("l.txt"), 2200, 15, 1280, Path::new("p.png.part")), words(&[
            "-nostdin", "-v", "warning", "-y", "-copyts", "-f", "concat", "-safe", "0", "-i", "l.txt",
            "-filter_complex", "[0:v:0]trim=start_pts=2200,setpts=PTS-STARTPTS,fps=15,scale=1280:-2:flags=lanczos,palettegen=stats_mode=diff",
            "-frames:v", "1", "-update", "1", "-c:v", "png", "-f", "image2", "p.png.part"]));
        assert_eq!(GifArgs::gif(Path::new("l.txt"), Path::new("p.png"), 0, 10, 0, Path::new("o.gif.snapflare-part")), words(&[
            "-nostdin", "-v", "warning", "-y", "-copyts", "-f", "concat", "-safe", "0", "-i", "l.txt", "-i", "p.png",
            "-filter_complex", "[0:v:0]trim=start_pts=0,setpts=PTS-STARTPTS,fps=10,scale=iw:-2:flags=lanczos[x];[x][1:v]paletteuse=dither=sierra2_4a",
            "-f", "gif", "o.gif.snapflare-part"]));
    }

    #[test]
    fn every_list_but_the_recordings_carries_nostdin_and_copyts_first() {
        let one = facts(0, 60, 0, 0, true);
        let parts = [JoinPart { video: Path::new("1.mkv"), audio: Path::new("1.mkv"), facts: &one }];
        let f = Finish { parts: &parts, tracks: &[Track::Mix], container: Container::Mp4, kbps: 128,
                         list: Path::new("l"), graph: Path::new("g"), out: Path::new("o") };
        let lists = [ScanArgs::build(Path::new("p")), CutArgs::build(Path::new("p"), 1, Path::new("c")),
                     FinishArgs::build(&f), GifArgs::palette(Path::new("l"), 0, 15, 0, Path::new("p")),
                     GifArgs::gif(Path::new("l"), Path::new("p"), 0, 15, 0, Path::new("o"))];
        for args in lists {
            assert_eq!(args[0], "-nostdin", "{args:?}");
            let copyts = args.iter().position(|a| a == "-copyts").unwrap();
            let input = args.iter().position(|a| a == "-i").unwrap();
            assert!(copyts < input, "{args:?}");
        }
        for (args, _, _) in matrix().into_iter().take(4) {
            assert!(!args.iter().any(|a| a == "-nostdin"), "the recording reads q on its stdin");
        }
    }
}
