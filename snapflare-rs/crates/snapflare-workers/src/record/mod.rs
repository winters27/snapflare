//! Recording's own workers: the sound pump child and the session's side of
//! it.

/// The annotation burn's job.
pub mod burn;
/// A recording's close and recovery, step by step, and its crash hook.
pub mod close;
/// The `--audio-pump` child mode.
pub mod pump;
/// The `RecMics` job: the microphones, listed by a pump child.
#[cfg(windows)]
pub mod mics;
pub(crate) mod pump_place;
pub(crate) mod pump_queue;
/// The session's side of a pump child.
#[cfg(windows)]
pub mod pump_client;
#[cfg(windows)]
pub(crate) mod pump_windows;
/// A Windows recording's children as its session drives them.
#[cfg(windows)]
pub(crate) mod session_kids;
/// The cards and monitors a Windows recording's capture is mapped on.
#[cfg(windows)]
pub(crate) mod display_map;
/// A recording part's power request, and the sleep notice held for its end.
#[cfg(windows)]
pub(crate) mod awake;
/// The encoder probe: the run's probe cache and the `RecProbe` job.
#[cfg(windows)]
pub mod probe;
/// What the probe's key reads of the machine.
#[cfg(windows)]
pub(crate) mod probe_key;
/// The built FFmpeg lists, run on our FFmpeg.
#[cfg(all(test, windows))]
mod lists;
/// A real start timed from the press to the first frame (opt-in).
#[cfg(all(test, windows))]
mod start_timing;

/// What every recording job needs from the run: its state folder and its
/// token, which names its journal and its work files, and the run's one
/// probe cache.
#[cfg(windows)]
pub struct RecordEnv {
    pub state: std::sync::Arc<snapflare_platform::child_api::StateDir>,
    pub run: snapflare_core::run::RunToken,
    pub probe: probe::ProbeCache,
}

#[cfg(windows)]
static ENV: std::sync::OnceLock<RecordEnv> = std::sync::OnceLock::new();

/// Set once by the binary at start, before any recording job runs.
#[cfg(windows)]
pub fn set_env(env: RecordEnv) { let _ = ENV.set(env); }

/// The run's recording environment, once the binary set it.
#[cfg(windows)]
pub fn env() -> Option<&'static RecordEnv> { ENV.get() }
