//! The plumbing both Convert dialogs are built on.
//!
//! A [`Shell`] opens a frameless glass window with the look's title strip
//! (`look::strip`, the dialogs' 44 px one) and turns raw window events into
//! the handful of things a dialog reacts to ([`Input`]); a [`Page`] is the
//! body under the strip, painted fresh each frame on the window's Primary
//! glass with its small light (Spectral: Primary, no fringe), in Geist with
//! the look's controls.

use std::num::NonZeroU32;
use std::rc::Rc;

use anyhow::{anyhow, Result};
use snapflare_core::pixels::{PixelWriter, Pixels};
use snapflare_core::text::ui::{self, Curve, Style, Weight};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId};

use crate::look::base::{Expression, LightField};
use crate::look::paint::{self as lp, BoxSpec, Rgba};
use crate::look::strip::{self, Button, DIALOG_H};
use crate::editor::glass::Grip;
use crate::look::widgets::{self, Key as WKey, Sprites, State};
use crate::look::{text, Look};

/// `(x, y, width, height)` in a dialog body's pixels.
pub(crate) type Rect = (i32, i32, i32, i32);

/// Whether `p` falls in `r` (left and top edges in, right and bottom out).
pub(crate) fn inside(r: Rect, p: (i32, i32)) -> bool {
    let (x, y, w, h) = r;
    p.0 >= x && p.0 < x + w && p.1 >= y && p.1 < y + h
}

/// One window event, reduced to what a dialog acts on. The shell has
/// already dealt with anything aimed at the title strip.
pub(crate) enum Input {
    /// The OS close, or the strip's own close button.
    Close,
    /// A named key went down.
    Key(NamedKey),
    /// The pointer moved; [`Shell::cursor`] holds where.
    Moved,
    /// Left button down in the body, at [`Shell::cursor`].
    Press,
    /// Left button up.
    Release,
    Wheel(MouseScrollDelta),
    /// Draw again: asked for, or the window changed size.
    Paint,
    Nothing,
}

/// The glass a dialog is drawn on: Primary, with the small dialogs' light.
const EXPRESSION: Expression = Expression::PrimarySmall;

/// A fixed-size dialog window: frameless glass, the title strip across its
/// top and a software-drawn body under it.
pub(crate) struct Shell {
    window: Rc<Window>,
    /// Its scale and logical size (strip included).
    dpi: crate::chrome::Dpi,
    /// Let go while minimized, with `spare`, `cache` and `field`.
    surface: crate::resources::WindowSurface,
    /// The strip button under the pointer.
    hover: Option<Button>,
    /// The strip's title.
    heading: &'static str,
    /// Names this dialog in log lines.
    tag: &'static str,
    /// Last frame's pixels, reused so painting doesn't allocate.
    spare: Vec<u32>,
    /// The controls' surfaces.
    cache: Sprites,
    /// The window's light, for its size (shared with the page being drawn,
    /// which lays its groups on it smooth).
    field: Option<Rc<LightField>>,
    /// The pointer in body coordinates: (0, 0) is just under the strip.
    pub(crate) cursor: (i32, i32),
    /// The window was made transparent for the acrylic glass.
    glass: bool,
    /// Its first frame is shown (it starts cloaked).
    revealed: bool,
}

impl Shell {
    /// Open a dialog whose body is `body` pixels (the strip is added on
    /// top), centered on the main screen and given focus.
    pub(crate) fn open(
        loop_target: &ActiveEventLoop,
        title: &str,
        heading: &'static str,
        tag: &'static str,
        body: (u32, u32),
    ) -> Result<Shell> {
        let logical = (body.0, body.1 + DIALOG_H as u32);
        let main = loop_target.primary_monitor().or_else(|| loop_target.available_monitors().next());
        let work = main.as_ref().and_then(|m| crate::chrome::work_area_at((m.position().x + m.size().width as i32 / 2, m.position().y + m.size().height as i32 / 2)));
        let mut dpi = crate::chrome::Dpi::plan(main.as_ref().map_or(1.0, |m| m.scale_factor()), logical, work);
        let size = dpi.device();
        let (x, y) = centred_on_main_screen(loop_target, size);
        let (attrs, glass) = crate::look::glass::attrs(crate::chrome::frameless(WindowAttributes::default())
            .with_title(title)
            .with_window_icon(crate::brand_icon::shared())
            .with_inner_size(size)
            .with_position(PhysicalPosition::new(x, y))
            .with_resizable(false));
        let window = Rc::new(
            loop_target.create_window(attrs).map_err(|e| anyhow!("{tag}: couldn't open the window: {e}"))?,
        );
        dpi.after_create(&window);
        crate::chrome::finish(&window);
        let glass = crate::look::glass::apply_window(&window, glass);
        // Hidden until its first frame is on the glass (`show` uncloaks it).
        crate::reveal::cloak(&window);
        window.set_visible(true);
        // The app lives in the tray (a menu-bar agent with no Dock icon on
        // macOS), so a dialog that opened behind the front app could never
        // be found. Ask for focus outright; elsewhere it is just a raise.
        window.focus_window();
        window.set_cursor(CursorIcon::Default);
        let surface = crate::resources::WindowSurface::new(&window)
            .map_err(|e| anyhow!("{tag}: no drawing surface: {e}"))?;
        Ok(Shell {
            dpi,
            window,
            surface,
            hover: None,
            heading,
            tag,
            spare: Vec::new(),
            cache: Sprites::default(),
            field: None,
            cursor: Default::default(),
            glass,
            revealed: false,
        })
    }

    pub(crate) fn id(&self) -> WindowId { self.window.id() }

    /// Minimized: it then counts as hidden.
    pub(crate) fn minimized(&self) -> bool { self.window.is_minimized() == Some(true) }

    /// What the window keeps between frames: its surface, the last frame,
    /// the controls' surfaces and its light.
    pub(crate) fn bytes(&self) -> usize {
        self.surface.bytes() + self.spare.capacity() * 4 + self.cache.bytes() + self.field.as_deref().map_or(0, LightField::bytes)
    }

    /// Minimized, everything it keeps between frames goes; the next frame
    /// makes it again. The bytes released.
    pub(crate) fn free_buffers(&mut self) -> usize {
        let freed = self.bytes();
        self.surface.free();
        self.spare = Vec::new();
        self.cache = Sprites::default();
        self.field = None;
        freed
    }

    pub(crate) fn repaint(&self) { self.window.request_redraw(); }

    /// The strip's button under the window position `at` (logical), if any.
    fn strip_button(&self, at: (i32, i32)) -> Option<Button> {
        strip::hit(self.dpi.logical().0 as i32, DIALOG_H, at)
    }

    /// Sort one event: the strip takes its hovers and presses (a press on
    /// it moves the window, Minimize minimizes it), the rest is handed on.
    pub(crate) fn input(&mut self, event: WindowEvent) -> Input {
        // Moved to a screen of another scale: the light is made again for it.
        if self.dpi.on_event(&self.window, &event) { self.field = None; }
        match event {
            WindowEvent::CloseRequested => Input::Close,
            WindowEvent::KeyboardInput {
                event: KeyEvent { logical_key: Key::Named(key), state: ElementState::Pressed, .. },
                ..
            } => Input::Key(key),
            WindowEvent::CursorLeft { .. } => {
                if self.hover.take().is_some() { self.repaint(); }
                Input::Nothing
            }
            WindowEvent::CursorMoved { position, .. } => {
                let at = self.dpi.to_logical(position);
                let now = self.strip_button(at);
                if now != self.hover { self.hover = now; self.repaint(); }
                self.cursor = (at.0, at.1 - DIALOG_H);
                Input::Moved
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Released => Input::Release,
                ElementState::Pressed if self.cursor.1 >= 0 => Input::Press,
                ElementState::Pressed => match self.strip_button((self.cursor.0, self.cursor.1 + DIALOG_H)) {
                    Some(Button::Close) => Input::Close,
                    Some(Button::Minimize) => { self.window.set_minimized(true); Input::Nothing }
                    None => { let _ = self.window.drag_window(); Input::Nothing }
                },
            },
            WindowEvent::MouseWheel { delta, .. } => Input::Wheel(match delta {
                MouseScrollDelta::PixelDelta(p) => MouseScrollDelta::PixelDelta(PhysicalPosition::new(self.dpi.wheel(p.x), self.dpi.wheel(p.y))),
                lines => lines,
            }),
            ref ev @ WindowEvent::Resized(_) if crate::resources::minimizes(ev) => {
                self.free_buffers();
                Input::Nothing
            }
            WindowEvent::Resized(_) | WindowEvent::RedrawRequested => Input::Paint,
            _ => Input::Nothing,
        }
    }

    /// Store what is under the pointer now in `slot`, show the hand cursor
    /// when it is something clickable, and repaint if it changed.
    pub(crate) fn track_hover<T: PartialEq>(&self, slot: &mut T, now: T, clickable: bool) {
        self.window.set_cursor(if clickable { CursorIcon::Pointer } else { CursorIcon::Default });
        if *slot != now {
            *slot = now;
            self.repaint();
        }
    }

    /// A fresh frame to paint the body on, its glass and light already
    /// laid. `None` while the window has no area.
    pub(crate) fn page(&mut self) -> Option<Page> {
        let size = self.window.inner_size();
        let frame = (NonZeroU32::new(size.width)?, NonZeroU32::new(size.height)?);
        let (w, h, s) = (size.width, size.height, self.dpi.s);
        if !self.field.as_ref().is_some_and(|f| f.fits(w, h, s, EXPRESSION)) {
            self.field = Some(Rc::new(LightField::new(w, h, s, EXPRESSION)));
        }
        let field = self.field.clone()?;
        let px = std::mem::take(&mut self.spare);
        let mut cache = std::mem::take(&mut self.cache);
        cache.set_scale(s);
        let logical = self.dpi.logical();
        Some(Page::on_glass(px, (frame.0.get() as i32, frame.1.get() as i32), (logical.0 as i32, logical.1 as i32), s,
                            crate::look::current(), cache, field))
    }

    /// Put `page` on screen, the strip drawn over its top.
    pub(crate) fn show(&mut self, mut page: Page) {
        page.strip(self.heading, self.hover);
        let tag = self.tag;
        let (fw, fh) = (page.dev.w as u32, page.dev.h as u32);
        let (opaque, dense) = page.faces_in_frame();
        let opacity = page.look.glass().opacity;
        let s = page.s;
        self.cache = std::mem::take(&mut page.cache);
        let (Some(nw), Some(nh)) = (NonZeroU32::new(fw), NonZeroU32::new(fh)) else { self.spare = page.dev.px; return };
        match self.surface.get() {
            Err(e) => snapflare_core::log!("{tag}: couldn't make the surface again: {e}"),
            Ok(surface) => match surface.resize(nw, nh) {
                Err(e) => snapflare_core::log!("{tag}: couldn't size the surface: {e}"),
                Ok(()) => match surface.buffer_mut() {
                    Err(e) => snapflare_core::log!("{tag}: no frame to draw into: {e}"),
                    Ok(mut frame) => {
                        let n = frame.len().min(page.dev.px.len());
                        frame[..n].copy_from_slice(&page.dev.px[..n]);
                        let faces = crate::look::glass::Faces { opaque: &opaque, dense: &dense };
                        crate::look::glass::present_at(&mut frame, fw as usize, opacity, self.glass, faces, s);
                        if let Err(e) = frame.present() {
                            snapflare_core::log!("{tag}: couldn't show the frame: {e}");
                        }
                        if !self.revealed {
                            crate::reveal::uncloak(&self.window);
                            self.revealed = true;
                        }
                    }
                },
            },
        }
        self.spare = page.dev.px;
    }
}

/// Where a window of `size` goes to sit in the middle of the main screen
/// (or the first screen, or an assumed 1920x1080 if none is reported).
fn centred_on_main_screen(loop_target: &ActiveEventLoop, size: PhysicalSize<u32>) -> (i32, i32) {
    let screen = loop_target
        .primary_monitor()
        .or_else(|| loop_target.available_monitors().next())
        .map(|m| {
            let (at, extent) = (m.position(), m.size());
            ((at.x, at.y), (extent.width as i32, extent.height as i32))
        });
    let (origin, extent) = screen.unwrap_or(((0, 0), (1920, 1080)));
    centred(origin, extent, (size.width as i32, size.height as i32))
}

/// Top-left corner that centers `size` on a screen at `origin` of `extent`,
/// never above or left of the screen when the window is the bigger one.
fn centred(origin: (i32, i32), extent: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    let x = origin.0 + (extent.0 - size.0) / 2;
    let y = origin.1 + (extent.1 - size.1) / 2;
    (x.max(origin.0), y.max(origin.1))
}

/// The words on a dialog's buttons and its status line (its groups and
/// rows take Settings' styles).
pub(crate) fn button_style() -> Style { Style::new(13.0, Weight::SemiBold) }
pub(crate) fn ghost_style() -> Style { Style::new(12.5, Weight::Medium) }
pub(crate) fn status_style() -> Style { Style::new(12.5, Weight::Regular) }

/// A dialog being painted: the whole window's `0x00RRGGBB` device pixels
/// (`dev`), the body `w` by `h` logical pixels under the strip, at scale `s`.
/// As a [`PixelWriter`] it is the body alone, logical, (0, 0) just under the
/// strip; text, sprites and the glass draw on `dev` at full resolution.
pub(crate) struct Page {
    dev: Frame,
    s: f32,
    w: i32,
    h: i32,
    /// The whole window, strip included, logical.
    frame: (i32, i32),
    look: Look,
    cache: Sprites,
    /// The controls with a face, in body pixels: they present opaque
    /// (Tertiary: they never take the desktop's colour through the glass).
    opaque: Vec<crate::look::glass::Opaque>,
    /// The groups, in body pixels and clipped to the body: they present as
    /// denser glass, as Settings' do.
    dense: Vec<crate::look::glass::Opaque>,
    /// The window's light, which a group lies on smooth.
    field: Rc<LightField>,
}

impl Page {
    /// The device frame `device` big on the window's glass, its layout
    /// `frame` logical pixels at `s`: `px` (any old frame) refilled with the
    /// glass's tint and `field`'s light.
    fn on_glass(mut px: Vec<u32>, device: (i32, i32), frame: (i32, i32), s: f32, look: Look, cache: Sprites, field: Rc<LightField>) -> Page {
        let (fw, fh) = (device.0.max(0) as usize, device.1.max(0) as usize);
        px.clear();
        px.resize(fw * fh, 0);
        field.draw(&mut Pixels::new(&mut px, fw, fh), look.glass().tint);
        Page { dev: Frame::new(px, device.0.max(0), device.1.max(0)), s, w: frame.0, h: (frame.1 - DIALOG_H).max(0), frame, look, cache,
               opaque: Vec::new(), dense: Vec::new(), field }
    }

    /// A page with no window behind it, a `w` by `h` body in `look`, so a
    /// test can paint a dialog and look at it.
    #[cfg(test)]
    pub(crate) fn offscreen(w: u32, h: u32, look: Look) -> Page { Page::offscreen_at(w, h, look, 1.0) }

    /// [`Page::offscreen`] at `s`, its frame the device size of the layout.
    #[cfg(test)]
    pub(crate) fn offscreen_at(w: u32, h: u32, look: Look, s: f32) -> Page {
        let frame = (w as i32, h as i32 + DIALOG_H);
        let device = (snapflare_core::dpi::to_device(frame.0 as f32, s), snapflare_core::dpi::to_device(frame.1 as f32, s));
        let field = Rc::new(LightField::new(device.0 as u32, device.1 as u32, s, EXPRESSION));
        let mut cache = Sprites::default();
        cache.set_scale(s);
        Page::on_glass(Vec::new(), device, frame, s, look, cache, field)
    }

    /// The body's device origin: the strip's height down.
    fn body_origin(&self) -> (i32, i32) { (0, snapflare_core::dpi::to_device(DIALOG_H as f32, self.s)) }

    /// The body as a scaled writer over the device frame, for one draw.
    fn body(&mut self) -> snapflare_core::pixels::Scaled<'_> {
        let (origin, size, s) = (self.body_origin(), (self.w, self.h), self.s);
        snapflare_core::pixels::Scaled::at(&mut self.dev, s, origin, size)
    }

    /// The whole window as it would show, title strip on top, with the
    /// strip's `hover` lit: the frame as drawn (before the glass takes the
    /// desktop through it) and the same over the acrylic sheet of a dark
    /// desktop, its faces presented as [`Shell::show`] lays them.
    #[cfg(test)]
    pub(crate) fn window_frames(mut self, heading: &str, hover: Option<Button>) -> (Vec<u32>, Vec<u32>, (usize, usize)) {
        self.strip(heading, hover);
        let (opaque, dense) = self.faces_in_frame();
        let drawn = self.dev.px.clone();
        let mut shown = self.dev.px;
        let faces = crate::look::glass::Faces { opaque: &opaque, dense: &dense };
        crate::look::glass::preview_faces_at(&mut shown, self.dev.w.max(1) as usize, self.look.glass().opacity, 0x363636, faces, self.s);
        (drawn, shown, (self.dev.w as usize, self.dev.h as usize))
    }

    /// What its frame counted: sprites made for another scale, and pixels
    /// read back through logical blocks (both 0 in a frame drawn right).
    #[cfg(test)]
    pub(crate) fn counts(&self) -> (u64, u64) { (self.dev.mismatched.get(), self.dev.logical_reads.get()) }

    /// The look it is drawn in.
    pub(crate) fn look(&self) -> Look { self.look }

    /// The strip over the frame's top: the mark, `heading` and Minimize and
    /// Close (`hover` lit).
    fn strip(&mut self, heading: &str, hover: Option<Button>) {
        let (frame, s) = (self.frame, self.s);
        let mut out = snapflare_core::pixels::Scaled::at(&mut self.dev, s, (0, 0), frame);
        strip::draw(&mut out, &mut self.cache, frame.0, DIALOG_H, heading, self.look, hover);
        let (m, r) = out.counts();
        self.dev.mismatched.set(self.dev.mismatched.get() + m);
        self.dev.logical_reads.set(self.dev.logical_reads.get() + r);
    }

    /// The opaque faces and the dense ones (the groups) in frame pixels.
    fn faces_in_frame(&self) -> (Vec<crate::look::glass::Opaque>, Vec<crate::look::glass::Opaque>) {
        let frame = |v: &[crate::look::glass::Opaque]| v.iter().map(|&(x, y, w, h, r)| (x, y + DIALOG_H, w, h, r)).collect();
        (frame(&self.opaque), frame(&self.dense))
    }

    /// The look's surface for `key` with its box's top left at `(x, y)`.
    pub(crate) fn blit(&mut self, key: WKey, x: i32, y: i32) {
        let s = widgets::sprite(&mut self.cache, key, self.look);
        lp::blit(self, &s, x, y, 1.0);
    }

    /// `s` in `style`, its line's top at `top`; returns where it ends.
    pub(crate) fn text(&mut self, x: i32, top: i32, s: &str, style: Style, color: u32) -> i32 {
        (x as f32 + ui::draw_top(self, x as f32, top, s, style, color, Curve::Light)).ceil() as i32
    }

    /// `s` in `style` from `x`, its line centered down `r`.
    pub(crate) fn text_mid(&mut self, x: i32, r: Rect, s: &str, style: Style, color: u32) -> i32 {
        let top = r.1 + ((r.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
        self.text(x, top, s, style, color)
    }

    /// `s` centered in `r`.
    pub(crate) fn centered(&mut self, r: Rect, s: &str, style: Style, color: u32) {
        let w = ui::width(s, style);
        self.text_mid((r.0 as f32 + (r.2 as f32 - w) / 2.0).round() as i32, r, s, style, color);
    }

    /// A dialog button: the main action (`primary`) on the look's white
    /// face, the others quiet.
    pub(crate) fn button(&mut self, r: Rect, caption: &str, primary: bool, state: State) {
        if primary {
            self.blit(WKey::White { w: r.2, h: r.3, state }, r.0, r.1);
            let ink = self.look.scheme.on_white();
            let w = ui::width(caption, button_style());
            let top = r.1 + ((r.3 as f32 - ui::line_height(button_style())) / 2.0).round() as i32;
            ui::draw_top(self, (r.0 as f32 + (r.2 as f32 - w) / 2.0).round(), top, caption, button_style(), ink, Curve::Linear);
        } else {
            self.blit(WKey::Ghost { w: r.2, h: r.3, state }, r.0, r.1);
            let ink = if state == State::Disabled { text::DISABLED_CONTROL } else { text::GHOST };
            self.centered(r, caption, ghost_style(), ink);
        }
        self.opaque.push((r.0, r.1, r.2, r.3, crate::look::spectral::snap::radius::CONTROL));
    }

    /// A slider across `track` as the editor's (slider B, Brandon
    /// 2026-11-29): a slim white track filled in the primary ink up to the
    /// thumb at `share`, the white pill thumb with the main buttons' edge,
    /// lifted per `grip`, all at `fade` (a row that does not apply now is
    /// drawn at [`widgets::DIM`]). While it is dragged, `value` floats over
    /// the thumb on its graphite bubble, kept inside `room` (x from, x to).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slider(&mut self, track: Rect, share: f32, fade: f32, grip: Grip, value: &str, style: Style, room: (i32, i32)) {
        const H: i32 = 4;
        let (tx, ty, tw, th) = track;
        if tw <= 0 { return; }
        let y = ty + (th - H) / 2;
        let k = self.s;
        let line = Rgba::white(0.14);
        lp::blit(self, &BoxSpec::new(tw as f32, H as f32, H as f32 / 2.0, line, line).at(k).render(), tx, y, fade);
        let cx = tx + ((tw - 1) as f32 * share.clamp(0.0, 1.0)).round() as i32;
        let fill = Rgba::hex(text::PRIMARY);
        let len = (cx - tx + 1).max(H);
        lp::blit(self, &BoxSpec::new(len as f32, H as f32, H as f32 / 2.0, fill, fill).at(k).render(), tx, y, fade);
        let (w, h) = crate::editor::glass::thumb_size(grip);
        let state = if grip == Grip::Rest { State::Rest } else { State::Hover };
        let thumb = (cx - w / 2, ty + th / 2 - h / 2);
        let s = widgets::sprite(&mut self.cache, WKey::White { w, h, state }, self.look);
        lp::blit(self, &s, thumb.0, thumb.1, fade);
        // Faded, it lets the glass through like the row it sits on.
        if fade >= 1.0 {
            self.opaque.push((thumb.0, thumb.1, w, h, crate::look::spectral::snap::radius::CONTROL));
        }
        if grip == Grip::Held {
            use crate::editor::glass::{BUBBLE_GAP, BUBBLE_H};
            let ww = ui::width(value, style).ceil() as i32;
            let bw = ww + 18;
            let bx = (cx - bw / 2).clamp(room.0, (room.1 - bw).max(room.0));
            let by = thumb.1 - BUBBLE_GAP - BUBBLE_H;
            lp::blit(self, &widgets::value_bubble(bw, BUBBLE_H, k), bx, by, 1.0);
            self.text_mid(bx + (bw - ww) / 2, (bx, by, bw, BUBBLE_H), value, style, text::PRIMARY);
            self.opaque.push((bx, by, bw, BUBBLE_H, BUBBLE_H as f32 / 2.0));
        }
    }

    /// A group as Settings draws one: its surface `tile` laid on the glass
    /// smooth (the light passes under it, its grain does not), `title` over
    /// it in the primary ink on the rows' content edge ("" for none), and a
    /// quiet hairline between its 56 px rows. As much of it as lies in the
    /// body presents as denser glass.
    pub(crate) fn group(&mut self, tile: Rect, title: &str) {
        use crate::settings_form::layout as sl;
        let tint = self.look.glass().tint;
        // Through the whole window (the strip included), so the light is
        // sampled where the group lies in the frame, not 44 rows up.
        let (field, frame, s) = (self.field.clone(), self.frame, self.s);
        let mut whole = snapflare_core::pixels::Scaled::at(&mut self.dev, s, (0, 0), frame);
        field.draw_smooth(&mut whole, tint, (tile.0, tile.1 + DIALOG_H, tile.2, tile.3));
        if !title.is_empty() {
            let top = tile.1 - sl::GROUP_LABEL_H - sl::GROUP_LABEL_GAP;
            self.text(tile.0 + sl::ROW_PAD_X, top, title, sl::group_style(), text::PRIMARY);
        }
        self.blit(WKey::Tile { w: tile.2, h: tile.3, on: tint }, tile.0, tile.1);
        if let Some(r) = crate::settings_form::paint::meet(tile, (0, 0, self.w, self.h)) {
            self.dense.push((r.0, r.1, r.2, r.3, crate::look::radius::TILE));
        }
        let rows = (tile.3 - 1) / (sl::ROW_H + 1);
        for i in 1..rows {
            let row_y = tile.1 + 1 + i * (sl::ROW_H + 1);
            crate::look::lighten(self, tile.0 + 1, row_y - 1, tile.2 - 2, 1, 0.055);
        }
    }

    /// A row's words as Settings sets them: its label, and under it 2 px
    /// down its `helper` line in that ink, the two centered down the row.
    /// `dimmed`: the row does not apply now, so both are in the hint ink.
    pub(crate) fn row_words(&mut self, r: Rect, label: &str, helper: Option<(&str, u32)>, dimmed: bool) {
        use crate::settings_form::layout as sl;
        let ls = sl::label_style();
        let lh = ui::line_height(ls).round() as i32;
        let (x, mid) = (r.0 + sl::ROW_PAD_X, r.1 + r.3 / 2);
        let top = if helper.is_some() { mid - (lh + 2 + 16) / 2 } else { mid - lh / 2 };
        self.text(x, top, label, ls, if dimmed { text::HINT } else { text::PRIMARY });
        if let Some((words, ink)) = helper {
            self.text(x, top + lh + 2, words, sl::sub_style(), if dimmed { text::HINT } else { ink });
        }
    }

    /// Settings' segmented control for `words`, right-aligned to `right`
    /// and centered on `mid` ([`widgets::segmented`]); returns the segments.
    /// As in Settings, the picked segment's face presents opaque and the
    /// recessed track around it stays glass.
    pub(crate) fn segmented(&mut self, right: i32, mid: i32, words: &[&str], picked: usize, hover: Option<usize>, off: bool) -> Vec<Rect> {
        let (look, mut cache) = (self.look, std::mem::take(&mut self.cache));
        let segs = widgets::segmented(self, &mut cache, look, right, mid, words, picked, hover, off);
        self.cache = cache;
        if let Some(r) = segs.get(picked).filter(|_| !off) {
            self.opaque.push((r.0, r.1, r.2, r.3, crate::look::spectral::snap::radius::SEGMENT));
        }
        segs
    }
}

/// Tests: `page` with its strip, as the glass shows it over a dark desktop,
/// to `target/renders/<name>.png` for the polish pass.
#[cfg(test)]
pub(crate) fn save_render(page: Page, heading: &str, hover: Option<Button>, name: &str) {
    let (_, shown, (w, h)) = page.window_frames(heading, hover);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
        let c = shown[y as usize * w + x as usize];
        image::Rgb([(c >> 16) as u8, (c >> 8) as u8, c as u8])
    });
    img.save(dir.join(format!("{name}.png"))).unwrap();
}

/// A dialog's device frame: its pixels, size and what was counted on it.
struct Frame {
    px: Vec<u32>,
    w: i32,
    h: i32,
    mismatched: std::cell::Cell<u64>,
    logical_reads: std::cell::Cell<u64>,
}

impl Frame {
    fn new(px: Vec<u32>, w: i32, h: i32) -> Frame { Frame { px, w, h, mismatched: Default::default(), logical_reads: Default::default() } }
}

impl PixelWriter for Frame {
    fn size(&self) -> (i32, i32) { (self.w, self.h) }
    fn read(&self, x: i32, y: i32) -> u32 { self.px[(y * self.w + x) as usize] }
    fn put(&mut self, x: i32, y: i32, color: u32) { self.px[(y * self.w + x) as usize] = color & 0x00FF_FFFF; }
    fn fill_run(&mut self, x0: i32, x1: i32, y: i32, color: u32) {
        if y < 0 || y >= self.h { return; }
        let (a, b) = (x0.max(0), x1.min(self.w));
        if a >= b { return; }
        let row = (y * self.w) as usize;
        self.px[row + a as usize..row + b as usize].fill(color & 0x00FF_FFFF);
    }
    fn scale(&self) -> f32 { 1.0 }
    fn device(&mut self) -> Option<&mut dyn PixelWriter> { None }
    fn device_origin(&self) -> (i32, i32) { (0, 0) }
    fn device_clip(&self) -> (i32, i32, i32, i32) { (0, 0, self.w, self.h) }
    fn mismatch(&self) { self.mismatched.set(self.mismatched.get() + 1); }
}

/// The body, logical: each call goes through a scaled writer over the
/// device frame, at the body's origin under the strip.
impl PixelWriter for Page {
    fn size(&self) -> (i32, i32) { (self.w, self.h) }
    fn read(&self, x: i32, y: i32) -> u32 {
        if self.s != 1.0 { self.dev.logical_reads.set(self.dev.logical_reads.get() + 1); }
        let (o, s) = (self.body_origin(), self.s);
        let d = |v: i32| snapflare_core::dpi::to_device(v as f32, s);
        self.dev.read((o.0 + d(x)).clamp(0, (self.dev.w - 1).max(0)), (o.1 + d(y)).clamp(0, (self.dev.h - 1).max(0)))
    }
    fn put(&mut self, x: i32, y: i32, color: u32) { self.body().put(x, y, color); }
    fn fill_run(&mut self, x0: i32, x1: i32, y: i32, color: u32) { self.body().fill_run(x0, x1, y, color); }
    fn scale(&self) -> f32 { self.s }
    fn device(&mut self) -> Option<&mut dyn PixelWriter> { Some(&mut self.dev) }
    fn device_origin(&self) -> (i32, i32) { self.body_origin() }
    fn device_clip(&self) -> (i32, i32, i32, i32) {
        let o = self.body_origin();
        (0, o.1, self.dev.w, (self.dev.h - o.1).max(0))
    }
    fn mismatch(&self) { self.dev.mismatch(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_centred_and_kept_on_screen() {
        assert_eq!(centred((0, 0), (1920, 1080), (480, 312)), (720, 384));
        // A second screen to the left of the main one.
        assert_eq!(centred((-1280, 0), (1280, 1024), (280, 200)), (-780, 412));
        // Bigger than the screen: pinned to its top-left corner.
        assert_eq!(centred((100, 50), (400, 300), (800, 600)), (100, 50));
    }

    #[test]
    fn inside_counts_the_top_left_edges_only() {
        let r = (10, 20, 5, 4);
        assert!(inside(r, (10, 20)));
        assert!(inside(r, (14, 23)));
        assert!(!inside(r, (15, 20)));
        assert!(!inside(r, (10, 24)));
        assert!(!inside(r, (9, 21)));
    }

    /// The body is drawn under the strip: a page's (0, 0) is the frame's
    /// first row under it, and its faces present opaque at the same place.
    #[test]
    fn the_body_lies_under_the_strip() {
        let mut page = Page::offscreen(100, 40, Look::EDITOR);
        page.put(3, 0, 0x00AB_CDEF);
        assert_eq!(page.dev.px[DIALOG_H as usize * 100 + 3], 0x00AB_CDEF);
        // At 150 % the same logical pixel is a block under the 66 px strip.
        let mut big = Page::offscreen_at(100, 40, Look::EDITOR, 1.5);
        big.put(3, 0, 0x00AB_CDEF);
        assert_eq!((big.dev.w, big.dev.h), (150, 126));
        let at = |x: usize, y: usize| big.dev.px[y * 150 + x];
        assert!(at(5, 66) == 0x00AB_CDEF && at(4, 66) != 0x00AB_CDEF && at(5, 65) != 0x00AB_CDEF);
        assert_eq!(page.size(), (100, 40));
        page.button((10, 5, 30, 20), "Go", false, State::Rest);
        // A group runs past the body's foot: only the part in the body is dense.
        page.group((4, 30, 92, 20), "");
        let r = crate::look::spectral::snap::radius::CONTROL;
        assert_eq!(page.faces_in_frame(), (vec![(10, 5 + DIALOG_H, 30, 20, r)], vec![(4, 30 + DIALOG_H, 92, 10, crate::look::radius::TILE)]));
    }
}
