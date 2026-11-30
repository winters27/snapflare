//! The `Copy` job: a picture framed and put on the clipboard, a text, or
//! the release of a replaced picture's memory.

use snapflare_core::log;
use snapflare_platform::jobs::{Copied, CopyAnswer, CopyJob, CopyWhat};
use snapflare_platform::wake::WorkerToken;
use snapflare_platform::Error;

/// Runs one clipboard job and sends its one answer. A picture's failure is
/// the clipboard's own reason, which the loop words for the person.
pub fn run(_t: &WorkerToken, job: CopyJob) {
    let result = match job.what {
        CopyWhat::Picture { img, frame } => {
            let framed = crate::frame::for_clipboard(&img, frame);
            drop(img);
            let (width, height) = framed.dimensions();
            match crate::clipboard::copy_image_png(&framed) {
                Ok(()) => {
                    log!("{width}x{height} picture on the clipboard");
                    Ok(Copied::Picture((width, height)))
                }
                Err(e) => {
                    let reason = match e { Error::Clipboard(why) => why, other => other.to_string() };
                    log!("clipboard: {reason}");
                    Err(reason)
                }
            }
        }
        CopyWhat::Text(text) => crate::clipboard::copy_text(&text).map(|()| Copied::Text).map_err(|e| e.to_string()),
        CopyWhat::Release => {
            crate::clipboard::release();
            Ok(Copied::Released)
        }
    };
    let _ = job.answer.send(CopyAnswer { tag: job.tag, result });
}
