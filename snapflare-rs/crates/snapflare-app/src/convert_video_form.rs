//! The Convert video dialog: re-encode a clip with FFmpeg.
//!
//! The user picks a video, a container (MP4, MOV, WEBM, MKV or GIF), and
//! for the ones that re-encode a quality preset and a size cap; GIF adds a
//! frame rate. Convert runs FFmpeg on a `Convert` job and writes
//! `<name>.snapflare.<ext>` beside the original. The status line counts
//! the seconds while it runs and says where the result went, or why there
//! is none.
//!
//! MKV is a plain container swap (streams copied as they are), so its
//! Quality and Size rows are dimmed and say so. GIF makes a palette first
//! and then the GIF, in two FFmpeg runs (`snapflare_workers::gif`), taking
//! only the size and frame rate, so its Quality row is dimmed too.
//!
//! The layout pieces are shared with Convert image (`convert_image_form`).

use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::time::Instant;

use anyhow::Result;
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{ConvertJob, Converted, GifOpts, VideoPlan};
use snapflare_platform::wake::{waking_channel, Entry, WakingReceiver};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::NamedKey;
use winit::window::WindowId;

use crate::dialog::{inside, Input, Page, Shell};
use crate::convert_image_form::{
    choose_file, convert_button, convert_button_on, draw_file_row, draw_segments, output_beside, picked_file, Form, Status,
};
use crate::file_dialog::Asked;

const CARD_W: u32 = 760;
/// The Output group's foot, then the Convert button 24 px under it and
/// 24 px of room under that (`the_card_ends_24_px_under_the_button`).
const CARD_H: u32 = 434;
const CARD: (u32, u32) = (CARD_W, CARD_H);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VidFormat { Mp4, Mov, Webm, Mkv, Gif }

const FORMATS: [VidFormat; 5] = [VidFormat::Mp4, VidFormat::Mov, VidFormat::Webm, VidFormat::Mkv, VidFormat::Gif];

impl VidFormat {
    fn ext(self) -> &'static str {
        match self {
            VidFormat::Mp4 => "mp4",
            VidFormat::Mov => "mov",
            VidFormat::Webm => "webm",
            VidFormat::Mkv => "mkv",
            VidFormat::Gif => "gif",
        }
    }

    fn caption(self) -> &'static str {
        match self {
            VidFormat::Mp4 => "MP4",
            VidFormat::Mov => "MOV",
            VidFormat::Webm => "WEBM",
            VidFormat::Mkv => "MKV",
            VidFormat::Gif => "GIF",
        }
    }
}

/// Size against looks, in three steps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VidQuality { Low, Med, High }

const QUALITIES: [VidQuality; 3] = [VidQuality::Low, VidQuality::Med, VidQuality::High];

/// What each quality step sets.
struct Knobs {
    /// libx264's speed against compression.
    x264_preset: &'static str,
    /// libx264's constant rate factor; lower looks better. 28, 23 and 20
    /// are roughly FFmpeg's "a bit lossy", "the default" and "very close
    /// to the original".
    x264_crf: &'static str,
    /// libvpx-vp9's (0 to 63), chosen to match the x264 steps.
    vp9_crf: &'static str,
}

impl VidQuality {
    fn knobs(self) -> Knobs {
        let (x264_preset, x264_crf, vp9_crf) = match self {
            VidQuality::Low => ("fast", "28", "38"),
            VidQuality::Med => ("medium", "23", "32"),
            VidQuality::High => ("slow", "20", "28"),
        };
        Knobs { x264_preset, x264_crf, vp9_crf }
    }

    fn caption(self) -> &'static str {
        match self {
            VidQuality::Low => "Low",
            VidQuality::Med => "Medium",
            VidQuality::High => "High",
        }
    }
}

/// A cap on the width. It only ever shrinks: `min(cap, iw)` leaves a
/// smaller clip at its own size instead of blowing it up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VidResize { Source, P1080, P720, P480 }

const SIZES: [VidResize; 4] = [VidResize::Source, VidResize::P1080, VidResize::P720, VidResize::P480];

impl VidResize {
    /// The `scale` filter for the cap. Width is the edge capped, desktop
    /// captures being mostly landscape; `-2` keeps the aspect ratio and an
    /// even height, which several encoders insist on.
    fn scale_expr(self) -> Option<&'static str> {
        match self {
            VidResize::Source => None,
            VidResize::P1080 => Some("scale='min(1920,iw)':'-2'"),
            VidResize::P720 => Some("scale='min(1280,iw)':'-2'"),
            VidResize::P480 => Some("scale='min(854,iw)':'-2'"),
        }
    }

    fn caption(self) -> &'static str {
        match self {
            VidResize::Source => "Source",
            VidResize::P1080 => "1080p",
            VidResize::P720 => "720p",
            VidResize::P480 => "480p",
        }
    }
}

/// GIF frame rate. A GIF's size grows in step with it, so it is worth a
/// choice there; the other formats keep the clip's own rate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GifFps { Eight, Twelve, TwentyFour }

const FRAME_RATES: [GifFps; 3] = [GifFps::Eight, GifFps::Twelve, GifFps::TwentyFour];

impl GifFps {
    fn per_second(self) -> u32 {
        match self {
            GifFps::Eight => 8,
            GifFps::Twelve => 12,
            GifFps::TwentyFour => 24,
        }
    }

    fn caption(self) -> &'static str {
        match self {
            GifFps::Eight => "8 fps",
            GifFps::Twelve => "12 fps",
            GifFps::TwentyFour => "24 fps",
        }
    }
}

/// The work for turning `src` into `dst` as `format`. MKV copies the
/// streams, so it ignores quality and size.
fn plan(format: VidFormat, src: &str, dst: &str, quality: VidQuality, size: VidResize, fps: GifFps) -> VideoPlan {
    let knobs = quality.knobs();
    let encode = match format {
        VidFormat::Gif => return VideoPlan::Gif(GifOpts { fps: fps.per_second(), scale: size.scale_expr() }),
        VidFormat::Mkv => vec!["-c", "copy"],
        VidFormat::Webm => vec![
            "-c:v", "libvpx-vp9", "-crf", knobs.vp9_crf, "-b:v", "0",
            "-c:a", "libopus", "-b:a", "128k",
        ],
        VidFormat::Mp4 | VidFormat::Mov => vec![
            "-c:v", "libx264", "-preset", knobs.x264_preset, "-crf", knobs.x264_crf,
            "-c:a", "aac", "-b:a", "160k",
            "-movflags", "+faststart",
        ],
    };
    let scale = match format {
        VidFormat::Mkv => None,
        _ => size.scale_expr(),
    };
    let mut args = vec!["-y", "-i", src];
    if let Some(filter) = scale {
        args.extend(["-vf", filter]);
    }
    args.extend(encode);
    args.push(dst);
    VideoPlan::Ffmpeg(args.into_iter().map(str::to_owned).collect())
}

/// Starts a `Convert` job; a start that fails (another conversion still
/// running from a closed dialog, say) answers on the job's own channel.
fn start_convert(entry: Entry<ConvertJob>, job: ConvertJob) {
    let failed = job.answer.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Convert, entry, job, move |why| {
        let _ = failed.send(Converted(Err(why)));
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Convert,
    Source,
    Format(VidFormat),
    Quality(VidQuality),
    Resize(VidResize),
    Fps(GifFps),
}

/// Whether `control` means anything for `format`: no quality or size for a
/// stream copy, no quality for GIF (its plan takes only the frame rate and
/// size), and a frame rate only for GIF. A row that does not is dimmed and
/// takes no clicks.
fn applies(format: VidFormat, control: Control) -> bool {
    match control {
        Control::Quality(_) => !matches!(format, VidFormat::Mkv | VidFormat::Gif),
        Control::Resize(_) => format != VidFormat::Mkv,
        Control::Fps(_) => format == VidFormat::Gif,
        _ => true,
    }
}

pub enum ConvertVideoOutcome {
    Closed,
}

pub struct ConvertVideoView {
    shell: Shell,
    form: Form<Control>,
    source: Option<PathBuf>,
    format: VidFormat,
    quality: VidQuality, resize: VidResize, fps: GifFps,
    hover: Option<Control>,
    status: Status,
    /// The running line's look as last painted (`Status::frame_key`).
    status_drawn: Option<(u128, u128)>,
    /// The `Convert` job's answer, while a conversion runs.
    result: Option<WakingReceiver<Converted>>,
    /// The input picker, while it is up.
    picking: Option<Asked>,
    /// The Videos folder, where the picker opens with no input chosen.
    usual: Option<PathBuf>,
    pub outcome: Option<ConvertVideoOutcome>,
}

impl ConvertVideoView {
    /// `videos` is the Videos folder from the kept `Folders`.
    pub fn new(loop_target: &ActiveEventLoop, videos: Option<PathBuf>) -> Result<Self> {
        let shell = Shell::open(loop_target, "Snapflare: Convert video", "Convert video", "convert-video", CARD)?;
        let form = form();
        // Starts on an MP4 at medium quality and full size (12 fps for GIF).
        let mut view = ConvertVideoView {
            shell, form,
            format: VidFormat::Mp4, quality: VidQuality::Med, resize: VidResize::Source, fps: GifFps::Twelve,
            source: None, hover: None, status: Status::Idle, status_drawn: None, result: None, picking: None,
            usual: videos, outcome: None,
        };
        view.paint();
        Ok(view)
    }

    pub fn window_id(&self) -> WindowId { self.shell.id() }

    /// Minimized: it then counts as hidden.
    pub fn minimized(&self) -> bool { self.shell.minimized() }

    /// A conversion is running.
    pub fn converting(&self) -> bool { self.result.is_some() }

    /// When the running line next changes.
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> { self.status.next_frame_change(now) }

    /// Called on every pass of the loop: picks up the picker's answer and
    /// the worker's result when they land, and keeps the running line's
    /// clock moving, a frame each time it changes.
    pub fn tick(&mut self) {
        // A new choice clears the last result line.
        let asking = self.picking.is_some();
        match picked_file(&mut self.picking) {
            Some(Ok(path)) => (self.source, self.status) = (Some(path), Status::Idle),
            Some(Err(why)) => self.status = Status::Failed(why),
            None => {}
        }
        if asking && self.picking.is_none() { self.shell.repaint(); }
        let answer = match self.result.as_ref().map(WakingReceiver::try_recv) {
            Some(Ok(Converted(done))) => Some(done),
            Some(Err(TryRecvError::Disconnected)) => Some(Err("The conversion stopped unexpectedly.".to_owned())),
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        if let Some(done) = answer {
            self.status = match done {
                Ok(path) => Status::Saved(path),
                Err(why) => Status::Failed(why),
            };
            self.result = None;
            self.shell.repaint();
        }
        if self.status.frame_key(Instant::now()) != self.status_drawn {
            self.shell.repaint();
        }
    }

    pub fn handle_event(&mut self, event: WindowEvent) {
        match self.shell.input(event) {
            Input::Close | Input::Key(NamedKey::Escape) => self.outcome = Some(ConvertVideoOutcome::Closed),
            Input::Moved => {
                let now = self.control_at(self.shell.cursor);
                self.shell.track_hover(&mut self.hover, now, now.is_some());
            }
            Input::Press => {
                if let Some(control) = self.control_at(self.shell.cursor) {
                    self.press(control);
                    // A press can change what is under the pointer (Convert
                    // goes quiet while it works).
                    let now = self.control_at(self.shell.cursor);
                    self.shell.track_hover(&mut self.hover, now, now.is_some());
                    self.shell.repaint();
                }
            }
            Input::Paint => self.paint(),
            _ => {}
        }
    }

    /// The control under `p`: a dimmed row's take no clicks, nor does
    /// Convert while a conversion runs.
    fn control_at(&self, p: (i32, i32)) -> Option<Control> {
        if !self.status.working() && inside(convert_button(CARD), p) { return Some(Control::Convert); }
        self.form.hit(p, |c| applies(self.format, c))
    }

    fn press(&mut self, control: Control) {
        match control {
            // One picker at a time; `tick` takes its answer.
            Control::Source if self.picking.is_none() => {
                self.picking = choose_file(self.window_id(), "Choose a video", self.source.as_deref(),
                    self.usual.clone(), "Videos", &["mp4", "mov", "webm", "mkv", "avi", "m4v", "gif"]);
            }
            Control::Source => {}
            Control::Format(f) => (self.format, self.status) = (f, Status::Idle),
            Control::Quality(q) => self.quality = q,
            Control::Resize(r) => self.resize = r,
            Control::Fps(f) => self.fps = f,
            Control::Convert => self.start(),
        }
    }

    /// Start a `Convert` job, unless one is already running. FFmpeg is found
    /// on the job's thread; a missing one is its answer.
    fn start(&mut self) {
        if self.status.working() { return; }
        let Some(src) = self.source.clone() else {
            self.status = Status::Failed("Choose a video to convert first.".to_owned());
            return;
        };
        let Some((workers, waker)) = crate::wake::loop_jobs() else { return };
        let dst = output_beside(&src, self.format.ext());
        let plan = plan(self.format, &src.to_string_lossy(), &dst.to_string_lossy(), self.quality, self.resize, self.fps);
        let (answer, rx) = waking_channel(waker);
        start_convert(workers.convert, ConvertJob { src, dst, plan, stop: CancelFlag::new(), answer });
        (self.result, self.status) = (Some(rx), Status::Working(Instant::now()));
    }

    fn paint(&mut self) {
        // Noted first: a frame with nothing to draw on (the window shrunk
        // to nothing) is not asked for again.
        self.status_drawn = self.status.frame_key(Instant::now());
        let Some(mut page) = self.shell.page() else { return };
        let shown = Shown {
            source: self.source.as_deref(), format: self.format, quality: self.quality, resize: self.resize, fps: self.fps,
            hover: self.hover, status: &self.status,
        };
        paint_body(&mut page, &self.form, &shown);
        self.shell.show(page);
    }
}

/// The Convert video dialog's groups: the file, then the Output group.
/// Every row is always there (one that does not apply is dimmed), so
/// changing the format never moves the rest of the form.
fn form() -> Form<Control> {
    Form::new(CARD_W)
        .group("")
        .file("Video file", Control::Source)
        .group("Output")
        .segments("Format", &FORMATS.map(Control::Format), &FORMATS.map(VidFormat::caption))
        .segments("Quality", &QUALITIES.map(Control::Quality), &QUALITIES.map(VidQuality::caption))
        .segments("Size", &SIZES.map(Control::Resize), &SIZES.map(VidResize::caption))
        .segments("Frame rate", &FRAME_RATES.map(Control::Fps), &FRAME_RATES.map(GifFps::caption))
}

/// Why a row is dimmed for `format`.
const COPIES: &str = "MKV copies the video as it is";
const GIF_ONLY: &str = "GIF only";
const GIF_SIZE: &str = "GIF sets its size by frame rate";

/// What the dialog's body shows.
struct Shown<'a> {
    source: Option<&'a std::path::Path>,
    format: VidFormat,
    quality: VidQuality,
    resize: VidResize,
    fps: GifFps,
    hover: Option<Control>,
    status: &'a Status,
}

/// The body: the groups, the Convert button and the status line.
fn paint_body(page: &mut Page, form: &Form<Control>, s: &Shown) {
    let right = form.right();
    // Each row's helper says what it does, or why it is dimmed, so its
    // label never moves when the format changes.
    form.paint(page, |page, row| {
        let Some(&(first, _)) = row.ctls.first() else { return };
        let lit = applies(s.format, first);
        match first {
            Control::Source => draw_file_row(page, row, right, s.source, "No video chosen", s.hover == Some(Control::Source)),
            Control::Format(_) => {
                let caption = |c: Control| if let Control::Format(f) = c { f.caption() } else { "" };
                draw_segments(page, row, right, caption, Control::Format(s.format), s.hover, None, false);
            }
            Control::Quality(_) => {
                let caption = |c: Control| if let Control::Quality(q) = c { q.caption() } else { "" };
                let helper = if lit { "Low makes the smallest file" } else if s.format == VidFormat::Gif { GIF_SIZE } else { COPIES };
                draw_segments(page, row, right, caption, Control::Quality(s.quality), s.hover, Some(helper), !lit);
            }
            Control::Resize(_) => {
                let caption = |c: Control| if let Control::Resize(z) = c { z.caption() } else { "" };
                let helper = if lit { "Can only shrink" } else { COPIES };
                draw_segments(page, row, right, caption, Control::Resize(s.resize), s.hover, Some(helper), !lit);
            }
            Control::Fps(_) => {
                let caption = |c: Control| if let Control::Fps(f) = c { f.caption() } else { "" };
                let helper = if lit { "Fewer frames make a smaller file" } else { GIF_ONLY };
                draw_segments(page, row, right, caption, Control::Fps(s.fps), s.hover, Some(helper), !lit);
            }
            Control::Convert => {}
        }
    });
    convert_button_on(page, CARD, s.hover == Some(Control::Convert), s.status.working());
    s.status.paint(page, CARD);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(format: VidFormat, quality: VidQuality, size: VidResize) -> Vec<String> {
        match plan(format, "in.mov", "out.mp4", quality, size, GifFps::Twelve) {
            VideoPlan::Ffmpeg(a) => a,
            VideoPlan::Gif(_) => panic!("{format:?} should be a single run"),
        }
    }

    fn never_converts(_t: &snapflare_platform::wake::WorkerToken, _job: ConvertJob) { panic!("a refused job never runs"); }

    #[test]
    fn a_conversion_that_cannot_start_answers_its_own_failure() {
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, rx) = waking_channel(&waker);
        let job = ConvertJob { src: "a.mov".into(), dst: "a.snapflare.mp4".into(), plan: VideoPlan::Ffmpeg(Vec::new()),
                               stop: CancelFlag::new(), answer };
        start_convert(Entry::new(never_converts), job);
        assert!(matches!(rx.try_recv(), Ok(Converted(Err(_)))), "the failed start answers");
    }

    #[test]
    fn mp4_and_mov_encode_with_x264_and_aac() {
        let want = [
            "-y", "-i", "in.mov",
            "-c:v", "libx264", "-preset", "medium", "-crf", "23",
            "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart",
            "out.mp4",
        ];
        assert_eq!(args(VidFormat::Mp4, VidQuality::Med, VidResize::Source), want);
        assert_eq!(args(VidFormat::Mov, VidQuality::Med, VidResize::Source), want);
        let small = [
            "-y", "-i", "in.mov", "-vf", "scale='min(1280,iw)':'-2'",
            "-c:v", "libx264", "-preset", "fast", "-crf", "28",
            "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart",
            "out.mp4",
        ];
        assert_eq!(args(VidFormat::Mp4, VidQuality::Low, VidResize::P720), small);
        let sharp = args(VidFormat::Mov, VidQuality::High, VidResize::P1080);
        assert_eq!(&sharp[3..11], ["-vf", "scale='min(1920,iw)':'-2'", "-c:v", "libx264", "-preset", "slow", "-crf", "20"]);
    }

    #[test]
    fn webm_encodes_with_vp9_and_opus() {
        assert_eq!(args(VidFormat::Webm, VidQuality::Med, VidResize::Source), [
            "-y", "-i", "in.mov",
            "-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0",
            "-c:a", "libopus", "-b:a", "128k",
            "out.mp4",
        ]);
        assert_eq!(args(VidFormat::Webm, VidQuality::Low, VidResize::P480), [
            "-y", "-i", "in.mov", "-vf", "scale='min(854,iw)':'-2'",
            "-c:v", "libvpx-vp9", "-crf", "38", "-b:v", "0",
            "-c:a", "libopus", "-b:a", "128k",
            "out.mp4",
        ]);
        assert_eq!(args(VidFormat::Webm, VidQuality::High, VidResize::Source)[6], "28");
    }

    #[test]
    fn mkv_copies_the_streams_whatever_the_knobs_say() {
        let copy = ["-y", "-i", "in.mov", "-c", "copy", "out.mp4"];
        for q in QUALITIES {
            for s in SIZES {
                assert_eq!(args(VidFormat::Mkv, q, s), copy);
            }
        }
    }

    #[test]
    fn gif_takes_the_two_run_path_with_the_chosen_rate_and_cap() {
        let VideoPlan::Gif(opts) = plan(VidFormat::Gif, "in.mp4", "out.gif", VidQuality::Med, VidResize::P720, GifFps::Twelve)
        else { panic!("GIF must take the two-run path") };
        assert_eq!(opts.fps, 12);
        assert_eq!(opts.scale, Some("scale='min(1280,iw)':'-2'"));
        let VideoPlan::Gif(plain) = plan(VidFormat::Gif, "a", "b", VidQuality::Low, VidResize::Source, GifFps::TwentyFour)
        else { unreachable!() };
        assert_eq!((plain.fps, plain.scale), (24, None));
    }

    #[test]
    fn rows_dim_when_the_format_ignores_them() {
        let q = Control::Quality(VidQuality::Low);
        let s = Control::Resize(VidResize::P720);
        let f = Control::Fps(GifFps::Eight);
        assert!(applies(VidFormat::Mp4, q) && applies(VidFormat::Mp4, s) && !applies(VidFormat::Mp4, f));
        assert!(!applies(VidFormat::Mkv, q) && !applies(VidFormat::Mkv, s) && !applies(VidFormat::Mkv, f));
        assert!(!applies(VidFormat::Gif, q) && applies(VidFormat::Gif, s) && applies(VidFormat::Gif, f));
        for format in FORMATS {
            assert!(applies(format, Control::Source) && applies(format, Control::Format(VidFormat::Gif)));
        }
    }

    /// Every state of the dialog for the polish pass:
    /// `target/renders/convert-video-*.png`.
    #[test]
    #[ignore]
    fn convert_video_renders() {
        use crate::look::strip::Button;
        use crate::look::Look;
        let src = std::path::Path::new(r"D:\Videos\Snapflare\2026-11-28 recording of the editor.mp4");
        let working = Status::Working(Instant::now() - std::time::Duration::from_millis(12_500));
        let saved = Status::Saved(output_beside(src, "gif"));
        let failed = Status::Failed("FFmpeg stopped: the clip has no video stream.".into());
        let idle = Status::Idle;
        type Case<'a> = (&'a str, Option<&'a std::path::Path>, VidFormat, Option<Control>, &'a Status, Option<Button>);
        let cases: [Case; 6] = [
            ("empty", None, VidFormat::Mp4, None, &idle, None),
            ("mp4-hover", Some(src), VidFormat::Mp4, Some(Control::Quality(VidQuality::High)), &idle, None),
            ("mkv", Some(src), VidFormat::Mkv, None, &idle, None),
            ("gif-working", Some(src), VidFormat::Gif, None, &working, None),
            ("gif-saved", Some(src), VidFormat::Gif, Some(Control::Convert), &saved, Some(Button::Close)),
            ("failed", Some(src), VidFormat::Webm, None, &failed, None),
        ];
        let form = form();
        for (name, source, format, hover, status, strip) in cases {
            // At 100 %, and at Brandon's 150 % and 200 % for the polish pass.
            for (s, suffix) in [(1.0f32, ""), (1.5, "@150"), (2.0, "@200")] {
                let mut page = Page::offscreen_at(CARD_W, CARD_H, Look::EDITOR, s);
                let shown = Shown { source, format, quality: VidQuality::Med, resize: VidResize::P720, fps: GifFps::Twelve, hover, status };
                paint_body(&mut page, &form, &shown);
                crate::dialog::save_render(page, "Convert video", strip, &format!("convert-video-{name}{suffix}"));
            }
        }
    }

    /// Every format and status at 125 to 200 %: made at the window's scale,
    /// nothing blended through logical blocks.
    #[test]
    fn every_state_draws_at_every_scale() {
        use crate::look::Look;
        let src = std::path::Path::new(r"D:\Videos\clip.mp4");
        let failed = Status::Failed("FFmpeg stopped.".into());
        let working = Status::Working(Instant::now());
        let form = form();
        for s in [1.25f32, 1.5, 1.75, 2.0] {
            for (format, hover, status) in [(VidFormat::Mp4, Some(Control::Quality(VidQuality::High)), &Status::Idle),
                                            (VidFormat::Gif, Some(Control::Convert), &working), (VidFormat::Webm, None, &failed)] {
                let mut page = Page::offscreen_at(CARD_W, CARD_H, Look::EDITOR, s);
                let shown = Shown { source: Some(src), format, quality: VidQuality::Med, resize: VidResize::P720, fps: GifFps::Twelve, hover, status };
                paint_body(&mut page, &form, &shown);
                assert_eq!(page.counts(), (0, 0), "at {s}: {format:?}");
            }
        }
    }

    /// Settings' groups: the file row alone, then Output's four rows, each
    /// control ending on the rows' content edge and centered on its row.
    #[test]
    fn the_form_keeps_every_row_in_place() {
        let form = form();
        assert_eq!(form.rect_of(Control::Source), Some((24, 21, 712, 56)));
        for (c, row_y) in [(Control::Format(VidFormat::Gif), 124), (Control::Quality(VidQuality::High), 181),
                           (Control::Resize(VidResize::P480), 238), (Control::Fps(GifFps::TwentyFour), 295)] {
            let r = form.rect_of(c).unwrap();
            assert_eq!((r.0 + r.2 + 4, r.1, r.3), (form.right(), row_y + 28 - 13, 26));
        }
        assert_eq!(form.right(), 760 - 24 - 18);
        // The dimmed frame rates take no clicks outside GIF.
        let eight = form.rect_of(Control::Fps(GifFps::Eight)).unwrap();
        let p = (eight.0 + 4, eight.1 + 4);
        assert!(form.hit(p, |c| applies(VidFormat::Mp4, c)).is_none());
        assert!(form.hit(p, |c| applies(VidFormat::Gif, c)) == Some(Control::Fps(GifFps::Eight)));
    }

    /// No empty band: the card ends with the Convert button 24 px under the
    /// last group and 24 px under the button, whatever the format.
    #[test]
    fn the_card_ends_24_px_under_the_button() {
        let button = convert_button(CARD);
        assert_eq!(button.1, form().bottom() + 24);
        assert_eq!(button.1 + button.3 + 24, CARD_H as i32);
    }
}
