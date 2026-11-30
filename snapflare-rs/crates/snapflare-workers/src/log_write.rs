//! The log writer: a full stderr pipe blocks its writer, so only this job
//! writes the log, and every other thread only pushes into the ring.

use std::io::Write;

use snapflare_core::log;
use snapflare_platform::jobs::LogReq;
use snapflare_platform::wake::WorkerToken;

/// Writes every line in the ring, then ends once the ring is empty (the
/// ring notes the end under its lock, so a push after it starts a new
/// writer).
pub fn run(_t: &WorkerToken, _req: LogReq) {
    let mut err = std::io::stderr();
    while let Some(lines) = log::take() {
        for line in lines {
            let _ = writeln!(err, "{line}");
        }
    }
}
