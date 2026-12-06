//! The soak build's entry (feature `soak`, never shipped): `snapflare
//! cycles` and `snapflare soak <n>`.
//!
//! It runs none of start-up's duties. Its instance lock is in the soak's
//! temp root (`brand::soak_lock_dir`), taken before anything else; every
//! other folder is in this run's own fresh folder under that root
//! (`brand::soak_run_root`): settings, state, the recent captures, saves and
//! recordings, whose journal and work files are under this run's own token.
//! Hotkeys and update checks are off and no toast identity is
//! registered; notices go to the run log (`soak-run.log`), the probe's lines
//! to `resource.log`, both in the run folder. The clipboard is saved before the run and put back after it on
//! every way out of the loop (a kill runs no code: the saved file stays in
//! the run folder for a hand restore). The PC and its display are kept
//! awake while it runs.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use snapflare_app::SoakPlan;
use snapflare_core::brand;
use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::log;
use snapflare_platform::child_api::{HeldInstance, StateDir};
use snapflare_platform::wake::{Entry, Waker};

/// What the command line asks a soak build to run, or the exit code.
pub fn asked() -> Result<SoakPlan, u32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    plan_or_refusal(&args)
}

/// The plan, or 1 when the command line names none: a soak build never
/// runs a normal start, which would use the real state folder, instance
/// lock and toast identity.
fn plan_or_refusal(args: &[String]) -> Result<SoakPlan, u32> {
    plan_of(args).ok_or_else(|| {
        log!("soak: a soak build runs only `snapflare cycles` or `snapflare soak <n>`");
        1
    })
}

/// `cycles`, or `soak <n>` with n at least 1.
fn plan_of(args: &[String]) -> Option<SoakPlan> {
    match args.first().map(String::as_str)? {
        "cycles" => Some(SoakPlan::Cycles),
        "soak" => args.get(1)?.parse().ok().filter(|n| *n > 0).map(SoakPlan::Soak),
        _ => None,
    }
}

/// The soak run's folders, made fresh under `root`.
struct Roots {
    root: PathBuf,
    config: PathBuf,
    cache: PathBuf,
    state: PathBuf,
    saves: PathBuf,
    recordings: PathBuf,
}

impl Roots {
    fn under(root: &Path) -> Roots {
        let [config, cache, state, saves, recordings] = brand::soak_dirs(root);
        Roots { root: root.to_owned(), config, cache, state, saves, recordings }
    }

    /// Every folder the run writes in.
    fn all(&self) -> [&Path; 5] { [&self.config, &self.cache, &self.state, &self.saves, &self.recordings] }
}

/// The run's settings: auto-copy and the editor on, the pointer out of the
/// picture, every hotkey off, no update checks, saves in the temp root.
fn settings(roots: &Roots) -> snapflare_core::AppSettings {
    let mut s = snapflare_core::AppSettings {
        auto_copy: true,
        open_editor: true,
        close_after_copy: true,
        resizable_selection: false,
        keep_recent: true,
        capture_cursor: false,
        check_for_updates: false,
        start_with_windows: false,
        save_directory: roots.saves.to_string_lossy().into_owned(),
        recordings_directory: roots.recordings.to_string_lossy().into_owned(),
        ..Default::default()
    };
    for action in HotkeyAction::ALL { s.set_hotkey_for(action, None); }
    s
}

/// The run's paths: settings and state in its own folders.
fn paths(roots: &Roots) -> brand::Paths { brand::Paths::soak(&roots.root) }

/// The soak lock in `lock_dir`, taken before anything else, then the run's
/// fresh folders made: `None` when another soak run holds the lock (or it
/// could not be taken), and then no file was written. Old run folders are
/// left for the runbook's cleanup.
fn start(lock_dir: &Path, roots: &Roots) -> Result<Option<(HeldInstance, StateDir)>> {
    // The temp root's own instance lock, never the real state folder's.
    let state_dir = match snapflare_workers::state::at(lock_dir) {
        Ok(d) => d,
        Err(no) => { log!("soak: {}", no.words()); return Ok(None) }
    };
    let held = match snapflare_workers::instance::take(&state_dir) {
        snapflare_workers::instance::Took::Holder(h) => h,
        snapflare_workers::instance::Took::Busy { why } => { log!("soak: the soak lock was not taken ({why})"); return Ok(None) }
        snapflare_workers::instance::Took::Held => { log!("soak: another soak run holds {}", lock_dir.display()); return Ok(None) }
    };
    for dir in roots.all() { std::fs::create_dir_all(dir)?; }
    Ok(Some((held, state_dir)))
}

/// Runs `plan` to its end.
pub fn run(plan: SoakPlan, waker: Waker) -> Result<()> {
    let roots = Roots::under(&brand::soak_run_root());
    let Some((mut held, state_dir)) = start(&brand::soak_lock_dir(), &roots)? else { super::end(1) };
    // Recordings journal and keep their work files in this run's own state
    // folder under a token of their own, as a normal start sets them up;
    // without it every recording fails before it starts.
    #[cfg(target_os = "windows")]
    {
        let rec_state = match snapflare_workers::state::at(&roots.state) {
            Ok(d) => std::sync::Arc::new(d),
            Err(no) => { log!("soak: {}", no.words()); super::end(1) }
        };
        let token = snapflare_workers::state::draw_token();
        snapflare_workers::record::set_env(snapflare_workers::record::RecordEnv {
            state: rec_state.clone(), run: token,
            probe: snapflare_workers::record::probe::ProbeCache::create_new(&rec_state, token),
        });
    }
    let clipboard = roots.root.join("clipboard.bin");
    let run_log = roots.root.join("soak-run.log");
    // Each recording part's frame counts go to it as well.
    snapflare_workers::soak::set_run_log(run_log.clone());
    // Before the probe thread is up, so straight into the run log.
    snapflare_workers::soak::save_clipboard(&clipboard, &run_log);
    snapflare_workers::soak::hold_awake();
    log!("soak: {plan:?} in {}", roots.root.display());

    let settings = settings(&roots);
    let paths = paths(&roots);
    let workers = snapflare_app::Workers { grab: Entry::new(snapflare_workers::soak::grab), ..super::workers() };
    snapflare_workers::helpers::install(&snapflare_app::APP_SPAWN);
    let folders = snapflare_workers::probe::resolve(&snapflare_platform::jobs::FolderSettings::of(&settings));
    // "Capture last region" takes 1280 x 720 at (100, 100).
    let app_state = snapflare_core::app_state::AppState { last_region: Some([100, 100, 1280, 720]), ..Default::default() };

    let (recent_cmds, recent_rx) = std::sync::mpsc::channel();
    let (recent_tx, recent_replies) = snapflare_platform::wake::waking_channel(&waker);
    let (ended, recent_ended) = std::sync::mpsc::channel::<()>();
    let recent_dir = paths.recent.clone();
    let recent_body = snapflare_platform::wake::Body::new(move |_| {
        snapflare_workers::recent::run(recent_dir, true, recent_rx, recent_tx);
        let _ = ended.send(());
    });
    if let Err(e) = snapflare_app::start_listed(&snapflare_app::ThreadEntry::RECENT, recent_body, &waker) {
        log!("soak: the recent captures thread didn't start: {e}");
    }
    let (flushed, flushed_rx) = std::sync::mpsc::channel::<()>();
    let (restore_at_end, log_at_end) = (clipboard.clone(), run_log.clone());
    let signals = super::start_signals(&waker, snapflare_workers::signals::Extras {
        channel: held.take_listener().map(|l| snapflare_workers::instance::Channel::new(l, snapflare_workers::state::draw_token())),
        settings: Some(paths.settings.clone()),
        on_session_end: Some(Box::new(move || {
            let _ = flushed_rx.recv_timeout(super::SESSION_END_BOUND);
            snapflare_workers::soak::restore_clipboard(&restore_at_end, &log_at_end);
            super::drain_log(Duration::from_millis(100));
            snapflare_platform::panic::end_process(0)
        })),
    });
    let side = snapflare_workers::resource_probe::SoakSide {
        run_log: Some(run_log.clone()), clipboard: Some(clipboard.clone()),
    };
    let probe = super::start_probe(&waker, &roots.root, side);
    let settings_path = paths.settings.clone();
    let ended = snapflare_app::run(snapflare_app::Boot {
        settings, settings_error: None, paths, old_config: None, waker, workers, folders,
        install: super::install_source::detected().clone(), app_state, settings_stamp: None,
        system_shortcuts: snapflare_workers::system_shortcuts::facts(), recent: (recent_cmds, recent_replies),
        toast_id: "", request: None, probe, soak: Some(plan), signals,
    })?;
    let code = super::after_loop(ended, &settings_path, &recent_ended);
    let _ = flushed.send(());
    snapflare_workers::soak::restore_clipboard(&clipboard, &run_log);
    drop((held, state_dir));
    super::end(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_names_the_run() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(plan_of(&args(&["cycles"])), Some(SoakPlan::Cycles));
        assert_eq!(plan_of(&args(&["soak", "50"])), Some(SoakPlan::Soak(50)));
        for no in [&[][..], &["soak"], &["soak", "0"], &["soak", "x"], &["--settings"]] {
            assert_eq!(plan_of(&args(no)), None, "{no:?}");
        }
    }

    /// A soak build with no plan on its command line exits 1 instead of
    /// running a normal start.
    #[test]
    fn a_soak_build_without_a_plan_exits_1() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        for no in [&[][..], &["--settings"], &["soak"], &["--login"]] {
            assert_eq!(plan_or_refusal(&args(no)), Err(1), "{no:?}");
        }
        assert_eq!(plan_or_refusal(&args(&["soak", "3"])), Ok(SoakPlan::Soak(3)));
    }

    /// Every folder, the settings' save folders, the state and the probe
    /// files of a soak run are under the temp folder.
    #[test]
    fn every_root_of_a_soak_run_is_under_the_temp_folder() {
        let temp = std::env::temp_dir();
        let roots = Roots::under(&brand::soak_run_root());
        for dir in roots.all() { assert!(dir.starts_with(&temp), "{}", dir.display()); }
        let p = paths(&roots);
        for file in [&p.settings, &p.state, &p.recent] { assert!(file.starts_with(&roots.root), "{}", file.display()); }
        let s = settings(&roots);
        for dir in [&s.save_directory, &s.recordings_directory] { assert!(Path::new(dir).starts_with(&roots.root), "{dir}"); }
        for a in HotkeyAction::ALL { assert_eq!(s.hotkey_for(a), None, "{a:?}"); }
        assert!(!s.check_for_updates);
        for dir in [brand::new_config_dir().unwrap(), brand::new_cache_dir().unwrap(), brand::gif_work_dir()] {
            assert!(dir.starts_with(&roots.root), "{}", dir.display());
        }
        assert_eq!(brand::old_config_dir(), None);
    }

    /// A second start while a run holds the soak lock gets nothing and
    /// writes nothing: no run folder, no change in the lock's folder.
    #[test]
    fn a_held_soak_lock_stops_a_second_start_before_any_file() {
        let base = std::env::temp_dir().join(format!("snapflare-soak-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let lock = base.join("lock");
        let first = Roots::under(&base.join("run-a"));
        let held = start(&lock, &first).unwrap();
        assert!(held.is_some() && first.state.is_dir());
        let names = |dir: &Path| {
            let mut n: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name()).collect();
            n.sort();
            n
        };
        let (lock_before, base_before) = (names(&lock), names(&base));
        let second = Roots::under(&base.join("run-b"));
        assert!(start(&lock, &second).unwrap().is_none());
        assert!(!second.root.exists());
        assert_eq!((names(&lock), names(&base)), (lock_before, base_before));
        drop(held);
        let _ = std::fs::remove_dir_all(&base);
    }
}
