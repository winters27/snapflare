//! The Convert image dialog, and the form pieces it shares with Convert
//! video.
//!
//! The user picks a picture, a format to save it as (PNG, JPG, WEBP or
//! BMP), optionally a smaller size and, for the formats that have one, a
//! quality. Convert writes `<name>.snapflare.<ext>` beside the original,
//! which is never touched, and says where it went. A `ConvertImage` job does
//! the work with the `image` crate in-process; nothing has to be installed.
//!
//! The shared half ([`Form`], [`Status`], [`draw_file_row`],
//! [`draw_segments`], [`output_beside`], [`choose_file`]) is the layout both
//! Convert dialogs use: Settings' raised groups of rows (the file on its
//! own, then the Output group), and the Convert button with a status line
//! along the bottom. A row that does not apply to the chosen format is
//! dimmed with a line saying why, never hidden, so nothing moves.

use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::Instant;

use anyhow::Result;
use snapflare_platform::jobs::{ConvertImageJob, Converted, DialogAnswer, DialogAsk, PictureKind};
use snapflare_platform::wake::{waking_channel, Entry, WakingReceiver};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::NamedKey;
use winit::window::WindowId;

use snapflare_core::text::ui::{self, Style};

use crate::dialog::{inside, status_style, Input, Page, Rect, Shell};
use crate::editor::glass::Grip;
use crate::file_dialog::Asked;
use crate::look::text;
use crate::look::widgets::{self, State};
use crate::settings_form::layout as sl;

const CARD_W: u32 = 720;
/// The Output group's foot, then the Convert button 24 px under it and
/// 24 px of room under that (`the_card_ends_24_px_under_the_button`).
const CARD_H: u32 = 377;
const CARD: (u32, u32) = (CARD_W, CARD_H);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ImgFormat { Png, Jpg, Webp, Bmp }

const FORMATS: [ImgFormat; 4] = [ImgFormat::Png, ImgFormat::Jpg, ImgFormat::Webp, ImgFormat::Bmp];

impl ImgFormat {
    fn ext(self) -> &'static str {
        match self {
            ImgFormat::Png => "png",
            ImgFormat::Jpg => "jpg",
            ImgFormat::Webp => "webp",
            ImgFormat::Bmp => "bmp",
        }
    }

    fn caption(self) -> &'static str {
        match self {
            ImgFormat::Png => "PNG",
            ImgFormat::Jpg => "JPG",
            ImgFormat::Webp => "WEBP",
            ImgFormat::Bmp => "BMP",
        }
    }

    /// Whether the Quality slider means anything for this format, and so
    /// whether its row is lit and takes clicks.
    fn has_quality(self) -> bool { matches!(self, ImgFormat::Jpg | ImgFormat::Webp) }

    /// What the `ConvertImage` job writes for it.
    fn kind(self) -> PictureKind {
        match self {
            ImgFormat::Png => PictureKind::Png,
            ImgFormat::Jpg => PictureKind::Jpg,
            ImgFormat::Webp => PictureKind::Webp,
            ImgFormat::Bmp => PictureKind::Bmp,
        }
    }
}

/// Output size. Shrinking only: scaling a screenshot up adds nothing but
/// blur, so there is no option for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ImgResize { Source, P50, P25 }

const SIZES: [ImgResize; 3] = [ImgResize::Source, ImgResize::P50, ImgResize::P25];

impl ImgResize {
    /// What both sides are divided by, or `None` to keep the size.
    fn divisor(self) -> Option<u32> {
        match self {
            ImgResize::Source => None,
            ImgResize::P50 => Some(2),
            ImgResize::P25 => Some(4),
        }
    }

    fn caption(self) -> &'static str {
        match self {
            ImgResize::Source => "Source",
            ImgResize::P50 => "50%",
            ImgResize::P25 => "25%",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control { Convert, Source, Format(ImgFormat), Resize(ImgResize), Quality }

pub enum ConvertImageOutcome {
    Closed,
}

pub struct ConvertImageView {
    shell: Shell,
    form: Form<Control>,
    source: Option<PathBuf>,
    format: ImgFormat,
    /// 0 to 100; used by JPG.
    quality: u8,
    resize: ImgResize,
    hover: Option<Control>,
    /// The Quality knob is held down.
    dragging: bool,
    status: Status,
    /// The running line's look as last painted (`Status::frame_key`).
    status_drawn: Option<(u128, u128)>,
    /// The `ConvertImage` job's answer, while a conversion runs.
    result: Option<WakingReceiver<Converted>>,
    /// The input picker, while it is up.
    picking: Option<Asked>,
    /// The Pictures folder, where the picker opens with no input chosen.
    usual: Option<PathBuf>,
    pub outcome: Option<ConvertImageOutcome>,
}

impl ConvertImageView {
    /// `pictures` is the Pictures folder from the kept `Folders`.
    pub fn new(loop_target: &ActiveEventLoop, pictures: Option<PathBuf>) -> Result<Self> {
        let shell = Shell::open(loop_target, "Snapflare: Convert image", "Convert image", "convert-image", CARD)?;
        let form = form();
        // Starts on PNG at full size; JPG's quality starts at 90.
        let mut view = ConvertImageView {
            shell, form, quality: 90,
            format: ImgFormat::Png, resize: ImgResize::Source,
            source: None, hover: None, dragging: false, status: Status::Idle, status_drawn: None, result: None,
            picking: None, usual: pictures, outcome: None,
        };
        view.paint();
        Ok(view)
    }

    pub fn window_id(&self) -> WindowId { self.shell.id() }

    /// Minimized: it then counts as hidden.
    pub fn minimized(&self) -> bool { self.shell.minimized() }

    /// A conversion is running.
    pub fn converting(&self) -> bool { self.result.is_some() }

    pub fn handle_event(&mut self, event: WindowEvent) {
        match self.shell.input(event) {
            Input::Close | Input::Key(NamedKey::Escape) => self.outcome = Some(ConvertImageOutcome::Closed),
            Input::Moved => {
                if self.dragging { self.quality_follows_pointer(); }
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
            Input::Release if self.dragging => {
                self.dragging = false;
                self.shell.repaint();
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
                self.picking = choose_file(self.window_id(), "Choose an image", self.source.as_deref(),
                    self.usual.clone(), "Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tiff", "tif"]);
            }
            Control::Source => {}
            Control::Format(f) => (self.format, self.status) = (f, Status::Idle),
            Control::Resize(r) => self.resize = r,
            Control::Quality => {
                self.dragging = true;
                self.quality_follows_pointer();
            }
            Control::Convert => self.convert(),
        }
    }

    fn quality_follows_pointer(&mut self) {
        let Some(track) = self.form.rect_of(Control::Quality) else { return };
        if let Some(q) = quality_at(self.shell.cursor.0, track) {
            self.quality = q;
            self.shell.repaint();
        }
    }

    /// Start a `ConvertImage` job writing the converted copy, unless one is
    /// already running; `tick` leaves its answer in `status`.
    fn convert(&mut self) {
        if self.status.working() { return; }
        let Some(src) = self.source.clone() else {
            self.status = Status::Failed("Choose an image to convert first.".to_owned());
            return;
        };
        let Some((workers, waker)) = crate::wake::loop_jobs() else { return };
        let dst = output_beside(&src, self.format.ext());
        let (answer, rx) = waking_channel(waker);
        let job = ConvertImageJob {
            src, dst, kind: self.format.kind(), quality: self.quality, divisor: self.resize.divisor(), answer,
        };
        start_convert_image(workers.convert_image, job);
        (self.result, self.status) = (Some(rx), Status::Working(Instant::now()));
    }

    /// When the running line next changes.
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> { self.status.next_frame_change(now) }

    /// Called on every pass of the loop: the picker's answer and the job's
    /// when they land, and the running line's clock when it changed.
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

    fn paint(&mut self) {
        // Noted first: a frame with nothing to draw on (the window shrunk
        // to nothing) is not asked for again.
        self.status_drawn = self.status.frame_key(Instant::now());
        let Some(mut page) = self.shell.page() else { return };
        let shown = Shown {
            source: self.source.as_deref(), format: self.format, resize: self.resize, quality: self.quality,
            hover: self.hover, dragging: self.dragging, status: &self.status,
        };
        paint_body(&mut page, &self.form, &shown);
        self.shell.show(page);
    }
}

/// What the dialog's body shows.
struct Shown<'a> {
    source: Option<&'a Path>,
    format: ImgFormat,
    resize: ImgResize,
    quality: u8,
    hover: Option<Control>,
    /// Quality's slider is being dragged.
    dragging: bool,
    status: &'a Status,
}

/// Whether `control` means anything for `format`: Quality only for the
/// formats that have one.
fn applies(format: ImgFormat, control: Control) -> bool {
    control != Control::Quality || format.has_quality()
}

/// The body: the groups, the Convert button and the status line.
fn paint_body(page: &mut Page, form: &Form<Control>, s: &Shown) {
    let right = form.right();
    form.paint(page, |page, row| match row.ctls.first().map(|&(c, _)| c) {
        Some(Control::Source) => {
            draw_file_row(page, row, right, s.source, "No image chosen", s.hover == Some(Control::Source));
        }
        Some(Control::Format(_)) => {
            let caption = |c: Control| if let Control::Format(f) = c { f.caption() } else { "" };
            draw_segments(page, row, right, caption, Control::Format(s.format), s.hover, None, false);
        }
        Some(Control::Resize(_)) => {
            let caption = |c: Control| if let Control::Resize(z) = c { z.caption() } else { "" };
            draw_segments(page, row, right, caption, Control::Resize(s.resize), s.hover, Some("Can only shrink"), false);
        }
        Some(Control::Quality) => {
            let lit = applies(s.format, Control::Quality);
            let grip = if !lit { Grip::Rest } else if s.dragging { Grip::Held } else if s.hover == Some(Control::Quality) { Grip::Hover } else { Grip::Rest };
            draw_quality(page, row, right, s.quality, lit, grip);
        }
        _ => {}
    });
    convert_button_on(page, CARD, s.hover == Some(Control::Convert), s.status.working());
    s.status.paint(page, CARD);
}

/// The Convert image dialog's groups: the file, then the Output group.
fn form() -> Form<Control> {
    Form::new(CARD_W)
        .group("")
        .file("Image file", Control::Source)
        .group("Output")
        .segments("Format", &FORMATS.map(Control::Format), &FORMATS.map(ImgFormat::caption))
        .segments("Size", &SIZES.map(Control::Resize), &SIZES.map(ImgResize::caption))
        .slider("Quality", Control::Quality, readout_room())
}

/// Room kept for the Quality readout, right of the track: its widest
/// value, so the track never moves as the value changes.
fn readout_room() -> i32 { ui::width("100%", value_style()).ceil() as i32 + 12 }

/// A value read out beside its control: tabular, so it holds still as it
/// changes.
fn value_style() -> Style { sl::label_style().tabular() }

/// The Quality row: its words, the slider along its track, and the value
/// as a percentage ending at the controls' right edge. `lit`: the format
/// has a quality; otherwise the row is dimmed and says why.
fn draw_quality(page: &mut Page, row: &Row<Control>, right: i32, quality: u8, lit: bool, grip: Grip) {
    let helper = if lit { "Smaller file at lower values" } else { "PNG and BMP keep every pixel" };
    page.row_words(row.rect, row.label, Some((helper, text::SUBLINE)), !lit);
    let Some(&(_, track)) = row.ctls.first() else { return };
    let readout = format!("{quality}%");
    let room = (row.rect.0, right);
    page.slider(track, f32::from(quality.min(100)) / 100.0, if lit { 1.0 } else { widgets::DIM }, grip, &readout, value_style(), room);
    let rw = ui::width(&readout, value_style()).ceil() as i32;
    page.text_mid(right - rw, row.rect, &readout, value_style(), if lit { text::PRIMARY } else { text::HINT });
}

/// The quality a press or drag at `x` picks on the slider's `track`: its
/// left edge 0 and its right edge 100.
fn quality_at(x: i32, track: Rect) -> Option<u8> {
    let (left, _, span, _) = track;
    if span <= 1 { return None; }
    let t = ((x - left) as f32 / (span - 1) as f32).clamp(0.0, 1.0);
    Some((t * 100.0).round() as u8)
}

/// Starts a `ConvertImage` job; a start that fails (another conversion
/// still running from a closed dialog, say) answers on the job's own
/// channel.
fn start_convert_image(entry: Entry<ConvertImageJob>, job: ConvertImageJob) {
    let failed = job.answer.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::ConvertImage, entry, job, move |why| {
        let _ = failed.send(Converted(Err(why)));
    });
}

// ── Shared by both Convert dialogs ──────────────────────────────────────────

/// Space between the body's edges and its content.
pub(crate) const EDGE: i32 = 24;
/// The first group's top.
const TOP: i32 = 20;
const BTN_H: i32 = 34;
const CONVERT_W: i32 = 140;

/// One row of a group, Settings' 56 px: its label, and its controls with
/// where each takes clicks.
pub(crate) struct Row<C> {
    pub(crate) rect: Rect,
    pub(crate) label: &'static str,
    pub(crate) ctls: Vec<(C, Rect)>,
}

/// One group: its title ("" for none), its surface and its rows.
struct Tile<C> {
    title: &'static str,
    rect: Rect,
    rows: Vec<Row<C>>,
}

/// A column of Settings' groups down the dialog, each a raised surface of
/// rows, the controls on one right edge.
pub(crate) struct Form<C> {
    left: i32,
    span: i32,
    tiles: Vec<Tile<C>>,
}

impl<C: Copy + PartialEq> Form<C> {
    /// An empty column filling a card `card_w` wide.
    pub(crate) fn new(card_w: u32) -> Self {
        Form { left: EDGE, span: card_w as i32 - 2 * EDGE, tiles: Vec::new() }
    }

    /// A new group under the last one (Settings' 20 px apart), titled
    /// `title` ("" for none), for the rows that follow.
    pub(crate) fn group(mut self, title: &'static str) -> Self {
        let mut y = self.tiles.last().map_or(TOP, |t| t.rect.1 + t.rect.3 + sl::STACK_GAP);
        if !title.is_empty() { y += sl::GROUP_LABEL_H + sl::GROUP_LABEL_GAP; }
        self.tiles.push(Tile { title, rect: (self.left, y, self.span, 2), rows: Vec::new() });
        self
    }

    /// The controls' right edge: the rows' content edge.
    pub(crate) fn right(&self) -> i32 { self.left + self.span - sl::ROW_PAD_X }

    /// A row at the foot of the last group, its controls from `ctls` (given
    /// the row, the right edge and the row's middle). As Settings', 1 px
    /// lies between rows and inside the surface's edge.
    fn row(mut self, label: &'static str, ctls: impl FnOnce(Rect, i32, i32) -> Vec<(C, Rect)>) -> Self {
        let right = self.right();
        let Some(tile) = self.tiles.last_mut() else { return self };
        let n = tile.rows.len() as i32;
        let rect = (tile.rect.0, tile.rect.1 + 1 + n * (sl::ROW_H + 1), tile.rect.2, sl::ROW_H);
        tile.rect.3 = (n + 1) * sl::ROW_H + n + 2;
        let ctls = ctls(rect, right, rect.1 + sl::ROW_H / 2);
        tile.rows.push(Row { rect, label, ctls });
        self
    }

    /// A file row: the whole row is its one click target.
    pub(crate) fn file(self, label: &'static str, control: C) -> Self {
        self.row(label, |r, _, _| vec![(control, r)])
    }

    /// A row with a segmented control, one segment per control, each
    /// sized to its word.
    pub(crate) fn segments(self, label: &'static str, controls: &[C], words: &[&str]) -> Self {
        self.row(label, |_, right, mid| controls.iter().copied().zip(widgets::segment_rects(words, right, mid).1).collect())
    }

    /// A row with a slider: its track starts on the left edge of the
    /// widest control above it in the group, so the two line up, and ends
    /// `readout_room` short of the right edge, where its value is read out.
    pub(crate) fn slider(self, label: &'static str, control: C, readout_room: i32) -> Self {
        let left = self.tiles.last().and_then(|t| t.rows.iter().flat_map(|r| &r.ctls).map(|(_, r)| r.0).min())
            .map_or(self.left + self.span / 2, |x| x - 4);
        self.row(label, |r, right, _| vec![(control, (left, r.1, right - readout_room - left, r.3))])
    }

    pub(crate) fn rect_of(&self, control: C) -> Option<Rect> {
        self.items().find(|&(c, _)| c == control).map(|(_, r)| r)
    }

    /// The control under `p` among those that apply now.
    pub(crate) fn hit(&self, p: (i32, i32), applies: impl Fn(C) -> bool) -> Option<C> {
        self.items().find(|&(c, r)| applies(c) && inside(r, p)).map(|(c, _)| c)
    }

    /// Draw every group, then each of its rows through `row`.
    pub(crate) fn paint(&self, page: &mut Page, mut row: impl FnMut(&mut Page, &Row<C>)) {
        for t in &self.tiles {
            page.group(t.rect, t.title);
            for r in &t.rows { row(page, r); }
        }
    }

    /// The last group's foot.
    #[cfg(test)]
    pub(crate) fn bottom(&self) -> i32 { self.tiles.last().map_or(TOP, |t| t.rect.1 + t.rect.3) }

    fn rows(&self) -> impl Iterator<Item = &Row<C>> + '_ {
        self.tiles.iter().flat_map(|t| &t.rows)
    }

    fn items(&self) -> impl Iterator<Item = (C, Rect)> + '_ {
        self.rows().flat_map(|r| r.ctls.iter().copied())
    }
}

/// Where a Convert dialog's main button goes: the bottom-right corner.
pub(crate) fn convert_button(card: (u32, u32)) -> Rect {
    (card.0 as i32 - EDGE - CONVERT_W, card.1 as i32 - EDGE - BTN_H, CONVERT_W, BTN_H)
}

/// The Convert button, the dialog's main action: quiet (disabled) while a
/// conversion runs, so it does not look ready to press again.
pub(crate) fn convert_button_on(page: &mut Page, card: (u32, u32), hovered: bool, working: bool) {
    let state = if working { State::Disabled } else if hovered { State::Hover } else { State::Rest };
    page.button(convert_button(card), "Convert", true, state);
}

/// A row with a segmented control, as Settings draws one: its label and
/// `helper` line, and the segments (`caption` for each control's word)
/// with `picked` lit and `hover` in the primary ink. `dimmed`: the row does
/// not apply now; everything is a step down and nothing is hovered.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segments<C: Copy + PartialEq>(
    page: &mut Page,
    row: &Row<C>,
    right: i32,
    caption: impl Fn(C) -> &'static str,
    picked: C,
    hover: Option<C>,
    helper: Option<&str>,
    dimmed: bool,
) {
    page.row_words(row.rect, row.label, helper.map(|h| (h, text::SUBLINE)), dimmed);
    let words: Vec<&str> = row.ctls.iter().map(|&(c, _)| caption(c)).collect();
    let at = |want: Option<C>| row.ctls.iter().position(|&(c, _)| Some(c) == want);
    let hover = if dimmed { None } else { at(hover) };
    page.segmented(right, row.rect.1 + row.rect.3 / 2, &words, at(Some(picked)).unwrap_or(0), hover, dimmed);
}

/// The file row, as Settings' folder rows: its label, the chosen path on
/// the line under it cut in the middle (or `placeholder`, quieter), and
/// Browse... on the right edge. The whole row is one click target:
/// `hovered`, Browse lights.
pub(crate) fn draw_file_row<C>(page: &mut Page, row: &Row<C>, right: i32, chosen: Option<&Path>, placeholder: &str, hovered: bool) {
    let mid = row.rect.1 + row.rect.3 / 2;
    let w = sl::ghost_w("Browse...");
    let browse = (right - w, mid - 15, w, 30);
    let room = (browse.0 - 12 - (row.rect.0 + sl::ROW_PAD_X)) as f32;
    let shown = chosen.map(|p| ui::fit_middle(&p.to_string_lossy(), sl::sub_style(), room));
    let helper = match &shown {
        Some(path) => (path.as_str(), text::SUBLINE),
        None => (placeholder, text::HINT),
    };
    page.row_words(row.rect, row.label, Some(helper), false);
    page.button(browse, "Browse...", false, if hovered { State::Hover } else { State::Rest });
}

/// What the last Convert press came to.
pub(crate) enum Status {
    Idle,
    /// Running in the background since then.
    Working(Instant),
    Saved(PathBuf),
    Failed(String),
}

impl Status {
    /// A conversion is running.
    pub(crate) fn working(&self) -> bool { matches!(self, Status::Working(_)) }

    /// What the running line shows at `now`: its dots (one more every
    /// 400 ms) and its seconds. `None` when it does not run.
    pub(crate) fn frame_key(&self, now: Instant) -> Option<(u128, u128)> {
        let Status::Working(since) = self else { return None };
        let ms = now.saturating_duration_since(*since).as_millis();
        Some((ms / 400, ms / 1000))
    }

    /// When the running line next changes: a dot or a second.
    pub(crate) fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        let Status::Working(since) = self else { return None };
        let dot = crate::schedule::step_after(*since, std::time::Duration::from_millis(400), now);
        let second = crate::schedule::step_after(*since, std::time::Duration::from_secs(1), now);
        Some(dot.min(second))
    }

    /// The status line, left of the Convert button and level with it: the
    /// running line quiet, its dots in a room of their own so the seconds
    /// after them hold still; the copy's file name in the primary ink (it
    /// lies beside the original, so its folder is known); why there is none
    /// in the error colour after a failure's mark.
    pub(crate) fn paint(&self, page: &mut Page, card: (u32, u32)) {
        let style = status_style();
        let button = convert_button(card);
        let line = (EDGE, button.1, button.0 - 16 - EDGE, button.3);
        match self {
            Status::Idle => {}
            Status::Working(since) => {
                let ms = since.elapsed().as_millis();
                let x = page.text_mid(line.0, line, "Working", style, text::SUBLINE);
                page.text_mid(x, line, &".".repeat((ms / 400 % 4) as usize), style, text::SUBLINE);
                let rest = format!("{}s  (keep using the app meanwhile)", ms / 1000);
                let at = x + ui::width("...", style).ceil() as i32 + 8;
                page.text_mid(at, line, &ui::fit_end(&rest, style.tabular(), (line.0 + line.2 - at) as f32), style.tabular(), text::SUBLINE);
            }
            Status::Saved(path) => {
                // Only the name is cut, in its middle, so its tag and
                // extension stay readable.
                let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                let x = page.text_mid(line.0, line, "Saved as ", style, text::PRIMARY);
                page.text_mid(x, line, &ui::fit_middle(&name, style, (line.0 + line.2 - x) as f32), style, text::PRIMARY);
            }
            Status::Failed(why) => {
                let danger = page.look().scheme.danger();
                let mid = line.1 + line.3 / 2;
                crate::settings_form::paint::mark(page, line.0, mid - 7, 14, false, danger);
                let x = line.0 + 20;
                page.text_mid(x, line, &ui::fit_end(why, style, (line.0 + line.2 - x) as f32), style, danger);
            }
        }
    }
}

/// Where a converted copy of `src` goes: beside it, as
/// `<stem>.snapflare.<ext>`, so the original stays as it was.
pub(crate) fn output_beside(src: &Path, ext: &str) -> PathBuf {
    let stem = src.file_stem().map_or_else(|| "snapflare".into(), |s| s.to_string_lossy());
    let folder = src.parent().map_or_else(std::env::temp_dir, Path::to_path_buf);
    folder.join(format!("{stem}.snapflare.{ext}"))
}

/// Ask for one file with the system's picker for `window`, opening in the
/// current file's folder, else the user's `usual` folder, else the temp
/// folder. Its answer comes through [`picked_file`].
pub(crate) fn choose_file(
    window: WindowId,
    title: &str,
    current: Option<&Path>,
    usual: Option<PathBuf>,
    kind: &str,
    extensions: &[&str],
) -> Option<Asked> {
    let start = current
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or(usual)
        .unwrap_or_else(std::env::temp_dir);
    let filters = vec![(kind.to_owned(), extensions.iter().map(|e| (*e).to_owned()).collect())];
    crate::file_dialog::ask(window, DialogAsk::Open { title: title.to_owned(), start, filters })
}

/// The file the picker on its way chose, once it answered (`Err` with the
/// words for a picker that failed); `None` meanwhile and for a cancel.
/// `picking` is cleared at the answer.
pub(crate) fn picked_file(picking: &mut Option<Asked>) -> Option<Result<PathBuf, String>> {
    let answer = picking.as_ref()?.answer()?;
    *picking = None;
    match answer {
        DialogAnswer::Picked(paths) => paths.into_iter().next().map(Ok),
        DialogAnswer::Failed(why) => Some(Err(why)),
        DialogAnswer::Cancelled | DialogAnswer::Button(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The running line asks for a frame only when its dots or seconds
    /// change, each at the time the loop was told to wake.
    #[test]
    fn the_running_line_draws_only_when_it_changes() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let working = Status::Working(t0);
        let mut drawn = working.frame_key(t0);
        let mut wake = working.next_frame_change(t0).unwrap();
        let mut frames = Vec::new();
        for ms in (5..2100).step_by(5) {
            let now = at(ms);
            if working.frame_key(now) != drawn {
                assert_eq!(now, wake, "a change the loop would not have woken for");
                frames.push(ms);
                drawn = working.frame_key(now);
                wake = working.next_frame_change(now).unwrap();
            }
        }
        assert_eq!(frames, [400, 800, 1000, 1200, 1600, 2000]);
        assert_eq!(Status::Idle.next_frame_change(t0), None);
    }

    fn layout() -> Form<Control> { form() }

    /// Settings' groups: the file row alone at the top, the Output group's
    /// title 20 px under it and its three rows 1 px apart; the controls
    /// end on the rows' content edge.
    #[test]
    fn the_form_lays_out_settings_groups() {
        let form = layout();
        assert_eq!(form.rect_of(Control::Source), Some((24, 21, 672, 56)));
        let tiles: Vec<Rect> = form.tiles.iter().map(|t| t.rect).collect();
        assert_eq!(tiles, [(24, 20, 672, 58), (24, 123, 672, 172)]);
        let rows: Vec<i32> = form.rows().map(|r| r.rect.1).collect();
        assert_eq!(rows, [21, 124, 181, 238]);
        let bmp = form.rect_of(Control::Format(ImgFormat::Bmp)).unwrap();
        assert_eq!((bmp.0 + bmp.2 + 4, bmp.1, bmp.3), (form.right(), 124 + 28 - 13, 26));
        let p25 = form.rect_of(Control::Resize(ImgResize::P25)).unwrap();
        assert_eq!(p25.0 + p25.2 + 4, form.right());
        // The slider's track starts on the Format control's well.
        let png = form.rect_of(Control::Format(ImgFormat::Png)).unwrap();
        let track = form.rect_of(Control::Quality).unwrap();
        assert_eq!((track.0, track.1, track.0 + track.2), (png.0 - 4, 238, form.right() - readout_room()));
    }

    /// No empty band: the card ends with the Convert button 24 px under the
    /// last group and 24 px under the button, whatever the format.
    #[test]
    fn the_card_ends_24_px_under_the_button() {
        let form = layout();
        let button = convert_button(CARD);
        assert_eq!(button.1, form.bottom() + 24);
        assert_eq!(button.1 + button.3 + 24, CARD_H as i32);
    }

    /// A dimmed row takes no clicks, and the gap between segments is not a
    /// control.
    #[test]
    fn dimmed_rows_take_no_clicks() {
        let form = layout();
        let quality = form.rect_of(Control::Quality).unwrap();
        let p = (quality.0 + 20, quality.1 + 28);
        assert!(form.hit(p, |c| applies(ImgFormat::Jpg, c)) == Some(Control::Quality));
        assert!(form.hit(p, |c| applies(ImgFormat::Png, c)).is_none());
        assert!(form.hit(p, |c| applies(ImgFormat::Bmp, c)).is_none());
        let png = form.rect_of(Control::Format(ImgFormat::Png)).unwrap();
        assert!(form.hit((png.0 + 2, png.1 - 2), |_| true).is_none(), "the well's rim");
    }

    /// The label and helper words on every row stay clear of its controls.
    #[test]
    fn row_words_stay_clear_of_the_controls() {
        let form = layout();
        for row in form.rows() {
            let helper = match row.label { "Quality" => "Smaller file at lower values", "Size" => "Can only shrink", _ => "" };
            let words = ui::width(row.label, sl::label_style()).max(ui::width(helper, sl::sub_style()));
            let end = row.rect.0 + sl::ROW_PAD_X + words.ceil() as i32;
            let first = row.ctls.iter().map(|(_, r)| r.0).min().unwrap();
            if row.label != "Image file" { assert!(end + 24 <= first, "{}: words end {end}, controls start {first}", row.label); }
        }
    }

    /// A press lands where the slider is drawn: from its track's left edge
    /// to its right one.
    #[test]
    fn quality_runs_along_the_slider_track() {
        let track = layout().rect_of(Control::Quality).unwrap();
        let (left, _, span, _) = track;
        assert_eq!(quality_at(left, track), Some(0));
        assert_eq!(quality_at(left - 50, track), Some(0));
        assert_eq!(quality_at(left + span - 1, track), Some(100));
        assert_eq!(quality_at(left + span + 50, track), Some(100));
        assert_eq!(quality_at(left + (span - 1) / 2, track), Some(50));
        assert_eq!(quality_at(0, (0, 0, 1, 36)), None, "no room to drag in");
        assert!(ImgFormat::Jpg.has_quality() && ImgFormat::Webp.has_quality());
        assert!(!ImgFormat::Png.has_quality() && !ImgFormat::Bmp.has_quality());
    }

    #[test]
    fn the_copy_goes_beside_the_original_with_a_snapflare_tag() {
        let src = Path::new("shots").join("cat.final.png");
        assert_eq!(output_beside(&src, "webp"), Path::new("shots").join("cat.final.snapflare.webp"));
        assert_eq!(output_beside(Path::new(""), "jpg"), std::env::temp_dir().join("snapflare.snapflare.jpg"));
    }

    #[test]
    fn each_format_asks_for_its_own_kind_and_size() {
        let kinds = FORMATS.map(ImgFormat::kind);
        assert_eq!(kinds, [PictureKind::Png, PictureKind::Jpg, PictureKind::Webp, PictureKind::Bmp]);
        assert_eq!(SIZES.map(ImgResize::divisor), [None, Some(2), Some(4)]);
    }

    fn never_converts(_t: &snapflare_platform::wake::WorkerToken, _job: ConvertImageJob) {
        panic!("a refused job never runs");
    }

    #[test]
    fn a_conversion_that_cannot_start_answers_its_own_failure() {
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, rx) = waking_channel(&waker);
        let job = ConvertImageJob { src: "a.png".into(), dst: "a.snapflare.jpg".into(), kind: PictureKind::Jpg,
                                    quality: 90, divisor: None, answer };
        start_convert_image(Entry::new(never_converts), job);
        assert!(matches!(rx.try_recv(), Ok(Converted(Err(_)))), "the failed start answers");
    }

    /// Every state of the dialog for the polish pass:
    /// `target/renders/convert-image-*.png`.
    #[test]
    #[ignore]
    fn convert_image_renders() {
        use crate::look::{Background, Look, Scheme};
        let src = Path::new(r"C:\Users\someone\Pictures\Screenshots\2026-11-28 Snapflare capture of the settings window.png");
        let working = Status::Working(Instant::now() - std::time::Duration::from_millis(2900));
        let saved = Status::Saved(output_beside(src, "jpg"));
        let saved_webp = Status::Saved(output_beside(src, "webp"));
        let failed = Status::Failed("The picture could not be read: it is not a PNG, JPG, WEBP, BMP, GIF or TIFF file.".into());
        let idle = Status::Idle;
        let soft = Look::EDITOR;
        let black = Look { scheme: Scheme::Mono, background: Background::Black };
        let pink = Look { scheme: Scheme::Pink, background: Background::Soft };
        type Case<'a> = (&'a str, Look, Option<&'a Path>, ImgFormat, Option<Control>, &'a Status, Option<Button>);
        let cases: [Case; 11] = [
            ("empty", soft, None, ImgFormat::Png, None, &idle, None),
            // Slider B: the thumb lifted under the pointer, then held with
            // the value over it.
            ("hover-quality", soft, Some(src), ImgFormat::Jpg, Some(Control::Quality), &idle, None),
            ("drag-quality", soft, Some(src), ImgFormat::Jpg, Some(Control::Quality), &idle, None),
            ("hover-browse", soft, None, ImgFormat::Png, Some(Control::Source), &idle, None),
            ("jpg", soft, Some(src), ImgFormat::Jpg, Some(Control::Format(ImgFormat::Webp)), &idle, None),
            ("hover-convert", soft, Some(src), ImgFormat::Jpg, Some(Control::Convert), &idle, Some(Button::Minimize)),
            ("working", soft, Some(src), ImgFormat::Jpg, None, &working, None),
            ("saved", soft, Some(src), ImgFormat::Jpg, None, &saved, None),
            ("failed", soft, Some(src), ImgFormat::Bmp, None, &failed, Some(Button::Close)),
            ("black", black, Some(src), ImgFormat::Webp, None, &saved_webp, None),
            ("pink", pink, Some(src), ImgFormat::Webp, Some(Control::Convert), &idle, None),
        ];
        use crate::look::strip::Button;
        let form = form();
        for (name, look, source, format, hover, status, strip) in cases {
            // At 100 %, and at Brandon's 150 % and 200 % for the polish pass.
            for (s, suffix) in [(1.0f32, ""), (1.5, "@150"), (2.0, "@200")] {
                let mut page = Page::offscreen_at(CARD_W, CARD_H, look, s);
                let dragging = name == "drag-quality";
                let shown = Shown { source, format, resize: ImgResize::P50, quality: 72, hover, dragging, status };
                paint_body(&mut page, &form, &shown);
                crate::dialog::save_render(page, "Convert image", strip, &format!("convert-image-{name}{suffix}"));
            }
        }
    }

    /// The dialog with a file picked, its strip and groups on the glass, at
    /// 100 % pixel for pixel (a group's light sampled where the group lies in
    /// the window, under the strip).
    #[test]
    fn the_dialog_keeps_its_golden_pixels() {
        use crate::look::Look;
        let src = Path::new(r"C:\Users\someone\Pictures\Screenshots\shot.png");
        let mut page = Page::offscreen(CARD_W, CARD_H, Look::EDITOR);
        let shown = Shown { source: Some(src), format: ImgFormat::Jpg, resize: ImgResize::P50, quality: 72, hover: None, dragging: false, status: &Status::Idle };
        paint_body(&mut page, &form(), &shown);
        let (drawn, _, _) = page.window_frames("Convert image", None);
        assert_eq!(crate::look::fingerprint(&drawn), CONVERT_GOLDEN, "the Convert image dialog's pixels changed");
    }

    /// Pinned 2026-11-29 once the group's light was sampled at its frame rows again (the 1x
    /// path then draws what `42afd74` drew, by the code check's reading). Retaken the same day
    /// for the white button's new edge (Brandon's pick: clean silver turning spectral at the
    /// top right corner), and again for slider B on Quality (Brandon's pick: a slim track and a
    /// white pill thumb).
    const CONVERT_GOLDEN: u64 = 15926716523853430367;

    /// Every state at 125 to 200 %: made at the window's scale, nothing
    /// blended through logical blocks.
    #[test]
    fn every_state_draws_at_every_scale() {
        use crate::look::Look;
        let src = Path::new(r"C:\Users\someone\Pictures\Screenshots\shot.png");
        let failed = Status::Failed("The picture could not be read.".into());
        let saved = Status::Saved(output_beside(src, "jpg"));
        let working = Status::Working(Instant::now());
        let form = form();
        for s in [1.25f32, 1.5, 1.75, 2.0] {
            for (n, (source, hover, status)) in [(None, Some(Control::Source), &Status::Idle), (Some(src), Some(Control::Convert), &working),
                                                 (Some(src), None, &saved), (Some(src), None, &failed),
                                                 (Some(src), Some(Control::Quality), &Status::Idle)].into_iter().enumerate() {
                let mut page = Page::offscreen_at(CARD_W, CARD_H, Look::EDITOR, s);
                // The last case holds Quality's thumb, its value over it.
                let dragging = n == 4;
                let shown = Shown { source, format: ImgFormat::Jpg, resize: ImgResize::P50, quality: 72, hover, dragging, status };
                paint_body(&mut page, &form, &shown);
                assert_eq!(page.counts(), (0, 0), "at {s}: case {n}");
            }
        }
    }
}
