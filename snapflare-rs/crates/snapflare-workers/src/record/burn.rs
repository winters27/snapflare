//! The annotation burn: the editor's ink drawn into a copy of a clip, on the
//! `Burn` job. The copy is `<stem>_annotated` beside the clip, its name
//! claimed first so no file is ever written over; a GIF stays a GIF (the
//! burn makes an MP4 in the GIF work folder, which then becomes the GIF).
//!
//! The overlays are painted by the app's painter, which the binary hands to
//! the job's entry as `compose`; each run of ink that starts away from the
//! committed frame reads its own frame here, through an FFmpeg seek.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use snapflare_core::brand::gif_work_dir;
use snapflare_core::record::args::BurnArgs;
use snapflare_platform::child_api::VerifiedFfmpeg;
use snapflare_platform::jobs::{BurnJob, Compose, Converted, GIF_RECORDING};
use snapflare_platform::wake::WorkerToken;

/// The `Burn` job: the bundled FFmpeg checked on this thread, the copy
/// made, and one answer, the copy's path or why there is none.
pub fn run_burn(t: &WorkerToken, job: BurnJob, compose: Compose) {
    let made = crate::ffmpeg::find().and_then(|ffmpeg| burn_with(t, &ffmpeg, &job, compose));
    let _ = job.answer.send(Converted(made));
}

/// The folder and name stem of a clip's annotated copy: `<stem>_annotated`
/// beside it.
fn annotated_name(video: &Path) -> (PathBuf, String) {
    let stem = video.file_stem().map_or_else(|| "snapflare".to_owned(), |s| s.to_string_lossy().into_owned());
    let folder = video.parent().map_or_else(std::env::temp_dir, Path::to_path_buf);
    (folder, format!("{stem}_annotated"))
}

/// The burn with an FFmpeg already checked. A copy that is not made, or is
/// stopped, leaves nothing under its name.
fn burn_with(t: &WorkerToken, ffmpeg: &VerifiedFfmpeg, job: &BurnJob, compose: Compose) -> Result<PathBuf, String> {
    let gif = job.video.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    let (dir, stem) = annotated_name(&job.video);
    let (out, file) = crate::files::claim(&dir, &stem, &job.facts, if gif { "gif" } else { "mp4" })
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    drop(file);
    let made = if gif {
        let _ = std::fs::create_dir_all(gif_work_dir());
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let temp = gif_work_dir().join(format!("{millis}-{}-annotated.mp4", std::process::id()));
        let made = encode(t, ffmpeg, job, compose, &temp)
            .and_then(|()| crate::gif::convert(t, ffmpeg, &temp, &out, GIF_RECORDING, &job.stop));
        let _ = std::fs::remove_file(&temp);
        made
    } else {
        encode(t, ffmpeg, job, compose, &out)
    };
    match made {
        Ok(()) => Ok(out),
        Err(why) => {
            let _ = std::fs::remove_file(&out);
            Err(why)
        }
    }
}

/// Temp files removed when this goes out of scope, however the burn ends.
struct TempFiles(Vec<PathBuf>);

impl Drop for TempFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The overlays painted, each written as a transparent PNG, and laid over
/// `job.video` into the MP4 at `out`.
fn encode(t: &WorkerToken, ffmpeg: &VerifiedFfmpeg, job: &BurnJob, compose: Compose, out: &Path) -> Result<(), String> {
    let overlays = compose(&job.ink, &mut |at| crate::video::extract_frame_at(ffmpeg, &job.video, at));
    if overlays.is_empty() {
        return Err("there are no annotation overlays to burn in".to_owned());
    }
    let pngs = TempFiles(overlays.iter().map(|_| crate::ffmpeg::temp_file("snapflare_annotate_overlay", "png")).collect());
    for ((picture, _, _), png) in overlays.iter().zip(&pngs.0) {
        picture.save(png).map_err(|e| format!("could not write an overlay image: {e}"))?;
    }
    let windows: Vec<(f32, Option<f32>)> = overlays.iter().map(|&(_, start, end)| (start, end)).collect();
    crate::gif::run(t, ffmpeg, &BurnArgs::build(&job.video, &pngs.0, &windows, out), &job.stop)?;
    if std::fs::metadata(out).map_or(0, |m| m.len()) == 0 {
        return Err(format!("ffmpeg finished without error but {} is missing or empty", out.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_annotated_copy_sits_beside_the_original() {
        let (dir, stem) = annotated_name(Path::new("/tmp/vids/snapflare_20260606_101010.mp4"));
        assert_eq!((dir, stem.as_str()), (PathBuf::from("/tmp/vids"), "snapflare_20260606_101010_annotated"));
    }

    /// On our FFmpeg: a clip with three sound tracks burned twice (the
    /// second copy takes the next name), each copy keeping every track, and
    /// a burn stopped before it starts leaves nothing under its name.
    #[cfg(windows)]
    #[test]
    fn a_burn_keeps_every_track_and_never_writes_over_a_copy() {
        use image::{Rgba, RgbaImage};
        use snapflare_core::file_name::NameFacts;
        use snapflare_core::record::args::ScanArgs;
        use snapflare_core::record::timeline::Scan;
        use snapflare_platform::child_api::CancelFlag;
        use snapflare_platform::jobs::{BurnInk, OverlayGroup};
        use snapflare_platform::wake::{start_named, waking_channel, Body, Waker};

        let Some(path) = crate::record::lists::ffmpeg() else { return };
        let ffmpeg = VerifiedFfmpeg::checked(path.clone());
        let dir = std::env::temp_dir().join(format!("snapflare v5 burn {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let made = std::process::Command::new(&path)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=160x120:r=30:d=2"])
            .args(["-f", "lavfi", "-i", "sine=f=440:d=2", "-f", "lavfi", "-i", "sine=f=600:d=2", "-f", "lavfi", "-i", "sine=f=800:d=2"])
            .args(["-map", "0", "-map", "1", "-map", "2", "-map", "3", "-c:v", "libx264", "-c:a", "aac"])
            .arg(&clip).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));

        /// One whole-clip overlay and one from a seek at 1 s.
        fn compose(ink: &BurnInk, seek: &mut dyn FnMut(f32) -> Result<RgbaImage, String>) -> Vec<OverlayGroup> {
            let (w, h) = ink.frame.dimensions();
            assert_eq!(seek(1.0).unwrap().dimensions(), (w, h));
            let clear = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
            vec![(clear.clone(), 0.0, None), (clear, 1.0, Some(1.5))]
        }
        let job = |answer, stop| BurnJob {
            video: clip.clone(),
            ink: BurnInk { annotations: Vec::new(), frame: RgbaImage::new(160, 120), frame_t: 0.0, duration: Some(2.0) },
            facts: NameFacts::at(chrono::Local::now(), 0, 0), stop, answer,
        };
        let waker = Waker::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let (f, make) = (ffmpeg.clone(), job);
        let stopped = CancelFlag::new();
        stopped.cancel();
        let (answer, _rx) = waking_channel(&waker);
        let jobs = [make(answer.clone(), CancelFlag::new()), make(answer.clone(), CancelFlag::new()), make(answer, stopped)];
        start_named("work-test", Body::new(move |t| {
            let got: Vec<_> = jobs.iter().map(|j| burn_with(t, &f, j, compose)).collect();
            let _ = tx.send(got);
        })).unwrap();
        let got = rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
        let first = got[0].clone().unwrap();
        let second = got[1].clone().unwrap();
        assert_eq!(first, dir.join("clip_annotated.mp4"));
        assert_ne!(first, second, "the second burn takes the next name");
        for copy in [&first, &second] {
            let out = std::process::Command::new(&path).args(ScanArgs::build(copy)).output().unwrap();
            let scan = Scan::read(&String::from_utf8_lossy(&out.stdout)).unwrap();
            assert_eq!(scan.sound.len(), 3, "every track kept in {}", copy.display());
            assert!(!scan.video.is_empty());
        }
        assert_eq!(got[2], Err("cancelled".to_owned()));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 3, "the clip and two copies, nothing from the stopped burn: {left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
