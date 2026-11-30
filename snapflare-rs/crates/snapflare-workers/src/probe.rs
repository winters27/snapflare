//! Looks at the disk for the loop: where screenshots and recordings go. A
//! folder on a network share can take seconds to answer, so the loop keeps
//! the last answer and never looks itself.

use std::path::{Path, PathBuf};

use snapflare_platform::jobs::{FolderSettings, Folders, FoldersAnswer, FoldersJob, WriteFolder};
use snapflare_platform::wake::WorkerToken;

/// The `Probe` job: resolves the folders it was asked about.
pub fn run(_t: &WorkerToken, job: FoldersJob) {
    let found = resolve(&job.asked);
    let _ = job.answer.send(FoldersAnswer { asked: job.asked, found: Ok(found) });
}

/// Screenshots go to the folder from Settings when it exists, else the
/// Pictures folder, else the temp folder. Recordings go to theirs when it
/// exists, else the Videos folder, then the home folder, then the temp
/// folder: Pictures is the wrong home for video clips on every desktop.
pub fn resolve(asked: &FolderSettings) -> Folders {
    let user = directories::UserDirs::new();
    let (screenshots, recordings) = fallbacks(user.as_ref());
    let screenshots = existing_folder(&asked.screenshots).unwrap_or(screenshots);
    let recordings = existing_folder(&asked.recordings).unwrap_or(recordings);
    let system = |dir: fn(&directories::UserDirs) -> Option<&Path>| user.as_ref().and_then(|u| dir(u).map(Path::to_path_buf));
    let running = crate::processes::running_programs();
    let rival = snapflare_core::rivals::among(running.iter().map(String::as_str)).first().copied();
    Folders {
        screenshots, recordings,
        pictures: system(directories::UserDirs::picture_dir),
        videos: system(directories::UserDirs::video_dir),
        documents: system(directories::UserDirs::document_dir),
        rival,
    }
}

/// Where screenshots and recordings go when their settings name no folder.
#[cfg(not(feature = "soak"))]
fn fallbacks(user: Option<&directories::UserDirs>) -> (PathBuf, PathBuf) {
    let screenshots = user.and_then(|u| u.picture_dir().map(Path::to_path_buf)).unwrap_or_else(std::env::temp_dir);
    let recordings = user.and_then(|u| u.video_dir().map(Path::to_path_buf))
        .or_else(|| user.map(|u| u.home_dir().to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    (screenshots, recordings)
}

/// The soak build's: the run folder's saves and recordings folders.
#[cfg(feature = "soak")]
fn fallbacks(_user: Option<&directories::UserDirs>) -> (PathBuf, PathBuf) {
    let [_, _, _, saves, recordings] = snapflare_core::brand::soak_dirs(&snapflare_core::brand::soak_run_root());
    (saves, recordings)
}

/// The folder a write goes to now: the setting's while it is a folder, else
/// the fallback. Read at each write, so a drive that came up after start is
/// used at once.
pub fn at_write(folder: &WriteFolder) -> PathBuf {
    existing_folder(&folder.setting).unwrap_or_else(|| folder.fallback.clone())
}

/// The folder named in a setting, if it is set and exists.
fn existing_folder(setting: &str) -> Option<PathBuf> {
    if setting.is_empty() {
        return None;
    }
    Some(PathBuf::from(setting)).filter(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_only_counts_when_it_names_a_real_folder() {
        let dir = std::env::temp_dir().join(format!("ff-files-setting-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(existing_folder(""), None);
        assert_eq!(existing_folder(&dir.join("nope").to_string_lossy()), None);
        assert_eq!(existing_folder(&dir.to_string_lossy()), Some(dir.clone()));
        let asked = FolderSettings { screenshots: dir.to_string_lossy().into_owned(), recordings: String::new() };
        assert_eq!(resolve(&asked).screenshots, dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A soak build saves under the soak root when no folder is set.
    #[cfg(feature = "soak")]
    #[test]
    fn a_soak_builds_save_fallback_is_under_the_temp_root() {
        let (screenshots, recordings) = fallbacks(directories::UserDirs::new().as_ref());
        let root = snapflare_core::brand::soak_run_root();
        assert!(screenshots.starts_with(&root) && recordings.starts_with(&root), "{screenshots:?} {recordings:?}");
    }
}
