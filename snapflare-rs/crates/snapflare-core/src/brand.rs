//! Every name and id Snapflare shows or leaves on the system, in one place,
//! and the ones Frame Fang (its name until 1.7.1) used, under [`old`], so an
//! upgrade can find and move what Frame Fang left behind.
//!
//! Nothing outside this module spells a settings or state file name or asks
//! `directories` for a folder (a test checks), so every reader and writer of a
//! file agrees on where it is.

use std::path::{Path, PathBuf};

/// The app's name, as people see it.
pub const NAME: &str = "Snapflare";
/// The executable's stem.
pub const BIN: &str = "snapflare";
/// The `directories` triple for Snapflare's own folders.
pub const DIRS: (&str, &str, &str) = ("org", "snapflare", "Snapflare");
/// The identity Windows toasts are sent under and the installer's Start menu
/// shortcut carries.
pub const AUMID: &str = "winters27.Snapflare";
/// The link scheme a Windows toast's click and buttons use
/// (`HKCU\Software\Classes\snapflare`): Windows opens the link, which starts
/// this image as a `--toast-action` child.
pub const URI_SCHEME: &str = "snapflare";
/// The child mode that scheme's links start.
pub const TOAST_ACTION_MODE: &str = "--toast-action";
/// The value name under `HKCU\...\CurrentVersion\Run`.
pub const RUN_VALUE: &str = "Snapflare";
/// The macOS LaunchAgent label (also its file name, with `.plist`).
pub const MAC_LABEL: &str = "io.github.winters27.snapflare";
/// The Linux desktop entry's file name (applications and autostart).
pub const DESKTOP_FILE: &str = "snapflare.desktop";
/// Set by the self-updater on the copy it starts, so that copy waits for the
/// one it replaces to let go of the single-instance lock.
pub const RELAUNCH_ENV: &str = "SNAPFLARE_RELAUNCHED_BY_UPDATER";
/// The User-Agent of every request to GitHub.
pub const USER_AGENT: &str = "snapflare-updater";
/// The GitHub repository releases come from.
pub const REPO: &str = "winters27/snapflare";
/// The oldest Windows build Snapflare runs on: Windows 10 version 1809. The
/// MSI's `LaunchCondition` and the `floor.json` the release workflow
/// publishes carry the same number (a test reads both).
pub const WINDOWS_FLOOR: u32 = 17763;
/// The release asset naming the oldest Windows build that release runs on,
/// as `{"windows_build": <n>}`. A release without one runs on
/// [`WINDOWS_FLOOR`].
pub const FLOOR_ASSET: &str = "floor.json";
/// The build-time path to the FFmpeg a build ships beside its binary.
pub const FFMPEG_ENV: &str = "SNAPFLARE_FFMPEG";
/// Set to log the editor's frame times.
pub const FRAME_LOG_ENV: &str = "SNAPFLARE_FRAME_LOG";
/// Set to `1` and the app touches no sign-in entry (dev runs).
pub const NO_AUTOSTART_ENV: &str = "SNAPFLARE_NO_AUTOSTART";
/// The Windows class of the hidden window that reads raw keys.
pub const RAW_KEYS_CLASS: &str = "SnapflareRawKeys";
/// The Windows state folder's name under `%LOCALAPPDATA%`.
pub const LOCAL_FOLDER: &str = "Snapflare";

/// The settings file, in the config folder.
pub const SETTINGS_FILE: &str = "settings.json";
/// What the app remembers on its own (last region, update checks).
pub const STATE_FILE: &str = "state.json";
/// Where an unreadable settings file is kept.
pub const BROKEN_SETTINGS_FILE: &str = "settings.broken.json";
/// Written in Frame Fang's config folder once everything there has a home
/// in Snapflare's, so it is never imported twice.
pub const MOVED_MARKER: &str = ".moved-to-snapflare";

/// Frame Fang's names, for finding and moving what it left behind.
pub mod old {
    pub const NAME: &str = "Frame Fang";
    pub const BIN: &str = "framefang";
    pub const DIRS: (&str, &str, &str) = ("org", "framefang", "Framefang");
    /// Toast identities, newest first: 1.7.1 used the first, 1.0.0 to 1.7.0
    /// the second.
    pub const AUMIDS: [&str; 2] = ["winters27.FrameFang", "Framefang"];
    pub const RUN_VALUE: &str = "Frame Fang";
    pub const MAC_LABEL: &str = "io.github.winters27.framefang";
    pub const DESKTOP_FILE: &str = "framefang.desktop";
    /// The default file name pattern Frame Fang wrote into settings.
    pub const DEFAULT_PATTERN: &str = "framefang_{yyyy}{MM}{dd}_{HH}{mm}{ss}";
    /// The macOS app bundle.
    pub const MAC_APP: &str = "Frame Fang.app";
}

#[cfg_attr(feature = "soak", allow(dead_code))]
fn dirs((q, o, a): (&str, &str, &str)) -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from(q, o, a)
}

/// The soak build's temp root, under which every folder of a soak build is:
/// the soak lock's folder and one folder per run.
pub fn soak_root() -> PathBuf { std::env::temp_dir().join("snapflare-soak") }

/// This process's run folder under the soak root, `run-<unix seconds>-<pid>`,
/// fixed at its first call: fresh for each run, so a second start never
/// touches a running soak's files, and an old run's clipboard file stays for
/// a hand restore.
pub fn soak_run_root() -> PathBuf {
    static RUN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    RUN.get_or_init(|| {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        soak_root().join(format!("run-{secs}-{}", std::process::id()))
    }).clone()
}

/// The soak lock's folder, the same for every run, so two runs never go at
/// once.
pub fn soak_lock_dir() -> PathBuf { soak_root().join("lock") }

/// The soak run's folders under `root`: config, cache, state, saves and
/// recordings.
pub fn soak_dirs(root: &Path) -> [PathBuf; 5] {
    ["config", "cache", "state", "saves", "recordings"].map(|d| root.join(d))
}

/// Snapflare's per-user config folder (lock, settings, state, toast icon).
/// Only found here; nothing is created.
#[cfg(not(feature = "soak"))]
pub fn new_config_dir() -> Option<PathBuf> { dirs(DIRS).map(|d| d.config_dir().to_owned()) }

/// Snapflare's per-user cache folder (recent captures, GIF work).
#[cfg(not(feature = "soak"))]
pub fn new_cache_dir() -> Option<PathBuf> { dirs(DIRS).map(|d| d.cache_dir().to_owned()) }

/// Frame Fang's config folder.
#[cfg(not(feature = "soak"))]
pub fn old_config_dir() -> Option<PathBuf> { dirs(old::DIRS).map(|d| d.config_dir().to_owned()) }

/// Frame Fang's cache folder.
#[cfg(not(feature = "soak"))]
pub fn old_cache_dir() -> Option<PathBuf> { dirs(old::DIRS).map(|d| d.cache_dir().to_owned()) }

/// Soak build: the config folder is the run folder's.
#[cfg(feature = "soak")]
pub fn new_config_dir() -> Option<PathBuf> { Some(soak_dirs(&soak_run_root())[0].clone()) }

/// Soak build: the cache folder is the run folder's.
#[cfg(feature = "soak")]
pub fn new_cache_dir() -> Option<PathBuf> { Some(soak_dirs(&soak_run_root())[1].clone()) }

/// Soak build: no Frame Fang.
#[cfg(feature = "soak")]
pub fn old_config_dir() -> Option<PathBuf> { None }

/// Soak build: no Frame Fang.
#[cfg(feature = "soak")]
pub fn old_cache_dir() -> Option<PathBuf> { None }

/// Where GIF recordings wait, as MP4, until they are converted.
pub fn gif_work_dir() -> PathBuf {
    new_cache_dir().map(|d| d.join("gif-work")).unwrap_or_else(|| std::env::temp_dir().join("snapflare-gif-work"))
}

/// Where this session reads and writes each file, decided once at start-up
/// (see `migrate::resolve`) and handed to whatever writes, so every reader
/// and writer of a file agrees on it for the whole run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// settings.json: Snapflare's, or Frame Fang's when copying it failed.
    pub settings: PathBuf,
    /// state.json, the same way.
    pub state: PathBuf,
    /// The recent-captures folder (always Snapflare's).
    pub recent: PathBuf,
    /// Nothing was found to start from: show the welcome.
    pub first_run: bool,
    /// Frame Fang's settings.json could not be read; this says so once.
    pub broken_note: Option<String>,
}

impl Paths {
    /// Snapflare's own files in `config` and `cache`, nothing migrated.
    pub fn fresh(config: &Path, cache: &Path, first_run: bool) -> Paths {
        Paths {
            settings: config.join(SETTINGS_FILE),
            state: config.join(STATE_FILE),
            recent: cache.join("recent"),
            first_run,
            broken_note: None,
        }
    }

    /// A soak run's files under its `root` (`soak_dirs`): state.json in its
    /// own state folder.
    pub fn soak(root: &Path) -> Paths {
        let [config, cache, state, _, _] = soak_dirs(root);
        Paths { state: state.join(STATE_FILE), ..Paths::fresh(&config, &cache, false) }
    }
}

#[cfg(test)]
mod soak_tests {
    use super::*;

    #[test]
    fn every_soak_folder_is_under_the_temp_root() {
        let root = soak_root();
        assert!(root.starts_with(std::env::temp_dir()), "{}", root.display());
        assert!(soak_run_root().starts_with(&root) && soak_lock_dir().starts_with(&root));
        assert_eq!(soak_run_root(), soak_run_root());
        for dir in soak_dirs(&root) { assert!(dir.starts_with(&root), "{}", dir.display()); }
    }

    /// A soak build's brand folders are the soak root's, and Frame Fang's
    /// are none.
    #[cfg(feature = "soak")]
    #[test]
    fn a_soak_builds_brand_folders_are_under_the_temp_root() {
        let root = soak_run_root();
        for dir in [new_config_dir(), new_cache_dir()] { assert!(dir.unwrap().starts_with(&root)); }
        assert!(gif_work_dir().starts_with(&root));
        assert_eq!((old_config_dir(), old_cache_dir()), (None, None));
    }
}
