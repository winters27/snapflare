//! The two converters' work: Convert image reads, shrinks and writes a
//! picture with the `image` crate; Convert video runs FFmpeg. Either can
//! take seconds on a big file, so neither runs on the loop.

use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{ConvertImageJob, ConvertJob, Converted, PictureKind, VideoPlan};
use snapflare_platform::wake::WorkerToken;

/// The `ConvertImage` job.
pub fn image(_t: &WorkerToken, job: ConvertImageJob) {
    let made = write_converted(&job.src, &job.dst, job.kind, job.quality, job.divisor).map(|()| job.dst);
    let _ = job.answer.send(Converted(made));
}

/// The `Convert` job. Nothing but Quit stops a conversion: closing the
/// dialog lets it finish.
pub fn video(t: &WorkerToken, job: ConvertJob) {
    let made = convert_video(t, &job.src, job.dst, &job.plan, &job.stop);
    let _ = job.answer.send(Converted(made));
}

fn convert_video(t: &WorkerToken, src: &Path, dst: PathBuf, plan: &VideoPlan, stop: &CancelFlag) -> Result<PathBuf, String> {
    let ffmpeg = crate::ffmpeg::find()?;
    let ran = match plan {
        VideoPlan::Gif(opts) => crate::gif::convert(t, &ffmpeg, src, &dst, *opts, stop),
        VideoPlan::Ffmpeg(args) => crate::gif::run(t, &ffmpeg, args, stop),
    };
    ran.map(|()| dst)
}

/// Read `src`, shrink it by `divisor` if one is given, and save it to `dst`
/// as `kind`.
fn write_converted(src: &Path, dst: &Path, kind: PictureKind, quality: u8, divisor: Option<u32>) -> Result<(), String> {
    let mut picture = image::open(src).map_err(|e| format!("Couldn't read the image: {e}"))?;
    if let Some(d) = divisor {
        // Lanczos3 is the sharpest downscale the crate has, worth it when a
        // 4K screenshot is being shrunk to drop into a document.
        let (w, h) = ((picture.width() / d).max(1), (picture.height() / d).max(1));
        picture = picture.resize(w, h, FilterType::Lanczos3);
    }
    let saved = match kind {
        // Both encoders are always built in; the extension picks which.
        PictureKind::Png | PictureKind::Bmp => picture.save(dst).map_err(|e| e.to_string()),
        PictureKind::Jpg => {
            let rgb = picture.to_rgb8();
            let mut bytes = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
                .encode(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
                .map_err(|e| e.to_string())
                .and_then(|()| std::fs::write(dst, &bytes).map_err(|e| e.to_string()))
        }
        // The crate's WEBP encoder is lossless only, so the slider shows
        // but has no effect here yet.
        PictureKind::Webp => picture.save_with_format(dst, image::ImageFormat::WebP).map_err(|e| e.to_string()),
    };
    saved.map_err(|e| format!("Couldn't save the image: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_round_trips_and_shrinks_on_request() {
        let dir = std::env::temp_dir().join(format!("sf-convert-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("in.png");
        image::RgbaImage::from_fn(16, 12, |x, y| image::Rgba([x as u8 * 15, y as u8 * 20, 90, 255]))
            .save(&src).unwrap();

        for (kind, ext, divisor, want, format) in [
            (PictureKind::Png, "png", None, (16, 12), image::ImageFormat::Png),
            (PictureKind::Jpg, "jpg", Some(2), (8, 6), image::ImageFormat::Jpeg),
            (PictureKind::Webp, "webp", Some(2), (8, 6), image::ImageFormat::WebP),
            (PictureKind::Bmp, "bmp", Some(4), (4, 3), image::ImageFormat::Bmp),
        ] {
            let dst = dir.join(format!("out.{ext}"));
            write_converted(&src, &dst, kind, 90, divisor).unwrap();
            let bytes = std::fs::read(&dst).unwrap();
            assert_eq!(image::guess_format(&bytes).unwrap(), format, "{kind:?} wrote the wrong kind of file");
            let back = image::load_from_memory(&bytes).unwrap();
            assert_eq!((back.width(), back.height()), want, "{kind:?}");
        }

        let missing = write_converted(&dir.join("gone.png"), &dir.join("x.png"), PictureKind::Png, 90, None);
        assert!(missing.unwrap_err().starts_with("Couldn't read the image"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
