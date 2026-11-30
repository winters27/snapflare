//! Video to GIF with FFmpeg, in two runs: the first finds the best 256
//! colors for the clip (`palettegen`), the second encodes with them
//! (`paletteuse`).
//!
//! One run with `split ... palettegen ... paletteuse` looks simpler, but the
//! palette only exists once the whole clip has been read, so FFmpeg holds
//! every decoded frame in memory until then: about 3.6 MB per 720p frame,
//! measured at 1.2 GB for 300 frames (2026-11-19). Two runs stay under
//! 100 MB for any length.
//!
//! Used by GIF recordings, Convert video and the annotation burn.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;

use snapflare_core::record::seam::WorkKind;
use snapflare_platform::child_api::{CancelFlag, VerifiedFfmpeg};
use snapflare_platform::jobs::GifOpts;
use snapflare_platform::wake::{Body, WorkerToken};

fn filters(o: GifOpts) -> String {
    match o.scale {
        Some(s) => format!("fps={},{s}", o.fps),
        None => format!("fps={}", o.fps),
    }
}

/// Run one: the palette, into `palette` (a PNG).
pub fn palette_args(src: &Path, palette: &Path, o: GifOpts) -> Vec<String> {
    vec![
        "-y".into(), "-i".into(), src.to_string_lossy().into_owned(),
        "-vf".into(), format!("{},palettegen=stats_mode=diff", filters(o)),
        palette.to_string_lossy().into_owned(),
    ]
}

/// Run two: the GIF, into `out`. `-f gif` names the format, so `out` may
/// end in anything (a `.part` work name).
pub fn gif_args(src: &Path, palette: &Path, out: &Path, o: GifOpts) -> Vec<String> {
    vec![
        "-y".into(), "-i".into(), src.to_string_lossy().into_owned(),
        "-i".into(), palette.to_string_lossy().into_owned(),
        "-lavfi".into(), format!("{}[x];[x][1:v]paletteuse=dither=sierra2_4a", filters(o)),
        "-f".into(), "gif".into(),
        out.to_string_lossy().into_owned(),
    ]
}

/// How long FFmpeg's stderr is waited for after it exits.
const STDERR_WAIT: Duration = Duration::from_secs(2);

/// Run `ffmpeg args` in its own kill slot, under the no-I/O watchdog,
/// killing it when `stop` is set. Its stderr is read as it comes on a
/// `GifHelper`, or a chatty FFmpeg blocks on a full pipe. The error is
/// FFmpeg's last line, or "cancelled".
pub fn run<S: AsRef<std::ffi::OsStr>>(t: &WorkerToken, ffmpeg: &VerifiedFfmpeg, args: &[S], stop: &CancelFlag)
    -> Result<(), String> {
    use crate::watched::{Look, Watched};
    let mut cmd = crate::ffmpeg::quiet(ffmpeg);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = Watched::spawn(&mut cmd).map_err(|e| format!("ffmpeg couldn't start: {e}"))?;
    let (tx, rx) = mpsc::channel();
    if let Some(mut pipe) = child.child_mut().stderr.take() {
        let reader = Body::new(move |_| {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut pipe, &mut text);
            let _ = tx.send(text);
        });
        let kind = WorkKind::GifHelper(crate::helpers::parent_id());
        if let Err(e) = crate::helpers::spawn().spawn(t, kind, reader, Body::new(|_| {})) {
            child.kill();
            return Err(format!("ffmpeg's output couldn't be read: {e:?}"));
        }
    }
    let status = loop {
        if stop.is_cancelled() {
            child.kill();
            return Err("cancelled".to_owned());
        }
        match child.look() {
            Look::Exited(st) => break st,
            Look::Running => std::thread::sleep(Duration::from_millis(50)),
            Look::Stalled => return Err("ffmpeg stopped reading and writing for 30 s and was ended".to_owned()),
        }
    };
    let text = rx.recv_timeout(STDERR_WAIT).unwrap_or_default();
    if status.success() { Ok(()) } else {
        Err(format!("ffmpeg: {}", text.lines().last().unwrap_or("failed")))
    }
}

/// `src` to a GIF at `out`, in two runs. The palette lives beside `out`
/// and is removed afterwards; on failure `out` is removed too.
pub fn convert(t: &WorkerToken, ffmpeg: &VerifiedFfmpeg, src: &Path, out: &Path, o: GifOpts, stop: &CancelFlag)
    -> Result<(), String> {
    let palette: PathBuf = {
        let mut p = out.as_os_str().to_owned();
        p.push(".palette.png");
        p.into()
    };
    let result = run(t, ffmpeg, &palette_args(src, &palette, o), stop)
        .and_then(|_| run(t, ffmpeg, &gif_args(src, &palette, out, o), stop));
    let _ = std::fs::remove_file(&palette);
    if result.is_err() { let _ = std::fs::remove_file(out); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::jobs::GIF_RECORDING;

    #[test]
    fn two_runs_and_the_second_reads_the_palette() {
        let (src, pal, out) = (Path::new("in.mp4"), Path::new("p.png"), Path::new("o.gif.part"));
        let a = palette_args(src, pal, GIF_RECORDING);
        assert!(a.iter().any(|s| s.contains("palettegen") && !s.contains("split")), "{a:?}");
        assert_eq!(a.last().unwrap(), "p.png");
        let b = gif_args(src, pal, out, GIF_RECORDING);
        let lavfi = &b[b.iter().position(|s| s == "-lavfi").unwrap() + 1];
        assert!(lavfi.contains("[1:v]paletteuse") && lavfi.starts_with("fps=15,"), "{lavfi}");
        assert_eq!(b.iter().filter(|s| *s == "-i").count(), 2, "the palette is the second input");
        let f = b.iter().position(|s| s == "-f").unwrap();
        assert_eq!(b[f + 1], "gif", "a work name with any ending still makes a GIF");
        assert_eq!(b.last().unwrap(), "o.gif.part");
    }

    #[test]
    fn the_two_command_lines_carry_the_rate_and_the_cap() {
        let opts = GifOpts { fps: 12, scale: Some("scale='min(1280,iw)':'-2'") };
        let (src, out, palette) = (Path::new("in.mp4"), Path::new("out.gif"), Path::new("out.gif.palette.png"));
        assert_eq!(palette_args(src, palette, opts), [
            "-y", "-i", "in.mp4",
            "-vf", "fps=12,scale='min(1280,iw)':'-2',palettegen=stats_mode=diff",
            "out.gif.palette.png",
        ]);
        assert_eq!(gif_args(src, palette, out, opts), [
            "-y", "-i", "in.mp4", "-i", "out.gif.palette.png",
            "-lavfi", "fps=12,scale='min(1280,iw)':'-2'[x];[x][1:v]paletteuse=dither=sierra2_4a",
            "-f", "gif", "out.gif",
        ]);
    }

    /// Needs a dev build's FFmpeg: `cargo test -- --ignored gif::`.
    #[test]
    #[ignore]
    fn encodes_a_two_second_clip() {
        use snapflare_platform::wake::start_named;
        let ffmpeg = crate::ffmpeg::dev_copy();
        let dir = std::env::temp_dir().join(format!("sf-gif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("clip.mp4");
        let made = std::process::Command::new(ffmpeg.path())
            .args(["-y", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=15", "-t", "2", "-pix_fmt", "yuv420p"])
            .arg(&src).output().unwrap();
        assert!(made.status.success());
        let (tx, rx) = mpsc::channel();
        let (f, d) = (ffmpeg.clone(), dir.clone());
        start_named("work-test", Body::new(move |t| {
            let out = d.join("clip.gif.part");
            let ok = convert(t, &f, &d.join("clip.mp4"), &out, GIF_RECORDING, &CancelFlag::new());
            let fail = convert(t, &f, &d.join("missing.mp4"), &d.join("x.gif"), GIF_RECORDING, &CancelFlag::new());
            let _ = tx.send((ok, fail));
        })).unwrap();
        let (ok, fail) = rx.recv_timeout(Duration::from_secs(60)).unwrap();
        ok.unwrap();
        let bytes = std::fs::read(dir.join("clip.gif.part")).unwrap();
        assert_eq!(&bytes[..6], b"GIF89a");
        // More than one frame: a graphic control extension per frame.
        assert!(bytes.windows(2).filter(|w| w == &[0x21, 0xF9]).count() > 1);
        assert!(fail.is_err() && !dir.join("x.gif").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
