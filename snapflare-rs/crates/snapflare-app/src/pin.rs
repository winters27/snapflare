/*!
Pinned images: a captured selection kept floating on screen in its own small
window, frameless and always on top.

Choosing Pin in the editor hands the cropped bitmap (and, when annotated, the
clean base picture plus its live annotations) here. Dragging with the left
button moves the window; hovering reveals a quiet top-right pill with Edit,
Copy and Close; double-clicking or pressing E / Enter unpins the image back
into the editor at its current spot; Esc, right click, middle click or Close
dismisses it.

The tray app owns the only event loop, so a pin cannot run one of its own.
`TrayApp` keeps a `Vec<PinView>` and routes each `WindowEvent` to the pin
whose `WindowId` it carries, the same way it drives the editor overlay. The
window plumbing (attributes, drawing surface, repaint cycle) is shared with
the recording panel and lives in `recording_indicator`.
*/

use {
    crate::icons::{render_icon, IconKind},
    crate::look::{paint as lp, spectral as sp, text},
    crate::recording_indicator::{drawing_surface, floating_attrs, open_window, repaint, SoftContext, SoftSurface},
    anyhow::Result,
    image::{ImageBuffer, Rgba},
    snapflare_core::{
        annotation::Annotation,
        dpi::{sanitize_scale, sample_index, to_device},
        pixels::{mix, Pixels},
        tool::Tool,
    },
    std::rc::Rc,
    std::time::{Duration, Instant},
    winit::{
        event::{ElementState, KeyEvent, MouseButton, WindowEvent},
        event_loop::ActiveEventLoop,
        keyboard::{Key, ModifiersState, NamedKey},
        window::{CursorIcon, Window, WindowId},
    },
};

type Bitmap = ImageBuffer<Rgba<u8>, Vec<u8>>;
type Rect = (i32, i32, i32, i32);

/// What an empty pin shows: the near-black window background.
const EMPTY_FILL: u32 = 0x0010_1014;
/// Maximum time and pointer drift between two left presses to count as a double-click.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(350);
const DOUBLE_CLICK_PX: i32 = 8;

/// Un-inked base image + annotations translated to `(0, 0)` of the cropped pin,
/// kept only when the pinned capture had annotations so Edit brings them back live.
pub struct PinEditable {
    pub base: Bitmap,
    pub ink: Vec<Annotation>,
}

/// Everything the editor hands to a pin: the rendered picture to display, plus
/// optional editable source when marks were drawn.
pub struct PinPayload {
    pub rendered: Bitmap,
    pub source: Option<Box<PinEditable>>,
}

/// What the tray should do after a pin handles one window event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinAction {
    Stay,
    Close,
    Edit,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PinBtn {
    Edit,
    Copy,
    Close,
}

impl PinBtn {
    const ALL: [PinBtn; 3] = [PinBtn::Edit, PinBtn::Copy, PinBtn::Close];

    fn icon(self) -> IconKind {
        match self {
            PinBtn::Edit => IconKind::Tool(Tool::Pen),
            PinBtn::Copy => IconKind::Copy,
            PinBtn::Close => IconKind::Close,
        }
    }
}

pub struct PinView {
    bitmap: Bitmap,
    source: Option<Box<PinEditable>>,
    window: Rc<Window>,
    // Never read, but the surface is only valid while its context lives.
    _context: SoftContext,
    canvas: SoftSurface,
    hovered: bool,
    cursor: (i32, i32),
    hot: Option<PinBtn>,
    mods: ModifiersState,
    last_left_press: Option<(Instant, (i32, i32))>,
}

impl PinView {
    /// Open a pin showing `payload.rendered` with its top-left corner at
    /// `screen_pos`, both in device pixels.
    pub fn new(
        loop_target: &ActiveEventLoop, payload: PinPayload, screen_pos: (i32, i32),
    ) -> Result<Self> {
        let size = payload.rendered.dimensions();
        let floating = open_window(loop_target, floating_attrs("Snapflare: pinned", size, screen_pos), "pin")?;
        // As a tray or menu-bar agent Snapflare has no Dock icon on macOS,
        // so a pin that opened behind the front app could not be brought
        // forward. Asking for focus fixes that; elsewhere it just raises it.
        floating.focus_window();
        floating.set_cursor(CursorIcon::Move);
        // Windows makes a window at the main screen's scale and stretches it
        // when it lands on a screen of another (probe 2026-11-29): a pin is
        // its picture's own pixels, so its size is asked back at once, before
        // its first frame, and on every scale change after.
        let want = winit::dpi::PhysicalSize::new(size.0, size.1);
        if floating.inner_size() != want { let _ = floating.request_inner_size(want); }
        let (context, canvas) = drawing_surface(&floating, "pin")?;

        let mut pin = Self {
            bitmap: payload.rendered,
            source: payload.source,
            window: floating,
            _context: context,
            canvas,
            hovered: false,
            cursor: (0, 0),
            hot: None,
            mods: ModifiersState::empty(),
            last_left_press: None,
        };
        pin.repaint_now();
        Ok(pin)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn bitmap(&self) -> &Bitmap {
        &self.bitmap
    }

    /// The pin's current top-left corner in virtual-screen pixels.
    pub fn screen_pos(&self) -> (i32, i32) {
        self.window.inner_position()
            .or_else(|_| self.window.outer_position())
            .map_or((0, 0), |p| (p.x, p.y))
    }

    /// Consume the pin and return the clean base image plus any live annotations
    /// to reopen in the editor.
    pub fn into_editable(self) -> (Bitmap, Vec<Annotation>) {
        match self.source {
            Some(src) => (src.base, src.ink),
            None => (self.bitmap, Vec::new()),
        }
    }

    fn scale(&self) -> f32 {
        sanitize_scale(self.window.scale_factor() as f32)
    }

    fn hit_btn(&self, p: (i32, i32)) -> Option<PinBtn> {
        let size = self.window.inner_size();
        let (_, btns) = pill_layout(size.width as i32, size.height as i32, self.scale())?;
        btns.into_iter().find(|(_, r)| inside(*r, p)).map(|(b, _)| b)
    }

    /// Handle one event for this pin.
    pub fn handle_event(&mut self, event: WindowEvent) -> PinAction {
        use WindowEvent as Ev;
        let escape = |key: &KeyEvent| {
            key.state == ElementState::Pressed && key.logical_key == Key::Named(NamedKey::Escape)
        };
        // Moved to a screen of another scale: the picture's own size, never
        // a stretched one (and never a size remembered from a `Resized`,
        // which Windows delivers stale).
        if let Ev::ScaleFactorChanged { inner_size_writer, .. } = &event {
            let mut writer = inner_size_writer.clone();
            let _ = writer.request_inner_size(winit::dpi::PhysicalSize::new(self.bitmap.width(), self.bitmap.height()));
        }
        match &event {
            Ev::CloseRequested => return PinAction::Close,
            Ev::ModifiersChanged(m) => self.mods = m.state(),
            Ev::KeyboardInput { event: key, .. } if escape(key) => return PinAction::Close,
            Ev::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                match &key.logical_key {
                    Key::Named(NamedKey::Enter) => return PinAction::Edit,
                    Key::Character(s) if s.eq_ignore_ascii_case("e") && !self.mods.control_key() && !self.mods.alt_key() => {
                        return PinAction::Edit;
                    }
                    Key::Character(s) if s.eq_ignore_ascii_case("c") && self.mods.control_key() => {
                        return PinAction::Copy;
                    }
                    _ => {}
                }
            }
            Ev::CursorMoved { position, .. } => {
                let p = (position.x as i32, position.y as i32);
                self.cursor = p;
                let next_hot = self.hit_btn(p);
                let changed = !self.hovered || self.hot != next_hot;
                self.hovered = true;
                self.hot = next_hot;
                if changed {
                    self.window.set_cursor(if next_hot.is_some() { CursorIcon::Pointer } else { CursorIcon::Move });
                    self.repaint_now();
                }
            }
            Ev::CursorLeft { .. } => {
                if self.hovered || self.hot.is_some() {
                    self.hovered = false;
                    self.hot = None;
                    self.window.set_cursor(CursorIcon::Move);
                    self.repaint_now();
                }
            }
            Ev::MouseInput { state: ElementState::Pressed, button, .. } => match button {
                MouseButton::Right | MouseButton::Middle => return PinAction::Close,
                MouseButton::Left => {
                    if let Some(btn) = self.hit_btn(self.cursor) {
                        self.last_left_press = None;
                        return match btn {
                            PinBtn::Edit => PinAction::Edit,
                            PinBtn::Copy => PinAction::Copy,
                            PinBtn::Close => PinAction::Close,
                        };
                    }
                    let now = Instant::now();
                    if is_double_click(self.last_left_press, now, self.cursor) {
                        self.last_left_press = None;
                        return PinAction::Edit;
                    }
                    self.last_left_press = Some((now, self.cursor));
                    // Let the window manager run the move (on X11 this is
                    // _NET_WM_MOVERESIZE, which every current WM supports), so it
                    // feels like dragging any other window.
                    drop(self.window.drag_window());
                }
                _ => (),
            },
            Ev::Resized(_) | Ev::RedrawRequested => self.repaint_now(),
            _ => (),
        }
        PinAction::Stay
    }

    fn repaint_now(&mut self) {
        let bitmap = &self.bitmap;
        let show_pill = self.hovered;
        let hot = self.hot;
        let scale = self.scale();
        repaint(&self.window, &mut self.canvas, "pin", |frame, width, height| {
            paint(bitmap, frame, width, height);
            if show_pill {
                paint_hover_pill(frame, width, height, scale, hot);
            }
        });
    }
}

fn inside((x, y, w, h): Rect, (px, py): (i32, i32)) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

fn is_double_click(prev: Option<(Instant, (i32, i32))>, now: Instant, at: (i32, i32)) -> bool {
    let Some((t0, p0)) = prev else { return false };
    now.duration_since(t0) <= DOUBLE_CLICK_TIME
        && (at.0 - p0.0).abs() <= DOUBLE_CLICK_PX
        && (at.1 - p0.1).abs() <= DOUBLE_CLICK_PX
}

/// Top-right hover pill geometry in device pixels: `(pill_rect, [(btn, btn_rect); 3])`.
/// Returns `None` when the pin is too small to hold the pill cleanly.
fn pill_layout(width: i32, height: i32, scale: f32) -> Option<(Rect, [(PinBtn, Rect); 3])> {
    let d = |v: i32| to_device(v as f32, scale).max(1);
    let (btn_s, pad, gap, margin) = (d(26), d(4), d(2), d(8));
    let pw = 2 * pad + 3 * btn_s + 2 * gap;
    let ph = 2 * pad + btn_s;
    if width < pw + 2 * margin || height < ph + 2 * margin {
        return None;
    }
    let px = width - margin - pw;
    let py = margin;
    let pill = (px, py, pw, ph);
    let mut btns = [(PinBtn::Edit, (0, 0, 0, 0)); 3];
    for (i, b) in PinBtn::ALL.into_iter().enumerate() {
        let bx = px + pad + i as i32 * (btn_s + gap);
        btns[i] = (b, (bx, py + pad, btn_s, btn_s));
    }
    Some((pill, btns))
}

fn paint_hover_pill(frame: &mut [u32], width: usize, height: usize, scale: f32, hot: Option<PinBtn>) {
    let Some((pill, btns)) = pill_layout(width as i32, height as i32, scale) else { return };
    let radius = 8.0 * scale;
    let mut box_spec = lp::BoxSpec::new(
        pill.2 as f32,
        pill.3 as f32,
        radius,
        lp::Rgba::hexa(sp::snap::OVERLAY_TINT, 0.91),
        lp::Rgba::hexa(sp::snap::OVERLAY_TINT, 0.91),
    );
    box_spec.border = Some((lp::Rgba::hex(sp::BORDER), lp::Rgba::hex(sp::EDGE_LIT)));
    let mut sprite = box_spec.render();
    sprite.k = 1.0;
    lp::blit(&mut Pixels::new(frame, width, height), &sprite, pill.0, pill.1, 1.0);

    for (btn, r) in btns {
        let is_hot = hot == Some(btn);
        if is_hot {
            let mut hbox = lp::BoxSpec::new(
                r.2 as f32,
                r.3 as f32,
                5.0 * scale,
                lp::Rgba::white(0.14),
                lp::Rgba::white(0.14),
            );
            hbox.border = None;
            let mut hs = hbox.render();
            hs.k = 1.0;
            lp::blit(&mut Pixels::new(frame, width, height), &hs, r.0, r.1, 1.0);
        }
        let fg_rgb = if is_hot { text::PRIMARY } else { mix(text::SUBLINE, text::PRIMARY, 160) };
        let fg = [(fg_rgb >> 16) as u8, (fg_rgb >> 8) as u8, fg_rgb as u8, 255];
        render_icon(frame, width, height, r.0, r.1, r.0 + r.2, r.1 + r.3, btn.icon(), fg, None);
    }
}

/// Fill `frame` (`width` by `height`, softbuffer's 0RGB pixels) with
/// `bitmap` scaled to fit. Normally the window is exactly the bitmap's size
/// and this is a straight copy, but a window manager that clamps the window,
/// or a move to a display with another scale factor, would otherwise crop the
/// picture rather than show all of it. An empty bitmap paints the background.
fn paint(bitmap: &Bitmap, frame: &mut [u32], width: usize, height: usize) {
    let (src_w, src_h) = bitmap.dimensions();
    if src_w == 0 || src_h == 0 {
        frame.fill(EMPTY_FILL);
        return;
    }
    let pixels = bitmap.as_raw();
    let src_stride = src_w as usize * 4;
    // Every row samples the same columns, so work them out once.
    let columns: Vec<usize> = (0..width)
        .map(|x| sample_index(x as u32, width as u32, src_w) as usize * 4)
        .collect();
    for (y, out_row) in frame.chunks_exact_mut(width).take(height).enumerate() {
        let row_start = sample_index(y as u32, height as u32, src_h) as usize * src_stride;
        let src_row = &pixels[row_start..row_start + src_stride];
        for (out, &at) in out_row.iter_mut().zip(&columns) {
            let [r, g, b] = [src_row[at], src_row[at + 1], src_row[at + 2]].map(u32::from);
            *out = r << 16 | g << 8 | b;
        }
    }
}

#[cfg(test)]
mod checks {
    use super::{
        is_double_click, paint, paint_hover_pill, pill_layout, sample_index, Bitmap, Duration, ImageBuffer, Instant,
        PinBtn, Rgba, EMPTY_FILL,
    };

    fn bitmap(w: u32, h: u32, colour: impl Fn(u32, u32) -> [u8; 4]) -> Bitmap {
        ImageBuffer::from_fn(w, h, |x, y| Rgba(colour(x, y)))
    }

    #[test]
    fn same_size_is_a_straight_copy_without_alpha() {
        let src = bitmap(3, 2, |x, y| [x as u8 * 10, y as u8 * 20, 7, 128]);
        let mut frame = vec![0u32; 6];
        paint(&src, &mut frame, 3, 2);
        assert_eq!(
            frame,
            [0x00_00_07, 0x0A_00_07, 0x14_00_07, 0x00_14_07, 0x0A_14_07, 0x14_14_07]
        );
    }

    #[test]
    fn a_larger_window_repeats_source_pixels() {
        let src = bitmap(2, 1, |x, _| if x == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
        let mut frame = vec![0u32; 8];
        paint(&src, &mut frame, 4, 2);
        let red = 0xFF_00_00;
        let blue = 0x00_00_FF;
        assert_eq!(frame, [red, red, blue, blue, red, red, blue, blue]);
    }

    #[test]
    fn every_pixel_matches_sample_index() {
        let src = bitmap(5, 3, |x, y| [x as u8, y as u8, (x * y) as u8, 255]);
        let (w, h) = (7usize, 4usize);
        let mut frame = vec![0u32; w * h];
        paint(&src, &mut frame, w, h);
        for y in 0..h {
            for x in 0..w {
                let sx = sample_index(x as u32, w as u32, 5);
                let sy = sample_index(y as u32, h as u32, 3);
                let p = src.get_pixel(sx, sy).0;
                let want = u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
                assert_eq!(frame[y * w + x], want, "({x}, {y})");
            }
        }
    }

    #[test]
    fn an_empty_bitmap_paints_the_background() {
        let src = Bitmap::new(0, 0);
        let mut frame = vec![1u32; 4];
        paint(&src, &mut frame, 2, 2);
        assert!(frame.iter().all(|&p| p == EMPTY_FILL));
    }

    #[test]
    fn hover_pill_fits_top_right_and_skips_tiny_pins() {
        assert!(pill_layout(60, 40, 1.0).is_none(), "too tiny for pill");
        let (pill, btns) = pill_layout(300, 200, 1.5).expect("fits");
        assert!(pill.0 >= 0 && pill.1 >= 0 && pill.0 + pill.2 <= 300 && pill.1 + pill.3 <= 200);
        assert_eq!(btns.map(|(b, _)| b), [PinBtn::Edit, PinBtn::Copy, PinBtn::Close]);
        let mut frame = vec![0x20_20_24u32; 300 * 200];
        paint_hover_pill(&mut frame, 300, 200, 1.5, Some(PinBtn::Edit));
        assert!(frame.iter().any(|&p| p != 0x20_20_24), "pill painted");
    }

    #[test]
    fn double_click_requires_close_time_and_position() {
        let t0 = Instant::now();
        assert!(is_double_click(Some((t0, (50, 50))), t0 + Duration::from_millis(120), (54, 48)));
        assert!(!is_double_click(Some((t0, (50, 50))), t0 + Duration::from_millis(500), (50, 50)));
        assert!(!is_double_click(Some((t0, (50, 50))), t0 + Duration::from_millis(100), (80, 50)));
        assert!(!is_double_click(None, t0, (50, 50)));
    }
}
