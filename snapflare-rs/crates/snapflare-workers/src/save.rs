//! The `Save` job: a finished picture, framed as Settings say, written to
//! the screenshots folder under a fresh name or where Save As pointed.
//! Every picture is written whole to a temp beside its name and renamed
//! onto it written through, so a crash or a full disk never leaves half a
//! picture under the name.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use image::RgbaImage;
use snapflare_core::failure::{save_folder_failure, save_write_failure};
use snapflare_core::file_name::NameFacts;
use snapflare_core::log;
use snapflare_platform::jobs::{SaveAnswer, SaveJob, SaveTo, Saved};
use snapflare_platform::wake::WorkerToken;

/// Runs one save and sends its one answer.
pub fn run(_t: &WorkerToken, job: SaveJob) {
    let framed = crate::frame::apply(&job.img, job.frame);
    let result = match job.to {
        SaveTo::Folder { folder, pattern, facts, first_folder } => {
            let folder = crate::probe::at_write(&folder);
            save_capture(&folder, &pattern, &framed, &facts)
                .map(|path| Saved { path, new_folder: first_folder.then(|| folder.clone()), folder: Some(folder) })
        }
        SaveTo::Path(path) => write_image(path, &framed).map(|path| Saved { path, new_folder: None, folder: None }),
    };
    match &result {
        Ok(s) => log!("screenshot written to {}", s.path.display()),
        Err(e) => log!("screenshot not written: {e}"),
    }
    let _ = job.answer.send(SaveAnswer { tag: job.tag, result });
}

/// Encode `img` as PNG into `file`. The writer is flushed by hand because a
/// dropped `BufWriter` swallows the last write's error, and a full disk must
/// not read as saved.
fn write_png(img: &RgbaImage, file: &mut File) -> io::Result<()> {
    let mut out = BufWriter::new(file);
    img.write_with_encoder(image::codecs::png::PngEncoder::new(&mut out)).map_err(io::Error::other)?;
    out.flush()
}

/// Save `framed` into the screenshots folder `folder` under a fresh name from
/// `pattern` (never over an existing file). The name is claimed first, by an
/// empty file, so no other save takes it; the picture then replaces that
/// empty file whole. The errors' words go to the person in a toast, so each
/// names the path and the OS's reason: "save failed" alone gives nothing to
/// act on.
fn save_capture(folder: &Path, pattern: &str, framed: &RgbaImage, facts: &NameFacts) -> Result<PathBuf, String> {
    let folder_text = folder.display().to_string();
    std::fs::create_dir_all(folder).map_err(|e| save_folder_failure(&folder_text, &e.to_string()))?;
    let (path, claimed) = crate::files::claim(folder, pattern, facts, "png")
        .map_err(|e| save_write_failure(&folder_text, &e.to_string()))?;
    // The rename onto the claimed name needs its handle closed.
    drop(claimed);
    if let Err(reason) = crate::files::write_atomic_by(&path, |file| write_png(framed, file)) {
        // The claim's empty file would read as a broken picture.
        let _ = std::fs::remove_file(&path);
        return Err(save_write_failure(&path.display().to_string(), &reason.to_string()));
    }
    Ok(path)
}

/// The words for a picture that could not be written to `path`.
fn write_failure(path: &Path, reason: &dyn std::fmt::Display) -> String {
    save_write_failure(&path.display().to_string(), &reason.to_string())
}

/// Write a JPEG at quality 92. JPEG has no transparency, so the picture is
/// laid on white first (a shadow's clear margin would turn black otherwise).
fn write_jpeg(path: &Path, bmp: &RgbaImage) -> Result<(), String> {
    let rgb = image::DynamicImage::ImageRgba8(crate::frame::on_white(bmp)).to_rgb8();
    crate::files::write_atomic_by(path, |file| {
        let mut out = BufWriter::new(file);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&rgb).map_err(io::Error::other)?;
        out.flush()
    })
    .map_err(|e| write_failure(path, &e))
}

/// Write `bmp` where Save As pointed, in the format its extension names: JPEG
/// for `.jpg` and `.jpeg`, PNG for `.png`, and PNG with `.png` appended for a
/// name with no image extension. Returns the path actually written. A file
/// already there (the dialog asked to replace it) is replaced whole, and
/// kept as it was when the write fails.
fn write_image(path: PathBuf, bmp: &RgbaImage) -> Result<PathBuf, String> {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let target = match ext.as_deref() {
        Some("jpg" | "jpeg") => {
            write_jpeg(&path, bmp)?;
            return Ok(path);
        }
        Some("png") => path,
        _ => {
            let mut named = path.into_os_string();
            named.push(".png");
            PathBuf::from(named)
        }
    };
    crate::files::write_atomic_by(&target, |file| write_png(bmp, file)).map_err(|e| write_failure(&target, &e))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::settings::OutputFrame;
    use snapflare_platform::jobs::WriteFolder;
    use snapflare_platform::wake::{start_named, waking_channel, Body, Entry, Waker};
    use std::time::{Duration, Instant};

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-save-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn facts(pic: &RgbaImage) -> NameFacts { NameFacts::at(chrono::Local::now(), pic.width(), pic.height()) }

    /// Runs `job` as a real `Save` job and returns its answer.
    fn answer(img: RgbaImage, frame: OutputFrame, to: SaveTo) -> SaveAnswer {
        let waker = Waker::new();
        let (tx, rx) = waking_channel(&waker);
        let job = Entry::new(run).body(SaveJob { tag: 7, img, frame, to, answer: tx });
        start_named("work-save", Body::new(move |t| job.run(t))).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(a) = rx.try_recv() { return a; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_save_writes_the_framed_picture_through_the_worker_and_answers() {
        let dir = scratch_dir("job");
        let pic = image::ImageBuffer::from_pixel(6, 6, image::Rgba([1u8, 2, 3, 255]));
        let to = SaveTo::Folder { folder: setting(&dir), pattern: "shot".into(), facts: facts(&pic), first_folder: true };
        let SaveAnswer { tag: 7, result: Ok(saved) } = answer(pic.clone(), OutputFrame::Border, to)
            else { panic!("saved, with its tag") };
        assert_eq!(saved.path, dir.join("shot.png"));
        assert_eq!(saved.new_folder, Some(dir.clone()), "the first folder is given back to keep");
        let back = image::open(&saved.path).unwrap();
        assert_eq!((back.width(), back.height()), (10, 10), "framed as asked");
        let again = SaveTo::Folder { folder: setting(&dir), pattern: "shot".into(), facts: facts(&pic), first_folder: false };
        let SaveAnswer { result: Ok(second), .. } = answer(pic, OutputFrame::None, again) else { panic!("saved") };
        assert_eq!(second.path, dir.join("shot (2).png"), "never over the first");
        assert_eq!(second.new_folder, None);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "two pictures and no temp beside them");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `dir` as the folder Settings names, with a fallback that is never
    /// used while `dir` is there.
    fn setting(dir: &Path) -> WriteFolder {
        WriteFolder { setting: dir.to_string_lossy().into_owned(), fallback: dir.join("never") }
    }

    #[test]
    fn the_folder_is_decided_at_each_save() {
        let dir = scratch_dir("atwrite");
        let (configured, fallback) = (dir.join("share"), dir.join("pictures"));
        let pic = image::ImageBuffer::from_pixel(4, 4, image::Rgba([1u8, 2, 3, 255]));
        let folder = WriteFolder { setting: configured.to_string_lossy().into_owned(), fallback: fallback.clone() };
        let to = |folder: &WriteFolder| SaveTo::Folder {
            folder: folder.clone(), pattern: "shot".into(), facts: facts(&pic), first_folder: false,
        };
        // The configured folder is not there yet: the save falls back, and
        // says so.
        let SaveAnswer { result: Ok(first), .. } = answer(pic.clone(), OutputFrame::None, to(&folder))
            else { panic!("saved") };
        assert_eq!(first.folder.as_deref(), Some(fallback.as_path()));
        assert_eq!(first.path, fallback.join("shot.png"));
        // It came up: the next save uses it.
        std::fs::create_dir_all(&configured).unwrap();
        let SaveAnswer { result: Ok(next), .. } = answer(pic.clone(), OutputFrame::None, to(&folder))
            else { panic!("saved") };
        assert_eq!(next.folder.as_deref(), Some(configured.as_path()));
        assert_eq!(next.path, configured.join("shot.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn jpeg_lays_transparency_on_white() {
        let dir = scratch_dir("jpeg");
        let clear = image::ImageBuffer::from_pixel(8, 8, image::Rgba([0u8, 0, 0, 0]));
        let path = write_image(dir.join("x.jpg"), &clear).unwrap();
        let back = image::open(&path).unwrap().to_rgb8();
        assert!(back.get_pixel(4, 4)[0] > 240, "white, not black: {:?}", back.get_pixel(4, 4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_without_an_image_extension_gets_png() {
        let dir = scratch_dir("noext");
        let pic = image::ImageBuffer::from_pixel(4, 4, image::Rgba([10u8, 20, 30, 255]));
        let written = write_image(dir.join("shot"), &pic).unwrap();
        assert_eq!(written, dir.join("shot.png"));
        assert!(image::open(&written).is_ok());
        let upper = write_image(dir.join("TWO.PNG"), &pic).unwrap();
        assert_eq!(upper, dir.join("TWO.PNG"), "a known extension is kept as typed");
        let replaced = write_image(dir.join("TWO.PNG"), &image::ImageBuffer::from_pixel(2, 2, image::Rgba([1u8, 1, 1, 255])))
            .unwrap();
        assert_eq!(image::open(&replaced).unwrap().width(), 2, "Save As's Replace writes the new picture whole");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_cannot_be_made_names_itself() {
        let dir = scratch_dir("nofolder");
        let blocker = dir.join("file");
        std::fs::write(&blocker, b"x").unwrap();
        let pic = image::ImageBuffer::from_pixel(4, 4, image::Rgba([10u8, 20, 30, 255]));
        let err = save_capture(&blocker.join("inside"), "shot", &pic, &facts(&pic)).unwrap_err();
        assert!(err.contains("inside"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
