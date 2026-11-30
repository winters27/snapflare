/*!
The floating recording panel: a small always-on-top window shown while a
screen recording runs, so stopping it is one click instead of a trip to the
tray menu.

The panel is 268 by 56 pixels with no frame:

```text
+----------------------------------------------+
|  (o) Recording  00:12               [ Stop ] |
|      Mic and PC sound                        |
+----------------------------------------------+
```

On Spectral's Secondary glass (solid graphite, the tray menu's frame: a fine
white edge along the top, fading toward the corners, and the quiet ring on
the sides and bottom): the red dot is lit and still (no blink or glow), and
the clock counts wall time since the recording began. Under them, the sound
the recording takes as the session reports it ("PC sound (mic
unavailable)"), so a toast hidden by Focus Assist cannot hide what the
record key recorded. From the press until the session says `Started` the
panel says "Starting the recording..." with a grey dot and no clock, and its
button is Cancel. While the recording is paused (a lock, a sleep, the screen
gone) the panel says "Paused" with why in that line, a grey pause mark takes
the dot's place and the clock stands still. Dragging anywhere but the button
moves the panel; clicking Stop ends the recording.

`TrayApp` holds an `Option<RecordingIndicator>`, forwards the panel's
`WindowEvent`s to it by `WindowId`, and checks `stop_requested` after each one
to learn that STOP was pressed.

The panel must never end up in the video it controls, so `new_at` hides the
window from screen capture before handing it back:

- Windows: `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`, which makes DWM
  leave the window out of the BitBlt and DXGI reads gdigrab performs.
- macOS: `NSWindow.sharingType = NSWindowSharingNone`, which `screencapture`
  honours.
- Linux on X11 has nothing comparable (x11grab reads the composited root
  window). For a full-screen recording the tray loop never opens the panel
  there (see `start_recording` in tray_loop.rs). For a region recording the
  panel only matters if it overlaps the region, so the tray loop asks
  `snapflare_core::region::indicator_placement` for a spot outside it, and
  that placement is sized from [`SIZE`].

If hiding fails (Windows 10 before version 2004, for one), `new_at` returns an
error and the recording goes ahead without a panel: better no STOP button than
one recorded into the user's video.

This module also holds the few window helpers the small floating windows
(this panel and pinned images) share: their window attributes, the drawing
surface, and the resize, draw and present cycle.
*/

use {
    crate::painter,
    anyhow::{anyhow, bail, Result},
    std::{
        num::NonZeroU32,
        rc::Rc,
        time::{Duration, Instant},
    },
    winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::{ElementState, MouseButton, WindowEvent},
        event_loop::ActiveEventLoop,
        window::{CursorIcon, Window, WindowAttributes, WindowId, WindowLevel},
    },
};

/// The drawing surface a floating window paints into.
pub(crate) type SoftSurface = softbuffer::Surface<Rc<Window>, Rc<Window>>;
/// The softbuffer context a [`SoftSurface`] needs kept alive.
pub(crate) type SoftContext = softbuffer::Context<Rc<Window>>;

const PANEL_W: i32 = 268;
const PANEL_H: i32 = 56;

/// The panel's outer size in logical pixels.
pub const SIZE: (u32, u32) = (PANEL_W as u32, PANEL_H as u32);

/// The panel's size in device pixels on a screen of `scale`, for placing it
/// around a recorded region: `new_at` opens it at this size on the screen
/// its corner is on.
pub fn size_at(scale: f32) -> (u32, u32) {
    let d = |v: u32| snapflare_core::dpi::to_device(v as f32, scale) as u32;
    (d(SIZE.0), d(SIZE.1))
}

// Panel colours as 0x00RRGGBB: Spectral's Secondary glass (solid: the panel
// is never the active window, so acrylic would only ever show Windows' flat
// sheet), its quiet ring, its inks, and the recording red, a semantic colour.
const PANEL_FILL:   u32 = crate::look::spectral::snap::SECONDARY.tint;
const PANEL_EDGE:   u32 = crate::look::spectral::BORDER;
const LABEL_INK:    u32 = crate::look::spectral::TEXT;
const CLOCK_INK:    u32 = crate::look::spectral::TEXT_2;
const DOT_LIT:      u32 = crate::look::spectral::snap::REC_RED;
/// Spectral's paused ink (F17): the pause mark while paused, and the dot
/// while the recording is still starting (nothing is recorded yet).
const PAUSED_INK:   u32 = crate::look::spectral::snap::REC_PAUSED;
const BUTTON_FILL:  u32 = crate::look::spectral::snap::REC_RED;
const BUTTON_HOVER: u32 = 0x00f8_6b6b;
const BUTTON_INK:   u32 = crate::look::spectral::SURFACE;

/// The label line's and the sound line's tops: the two as one block,
/// centred on the panel (17 px and 14 px lines, 2 px apart).
const LABEL_TOP: i32 = 12;
const SOUND_TOP: i32 = LABEL_TOP + 17 + 2;

/// Centre of the record dot, on a pixel corner so its edge is the same
/// smooth curve on every side, 14 px in from the panel's left edge like the
/// Stop button from its right, and on the label's cap-height middle.
const DOT_CENTRE: (i32, i32) = (18, LABEL_TOP + 9);
/// Radius of the dot: an 8 px disc, a little under the label's capitals,
/// anti-aliased, lit and still the whole recording (no blink or glow:
/// Spectral has no continuous decorative motion; the clock shows it runs).
const DOT_RADIUS: f32 = 4.0;

/// The STOP button: 60 by 24, 14 pixels in from the right edge, centred
/// vertically.
const BUTTON: Rect = {
    let (w, h) = (60, 24);
    Rect { x: PANEL_W - w - 14, y: (PANEL_H - h) / 2, w, h }
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn contains(self, (px, py): (i32, i32)) -> bool {
        (self.x..self.x + self.w).contains(&px) && (self.y..self.y + self.h).contains(&py)
    }
}

/// The panel's clock: the time recorded, which stands still while the
/// recording is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Clock {
    started: Instant,
    paused_since: Option<Instant>,
    paused_total: Duration,
}

impl Clock {
    pub(crate) fn new(started: Instant) -> Clock { Clock { started, paused_since: None, paused_total: Duration::ZERO } }

    /// The time recorded by `now`.
    pub(crate) fn elapsed(&self, now: Instant) -> Duration {
        let paused = self.paused_total + self.paused_since.map_or(Duration::ZERO, |p| now.saturating_duration_since(p));
        now.saturating_duration_since(self.started).saturating_sub(paused)
    }

    pub(crate) fn pause(&mut self, now: Instant) {
        if self.paused_since.is_none() { self.paused_since = Some(now); }
    }

    pub(crate) fn resume(&mut self, now: Instant) {
        if let Some(p) = self.paused_since.take() { self.paused_total += now.saturating_duration_since(p); }
    }

    pub(crate) fn paused(&self) -> bool { self.paused_since.is_some() }
}

/// A pause's words as the panel's second line puts them: the toast's
/// reason after its "Paused: ", begun with a capital ("The screen was
/// locked").
pub(crate) fn pause_line(toast: &str) -> String {
    let reason = toast.split_once(": ").map_or(toast, |(_, r)| r);
    let mut chars = reason.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

pub struct RecordingIndicator {
    window: Rc<Window>,
    /// Its scale (the screen it is on) and logical size.
    dpi: crate::chrome::Dpi,
    // Never read, but the surface is only valid while its context lives.
    _context: SoftContext,
    surface: SoftSurface,
    clock: Clock,
    /// While paused, why, in the panel's words.
    paused: Option<String>,
    /// The clock's second and the dot's light as last drawn.
    drawn: u64,
    pointer: (i32, i32),
    over_button: bool,
    /// The sound the recording takes, in words.
    sound: String,
    /// From the press until `Started`: "Starting the recording...", no
    /// clock, and the button is Cancel.
    starting: bool,
    /// When the panel opened, for the starting words' sweep, and its frame
    /// last drawn (`busy::frame_key`).
    opened: Instant,
    drawn_sweep: u32,
    /// Becomes `true` when the user presses STOP (or Cancel, or closes the
    /// window). The tray loop checks it after every event, and when it
    /// flips drops the panel and stops the recording (cancels it while
    /// [`starting`](Self::starting)).
    pub stop_requested: bool,
}

impl RecordingIndicator {
    /// Open the panel with its top-left corner at `origin`. Where it goes
    /// matters: on X11 a panel inside the recorded rectangle ends up in the
    /// video, so `tray_loop` chooses `origin` with
    /// `snapflare_core::region::indicator_placement`. A panel opened at the
    /// press is `starting` until [`started`](Self::started).
    pub fn new_at(
        loop_target: &ActiveEventLoop,
        origin: (i32, i32),
        sound: String,
        starting: bool,
    ) -> Result<Self> {
        // At the scale of the screen its corner is on (where it was placed for that size).
        let mut dpi = crate::chrome::Dpi::plan(crate::chrome::scale_at((origin.0 + 1, origin.1 + 1)), SIZE, None);
        let size = dpi.device();
        let attrs = floating_attrs("Snapflare: recording", (size.width, size.height), origin);
        // Refuse to carry on if the panel would be recorded.
        let panel = open_window(loop_target, attrs, "recording indicator")
            .and_then(|panel| exclude_from_capture(&panel).map(|()| panel))?;
        dpi.after_create(&panel);
        panel.set_cursor(CursorIcon::Default);
        // Rounded like every other Snapflare surface, with the quiet dark
        // hairline: a frameless window is square with a light border otherwise.
        crate::chrome::finish(&panel);
        let (context, surface) = drawing_surface(&panel, "recording indicator")?;

        let mut indicator = Self {
            window: panel, dpi, _context: context, surface, clock: Clock::new(Instant::now()), paused: None, drawn: 0,
            pointer: (0, 0), over_button: false, sound, starting, opened: Instant::now(), drawn_sweep: 0, stop_requested: false,
        };
        indicator.repaint_now();
        Ok(indicator)
    }

    /// Whether the recording is still starting (the button cancels it).
    pub fn starting(&self) -> bool { self.starting }

    /// The session said `Started`: the clock starts from now and the button
    /// is Stop.
    pub fn started(&mut self) {
        if !self.starting { return; }
        self.starting = false;
        self.clock = Clock::new(Instant::now());
        self.paused = None;
        self.window.request_redraw();
    }

    /// The sound the recording takes now, drawn when it changed.
    pub fn set_sound(&mut self, sound: String) {
        if sound == self.sound { return; }
        self.sound = sound;
        self.window.request_redraw();
    }

    /// The recording paused (with the toast's words for why) or went on
    /// (`None`): the clock stands still while paused, and the panel says so.
    pub fn set_paused(&mut self, why: Option<&str>) {
        let now = Instant::now();
        match why {
            Some(w) => { self.clock.pause(now); self.paused = Some(pause_line(w)); }
            None => { self.clock.resume(now); self.paused = None; }
        }
        self.window.request_redraw();
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    /// Called on every pass of the loop: a frame only when the clock counts
    /// a second, so the clock keeps counting even when nothing else happens
    /// to the window.
    pub fn tick(&self) {
        if self.starting {
            // The starting words' band moves on.
            if crate::look::busy::frame_key(self.opened.elapsed()) != self.drawn_sweep { self.window.request_redraw(); }
            return;
        }
        if frame_key(self.clock.elapsed(Instant::now())) != self.drawn { self.window.request_redraw(); }
    }

    /// When the clock next changes; while starting (no clock), the starting
    /// words' next sweep frame; never while paused (it stands still).
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        if self.starting { return crate::look::busy::next_change(self.opened, now); }
        (!self.clock.paused()).then(|| now + next_change(self.clock.elapsed(now)))
    }

    pub fn handle_event(&mut self, event: WindowEvent) {
        use WindowEvent as Ev;
        // Dragged to a screen of another scale: drawn again at it.
        self.dpi.on_event(&self.window, &event);
        match &event {
            Ev::CloseRequested => self.stop_requested = true,
            Ev::CursorMoved { position: at, .. } => self.pointer_moved(self.dpi.to_logical(*at)),
            Ev::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => self.left_pressed(),
            Ev::Resized(_) | Ev::RedrawRequested => self.repaint_now(),
            _ => (),
        }
    }

    fn pointer_moved(&mut self, at: (i32, i32)) {
        self.pointer = at;
        let over = BUTTON.contains(at);
        self.window.set_cursor(if over { CursorIcon::Pointer } else { CursorIcon::Move });
        if over != self.over_button {
            self.over_button = over;
            self.window.request_redraw();
        }
    }

    fn left_pressed(&mut self) {
        if BUTTON.contains(self.pointer) {
            self.stop_requested = true;
            return;
        }
        // Anywhere else is a handle for moving the panel. The window manager
        // runs the drag, as it does for pins; if it declines, nothing moves.
        self.window.drag_window().ok();
    }

    fn repaint_now(&mut self) {
        let (elapsed, over_button) = (self.clock.elapsed(Instant::now()), self.over_button);
        self.drawn = frame_key(elapsed);
        let since = self.opened.elapsed();
        self.drawn_sweep = crate::look::busy::frame_key(since);
        let sweep = if self.starting { crate::look::busy::sweep(since) } else { None };
        let line = Line { sound: &self.sound, paused: self.paused.as_deref(), starting: self.starting, sweep };
        let s = self.dpi.s;
        repaint(&self.window, &mut self.surface, "recording indicator", |px, w, h| {
            let mut canvas = Canvas { px, w: w as i32, h: h as i32 };
            paint(&mut snapflare_core::pixels::Scaled::at(&mut canvas, s, (0, 0), (PANEL_W, PANEL_H)), elapsed, over_button, line);
        });
    }
}

// Shared by the small floating windows (this panel and pinned images).

/// Window attributes for a small frameless window that floats above
/// everything: `size` and `at` are in physical pixels.
pub(crate) fn floating_attrs(title: &str, size: (u32, u32), at: (i32, i32)) -> WindowAttributes {
    let icon = crate::brand_icon::shared();
    WindowAttributes::default()
        .with_title(title)
        .with_decorations(false).with_resizable(false)
        .with_inner_size(PhysicalSize::new(size.0, size.1))
        .with_position(PhysicalPosition::new(at.0, at.1))
        .with_window_icon(icon).with_window_level(WindowLevel::AlwaysOnTop)
}

/// Create the window, naming `what` it was for if the OS refuses.
pub(crate) fn open_window(loop_target: &ActiveEventLoop, attrs: WindowAttributes, what: &str) -> Result<Rc<Window>> {
    match loop_target.create_window(attrs) {
        Ok(window) => Ok(Rc::new(window)),
        Err(e) => bail!("couldn't open the {what} window: {e}"),
    }
}

/// The softbuffer context and surface for drawing into `window`.
pub(crate) fn drawing_surface(window: &Rc<Window>, what: &str) -> Result<(SoftContext, SoftSurface)> {
    let context = SoftContext::new(Rc::clone(window))
        .map_err(|e| anyhow!("couldn't set up drawing for the {what} window: {e}"))?;
    let surface = SoftSurface::new(&context, Rc::clone(window))
        .map_err(|e| anyhow!("couldn't create the {what} window's drawing surface: {e}"))?;
    Ok((context, surface))
}

/// Size `surface` to `window`, let `draw` fill the 0RGB pixels (given with
/// the width and height), and show the result. A zero-sized window (such as
/// a minimised one) is skipped. Failures are logged under `what`, since a
/// missed frame is not worth more than that.
pub(crate) fn repaint(
    window: &Window,
    surface: &mut SoftSurface,
    what: &str,
    draw: impl FnOnce(&mut [u32], usize, usize),
) {
    let inner = window.inner_size();
    let (Some(width), Some(height)) = (NonZeroU32::new(inner.width), NonZeroU32::new(inner.height)) else {
        return;
    };
    let cycle = || -> Result<(), String> {
        surface.resize(width, height).map_err(|e| format!("couldn't resize the surface: {e}"))?;
        let mut frame = surface.buffer_mut().map_err(|e| format!("couldn't get a frame to draw in: {e}"))?;
        draw(&mut *frame, width.get() as usize, height.get() as usize);
        frame.present().map_err(|e| format!("couldn't show the frame: {e}"))
    };
    if let Err(why) = cycle() {
        snapflare_core::log!("{what}: {why}");
    }
}

// Drawing the panel

/// Whether the dot is lit `elapsed` into the recording: on for the first
/// 600 ms of every second.
/// What the panel shows on its clock `elapsed` in: the second.
fn frame_key(elapsed: Duration) -> u64 { elapsed.as_secs() }

/// How long after `elapsed` the panel next looks different: the next second.
fn next_change(elapsed: Duration) -> Duration {
    Duration::from_secs(1) - Duration::from_nanos(u64::from(elapsed.subsec_nanos()))
}

/// The clock text, minutes and seconds with two digits each. Minutes keep
/// counting past 99 instead of wrapping.
fn clock_text(elapsed: Duration) -> String {
    let (minutes, seconds) = (elapsed.as_secs() / 60, elapsed.as_secs() % 60);
    format!("{minutes:02}:{seconds:02}")
}

/// The panel's second line: the sound, or while paused why; and whether
/// the recording is still starting.
#[derive(Clone, Copy)]
struct Line<'a> {
    sound: &'a str,
    paused: Option<&'a str>,
    starting: bool,
    /// While starting, the starting words' band (`busy::sweep`).
    sweep: Option<f32>,
}

/// The pause mark: two bars, each 2 by 8 px, 2 px apart, centred on the
/// dot's centre.
const PAUSE_BAR: (i32, i32) = (2, 8);
const PAUSE_GAP: i32 = 2;

/// The label's style, and where the clock starts: 8 px after the widest
/// word before it ("Recording"), so it never moves between states.
fn label_style() -> snapflare_core::text::ui::Style {
    snapflare_core::text::ui::Style::new(12.5, snapflare_core::text::ui::Weight::SemiBold)
}

fn label_x() -> f32 { (DOT_CENTRE.0 + DOT_RADIUS as i32 + 7) as f32 }

fn clock_x() -> f32 { label_x() + snapflare_core::text::ui::width("Recording", label_style()) + 8.0 }

/// Draw the whole panel. Positions come from the panel's design size, not
/// the window's, so a window the system resized just shows more or less of
/// the same layout.
fn paint(canvas: &mut dyn snapflare_core::pixels::PixelWriter, elapsed: Duration, over_button: bool, line: Line) {
    use snapflare_core::text::ui::{self, Curve, Style, Weight};
    let k = canvas.scale();
    let (cw, ch) = canvas.size();
    let whole = Rect { x: 0, y: 0, w: cw, h: ch };
    // The tray menu's frame: the glass with its fine top edge, the quiet
    // ring on the sides and the bottom only. The light is worked out for the
    // device frame.
    let d = |v: i32| snapflare_core::dpi::to_device(v as f32, k).max(0) as u32;
    let field = crate::look::base::LightField::new(d(whole.w), d(whole.h), k, crate::look::base::Expression::Secondary);
    field.draw(canvas, PANEL_FILL);
    frame_sides(canvas, whole, PANEL_EDGE);

    let (cx, cy) = DOT_CENTRE;
    let paused = line.paused.filter(|_| !line.starting);
    if paused.is_some() {
        // Nothing is being recorded: a grey pause mark where the dot was.
        let (bw, bh) = PAUSE_BAR;
        let left = cx - (2 * bw + PAUSE_GAP) / 2;
        for x in [left, left + bw + PAUSE_GAP] {
            fill(canvas, Rect { x, y: cy - bh / 2, w: bw, h: bh }, PAUSED_INK);
        }
    } else {
        let reach = DOT_RADIUS.ceil() as i32 + 1;
        let mut dot = crate::look::paint::Mask::new_at(2 * reach as usize, 2 * reach as usize, k);
        crate::look::icon::disc(&mut dot, reach as f32, reach as f32, DOT_RADIUS);
        let ink = if line.starting { PAUSED_INK } else { DOT_LIT };
        crate::look::icon::blit_mask(canvas, &dot, cx - reach, cy - reach, ink);
    }

    let label_x = label_x();
    let room = (BUTTON.x - 12) as f32 - label_x;
    if line.starting {
        let words = ui::fit_end(crate::tray_menu::STARTING, label_style(), room);
        crate::look::busy::draw_top(canvas, label_x, LABEL_TOP, &words, label_style(), LABEL_INK, line.sweep);
    } else {
        let word = if paused.is_some() { "Paused" } else { "Recording" };
        ui::draw_top(canvas, label_x, LABEL_TOP, word, label_style(), LABEL_INK, Curve::Light);
        let clock = Style::new(12.5, Weight::Medium).tabular();
        ui::draw_top(canvas, clock_x(), LABEL_TOP, &clock_text(elapsed), clock, CLOCK_INK, Curve::Light);
    }
    // The sound (or why it paused), a step quieter, under the label.
    let sound_style = Style::new(11.0, Weight::Regular);
    let words = paused.unwrap_or(line.sound);
    ui::draw_top(canvas, label_x, SOUND_TOP, &ui::fit_end(words, sound_style, room), sound_style, CLOCK_INK, Curve::Light);

    // Stop (Cancel while starting): the recording red, flat and rounded,
    // its word in the surface's dark.
    let face = crate::look::paint::Rgba::hex(if over_button { BUTTON_HOVER } else { BUTTON_FILL });
    let button = crate::look::paint::BoxSpec::new(BUTTON.w as f32, BUTTON.h as f32, 6.0, face, face).at(k).render();
    crate::look::paint::blit(canvas, &button, BUTTON.x, BUTTON.y, 1.0);
    let word = Style::new(12.5, Weight::SemiBold);
    let action = if line.starting { "Cancel" } else { "Stop" };
    let tw = ui::width(action, word);
    ui::draw_top(canvas, BUTTON.x as f32 + ((BUTTON.w as f32 - tw) / 2.0).round(), BUTTON.y + ((BUTTON.h as f32 - ui::line_height(word)) / 2.0).round() as i32,
                 action, word, BUTTON_INK, Curve::Light);
}

/// A view of a 0RGB pixel buffer as a `painter::Surface`, dropping writes
/// that fall outside it (a resized window can be smaller than the layout).
struct Canvas<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
}

impl Canvas<'_> {
    fn slot(&self, x: i32, y: i32) -> Option<usize> {
        let inside = (0..self.w).contains(&x) && (0..self.h).contains(&y);
        inside.then(|| y as usize * self.w as usize + x as usize)
    }
}

impl snapflare_core::pixels::PixelWriter for Canvas<'_> {
    fn size(&self) -> (i32, i32) { (self.w, self.h) }
    fn read(&self, x: i32, y: i32) -> u32 { self.slot(x, y).map_or(0, |i| self.px[i]) }
    fn put(&mut self, x: i32, y: i32, color: u32) {
        if let Some(i) = self.slot(x, y) { self.px[i] = color & 0x00FF_FFFF; }
    }
    fn scale(&self) -> f32 { 1.0 }
    fn device(&mut self) -> Option<&mut dyn snapflare_core::pixels::PixelWriter> { None }
    fn device_origin(&self) -> (i32, i32) { (0, 0) }
    fn device_clip(&self) -> (i32, i32, i32, i32) { (0, 0, self.w, self.h) }
    fn mismatch(&self) {}
}

impl painter::Surface for Canvas<'_> {
    fn width(&self) -> i32 { self.w }
    fn height(&self) -> i32 { self.h }

    fn read(&self, x: i32, y: i32) -> [u8; 4] {
        let [_, r, g, b] = self.slot(x, y).map_or(0, |i| self.px[i]).to_be_bytes();
        [r, g, b, 0xFF]
    }

    fn write(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if let Some(i) = self.slot(x, y) {
            let [r, g, b, _] = rgba;
            self.px[i] = u32::from_be_bytes([0, r, g, b]);
        }
    }
}

fn fill(canvas: &mut dyn snapflare_core::pixels::PixelWriter, r: Rect, rgb: u32) {
    for y in r.y..r.y + r.h { canvas.fill_run(r.x, r.x + r.w, y, rgb); }
}

/// A hairline border just inside `r` on its sides and bottom (the top is
/// the glass's own edge): one device pixel wide at 100 % and 150 %, whole
/// device pixels at any scale.
fn frame_sides(canvas: &mut dyn snapflare_core::pixels::PixelWriter, r: Rect, rgb: u32) {
    let line = |c: &mut dyn snapflare_core::pixels::PixelWriter, (x, y, w, h): (i32, i32, i32, i32)| {
        for row in y..y + h { c.fill_run(x, x + w, row, rgb); }
    };
    let drawn = snapflare_core::pixels::on_device(canvas, |dev, s, o| {
        let d = snapflare_core::dpi::to_device_rect((r.x, r.y, r.w, r.h), s);
        let (x, y, w, h) = (d.0 + o.0, d.1 + o.1, d.2, d.3);
        let t = crate::look::paint::hair(s) as i32;
        line(dev, (x, y + h - t, w, t));
        line(dev, (x, y, t, h));
        line(dev, (x + w - t, y, t, h));
    });
    if drawn.is_some() { return; }
    line(canvas, (r.x, r.y + r.h - 1, r.w, 1));
    line(canvas, (r.x, r.y, 1, r.h));
    line(canvas, (r.x + r.w - 1, r.y, 1, r.h));
}

// Keeping the panel out of recordings

/// The window's native handle, for the platform calls below.
#[cfg(any(windows, target_os = "macos"))]
fn native_handle(window: &Window) -> Result<winit::raw_window_handle::RawWindowHandle> {
    use winit::raw_window_handle::HasWindowHandle as _;
    match window.window_handle() {
        Ok(handle) => Ok(handle.as_raw()),
        Err(e) => bail!("couldn't get the native handle of a floating window: {e}"),
    }
}

/// Hide `window` from screen capture so it never appears in a recording.
/// From Windows 10 version 2004 (build 19041) `WDA_EXCLUDEFROMCAPTURE` makes
/// DWM drop the window from BitBlt and DXGI screen reads, which is what
/// ffmpeg's gdigrab does (OBS and KeePassXC rely on the same flag). The build
/// has to be checked first, because on older builds the call still succeeds
/// but behaves like `WDA_MONITOR`: the panel would record as a solid black
/// box, which is worse than recording it. Any failure comes back as an error,
/// and the tray loop records without the panel (the tray menu can still stop
/// it).
#[cfg(windows)]
pub(crate) fn exclude_from_capture(window: &Rc<Window>) -> Result<()> {
    use {
        windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE}},
        winit::raw_window_handle::RawWindowHandle,
    };

    /// Windows 10 version 2004, where the flag starts meaning "leave out".
    const FIRST_EXCLUDING_BUILD: u32 = 19041;

    // Screenshots of the chrome itself (the design's polish pass): a debug
    // build started with this switch leaves the window in captures. A
    // release build never reads it.
    if cfg!(debug_assertions) && std::env::var_os("SNAPFLARE_SHOW_IN_CAPTURE").is_some() { return Ok(()); }
    let found = windows_build_number();
    if found < FIRST_EXCLUDING_BUILD {
        bail!(
            "this is Windows build {found}, and hiding windows from capture needs build \
             {FIRST_EXCLUDING_BUILD} or later (older ones record a black box instead), so the \
             recording runs without the floating panel"
        );
    }
    let RawWindowHandle::Win32(win32) = native_handle(window)? else {
        bail!("the recording panel's handle is not a Win32 window");
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
    // SAFETY: `hwnd` is the live window winit just created on this thread.
    let excluded = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
    excluded.map_err(|e| anyhow!("Windows refused to hide the recording panel from capture: {e}"))
}

/// The Windows build number, read from `CurrentBuildNumber` in the registry
/// because `GetVersionEx` reports an old version to apps without a
/// compatibility manifest. 0 when it cannot be read, which callers treat as
/// too old for anything.
#[cfg(windows)]
pub(crate) fn windows_build_number() -> u32 {
    use windows::{
        core::{w, PCWSTR},
        Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
    };

    const VERSION_KEY: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    const BUILD_VALUE: PCWSTR = w!("CurrentBuildNumber");

    let mut text = [0u16; 32];
    let mut bytes = std::mem::size_of_val(&text) as u32;
    // SAFETY: `text` and `bytes` outlive the call, and `bytes` tells the API
    // how much room `text` has.
    let read = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, VERSION_KEY, BUILD_VALUE, RRF_RT_REG_SZ, None,
                     Some(text.as_mut_ptr().cast()), Some(&mut bytes))
    };
    read.ok().map_or(0, |()| build_from_reg_sz(&text, bytes))
}

/// Parse a `REG_SZ` the registry wrote into `text`. `bytes` is the size it
/// reported, which counts the terminating NUL.
#[cfg_attr(not(windows), allow(dead_code))]
fn build_from_reg_sz(text: &[u16], bytes: u32) -> u32 {
    let units = (bytes as usize / 2).saturating_sub(1).min(text.len());
    String::from_utf16_lossy(&text[..units]).trim().parse().unwrap_or(0)
}

/// macOS: setting `NSWindow.sharingType` to `NSWindowSharingNone` keeps the
/// window on the display but hidden from capture APIs, including the
/// `screencapture -v` process the recorder runs.
#[cfg(target_os = "macos")]
fn exclude_from_capture(panel: &Rc<Window>) -> Result<()> {
    use {
        objc2::{msg_send, runtime::AnyObject},
        winit::raw_window_handle::RawWindowHandle,
    };

    /// `NSWindowSharingNone`, an NSUInteger.
    const SHARING_NONE: usize = 0;

    let RawWindowHandle::AppKit(appkit) = native_handle(panel)? else {
        bail!("the recording panel's handle is not an AppKit view");
    };
    // SAFETY: `ns_view` is the live NSView winit created for this window,
    // and `window` is a plain NSView getter.
    let owner: Option<&AnyObject> = unsafe {
        let view: &AnyObject = &*appkit.ns_view.as_ptr().cast::<AnyObject>();
        let ns_window: *mut AnyObject = msg_send![view, window];
        ns_window.as_ref()
    };
    let Some(ns_window) = owner else {
        bail!("the recording panel's view has no NSWindow");
    };
    // SAFETY: `ns_window` is that view's live NSWindow, and
    // `setSharingType:` exists on every macOS release Snapflare runs on.
    let _: () = unsafe { msg_send![ns_window, setSharingType: SHARING_NONE] };
    Ok(())
}

/// Linux and the BSDs: X11 has no way to hide one window from x11grab, which
/// is why the tray loop decides where (and whether) to show the panel. This
/// keeps `new_at` the same on every platform.
#[cfg(all(not(windows), not(target_os = "macos")))]
fn exclude_from_capture(_: &Rc<Window>) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod checks {
    use super::{
        build_from_reg_sz, clock_text, clock_x, frame_key, label_style, label_x, next_change, paint, pause_line, Canvas,
        Clock, Duration, Line, Rect, BUTTON, BUTTON_FILL, BUTTON_HOVER, DOT_CENTRE, DOT_LIT, DOT_RADIUS, LABEL_TOP,
        PANEL_EDGE, PANEL_FILL, PANEL_H, PANEL_W, PAUSED_INK, SIZE, SOUND_TOP,
    };

    const SOUND: Line<'static> = Line { sound: "Mic and PC sound", paused: None, starting: false, sweep: None };
    const STARTING: Line<'static> = Line { sound: "Mic and PC sound", paused: None, starting: true, sweep: Some(0.45) };

    fn painted_with(elapsed: Duration, over_button: bool, line: Line) -> Vec<u32> {
        let mut px = vec![0u32; (PANEL_W * PANEL_H) as usize];
        let mut canvas = Canvas { px: &mut px, w: PANEL_W, h: PANEL_H };
        paint(&mut canvas, elapsed, over_button, line);
        px
    }

    fn painted(elapsed: Duration, over_button: bool) -> Vec<u32> { painted_with(elapsed, over_button, SOUND) }

    /// The panel at 125 to 200 %, recording, hovered, starting and paused: the
    /// device size of its layout, everything made at its scale and nothing
    /// blended through logical blocks; its ring a hairline on the right edge.
    #[test]
    fn the_panel_draws_at_every_scale() {
        let paused = Line { sound: "Mic", paused: Some("The screen was locked"), starting: false, sweep: None };
        for s in [1.25f32, 1.5, 1.75, 2.0] {
            let (w, h) = super::size_at(s);
            for (over, line) in [(false, SOUND), (true, SOUND), (false, STARTING), (false, paused)] {
                let mut px = vec![0u32; (w * h) as usize];
                let mut canvas = Canvas { px: &mut px, w: w as i32, h: h as i32 };
                let mut out = snapflare_core::pixels::Scaled::at(&mut canvas, s, (0, 0), (PANEL_W, PANEL_H));
                paint(&mut out, Duration::from_secs(75), over, line);
                assert_eq!(out.counts(), (0, 0), "at {s}");
                drop(out);
                let mid = (h / 2) as usize * w as usize;
                assert_eq!(px[mid + w as usize - 1], PANEL_EDGE, "at {s}: the right edge's ring");
            }
        }
    }

    /// The clock counts the time recorded: it stands still while paused and
    /// goes on from where it stood.
    #[test]
    fn the_clock_stops_while_paused() {
        let t0 = std::time::Instant::now();
        let s = Duration::from_secs;
        let mut c = Clock::new(t0);
        assert_eq!(c.elapsed(t0 + s(10)), s(10));
        c.pause(t0 + s(10));
        assert!(c.paused());
        assert_eq!(c.elapsed(t0 + s(70)), s(10), "still while paused");
        c.pause(t0 + s(80));
        c.resume(t0 + s(90));
        assert!(!c.paused());
        assert_eq!(c.elapsed(t0 + s(95)), s(15), "on from where it stood");
        c.resume(t0 + s(100));
        assert_eq!(c.elapsed(t0 + s(100)), s(20), "a resume with no pause changes nothing");
        assert_eq!(pause_line("Paused: the screen was locked"), "The screen was locked");
        assert_eq!(pause_line("Paused for a moment: the computer stopped responding"), "The computer stopped responding");
    }

    /// Paused, the panel says so with why, and a grey pause mark (two 2 by
    /// 8 bars, 2 px apart, centred on the dot's centre) takes the dot's
    /// place.
    #[test]
    fn a_paused_panel_says_why_with_a_pause_mark() {
        let paused = painted_with(Duration::from_secs(12), false,
                                  Line { sound: "Mic", paused: Some("The screen was locked"), starting: false, sweep: None });
        let (cx, cy) = DOT_CENTRE;
        for y in cy - 4..cy + 4 {
            for x in [cx - 3, cx - 2, cx + 1, cx + 2] { assert_eq!(at(&paused, x, y), PAUSED_INK, "({x}, {y})"); }
            for x in [cx - 4, cx - 1, cx, cx + 3] { assert_eq!(at(&paused, x, y), PANEL_FILL, "({x}, {y})"); }
        }
        assert_eq!(at(&paused, cx - 2, cy - 5), PANEL_FILL);
        assert_eq!(at(&paused, cx - 2, cy + 4), PANEL_FILL);
        assert_eq!(PAUSED_INK, crate::look::spectral::HEADING);
        let running = painted(Duration::from_secs(12), false);
        assert_ne!(paused, running);
    }

    /// The clock starts at the same x whether the label says Recording or
    /// Paused, so it never jumps when the recording pauses.
    #[test]
    fn the_clock_stays_put_between_recording_and_paused() {
        let first_ink = |line: Line| {
            let px = painted_with(Duration::from_secs(83), false, line);
            (clock_x() as i32 - 2..BUTTON.x).find(|&x| (LABEL_TOP..SOUND_TOP).any(|y| at(&px, x, y) != PANEL_FILL))
        };
        let paused = Line { sound: "Mic", paused: Some("The screen was locked"), starting: false, sweep: None };
        let (running, still) = (first_ink(SOUND), first_ink(paused));
        assert!(running.is_some());
        assert_eq!(running, still);
    }

    /// Starting: the words say so, the dot is grey (nothing recorded yet),
    /// there is no clock, and the button is Cancel.
    #[test]
    fn a_starting_panel_says_so_and_offers_cancel() {
        use snapflare_core::text::ui;
        let px = painted_with(Duration::from_secs(83), false, STARTING);
        let (cx, cy) = DOT_CENTRE;
        assert_eq!(at(&px, cx, cy), PAUSED_INK);
        assert!(ui::width(crate::tray_menu::STARTING, label_style()) <= (BUTTON.x - 12) as f32 - label_x(),
                "the words fit whole");
        assert_ne!(px, painted(Duration::from_secs(83), false));
        // the next frame waits for nothing: no clock
        assert_eq!(px, painted_with(Duration::from_secs(84), false, STARTING));
    }

    fn at(px: &[u32], x: i32, y: i32) -> u32 {
        px[(y * PANEL_W + x) as usize]
    }

    /// `target/renders/recording-panel.png` for the polish pass: the panel
    /// at rest, with Stop hovered, paused and starting, each at 1x and 4x.
    #[test]
    #[ignore]
    fn recording_panel_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (PANEL_W as u32, PANEL_H as u32);
        let mut img = image::RgbImage::from_pixel(5 * w + 30, 4 * 4 * h + 50, image::Rgb([128, 128, 128]));
        let paused = Line { sound: "Mic and PC sound", paused: Some("The screen was locked"), starting: false, sweep: None };
        for (row, (hover, line)) in [(false, SOUND), (true, SOUND), (false, paused), (false, STARTING)].into_iter().enumerate() {
            let px = painted_with(Duration::from_secs(83), hover, line);
            let y0 = 10 + row as u32 * (4 * h + 10);
            for y in 0..h {
                for x in 0..w {
                    let p = px[(y * w + x) as usize];
                    let rgb = image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                    img.put_pixel(10 + x, y0 + y, rgb);
                    for (sx, sy) in (0..4).flat_map(|a| (0..4).map(move |b| (a, b))) {
                        img.put_pixel(20 + w + 4 * x + sx, y0 + 4 * y + sy, rgb);
                    }
                }
            }
        }
        img.save(dir.join("recording-panel.png")).unwrap();
    }

    #[test]
    fn button_sits_where_the_layout_puts_it() {
        assert_eq!(BUTTON, Rect { x: 194, y: 16, w: 60, h: 24 });
        assert_eq!(SIZE, (268, 56));
    }

    #[test]
    fn button_hit_test_is_inclusive_left_and_top_only() {
        assert!(BUTTON.contains((194, 16)));
        assert!(BUTTON.contains((253, 39)));
        assert!(!BUTTON.contains((254, 20)));
        assert!(!BUTTON.contains((198, 40)));
        assert!(!BUTTON.contains((193, 20)));
        assert!(!BUTTON.contains((198, 15)));
    }

    /// The sound line fits beside the button in its commonest words, and a
    /// longer one is cut with an ellipsis, never under the button.
    #[test]
    fn the_sound_line_fits_left_of_stop() {
        use snapflare_core::text::ui::{self, Style, Weight};
        let room = (BUTTON.x - 12) as f32 - (DOT_CENTRE.0 + DOT_RADIUS as i32 + 7) as f32;
        let style = Style::new(11.0, Weight::Regular);
        for words in ["Mic and PC sound", "PC sound (mic unavailable)", "Mic (PC sound unavailable)", "No sound"] {
            assert!(ui::width(words, style) <= room, "{words}: {} of {room}", ui::width(words, style));
        }
        // the sound line's ink starts under the label
        let px = painted(Duration::ZERO, false);
        let lit = (SOUND_TOP..SOUND_TOP + 14).flat_map(|y| (29..BUTTON.x).map(move |x| (x, y)))
            .filter(|&(x, y)| at(&px, x, y) != PANEL_FILL).count();
        assert!(lit > 40, "{lit}");
    }

    /// The panel's frames, sampled every 10 ms for 3 s: a frame is asked
    /// for only when the clock's second changes (the dot is still), and each
    /// change falls exactly where `next_change` said the loop would wake.
    #[test]
    fn the_panel_draws_only_when_its_clock_changes() {
        let ms = Duration::from_millis;
        let mut drawn = frame_key(Duration::ZERO);
        let mut wake = next_change(Duration::ZERO);
        let mut frames = Vec::new();
        for t in (10..3000).step_by(10).map(ms) {
            if frame_key(t) != drawn {
                assert_eq!(t, wake, "a change the loop would not have woken for");
                frames.push(t.as_millis());
                drawn = frame_key(t);
                wake = t + next_change(t);
            }
        }
        assert_eq!(frames, [1000, 2000]);
    }

    #[test]
    fn clock_shows_minutes_and_seconds() {
        assert_eq!(clock_text(Duration::ZERO), "00:00");
        assert_eq!(clock_text(Duration::from_millis(12_900)), "00:12");
        assert_eq!(clock_text(Duration::from_secs(61)), "01:01");
        assert_eq!(clock_text(Duration::from_secs(100 * 60 + 5)), "100:05");
    }

    /// The tray menu's frame: the quiet ring on the sides and the bottom,
    /// and along the top a white edge brightest at the middle, fading
    /// toward the corners.
    #[test]
    fn panel_has_the_menus_frame() {
        let px = painted(Duration::from_millis(700), false);
        for (x, y) in [(0, 0), (PANEL_W - 1, 0), (0, 55), (PANEL_W - 1, 55), (100, 55), (0, 30), (PANEL_W - 1, 30)] {
            assert_eq!(at(&px, x, y), PANEL_EDGE, "({x}, {y})");
        }
        let lum = |c: u32| ((c >> 16) & 0xFF) + ((c >> 8) & 0xFF) + (c & 0xFF);
        let (mid, quarter, near) = (at(&px, PANEL_W / 2, 0), at(&px, PANEL_W / 4, 0), at(&px, 10, 0));
        assert!(lum(mid) > lum(quarter) && lum(quarter) > lum(near) && lum(near) >= lum(PANEL_FILL), "{mid:06x} {quarter:06x} {near:06x}");
        assert_ne!(mid, PANEL_EDGE);
        assert_eq!(at(&px, 1, 1), PANEL_FILL);
        assert_eq!(at(&px, 120, 50), PANEL_FILL);
    }

    #[test]
    fn button_changes_colour_under_the_pointer() {
        let corner_inside = (BUTTON.x + 2, BUTTON.y + 2);
        let idle = painted(Duration::ZERO, false);
        let hovered = painted(Duration::ZERO, true);
        assert_eq!(at(&idle, corner_inside.0, corner_inside.1), BUTTON_FILL);
        assert_eq!(at(&hovered, corner_inside.0, corner_inside.1), BUTTON_HOVER);
        // Rounded: its corner pixel is not the red face.
        assert_ne!(at(&idle, BUTTON.x, BUTTON.y), BUTTON_FILL);
    }

    /// The dot is the recording red and still at every moment, with no glow
    /// around it: the panel just past it is the panel.
    #[test]
    fn the_dot_is_lit_and_still_with_no_glow() {
        let (cx, cy) = DOT_CENTRE;
        for ms in [0u64, 100, 700, 61_250] {
            let px = painted(Duration::from_millis(ms), false);
            assert_eq!(at(&px, cx, cy), DOT_LIT, "{ms} ms");
            assert_eq!(at(&px, cx + 8, cy), PANEL_FILL, "glow at {ms} ms");
        }
    }

    /// The dot is round, not stepped: the same on all four sides, solid
    /// red inside, with partly covered pixels softening its curve.
    #[test]
    fn the_dot_is_a_smooth_symmetric_disc() {
        let px = painted(Duration::ZERO, false);
        let (cx, cy) = DOT_CENTRE;
        let r = DOT_RADIUS as i32;
        // Solid across its middle, edge to edge, and nothing past it.
        for d in 0..r {
            for (x, y) in [(cx + d, cy), (cx - 1 - d, cy), (cx, cy + d), (cx, cy - 1 - d)] {
                assert_eq!(at(&px, x, y), DOT_LIT, "({x}, {y})");
            }
        }
        for (x, y) in [(cx + r, cy), (cx - 1 - r, cy), (cx, cy + r), (cx, cy - 1 - r)] {
            assert_eq!(at(&px, x, y), PANEL_FILL, "past the edge at ({x}, {y})");
        }
        // Mirror images either way.
        for dy in -r - 1..=r {
            for dx in -r - 1..=r {
                let p = at(&px, cx + dx, cy + dy);
                assert_eq!(p, at(&px, cx - 1 - dx, cy + dy), "left-right at ({dx}, {dy})");
                assert_eq!(p, at(&px, cx + dx, cy - 1 - dy), "up-down at ({dx}, {dy})");
            }
        }
        // Anti-aliased: some edge pixels sit between the panel and the red.
        let soft = (-r..r).flat_map(|dy| (-r..r).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| at(&px, cx + dx, cy + dy))
            .filter(|&p| p != DOT_LIT && p != PANEL_FILL).count();
        assert!(soft >= 8, "{soft} soft pixels");
    }

    #[test]
    fn painting_a_smaller_window_clips_instead_of_panicking() {
        let mut px = vec![0u32; 30 * 10];
        let mut canvas = Canvas { px: &mut px, w: 30, h: 10 };
        paint(&mut canvas, Duration::ZERO, true, Line { sound: "Mic", paused: None, starting: false, sweep: None });
        assert_eq!(px[0], PANEL_EDGE);
    }

    #[test]
    fn registry_build_text_parses_without_its_nul() {
        let text: Vec<u16> = "19045\0".encode_utf16().collect();
        assert_eq!(build_from_reg_sz(&text, 12), 19045);
        let padded: Vec<u16> = " 22631 \0".encode_utf16().collect();
        assert_eq!(build_from_reg_sz(&padded, 16), 22631);
        assert_eq!(build_from_reg_sz(&text, 0), 0);
        let junk: Vec<u16> = "abc\0".encode_utf16().collect();
        assert_eq!(build_from_reg_sz(&junk, 8), 0);
    }
}
