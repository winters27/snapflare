//! The `Thumb` job: the scrolling editor's whole page drawn small for its
//! page map. A page tens of thousands of pixels tall takes a while to
//! shrink, so the map shows once this answers.

use snapflare_platform::jobs::ThumbJob;
use snapflare_platform::wake::WorkerToken;

/// Draws one thumbnail and sends it.
pub fn run(_t: &WorkerToken, job: ThumbJob) {
    let (w, h) = job.size;
    let thumb = image::imageops::resize(&job.img, w.max(1), h.max(1), image::imageops::FilterType::Triangle);
    drop(job.img);
    let _ = job.answer.send(Ok(thumb));
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{start_named, waking_channel, Body, Entry, Waker};
    use std::time::{Duration, Instant};

    #[test]
    fn a_thumbnail_comes_back_at_the_size_asked() {
        let waker = Waker::new();
        let (tx, rx) = waking_channel(&waker);
        let img = image::RgbaImage::from_pixel(100, 4000, image::Rgba([9, 9, 9, 255]));
        let job = Entry::new(run).body(ThumbJob { img, size: (5, 200), answer: tx });
        start_named("work-thumb", Body::new(move |t| job.run(t))).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let got = loop {
            if let Ok(g) = rx.try_recv() { break g; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(got.unwrap().dimensions(), (5, 200));
    }
}
