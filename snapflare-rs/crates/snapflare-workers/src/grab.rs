//! The `Grab` job: every screen read at once, the pointer drawn in when
//! Settings asks, and the windows on screen listed right after, so their
//! frames match the picture.

use snapflare_platform::jobs::{GrabAnswer, GrabJob, Grabbed};
use snapflare_platform::wake::WorkerToken;

/// Runs one grab and sends its one answer.
pub fn run(_t: &WorkerToken, job: GrabJob) {
    if !job.settle.is_zero() { std::thread::sleep(job.settle); }
    let found = crate::capture::read_screens(job.dim).map_err(|e| e.to_string()).map(|(mut shot, mut dimmed)| {
        snapflare_core::stages::mark("screens");
        if job.cursor {
            if let (Some(part), Some(d)) = (crate::cursor::draw_into(&mut shot), dimmed.as_mut()) {
                crate::capture::dim_again(d, &shot.bitmap, part);
            }
        }
        let windows = if job.windows { crate::windows_list::on_screen_windows() } else { Vec::new() };
        snapflare_core::stages::mark("windows");
        Grabbed { shot, windows, dimmed }
    });
    let _ = job.answer.send(GrabAnswer(found));
}
