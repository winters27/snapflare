//! The `Read` job: TEXT mode's text through the system's OCR (`ocr`), QR
//! mode's codes through `rqrr`, and the editor's words for Highlight. A QR
//! code drawn light on dark (dark-mode pages) is read inverted, and a small
//! one is read again twice as large.
//!
//! On Windows the text is read in a `--ocr` child, so the OCR engine never
//! loads into our process: TEXT mode starts one for its one reading, and the
//! editor keeps one for its session ([`OcrSession`]), ended by the editor's
//! close. QR codes are read here (pure Rust, no OS state).

use std::time::Duration;

use image::{GrayImage, RgbaImage};
use snapflare_core::read::{ReadAnswer, ReadKind, WordBox};
use snapflare_platform::jobs::{ReadGot, ReadJob, ReadWhat};
use snapflare_platform::wake::WorkerToken;

/// The longest a reading child may take over one turn of strips before it
/// is killed, which counts as a crash.
pub const READ_BOUND: Duration = Duration::from_secs(10);

/// Runs one read and sends its one answer.
pub fn run(t: &WorkerToken, job: ReadJob) {
    let got = match job.what {
        ReadWhat::Kind(ReadKind::Text) => ReadGot::Read(text_answer(text(t, job.img))),
        ReadWhat::Kind(kind) => ReadGot::Read(read(&job.img, kind)),
        ReadWhat::Words => ReadGot::Words(words(t, job.img)),
        ReadWhat::End => {
            #[cfg(windows)]
            EDITOR.end();
            ReadGot::Ended
        }
    };
    let _ = job.answer.send(got);
}

/// Read `img` for `kind`, here in this process.
pub fn read(img: &RgbaImage, kind: ReadKind) -> ReadAnswer {
    match kind {
        ReadKind::Qr => {
            let codes = qr_codes(img);
            if codes.is_empty() { ReadAnswer::Nothing } else { ReadAnswer::Qr(codes) }
        }
        ReadKind::Text => text_answer(crate::ocr::read_text(img).map_err(|e| e.to_string())),
    }
}

fn text_answer(read: Result<String, String>) -> ReadAnswer {
    match read {
        Ok(t) if t.trim().is_empty() => ReadAnswer::Nothing,
        Ok(t) => ReadAnswer::Text(t),
        Err(e) => ReadAnswer::Failed(e),
    }
}

#[cfg(windows)]
fn text(t: &WorkerToken, img: RgbaImage) -> Result<String, String> { read_text_in_child(t, img, READ_BOUND) }

#[cfg(not(windows))]
fn text(_t: &WorkerToken, img: RgbaImage) -> Result<String, String> {
    crate::ocr::read_text(&img).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn words(t: &WorkerToken, img: RgbaImage) -> Result<Vec<WordBox>, String> { EDITOR.words(t, img) }

#[cfg(not(windows))]
fn words(t: &WorkerToken, img: RgbaImage) -> Result<Vec<WordBox>, String> {
    crate::ocr::read_words(t, img).map_err(|e| e.to_string())
}

/// What a reading child that stopped answering says.
pub const STOPPED: &str = "text reading stopped";
/// What every reading says once the editor's child stopped twice.
pub const STOPPED_TWICE: &str = "Text reading stopped twice. Close the editor and open it again to try again.";

#[cfg(windows)]
pub use windows_child::{read_text_in_child, OcrSession};
#[cfg(windows)]
use windows_child::EDITOR;

#[cfg(windows)]
mod windows_child {
    use std::sync::{Mutex, PoisonError};
    use std::time::Duration;

    use image::RgbaImage;
    use snapflare_core::read::WordBox;
    use snapflare_core::record::seam::WorkKind;
    use snapflare_platform::wake::WorkerToken;

    use super::{READ_BOUND, STOPPED, STOPPED_TWICE};
    use crate::child_pipe::PipedChild;
    use crate::ocr::wire::{self, OcrFrame, OcrGot, OcrOp, OcrReply};

    type OcrChild = PipedChild<OcrFrame, OcrReply>;

    fn write(stdin: &mut std::process::ChildStdin, frame: OcrFrame) -> std::io::Result<()> { wire::write_frame(stdin, frame) }

    fn read(out: &mut std::io::BufReader<std::process::ChildStdout>) -> std::io::Result<OcrReply> { wire::read_reply(out) }

    fn start(t: &WorkerToken, kind: WorkKind) -> Result<OcrChild, String> {
        PipedChild::start(t, kind, "--ocr", write, read).map_err(|e| format!("text reading didn't start: {e}"))
    }

    /// The bound for a picture `h` tall: one per turn of strips.
    fn bound_for(base: Duration, h: u32) -> Duration { base * crate::ocr::strip_turns(h).max(1) }

    /// TEXT mode's one reading, in a child of its own that ends with it.
    pub fn read_text_in_child(t: &WorkerToken, img: RgbaImage, bound: Duration) -> Result<String, String> {
        let child = start(t, WorkKind::ChildPipe(crate::helpers::parent_id()))?;
        let bound = bound_for(bound, img.height());
        let got = child.ask(OcrFrame { id: 1, op: OcrOp::Text, img }, bound);
        child.end(Duration::from_secs(1));
        match got {
            Ok(Ok(OcrGot::Text(text))) => Ok(text),
            Ok(Ok(OcrGot::Words(_))) => Err(STOPPED.to_owned()),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(STOPPED.to_owned()),
        }
    }

    /// The editor's reading child, kept from its first reading to the
    /// editor's close so the engine loads once a session. A child that
    /// stopped answering is killed and its slot empties once its pipe owner
    /// has ended; after two such stops in one session every reading fails
    /// until the next session.
    pub struct OcrSession {
        state: Mutex<State>,
        bound: Duration,
    }

    struct State {
        child: Option<OcrChild>,
        /// The child in `child` was killed; its pipe owner may still be ending.
        dead: bool,
        crashes: u32,
        next_id: u64,
    }

    /// The editor's session.
    pub static EDITOR: OcrSession = OcrSession::new(READ_BOUND);

    impl OcrSession {
        pub const fn new(bound: Duration) -> OcrSession {
            OcrSession { state: Mutex::new(State { child: None, dead: false, crashes: 0, next_id: 1 }), bound }
        }

        /// Every word in `img`, read by the session's child.
        pub fn words(&self, t: &WorkerToken, img: RgbaImage) -> Result<Vec<WordBox>, String> {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if s.crashes >= 2 { return Err(STOPPED_TWICE.to_owned()); }
            if s.dead {
                // The slot is free once the old pipe owner has ended.
                let ended = s.child.as_mut().is_none_or(|c| c.wait_pipe_end(Duration::from_secs(1)));
                if !ended { return Err(STOPPED.to_owned()); }
                s.child = None;
                s.dead = false;
            }
            if s.child.is_none() { s.child = Some(start(t, WorkKind::OcrPipe)?); }
            let id = s.next_id;
            s.next_id += 1;
            let bound = bound_for(self.bound, img.height());
            let got = match s.child.as_ref() {
                Some(child) => child.ask(OcrFrame { id, op: OcrOp::Words, img }, bound),
                None => return Err(STOPPED.to_owned()),
            };
            match got {
                Ok(Ok(OcrGot::Words(words))) => Ok(words),
                Ok(Ok(OcrGot::Text(_))) => Err(STOPPED.to_owned()),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => {
                    s.crashes += 1;
                    s.dead = true;
                    Err(STOPPED.to_owned())
                }
            }
        }

        /// The session's end: its child ends (or is killed) and the next
        /// reading starts a fresh session.
        pub fn end(&self) {
            let child = {
                let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                s.dead = false;
                s.crashes = 0;
                s.child.take()
            };
            if let Some(child) = child { child.end(Duration::from_secs(1)); }
        }

        /// The process id of the session's child, live or killed, if any.
        pub fn pid(&self) -> Option<u32> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner).child.as_ref().map(PipedChild::pid)
        }
    }
}

/// Every QR code in `img`: as it is, then light-on-dark, then (for a small
/// picture) at twice the size.
pub fn qr_codes(img: &RgbaImage) -> Vec<String> {
    let luma: GrayImage = image::DynamicImage::ImageRgba8(img.clone()).to_luma8();
    let mut tries = vec![luma.clone(), inverted(&luma)];
    if luma.width().min(luma.height()) < 400 {
        let big = image::imageops::resize(&luma, luma.width() * 2, luma.height() * 2, image::imageops::FilterType::Nearest);
        tries.push(inverted(&big));
        tries.push(big);
    }
    for t in tries {
        let mut prepared = rqrr::PreparedImage::prepare(t);
        let found: Vec<String> = prepared.detect_grids().into_iter()
            .filter_map(|g| g.decode().ok().map(|(_, s)| s)).collect();
        if !found.is_empty() { return found; }
    }
    Vec::new()
}

fn inverted(g: &GrayImage) -> GrayImage {
    let mut out = g.clone();
    for p in out.pixels_mut() { p.0[0] = 255 - p.0[0]; }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{start_named, waking_channel, Body, Entry, Waker};
    use std::time::{Duration, Instant};

    fn code(text: &str, module: u32) -> RgbaImage {
        let q = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let g: GrayImage = q.render::<image::Luma<u8>>().module_dimensions(module, module).build();
        image::DynamicImage::ImageLuma8(g).to_rgba8()
    }

    #[test]
    fn reads_plain_light_on_dark_and_tiny_qr_codes() {
        let url = "https://example.com/frame-fang?x=1";
        assert_eq!(qr_codes(&code(url, 4)), vec![url.to_owned()]);
        // Dark mode: light modules on a dark page.
        let mut dark = code(url, 4);
        for p in dark.pixels_mut() { for c in 0..3 { p.0[c] = 255 - p.0[c]; } }
        assert_eq!(qr_codes(&dark), vec![url.to_owned()], "the inverted retry finds it");
        // One pixel a module.
        assert_eq!(qr_codes(&code(url, 1)), vec![url.to_owned()]);
        // Nothing there.
        let blank = RgbaImage::from_pixel(200, 200, image::Rgba([240, 240, 240, 255]));
        assert!(qr_codes(&blank).is_empty());
        assert_eq!(read(&blank, ReadKind::Qr), ReadAnswer::Nothing);
    }

    #[test]
    fn a_qr_read_answers_through_the_worker() {
        let url = "https://example.com/read";
        let waker = Waker::new();
        let (tx, rx) = waking_channel(&waker);
        let job = Entry::new(run).body(ReadJob { what: ReadWhat::Kind(ReadKind::Qr), img: code(url, 4), answer: tx });
        start_named("work-read", Body::new(move |t| job.run(t))).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let got = loop {
            if let Ok(g) = rx.try_recv() { break g; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(got, ReadGot::Read(ReadAnswer::Qr(codes)) if codes == [url]));
    }
}
