//! A recording opened for annotating: the `VideoOpen` job finds the clip and
//! reads its first frame and length, and each `Seek` reads the frame under
//! the editor's playhead. Each is an FFmpeg run, which takes a moment on a
//! long clip, so neither runs on the loop.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use image::RgbaImage;
use snapflare_core::failure::PART_SUFFIX;
use snapflare_core::log;
use snapflare_platform::child_api::VerifiedFfmpeg;
use snapflare_platform::jobs::{SeekJob, Seeked, VideoOpenAnswer, VideoOpenJob, VideoOpened};
use snapflare_platform::wake::WorkerToken;

use crate::ffmpeg::{find, quiet, run_quiet, stderr_tail, temp_file};

/// The `VideoOpen` job.
pub fn open(_t: &WorkerToken, job: VideoOpenJob) {
    let answer = opened(job.last, &job.folder);
    let _ = job.answer.send(answer);
}

fn opened(last: Option<PathBuf>, folder: &Path) -> VideoOpenAnswer {
    let latest = last.filter(|p| p.exists()).or_else(|| newest_recording(folder));
    let Some(video) = latest else { return VideoOpenAnswer::NoRecording };
    let ffmpeg = match find() {
        Ok(f) => f,
        Err(e) => return VideoOpenAnswer::Failed(e),
    };
    let frame = match extract_frame_at(&ffmpeg, &video, 0.0) {
        Ok(f) => f,
        Err(e) => return VideoOpenAnswer::Failed(e),
    };
    // The length drives the editor's timeline. When it can't be read
    // (FFmpeg says N/A) the timeline is hidden and the whole clip is
    // annotated as one.
    let duration = probe_duration(&ffmpeg, &video).map_err(|e| log!("snapflare: couldn't read the clip's length: {e}")).ok();
    VideoOpenAnswer::Opened(VideoOpened { video, frame, duration })
}

/// The `Seek` job.
pub fn seek(_t: &WorkerToken, job: SeekJob) {
    let frame = find().and_then(|ffmpeg| extract_frame_at(&ffmpeg, &job.video, job.at));
    let _ = job.answer.send(Seeked { at: job.at, frame });
}

/// Whether a file in the recordings folder is a finished clip: an MP4 or a
/// GIF, and not a half-copied work file.
fn is_finished_clip(path: &Path) -> bool {
    let is_video = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("gif"));
    let is_work_file = path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().contains(PART_SUFFIX));
    is_video && !is_work_file
}

/// The most recently modified clip in the recordings folder. It backs
/// "Annotate last recording" after a restart, when the app no longer
/// remembers which clip that was. On equal times the first one listed wins.
fn newest_recording(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !is_finished_clip(&path) {
                return None;
            }
            let modified: SystemTime = entry.metadata().and_then(|m| m.modified()).ok()?;
            Some((modified, path))
        })
        .reduce(|best, next| if next.0 > best.0 { next } else { best })
        .map(|(_, path)| path)
}

/// Hours, minutes and seconds out of `HH:MM:SS.cc`, as seconds.
fn clock_seconds(stamp: &str) -> Option<f32> {
    let mut fields = stamp.split(':').map(|field| field.parse::<f32>().ok());
    let hours = fields.next()??;
    let minutes = fields.next()??;
    let seconds = fields.next()??;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// The clip length from the input banner FFmpeg prints on stderr:
/// `  Duration: 00:00:12.34, start: 0.000000, bitrate: 1234 kb/s`. Broken
/// files say `N/A`.
fn parse_ffmpeg_duration(stderr: &str) -> Option<f32> {
    let after_label = stderr
        .lines()
        .map(str::trim_start)
        .find_map(|line| line.strip_prefix("Duration:"))?;
    clock_seconds(after_label.split(',').next()?.trim())
}

/// The clip length in seconds. ffprobe is not bundled, but `ffmpeg -i <clip>`
/// prints the same banner before stopping with "at least one output file must
/// be specified"; that exit status is expected, only the banner matters.
fn probe_duration(ffmpeg: &VerifiedFfmpeg, video: &Path) -> Result<f32, String> {
    let mut cmd = quiet(ffmpeg);
    cmd.arg("-i").arg(video);
    let banner = run_quiet(cmd)?;
    parse_ffmpeg_duration(&String::from_utf8_lossy(&banner.stderr))
        .ok_or_else(|| format!("ffmpeg printed no duration for {}", video.display()))
}

/// The frame at `secs` into the clip, at the clip's own resolution. It goes
/// through a PNG in the temp folder and arrives as an RGBA buffer, like any
/// screenshot. `ffmpeg` is the one the job checked.
pub fn extract_frame_at(ffmpeg: &VerifiedFfmpeg, video: &Path, secs: f32) -> Result<RgbaImage, String> {
    let png = temp_file("snapflare_annotate_frame", "png");
    let mut cmd = quiet(ffmpeg);
    cmd.arg("-y");
    // `-ss` ahead of `-i` seeks on the input: jump to a keyframe, then decode
    // up to the exact time. Left off at 0 so the first frame is asked for the
    // way it always was.
    if secs > 0.0 {
        cmd.args(["-ss", &format!("{secs:.3}")]);
    }
    cmd.arg("-i").arg(video).args(["-frames:v", "1", "-update", "1"]).arg(&png);
    let run = run_quiet(cmd)?;
    if !run.status.success() {
        let _ = std::fs::remove_file(&png);
        let why = stderr_tail(&String::from_utf8_lossy(&run.stderr));
        return Err(format!("no frame could be read from {}: {why}", video.display()));
    }
    let decoded = image::open(&png);
    let _ = std::fs::remove_file(&png);
    let frame = decoded.map_err(|e| format!("the extracted frame would not decode: {e}"))?;
    Ok(frame.into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sf-video-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_newest_clip_wins_and_work_files_and_pictures_do_not() {
        let dir = scratch_dir("newest");
        let first = dir.join("a.mp4");
        let second = dir.join("b.mp4");
        std::fs::write(&first, b"1").unwrap();
        std::fs::write(dir.join("c.png"), b"1").unwrap();
        // A strictly later modification time for the second clip.
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&second, b"2").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(dir.join("d.mp4.snapflare-part"), b"3").unwrap();
        assert_eq!(newest_recording(&dir), Some(second));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_or_missing_folder_has_no_newest_clip() {
        let dir = scratch_dir("empty");
        assert_eq!(newest_recording(&dir), None);
        assert_eq!(newest_recording(&dir.join("not-here")), None);
        assert!(matches!(opened(None, &dir), VideoOpenAnswer::NoRecording));
        assert!(matches!(opened(Some(dir.join("gone.mp4")), &dir), VideoOpenAnswer::NoRecording),
            "a last recording deleted since counts for nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_gif_counts_as_a_clip() {
        assert!(is_finished_clip(Path::new("clip.GIF")));
        assert!(is_finished_clip(Path::new("clip.mp4")));
        assert!(!is_finished_clip(Path::new("clip.png")));
        assert!(!is_finished_clip(Path::new("clip.gif.snapflare-part")));
    }

    #[test]
    fn the_duration_is_read_from_the_input_banner() {
        // The real shape: two-space indent, field ended by a comma.
        let banner = "ffmpeg version 6.1.1 Copyright (c) 2000-2023 the FFmpeg developers\n\
            Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'clip.mp4':\n\
            \x20 Metadata:\n\
            \x20   encoder         : Lavf60.3.100\n\
            \x20 Duration: 00:00:12.34, start: 0.000000, bitrate: 2048 kb/s\n\
            \x20 Stream #0:0[0x1](und): Video: h264 (High), yuv420p, 1280x720\n";
        let secs = parse_ffmpeg_duration(banner).unwrap();
        assert!((secs - 12.34).abs() < 0.01, "got {secs}");
        let long = parse_ffmpeg_duration("  Duration: 01:02:03.45, start: 0.000000, bitrate: 5 kb/s\n").unwrap();
        assert!((long - 3723.45).abs() < 0.01, "got {long}");
    }

    #[test]
    fn no_duration_comes_back_for_na_or_a_missing_line() {
        let broken = "  Duration: N/A, start: 0.000000, bitrate: N/A\n";
        assert!(parse_ffmpeg_duration(broken).is_none());
        assert!(parse_ffmpeg_duration("nothing useful\n").is_none());
        assert!(parse_ffmpeg_duration("").is_none());
        assert_eq!(parse_ffmpeg_duration("  Duration: 00:12, start: 0\n"), None, "needs three fields");
    }
}
