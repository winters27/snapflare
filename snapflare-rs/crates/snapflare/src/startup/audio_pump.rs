//! `--audio-pump <json>`: one sound source of one recording, out of our
//! process. The child checks the session's build line itself.

/// Runs the pump to its end: its exit code.
pub fn run(arg: Option<std::ffi::OsString>) -> i32 {
    snapflare_workers::record::pump::run_pump(arg)
}
