//! The built lists, run on our FFmpeg: two parts recorded through
//! `RecordArgs`'s own lists (the capture and the pipes swapped for lavfi
//! sources of a fixed length), scanned, a sleeping part's cut copy, the
//! finish to MP4 and to MKV and the two GIF runs, each judged by the output
//! rules, never by the exit code. In a folder whose name holds a space, an
//! apostrophe and an e with an accent.
//!
//! The FFmpeg is `SNAPFLARE_TEST_FFMPEG`, else the dev build's copy beside
//! the test binary's folder. With neither, the test prints a skip line, and
//! fails under CI.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use snapflare_core::record::args::{
    concat_list, Capture, Container, CutArgs, Finish, FinishArgs, GifArgs, JoinPart, Profile, RecordArgs, Run,
    ScanArgs, SoundIn, Sources, Track,
};
use snapflare_core::record::contract::{EncoderKind, RecId};
use snapflare_core::record::timeline::{judge_cut, judge_gif, judge_output, part_facts, Scan};
use snapflare_core::settings::{RecordFormat, RecordQuality, RecordSize};

/// The FFmpeg to run, or `None` to skip.
pub(crate) fn ffmpeg() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("SNAPFLARE_TEST_FFMPEG") {
        let named = PathBuf::from(named);
        assert!(named.is_file(), "SNAPFLARE_TEST_FFMPEG names no file: {}", named.display());
        return Some(named);
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.parent()?.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
    if beside.is_file() { return Some(beside); }
    assert!(std::env::var_os("CI").is_none(), "no FFmpeg to run the built lists on under CI");
    println!("skipped: no FFmpeg (set SNAPFLARE_TEST_FFMPEG)");
    None
}

/// Run FFmpeg with `args`, its stdout into `stdout` when given; its stderr.
fn run(ffmpeg: &Path, args: &[OsString], stdout: Option<&Path>) -> String {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::piped());
    match stdout {
        Some(file) => { cmd.stdout(std::fs::File::create(file).unwrap()); }
        None => { cmd.stdout(Stdio::null()); }
    }
    let done = cmd.output().unwrap();
    String::from_utf8_lossy(&done.stderr).into_owned()
}

/// A recording list with its capture and pipes swapped for lavfi sources
/// of `secs` seconds: testsrc2 at the capture's size and rate, and a stereo
/// 48 kHz tone per pipe.
pub(crate) fn on_lavfi(args: Vec<OsString>, size: (u32, u32), fps: u32, secs: u32) -> Vec<OsString> {
    let words: Vec<String> = args.into_iter().map(|a| a.into_string().unwrap()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if words[i] == "-f" && words[i + 1] == "gdigrab" {
            let end = words[i..].iter().position(|w| w == "desktop").unwrap() + i;
            out.extend(["-f".into(), "lavfi".into(), "-i".into(),
                        format!("testsrc2=s={}x{}:r={fps}:d={secs}", size.0, size.1)]);
            i = end + 1;
        } else if words[i] == "-thread_queue_size" {
            out.extend(["-f".into(), "lavfi".into(), "-i".into(),
                        format!("sine=frequency=440:r=48000:d={secs},aformat=channel_layouts=stereo")]);
            i += 10;
        } else {
            out.push(words[i].clone());
            i += 1;
        }
    }
    out.into_iter().map(OsString::from).collect()
}

/// A ddagrab recording's list and graph with each `ddagrab` (and its
/// download) swapped for a `testsrc2` of its texture size and `secs`
/// seconds on ddagrab's 1/1e6 time base, and the card's device options gone,
/// so the rest of the chain (the rebase and snap, the turns, `xstack`) runs
/// with no graphics card.
fn dda_on_lavfi(args: Vec<OsString>, graph: &str, sources: &Sources, fps: u32, secs: u32) -> (Vec<OsString>, String) {
    let Capture::Ddagrab { inputs, .. } = &sources.capture else { panic!("not ddagrab") };
    let mut out = Vec::new();
    let mut words = args.into_iter();
    while let Some(w) = words.next() {
        if w == "-init_hw_device" || w == "-filter_hw_device" { words.next(); } else { out.push(w); }
    }
    let mut n = 0;
    let chains: Vec<String> = graph.split(";\n").map(|chain| {
        let Some(at) = chain.strip_prefix("ddagrab=").and_then(|_| chain.find(",crop=iw:ih:0:0")) else { return chain.to_owned() };
        let (w, h) = inputs[n].texture;
        n += 1;
        format!("testsrc2=s={w}x{h}:r={fps}:d={secs},format=bgra,settb=1/1000000{}", &chain[at..])
    }).collect();
    (out, chains.join(";\n"))
}

#[test]
fn a_stacked_and_turned_ddagrab_graph_runs_on_lavfi() {
    use snapflare_core::record::capture::{DdaInput, Rotation};
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = std::env::temp_dir().join(format!("snapflare v11 it's \u{e9} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let profile = Profile {
        area: snapflare_core::settings::RecordArea::All, fps: 30, size: RecordSize::Source,
        quality: RecordQuality::Balanced, encoder: EncoderKind::Libx264, proven: Default::default(),
        format: RecordFormat::Mp4, tracks: false,
        kbps: 160, cursor: true, gif_fps: 15, gif_width: 0,
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    let run_ = Run { id: RecId(0x11), part: 1, base_wall_us: u64::try_from(now.as_micros()).unwrap(), go: None,
                     work: dir.join("stack.mkv"), graph: dir.join("graph.txt"), size: None };
    // a landscape monitor beside a portrait one turned upright from its
    // landscape texture, and a tone
    let input = |output, rotation, at| DdaInput { output, rotation, grab: None, texture: (320, 240),
                                                  opened: (0, 0), at };
    let sources = Sources {
        capture: Capture::Ddagrab { adapter: 0, ids: (0, 0), crop: None,
                                    inputs: vec![input(0, Rotation::Rotate0, (0, 40)), input(1, Rotation::Rotate270, (320, 0))] },
        sound: vec![SoundIn { track: Track::Mic, pipe: "a".into() }],
    };
    assert_eq!(sources.capture.size(), (560, 320));
    let (args, graph) = dda_on_lavfi(RecordArgs::build(&profile, &run_, &sources),
                                     &RecordArgs::graph(&profile, &run_, &sources), &sources, 30, 2);
    std::fs::write(&run_.graph, graph).unwrap();
    std::fs::write(run_.sound_graph(), RecordArgs::sound_graph(&sources, &profile).unwrap()).unwrap();
    let args = on_lavfi(args, (0, 0), 30, 2);
    let said = run(&ffmpeg, &args, None);
    assert!(said.contains(", 560x320"), "the stack's size:\n{said}");
    let scan = scan(&ffmpeg, &dir, &run_.work);
    // one frame per tick, nothing doubled by two clocks
    assert_eq!(scan.video.len(), 60, "{said}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Opt-in probe: 2 s (120 frames at 60 fps) of this PC's primary monitor
/// through the mapping and `RecordArgs`' own ddagrab list, on our FFmpeg
/// (`SNAPFLARE_TEST_FFMPEG` naming a 7.1.2, else the build's copy): FFmpeg's lines name the card,
/// output and texture the mapping expects, every frame is there at the
/// monitor's size, and the capture kept up (no frames repeated to fill).
#[test]
#[ignore = "records 2 s of this PC's primary monitor with ddagrab on the local FFmpeg"]
fn ddagrab_records_the_primary_monitor_at_full_rate() {
    use snapflare_core::record::capture::{self, Target};
    use snapflare_core::record::contract::CaptureKind;
    let ffmpeg = ffmpeg().expect("an FFmpeg to probe");
    let map = crate::record::display_map::read();
    let plan = capture::plan(&map, Target::Monitor { at: (0, 0) }, (0, 0));
    assert_eq!(plan.first.kind(), CaptureKind::Ddagrab, "{map:#?}");
    let dir = std::env::temp_dir().join(format!("snapflare v11 probe {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let profile = Profile {
        area: snapflare_core::settings::RecordArea::Monitor, fps: 60, size: RecordSize::Source,
        quality: RecordQuality::Balanced, encoder: EncoderKind::Libx264, proven: Default::default(),
        format: RecordFormat::Mp4, tracks: false,
        kbps: 160, cursor: true, gif_fps: 15, gif_width: 0,
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    let run_ = Run { id: RecId(0x11), part: 1, base_wall_us: u64::try_from(now.as_micros()).unwrap(), go: None,
                     work: dir.join("primary.mkv"), graph: dir.join("graph.txt"), size: None };
    let sources = Sources { capture: plan.first.clone(), sound: Vec::new() };
    for (path, text) in RecordArgs::graphs(&profile, &run_, &sources) { std::fs::write(path, text).unwrap(); }
    let mut args = RecordArgs::build(&profile, &run_, &sources);
    let out = args.pop().unwrap();
    args.extend(["-frames:v".into(), "120".into(), out]);
    let said = run(&ffmpeg, &args, None);
    // (the status line is redrawn after a carriage return)
    let lines: Vec<String> = said.split(['\n', '\r']).map(str::to_owned).collect();
    let identity = RecordArgs::identity(&profile, &run_, &sources).unwrap();
    assert!(identity.holds(&lines), "{identity:?} in:\n{said}");
    let (w, h) = sources.capture.size();
    assert!(said.contains(&format!(", {w}x{h}")), "the monitor's size {w}x{h}:\n{said}");
    let scan = scan(&ffmpeg, &dir, &run_.work);
    assert_eq!(scan.video.len(), 120, "{said}");
    // the last status line names dup= only when frames were repeated
    let status = lines.iter().rev().find(|l| l.starts_with("frame=")).cloned().unwrap_or_default();
    let dup = status.split("dup=").nth(1).and_then(|d| d.split_whitespace().next()).map_or(0, |d| d.parse::<u32>().unwrap());
    assert!(dup <= 6, "the capture kept up: {status}");
    println!("{status}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A part recorded from lavfi through `RecordArgs` with `sound` of its two
/// sound sources, and its scan.
fn record(ffmpeg: &Path, dir: &Path, profile: &Profile, part: u32, go: Option<Duration>, sound: usize, secs: u32)
    -> (PathBuf, Scan)
{
    let run_ = Run {
        id: RecId(0x5eed), part, base_wall_us: 0, go,
        work: dir.join(format!("clip.part{part}.mkv")), graph: dir.join(format!("graph-{part}.txt")), size: None,
    };
    let pipes = [SoundIn { track: Track::Mic, pipe: "a".into() }, SoundIn { track: Track::Sys, pipe: "b".into() }];
    let sources = Sources { capture: Capture::Gdigrab { region: None, desktop: (320, 240) },
                            sound: pipes[..sound].to_vec() };
    for (path, text) in RecordArgs::graphs(profile, &run_, &sources) { std::fs::write(path, text).unwrap(); }
    let args = on_lavfi(RecordArgs::build(profile, &run_, &sources), (320, 240), profile.fps, secs);
    let said = run(ffmpeg, &args, None);
    assert!(std::fs::metadata(&run_.work).is_ok_and(|m| m.len() > 0), "part {part} was not written:\n{said}");
    let scan = scan(ffmpeg, dir, &run_.work);
    (run_.work, scan)
}

fn scan(ffmpeg: &Path, dir: &Path, file: &Path) -> Scan {
    let out = dir.join("scan.txt");
    let said = run(ffmpeg, &ScanArgs::build(file), Some(&out));
    Scan::read(&std::fs::read_to_string(&out).unwrap()).unwrap_or_else(|e| panic!("{e:?} in {}:\n{said}", file.display()))
}

#[test]
fn ffmpeg_accepts_every_built_list() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = std::env::temp_dir().join(format!("snapflare v4 it's \u{e9} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let profile = Profile {
        area: snapflare_core::settings::RecordArea::Monitor, fps: 30, size: RecordSize::Source, quality: RecordQuality::Balanced, encoder: EncoderKind::Libx264,
        proven: Default::default(), format: RecordFormat::Mp4, tracks: true, kbps: 160, cursor: true, gif_fps: 15, gif_width: 0,
    };

    // Part 1: 6 s with both sounds as separate tracks and a 2 s countdown;
    // part 2: 4 s with no sound, ended at a sleep 3 s in.
    let (p1, scan1) = record(&ffmpeg, &dir, &profile, 1, Some(Duration::from_secs(2)), 2, 6);
    let (p2, scan2) = record(&ffmpeg, &dir, &profile, 2, None, 0, 4);
    let one = part_facts(&scan1, 30, Some(Duration::from_secs(2)), None).unwrap().unwrap();
    let two = part_facts(&scan2, 30, None, Some(Duration::from_secs(3))).unwrap().unwrap();
    assert_eq!((one.frames, one.cut, one.kept_frames()), (180, 60, 120), "{one:?}");
    // Up to 90 frames: B-frames shown before the sleep but decoded after
    // the first packet past it are not kept.
    assert!(two.kept as u64 == two.frames && (85..=90).contains(&two.kept), "{two:?}");
    assert_eq!(one.sound.len(), 3, "the mix, the mic and the computer's sound");

    // Part 2's cut copy, judged packet by packet.
    let cut2 = dir.join("clip.cut2.mkv");
    let said = run(&ffmpeg, &CutArgs::build(&p2, two.kept, &cut2), None);
    judge_cut(&scan2, &scan(&ffmpeg, &dir, &cut2), &said, two.kept).unwrap();

    let parts = [JoinPart { video: &p1, audio: &p1, facts: &one }, JoinPart { video: &cut2, audio: &p2, facts: &two }];
    let list = dir.join("list.txt");
    std::fs::write(&list, concat_list(&parts)).unwrap();
    let kept: Vec<u64> = parts.iter().map(|p| p.facts.kept_frames()).collect();
    for (container, ext) in [(Container::Mp4, "mp4"), (Container::Mkv, "mkv")] {
        let out = dir.join(format!("clip.{ext}.snapflare-part"));
        let graph = dir.join("finish.txt");
        let finish = Finish { parts: &parts, tracks: &[Track::Mix, Track::Mic, Track::Sys], container, kbps: 160,
                              list: &list, graph: &graph, out: &out };
        std::fs::write(&graph, FinishArgs::graph(&finish)).unwrap();
        let said = run(&ffmpeg, &FinishArgs::build(&finish), None);
        let made = scan(&ffmpeg, &dir, &out);
        judge_output(&made, &said, &kept, 30).unwrap_or_else(|e| panic!("{ext}: {e:?}\n{said}"));
        assert_eq!(made.sound.len(), 3, "{ext}: every track");
    }

    // Separate tracks with a part that lost a source before it began: its
    // one stream is the mix, its mic and PC sound tracks silence, and the
    // finish still passes.
    let (p3, scan3) = record(&ffmpeg, &dir, &profile, 3, None, 1, 3);
    let three = part_facts(&scan3, 30, None, None).unwrap().unwrap();
    assert_eq!(three.sound.len(), 1, "the mix alone");
    let lost = [JoinPart { video: &p1, audio: &p1, facts: &one }, JoinPart { video: &p3, audio: &p3, facts: &three }];
    let lost_list = dir.join("list-lost.txt");
    std::fs::write(&lost_list, concat_list(&lost)).unwrap();
    let out = dir.join("clip-lost.mp4.snapflare-part");
    let graph = dir.join("finish-lost.txt");
    let finish = Finish { parts: &lost, tracks: &[Track::Mix, Track::Mic, Track::Sys], container: Container::Mp4, kbps: 160,
                          list: &lost_list, graph: &graph, out: &out };
    std::fs::write(&graph, FinishArgs::graph(&finish)).unwrap();
    let said = run(&ffmpeg, &FinishArgs::build(&finish), None);
    let made = scan(&ffmpeg, &dir, &out);
    let kept_lost: Vec<u64> = lost.iter().map(|p| p.facts.kept_frames()).collect();
    judge_output(&made, &said, &kept_lost, 30).unwrap_or_else(|e| panic!("a lost source: {e:?}\n{said}"));
    assert_eq!(made.sound.len(), 3, "a lost source keeps every track");

    // The GIF, in two runs from the same list.
    let palette = dir.join("palette.png");
    let cut = one.cut_ticks();
    let said = run(&ffmpeg, &GifArgs::palette(&list, cut, 15, 0, &palette), None);
    assert!(palette.is_file(), "{said}");
    let gif = dir.join("clip.gif.snapflare-part");
    let said = run(&ffmpeg, &GifArgs::gif(&list, &palette, cut, 15, 0, &gif), None);
    judge_gif(&scan(&ffmpeg, &dir, &gif), &said, kept.iter().sum(), 30, 15).unwrap_or_else(|e| panic!("{e:?}\n{said}"));

    std::fs::remove_dir_all(&dir).unwrap();
}
