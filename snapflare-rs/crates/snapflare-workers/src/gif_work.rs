//! A GIF recording's last steps: the `Gif` job makes its MP4 into the GIF
//! and names it in the recordings folder, or keeps the MP4 there when that
//! fails; and at start-up, the MP4s an earlier run left unconverted are
//! kept the same way.

use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use snapflare_core::brand::{gif_work_dir, old_cache_dir};
use snapflare_core::failure::PART_SUFFIX;
use snapflare_core::file_name::NameFacts;
use snapflare_core::record::contract::{GifEvent, GifFailWhy, GifReq};
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{GifJob, GIF_RECORDING};
use snapflare_platform::wake::WorkerToken;

/// Frame Fang's work name for a file still being copied into place.
const OLD_PART_SUFFIX: &str = ".framefang-part";

/// The `Gif` job.
pub fn run(t: &WorkerToken, job: GifJob) {
    let GifReq::FromMp4 { mp4 } = &job.what;
    let made = make(t, mp4, &job.folder, &job.pattern, &job.facts, &job.stop);
    let _ = job.answer.send(made);
}

/// Convert `mp4` into a GIF and name it; on failure the MP4 is kept in
/// `folder` instead.
fn make(t: &WorkerToken, mp4: &Path, folder: &Path, pattern: &str, facts: &NameFacts, stop: &CancelFlag) -> GifEvent {
    let staging = part_path(&mp4.with_extension("gif"));
    let give_up = |text: String| GifEvent::Failed {
        entry: None,
        why: GifFailWhy::Error { text, kept: keep_gif_mp4(mp4, folder, pattern, facts) },
    };
    let made = crate::ffmpeg::find().and_then(|ffmpeg| crate::gif::convert(t, &ffmpeg, mp4, &staging, GIF_RECORDING, stop));
    if let Err(e) = made {
        return give_up(e);
    }
    match place(folder, pattern, facts, &staging) {
        Ok(path) => {
            let _ = std::fs::remove_file(mp4);
            GifEvent::Saved { entry: None, path, recovered: false, left: Vec::new() }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&staging);
            give_up(e)
        }
    }
}

/// Where Frame Fang left GIF recordings waiting: its cache folder, or the
/// temp folder when it had none.
fn old_gif_work_dirs() -> Vec<PathBuf> {
    old_cache_dir().map(|d| d.join("gif-work")).into_iter()
        .chain([std::env::temp_dir().join("framefang-gif-work")])
        .collect()
}

/// The name a file is copied under until it is whole.
fn part_path(to: &Path) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(PART_SUFFIX);
    name.into()
}

/// Move `from` onto `to` (which may already exist, empty, as a claimed name).
/// A rename when possible; across drives, a copy and then a delete.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Copy beside the target under the work name and rename only once it is
    // whole: a quit halfway must never leave a cut-off file under the real
    // name (the start-up sweep deletes work names).
    let staging = part_path(to);
    match std::fs::copy(from, &staging).and_then(|_| std::fs::rename(&staging, to)) {
        Ok(()) => {
            let _ = std::fs::remove_file(from);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&staging);
            let _ = std::fs::remove_file(to);
            Err(e)
        }
    }
}

/// Keep a GIF recording's MP4 in `dir` under a name of its own. `None` when
/// no name could be claimed or the move failed.
pub fn keep_gif_mp4(work: &Path, dir: &Path, pattern: &str, facts: &NameFacts) -> Option<PathBuf> {
    let _ = std::fs::create_dir_all(dir);
    let (path, claimed) = crate::files::claim(dir, pattern, facts, "mp4").ok()?;
    drop(claimed);
    move_file(work, &path).ok()?;
    Some(path)
}

/// Claim the GIF's final name and move the finished file onto it.
fn place(dir: &Path, pattern: &str, facts: &NameFacts, finished: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::create_dir_all(dir);
    let (path, claimed) = crate::files::claim(dir, pattern, facts, "gif").map_err(|e| e.to_string())?;
    drop(claimed);
    move_file(finished, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Files in the work folder left by an earlier run. This run's own files carry
/// its process id in the name and are skipped.
fn leftovers_from_earlier_runs(frame_fangs_too: bool) -> Vec<PathBuf> {
    let mine = format!("-{}.", std::process::id());
    let old = if frame_fangs_too { old_gif_work_dirs() } else { Vec::new() };
    std::iter::once(gif_work_dir()).chain(old)
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|listing| listing.flatten().map(|entry| entry.path()))
        .filter(|path| !path.file_name().is_some_and(|n| n.to_string_lossy().contains(&mine)))
        .collect()
}

/// Remove half-copied files a quit left in the recordings folder (Frame
/// Fang's work name too, when no Frame Fang can be running).
fn clear_part_files(recordings: &Path, frame_fangs_too: bool) {
    let Ok(listing) = std::fs::read_dir(recordings) else { return };
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(PART_SUFFIX) || (frame_fangs_too && name.ends_with(OLD_PART_SUFFIX)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// At start-up, before anything can record: GIF recordings that a crash or
/// a quit left unconverted move to the recordings folder as MP4, and
/// half-made files are removed. Frame Fang's work folders and work files
/// are swept too only when `frame_fangs_too` (its lock is ours, so it cannot
/// be writing them). Gives the notice to show, if any MP4 was kept.
pub fn sweep(recordings: &Path, pattern: &str, frame_fangs_too: bool) -> Option<(String, String)> {
    let found = leftovers_from_earlier_runs(frame_fangs_too);
    clear_part_files(recordings, frame_fangs_too);
    let mut rescued = 0;
    for path in found {
        let is_mp4 = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp4"));
        let has_content = std::fs::metadata(&path).is_ok_and(|m| m.len() > 0);
        if !(is_mp4 && has_content) {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let facts = NameFacts::at(Local::now(), 0, 0);
        if keep_gif_mp4(&path, recordings, pattern, &facts).is_some() {
            rescued += 1;
        }
    }
    (rescued > 0).then(|| {
        let (noun, verb) = if rescued == 1 { ("recording", "was") } else { ("recordings", "were") };
        ("Snapflare: unfinished GIF recordings".to_owned(),
         format!("{rescued} {noun} that never became a GIF {verb} saved as MP4 in {}.", recordings.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{start_named, Body};

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sf-gif-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_failed_conversion_keeps_the_recording_as_mp4() {
        let dir = scratch_dir("fail");
        let work = dir.join("123-4.mp4");
        // Not a video: FFmpeg, or the lack of one, fails on it either way.
        std::fs::write(&work, b"video").unwrap();
        let recordings = dir.join("rec");
        let (tx, rx) = std::sync::mpsc::channel();
        let (w, r) = (work.clone(), recordings.clone());
        start_named("work-test", Body::new(move |t| {
            let _ = tx.send(make(t, &w, &r, "clip", &NameFacts::at(Local::now(), 0, 0), &CancelFlag::new()));
        })).unwrap();
        match rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap() {
            GifEvent::Failed { entry: None, why: GifFailWhy::Error { kept: Some(path), .. } } => {
                assert_eq!(path, recordings.join("clip.mp4"));
                assert_eq!(std::fs::read(&path).unwrap(), b"video");
                assert!(!work.exists(), "moved, not copied");
            }
            other => panic!("expected the MP4 to be kept, got {other:?}"),
        }
        assert!(!recordings.join("clip.gif").exists(), "no empty GIF under the name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_work_name_is_the_target_plus_the_part_suffix() {
        assert_eq!(part_path(Path::new("/r/clip.gif")), PathBuf::from("/r/clip.gif.snapflare-part"));
        assert_eq!(
            part_path(&Path::new("/w/1-2.mp4").with_extension("gif")),
            PathBuf::from("/w/1-2.gif.snapflare-part")
        );
    }

    #[test]
    fn moving_a_file_replaces_the_claimed_empty_name() {
        let dir = scratch_dir("move");
        let from = dir.join("a.mp4");
        let to = dir.join("b.mp4");
        std::fs::write(&from, b"data").unwrap();
        std::fs::write(&to, b"").unwrap();
        move_file(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"data");
        assert!(!from.exists());
        assert!(move_file(&dir.join("missing.mp4"), &dir.join("c.mp4")).is_err());
        assert!(!dir.join("c.mp4").exists(), "no stray file after a failed move");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeping_a_recording_numbers_around_a_taken_name() {
        let dir = scratch_dir("keep");
        let facts = NameFacts::at(Local::now(), 0, 0);
        let rec = dir.join("rec");
        for round in 0..2 {
            let work = dir.join(format!("w{round}.mp4"));
            std::fs::write(&work, b"v").unwrap();
            let kept = keep_gif_mp4(&work, &rec, "clip", &facts).expect("kept");
            assert!(kept.exists());
        }
        assert_eq!(std::fs::read_dir(&rec).unwrap().count(), 2, "the second did not overwrite the first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn part_files_in_the_recordings_folder_are_cleared() {
        let dir = scratch_dir("parts");
        std::fs::write(dir.join("keep.mp4"), b"x").unwrap();
        std::fs::write(dir.join("half.mp4.framefang-part"), b"x").unwrap();
        std::fs::write(dir.join("half2.mp4.snapflare-part"), b"x").unwrap();
        clear_part_files(&dir, false);
        assert!(dir.join("half.mp4.framefang-part").exists(), "a Frame Fang that may be running keeps its work");
        clear_part_files(&dir, true);
        assert!(dir.join("keep.mp4").exists());
        assert!(!dir.join("half.mp4.framefang-part").exists(), "Frame Fang's work files go too");
        assert!(!dir.join("half2.mp4.snapflare-part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
