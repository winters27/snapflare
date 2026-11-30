//! The welcome window, shown once on the very first launch (board: Welcome,
//! 2026-11-20).
//!
//! After start-up the app has no window of its own, only a tray icon. This
//! window says otherwise in three steps: Welcome (the capture key as a light
//! keycap, or why it is taken), Your shortcut (change it and the switch
//! key), and The tray (where the icon is and where captures go).
//!
//! A bare window: no title strip, a 32 px close button, dragged from any
//! empty space. Listening for a key belongs to the tray (`crate::rebind`).
//! Closing it never quits the app.

use std::num::NonZeroU32;
use std::rc::Rc;

use anyhow::{anyhow, Result};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId};

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::pixels::{mix, PixelWriter, Pixels};
use snapflare_core::text::ui::{self, Curve, Style, Weight};
use snapflare_core::AppSettings;

use crate::firstrun_motion;
use crate::look::icon::{self, Icon};
use crate::look::paint::{self as lp, BoxSpec, Mask, Rgba, Sprite};
use crate::look::widgets::{self, Key as WKey, Sprites, State as WState};
use crate::look::{self as lk, strip, text, Look};
use crate::rebind::Target;
use crate::settings_form::layout::Hold;

pub(crate) const W: i32 = 1000;
pub(crate) const H: i32 = 660;
/// The hero's selection frame.
const FRAME: (i32, i32, i32, i32) = (230, 96, 540, 300);
/// The lower area where each step's own part sits.
const LOWER_Y: i32 = 416;
const CLOSE: (i32, i32, i32, i32) = (W - 14 - 32, 12, 32, 32);
/// The window's corners (the board's 12), where the app cuts them itself.
const RADIUS: i32 = 12;
/// How far above the pictured selection its size readout sits (the capture overlay's gap).
const CHIP_GAP: i32 = 10;
/// The glass Welcome is drawn on: the window glass's tint, as Settings and the dialogs.
const TINT: u32 = crate::look::spectral::snap::WINDOW_GLASS.tint;

pub enum FirstRunOutcome {
    /// Done, skipped, Esc or closed. The app carries on.
    Closed,
    /// Start listening for a key (the tray owns the session).
    Listen(Target),
    StopListening,
    OpenFolder,
    /// The system's own Print Screen page.
    OpenSystemPage,
    /// Another step shows: a refusal kept from an ended session goes, in the
    /// tray too, so it can't come back.
    StepChanged,
}

/// What can be pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Close, Skip, Primary, Step(u8),
    /// The capture chord's keycaps, which do what its Change does.
    Keys,
    Change, HoldKey, HoldChange, SystemPage, OpenFolder,
}

/// Everything drawn, apart from the window.
pub(crate) struct State {
    pub step: u8,
    pub settings: AppSettings,
    pub folder: String,
    pub wayland: bool,
    pub hover: Option<Hit>,
    pub focus: Option<Hit>,
    pub focus_visible: bool,
    pub listening: Option<Target>,
    pub listen_message: Option<String>,
    /// Windows takes the capture key (the Snipping Tool switch).
    pub takes: bool,
    /// Another screenshot tool that wants Print Screen is running.
    pub rival: Option<&'static str>,
    pub system_page: Option<crate::system_shortcuts::Page>,
    /// The capture shortcut was refused after binding.
    pub refused: bool,
}

impl State {
    /// The welcome always draws in Mono on Soft, as the board shows it.
    fn look(&self) -> Look { Look::EDITOR }

    fn plain_print_screen(&self) -> bool {
        self.settings.hotkey_for(HotkeyAction::Capture).is_some_and(|hk| hk.virtual_key == 0x2C && hk.modifiers.is_empty())
    }
}

/// The capture chord's keys, short names.
fn chord(s: &AppSettings) -> Vec<String> {
    match s.hotkey_for(HotkeyAction::Capture) {
        None => vec!["Not set".to_owned()],
        Some(hk) => hk.describe().split(" + ").map(|w| crate::settings_form::short_key(w).to_owned()).collect(),
    }
}

fn is_modifier_word(w: &str) -> bool { matches!(w, "Ctrl" | "Shift" | "Alt" | "Win" | "Cmd" | "Opt" | "Super") }

/// Every clickable thing on `step`, with where it is.
pub(crate) fn hits(st: &State) -> Vec<(Hit, (i32, i32, i32, i32))> {
    let mut v = vec![(Hit::Close, CLOSE)];
    let (prim, skip) = footer_buttons(st.step);
    v.push((Hit::Primary, prim));
    if let Some(s) = skip { v.push((Hit::Skip, s)); }
    for (i, r) in step_labels() .iter().enumerate() {
        if (i as u8) < st.step { v.push((Hit::Step(i as u8), r.1)); }
    }
    match st.step {
        0 => {
            v.extend(step1_keys(st).into_iter().map(|(_, r)| (Hit::Keys, r)));
            let (change, page) = step1_buttons(st);
            v.push((Hit::Change, change));
            if let Some(r) = page { v.push((Hit::SystemPage, r)); }
        }
        1 => {
            let (caps, change) = step2_keys(st);
            v.extend(caps.into_iter().map(|(_, r)| (Hit::Keys, r)));
            v.push((Hit::Change, change));
            let (key, ch) = hold_rects(st);
            v.push((Hit::HoldKey, key));
            v.push((Hit::HoldChange, ch));
            if let Some(r) = step2_card(st).and_then(|c| c.1) { v.push((Hit::SystemPage, r)); }
        }
        _ => v.push((Hit::OpenFolder, open_folder_rect(st))),
    }
    v
}

/// What Tab steps through, in reading order: the step's own controls, the
/// past steps' labels, Skip, the primary. Keycaps and their Change do one
/// thing, so only Change is a stop.
pub(crate) fn tab_order(st: &State) -> Vec<Hit> {
    let all: Vec<Hit> = hits(st).into_iter().map(|(h, _)| h).collect();
    let content = all.iter().copied().filter(|h| matches!(h, Hit::Change | Hit::HoldChange | Hit::SystemPage | Hit::OpenFolder));
    let steps = all.iter().copied().filter(|h| matches!(h, Hit::Step(_)));
    let footer = [Hit::Skip, Hit::Primary].into_iter().filter(|h| all.contains(h));
    content.chain(steps).chain(footer).collect()
}

/// What a key does in Welcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyDo { Activate(Hit), Skip, Go(u8), Focus(Hit), Nothing }

/// A key with no session listening: Enter the focused button (once Tab
/// has shown the focus) or the primary, Left or Backspace a step back, Esc
/// skips, Tab and Shift+Tab move the focus in reading order.
pub(crate) fn key_do(st: &State, key: &Key, shift: bool) -> KeyDo {
    match key {
        Key::Named(NamedKey::Enter) => KeyDo::Activate(st.focus.filter(|_| st.focus_visible).unwrap_or(Hit::Primary)),
        Key::Named(NamedKey::Escape) => KeyDo::Skip,
        Key::Named(NamedKey::ArrowLeft | NamedKey::Backspace) if st.step > 0 => KeyDo::Go(st.step - 1),
        Key::Named(NamedKey::Tab) => {
            let order = tab_order(st);
            if order.is_empty() { return KeyDo::Nothing; }
            let at = st.focus.and_then(|f| order.iter().position(|h| *h == f));
            let n = order.len();
            let next = match (at, shift) {
                (None, false) => 0,
                (None, true) => n - 1,
                (Some(i), false) => (i + 1) % n,
                (Some(i), true) => (i + n - 1) % n,
            };
            KeyDo::Focus(order[next])
        }
        _ => KeyDo::Nothing,
    }
}

fn hit_at(st: &State, p: (i32, i32)) -> Option<Hit> {
    hits(st).into_iter().rev().find(|(_, r)| p.0 >= r.0 && p.0 < r.0 + r.2 && p.1 >= r.1 && p.1 < r.1 + r.3).map(|(h, _)| h)
}

/// What letting the button go at `p` does: what it was pressed on, if it is
/// still there. A click acts as it ends, so a window it closes is gone only
/// after the whole click, and none of it reaches whatever is underneath.
fn released(st: &State, pressed: Option<Hit>, p: (i32, i32)) -> Option<Hit> {
    pressed.filter(|h| hit_at(st, p) == Some(*h))
}

// ── geometry ────────────────────────────────────────────────────────────────

fn primary_label(step: u8) -> &'static str { match step { 0 => "Get started", 1 => "Next", _ => "Done" } }
fn primary_style() -> Style { Style::new(13.5, Weight::SemiBold) }
fn label_style() -> Style { Style::new(12.0, Weight::Medium) }

/// The primary button and "Skip for now" (steps 1 and 2).
fn footer_buttons(step: u8) -> ((i32, i32, i32, i32), Option<(i32, i32, i32, i32)>) {
    let w = 18 + ui::width(primary_label(step), primary_style()).ceil() as i32 + 12 + 28 + 6;
    let prim = (W - 28 - w, H - 26 - 40, w, 40);
    let skip = (step < 2).then(|| {
        let sw = ui::width("Skip for now", Style::new(13.0, Weight::Medium)).ceil() as i32 + 28;
        (prim.0 - 6 - sw, prim.1, sw, 40)
    });
    (prim, skip)
}

/// The three step labels on the footer's hairline: name and rect.
fn step_labels() -> [(&'static str, (i32, i32, i32, i32)); 3] {
    let names = ["Welcome", "Your shortcut", "The tray"];
    let top = H - 26 - 12 - 16;
    let w = |s: &str| ui::width(s, label_style()).ceil() as i32;
    let (x0, x1) = (32, 32 + 300);
    [
        (names[0], (x0, top, w(names[0]), 16)),
        (names[1], (x0 + 150 - w(names[1]) / 2, top, w(names[1]), 16)),
        (names[2], (x1 - w(names[2]), top, w(names[2]), 16)),
    ]
}

/// The capture shortcut listens for its new keys.
fn listening_shortcut(st: &State) -> bool { st.listening == Some(Target::Shortcut(HotkeyAction::Capture)) }

/// Step 1's button that changes the shortcut where it is first seen.
fn step1_change_word(st: &State) -> &'static str { if listening_shortcut(st) { "Cancel" } else { "Change shortcut" } }

/// Step 1's buttons, centered: Change shortcut (as wide while it says
/// Cancel), and the system's page beside a taken key's explanation, when it
/// helps.
fn step1_buttons(st: &State) -> ((i32, i32, i32, i32), Option<(i32, i32, i32, i32)>) {
    use crate::settings_form::layout::ghost_w;
    let page = st.system_page.filter(|_| st.takes && st.plain_print_screen() && !listening_shortcut(st)).map(|p| ghost_w(p.button));
    let w = ghost_w("Change shortcut");
    let mut x = (W - w - page.map_or(0, |p| p + 8)) / 2;
    let y = LOWER_Y + 76 + 46;
    let change = (x, y, w, 30);
    x += w + 8;
    (change, page.map(|w| (x, y, w, 30)))
}

/// Step 2: the chord's dark keycaps and Change, centered.
fn step2_keys(st: &State) -> (Vec<(String, (i32, i32, i32, i32))>, (i32, i32, i32, i32)) {
    // While listening the caps say so, as Settings' rows do.
    let words = if listening_shortcut(st) { vec!["Press keys".to_owned()] } else { chord(&st.settings) };
    let ks = Style::new(12.0, Weight::Medium);
    let widths: Vec<i32> = words.iter().map(|w| ui::width(w, ks).ceil() as i32 + 18).collect();
    let caps_w: i32 = widths.iter().sum::<i32>() + 4 * (widths.len() as i32 - 1);
    let change_w = crate::settings_form::layout::ghost_w(change_word(st));
    let total = caps_w + 12 + change_w;
    let mut x = (W - total) / 2;
    let y = LOWER_Y + 4;
    let mut caps = Vec::new();
    for (w, cw) in words.into_iter().zip(widths) { caps.push((w, (x, y + 2, cw, 26))); x += cw + 4; }
    (caps, (x - 4 + 12, y, change_w, 30))
}

fn change_word(st: &State) -> &'static str {
    if listening_shortcut(st) { "Cancel" } else { "Change" }
}

/// Step 2's hold line: its keycap and Change.
fn hold_rects(st: &State) -> ((i32, i32, i32, i32), (i32, i32, i32, i32)) {
    let ss = Style::new(12.5, Weight::Regular);
    let key = hold_word(st);
    let kw = (ui::width(&key, Style::new(11.0, Weight::Medium)).ceil() as i32 + 14).max(76);
    let cw = crate::settings_form::layout::ghost_w("Change") - 6;
    let total = ui::width("Hold", ss).ceil() as i32 + 6 + kw + 6 + ui::width(hold_tail(st), ss).ceil() as i32 + 10 + cw;
    let x0 = (W - total) / 2 + ui::width("Hold", ss).ceil() as i32 + 6;
    let y = LOWER_Y + 52;
    ((x0, y, kw, 18), (x0 + kw + 6 + ui::width(hold_tail(st), ss).ceil() as i32 + 10, y, cw, 18))
}

fn hold_word(st: &State) -> String {
    if st.listening == Some(Target::Hold(Hold::Capture)) { "Press keys".to_owned() } else { st.settings.switch_key().label() }
}

fn hold_tail(st: &State) -> &'static str { if st.settings.open_editor { "to copy only" } else { "to open the editor" } }

/// Step 2's Print Screen card: its rect and its button, when it applies.
fn step2_card(st: &State) -> Option<((i32, i32, i32, i32), Option<(i32, i32, i32, i32)>)> {
    if !(cfg!(windows) && st.plain_print_screen() && (st.takes || st.rival.is_some())) { return None; }
    let card = (FRAME.0, LOWER_Y + 84, FRAME.2, 56);
    let btn = st.system_page.filter(|_| st.takes).map(|p| {
        let w = crate::settings_form::layout::ghost_w(p.button);
        (card.0 + card.2 - 16 - w, card.1 + 13, w, 30)
    });
    Some((card, btn))
}

fn open_folder_rect(st: &State) -> (i32, i32, i32, i32) {
    let line = saved_line(st);
    let s = Style::new(13.0, Weight::Regular);
    let w = crate::settings_form::layout::ghost_w("Open folder");
    let total = ui::width(&line, s).ceil() as i32 + 12 + w;
    ((W - total) / 2 + total - w, LOWER_Y + 108, w, 30)
}

fn saved_line(st: &State) -> String {
    let s = Style::new(13.0, Weight::Regular);
    format!("Captures are saved to {}", ui::fit_middle(&st.folder, s, 360.0))
}

/// What step 1 says about the capture key.
pub(crate) fn step1_line(st: &State) -> (String, String, u32) {
    // In a sentence keys go by their full names ("Print Screen"); keycaps
    // carry the short ones.
    let words = st.settings.hotkey_for(HotkeyAction::Capture).map(|hk| hk.describe()).unwrap_or_default();
    let warn = st.look().scheme.warn();
    if st.plain_print_screen() {
        match (st.takes, st.rival) {
            (true, Some(r)) => return (format!("Windows and {r} both want Print Screen."), String::new(), warn),
            (true, None) => return ("Windows opens the Snipping Tool with Print Screen.".into(), String::new(), warn),
            (false, Some(r)) => return (format!("{r} also wants Print Screen. Quit it to capture with Snapflare."), String::new(), warn),
            _ => {}
        }
    }
    // The key couldn't be registered and no cause is known: saying "Press
    // it" would be wrong. A known cause above says more.
    if st.refused {
        return ("Another app or Windows has this shortcut. Pick another.".into(), String::new(), warn);
    }
    if st.settings.hotkey_for(HotkeyAction::Capture).is_none() {
        return ("Pick a shortcut to capture with.".into(), String::new(), text::SUBLINE);
    }
    ("Press ".into(), format!("{words}|to take your first capture"), text::SUBLINE)
}

// ── the window ──────────────────────────────────────────────────────────────

pub struct FirstRunView {
    window: Rc<Window>,
    /// Its scale and logical size (W by H).
    dpi: crate::chrome::Dpi,
    /// The scale `base` was made at.
    base_scale: f32,
    /// Let go while minimized, with the sprites, the base layer and the
    /// scratch frame.
    surface: crate::resources::WindowSurface,
    pub(crate) st: State,
    cache: Sprites,
    base: crate::resources::Kept<Vec<u32>>,
    /// The design composed at full size while the window is another size
    /// (dropped once it is the right size again).
    scratch: Option<Vec<u32>>,
    mods: ModifiersState,
    cursor: (i32, i32),
    outcome: std::collections::VecDeque<FirstRunOutcome>,
    /// The other screenshot tool on Print Screen the last `Probe` found.
    found_rival: Option<&'static str>,
    /// The window was made transparent for the acrylic glass.
    glass: bool,
    /// What the left button went down on.
    pressed: Option<Hit>,
    /// The way in, or one step giving way to the next, while it runs.
    motion: Option<Motion>,
}

/// Welcome on its way between two pictures.
struct Motion {
    since: std::time::Instant,
    kind: Moving,
    /// The presented frame it starts from: the lit empty window, or the last step.
    from: Vec<u32>,
    /// The step as it ends, drawn at the first frame after anything in it
    /// changed.
    to: Option<Vec<u32>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Moving { Intro, Step }

impl Motion {
    fn over(&self, now: std::time::Instant) -> bool {
        let whole = match self.kind { Moving::Intro => firstrun_motion::INTRO, Moving::Step => firstrun_motion::STEP };
        now.saturating_duration_since(self.since) >= whole
    }
}

/// Where the parts of the way in lie, in device rows at `s`.
fn intro_rows(s: f32) -> firstrun_motion::Rows {
    let row = |y: i32| snapflare_core::dpi::to_device(y as f32, s) as usize;
    firstrun_motion::Rows { hero: row(FRAME.1 - 26), lower: row(LOWER_Y - 8), footer: row(footer_buttons(0).0 .1 - 3) }
}

/// The base layer, and `st`'s step over it unless the window is empty, as
/// presented (premultiplied for the glass) into `frame`, `fw` px a row.
fn paint(frame: &mut [u32], fw: usize, base: &[u32], st: Option<&State>, cache: &mut Sprites, s: f32, glass: bool) {
    frame.copy_from_slice(base);
    let mut faces = (Vec::new(), Vec::new());
    if let Some(st) = st {
        let fh = frame.len() / fw.max(1);
        let mut dev = Pixels::new(frame, fw, fh);
        draw(&mut snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (W, H)), st, cache);
        faces = present_faces(st);
    }
    let faces = crate::look::glass::Faces { opaque: &faces.0, dense: &faces.1 };
    crate::look::glass::present_at(frame, fw, crate::look::current().glass().opacity, glass, faces, s);
}

impl FirstRunView {
    /// `folder`: where screenshots go, ready to show. `rival`: the other
    /// screenshot tool the last `Probe` found running, if any.
    pub fn new(loop_target: &ActiveEventLoop, settings: &AppSettings, folder: &str, wayland: bool,
               rival: Option<&'static str>) -> Result<Self> {
        let monitor = loop_target.primary_monitor().or_else(|| loop_target.available_monitors().next());
        let (mx, my, mw, mh) = monitor.as_ref().map(|m| (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32))
            .unwrap_or((0, 0, 1920, 1080));
        let work = crate::chrome::work_area_at((mx + mw / 2, my + mh / 2));
        let mut dpi = crate::chrome::Dpi::plan(monitor.as_ref().map_or(1.0, |m| m.scale_factor()), (W as u32, H as u32), work);
        let size = dpi.device();
        let (dw, dh) = (size.width as i32, size.height as i32);
        let (attrs, glass) = crate::look::glass::attrs(crate::chrome::frameless_bare(WindowAttributes::default())
            .with_title("Welcome to Snapflare")
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(PhysicalPosition::new(mx + ((mw - dw) / 2).max(0), my + ((mh - dh) / 2).max(0)))
            .with_window_icon(crate::brand_icon::shared()));
        let window = Rc::new(loop_target.create_window(attrs).map_err(|e| anyhow!("welcome window: {e}"))?);
        dpi.after_create(&window);
        crate::chrome::finish_rounded(&window, dpi.px(RADIUS));
        let glass = crate::look::glass::apply_window(&window, glass);
        // Hidden until its first frame is on the glass.
        crate::reveal::cloak(&window);
        window.set_visible(true);
        window.focus_window();
        let surface = crate::resources::WindowSurface::new(&window).map_err(|e| anyhow!("welcome drawing surface: {e}"))?;
        let st = State {
            step: 0, settings: settings.clone(), folder: folder.to_owned(), wayland, hover: None, focus: None, focus_visible: false,
            listening: None, listen_message: None, takes: false, rival: None, system_page: crate::system_shortcuts::page(), refused: false,
        };
        let mut view = FirstRunView {
            window, dpi, base_scale: dpi.s, surface, st, cache: Sprites::default(), base: crate::resources::Kept::new(base_layer(dpi.s)), scratch: None, mods: ModifiersState::empty(),
            cursor: (0, 0), outcome: Default::default(), found_rival: rival, glass, pressed: None, motion: None,
        };
        view.recheck();
        view.start_motion(Moving::Intro);
        view.redraw();
        crate::reveal::uncloak(&view.window);
        Ok(view)
    }

    pub fn window_id(&self) -> WindowId { self.window.id() }

    pub fn take_outcomes(&mut self) -> Vec<FirstRunOutcome> { self.outcome.drain(..).collect() }

    /// Brought to the front: Snapflare was started again while it shows.
    pub fn focus(&self) { self.window.focus_window(); }

    /// When the way in (or from step to step) next moves.
    pub fn next_frame_change(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        self.motion.as_ref().map(|_| now + firstrun_motion::FRAME)
    }

    /// The loop's pass: the motion's next frame.
    pub fn tick(&self) {
        if self.motion.is_some() { self.window.request_redraw(); }
    }

    /// What is drawn changed.
    fn repaint(&mut self) {
        if let Some(m) = self.motion.as_mut() { m.to = None; }
        self.window.request_redraw();
    }

    /// Starts moving from what shows now (the empty window for the way in),
    /// unless Windows' animations are off.
    fn start_motion(&mut self, kind: Moving) {
        self.motion = None;
        let (phys, design, s) = (self.window.inner_size(), self.dpi.device(), self.dpi.s);
        if !crate::look::busy::animations_on() || s != self.base_scale || (phys.width, phys.height) != (design.width, design.height) { return; }
        self.cache.set_scale(s);
        let (w, h) = (design.width as usize, design.height as usize);
        let mut from = vec![0u32; w * h];
        let st = (kind == Moving::Step).then_some(&self.st);
        paint(&mut from, w, self.base.get(|| base_layer(s)), st, &mut self.cache, s, self.glass);
        self.motion = Some(Motion { since: std::time::Instant::now(), kind, from, to: None });
    }

    /// The settings as the tray now has them (a key just bound shows).
    pub fn adopt_settings(&mut self, s: &AppSettings) {
        if *s == self.st.settings { return; }
        self.st.settings = s.clone();
        self.recheck();
        self.repaint();
    }

    /// The listening session as the tray has it.
    pub fn set_listening(&mut self, target: Option<Target>, message: Option<String>) {
        if (target, &message) == (self.st.listening, &self.st.listen_message) { return; }
        self.st.listening = target;
        self.st.listen_message = message;
        self.repaint();
    }

    /// The capture shortcut was refused (or is fine again).
    pub fn set_refused(&mut self, refused: bool) {
        if refused != self.st.refused { self.st.refused = refused; self.repaint(); }
    }

    /// Who wants the capture key, looked at again (on focus, after a change).
    fn recheck(&mut self) {
        let hk = self.st.settings.hotkey_for(HotkeyAction::Capture);
        self.st.takes = hk.is_some_and(|hk| crate::system_shortcuts::system_takes(&hk));
        self.st.rival = self.st.plain_print_screen().then_some(self.found_rival).flatten();
    }

    /// A newer `Probe` answer's rival tool.
    pub fn set_rival(&mut self, rival: Option<&'static str>) {
        if rival == self.found_rival { return; }
        self.found_rival = rival;
        self.recheck();
        self.repaint();
    }

    pub fn handle_event(&mut self, event: WindowEvent) {
        // Moved to a screen of another scale: its picture is made again for it.
        self.dpi.on_event(&self.window, &event);
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::Focused(true) => { self.recheck(); self.repaint(); }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorLeft { .. } => self.set_hover(None),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = self.dpi.to_logical(position);
                let h = hit_at(&self.st, self.cursor);
                self.set_hover(h);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                self.st.focus_visible = false;
                self.motion = None;
                self.pressed = hit_at(&self.st, self.cursor);
                if self.pressed.is_none() {
                    if self.st.listening.is_some() { self.outcome.push_back(FirstRunOutcome::StopListening); }
                    let _ = self.window.drag_window();
                }
                self.repaint();
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if let Some(h) = released(&self.st, self.pressed.take(), self.cursor) { self.activate(h); }
            }
            // A held key acts once: its repeats would go on into whatever
            // has the keyboard once Welcome closes.
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && !event.repeat => {
                self.motion = None;
                self.repaint();
                self.on_key(event.logical_key);
            }
            ref ev @ WindowEvent::Resized(_) if crate::resources::minimizes(ev) => {
                use crate::resources::Resource as _;
                self.trim(crate::resources::Trim::Hidden);
            }
            WindowEvent::Resized(_) => { crate::chrome::finish_rounded(&self.window, self.dpi.px(RADIUS)); self.redraw(); }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn set_hover(&mut self, h: Option<Hit>) {
        self.window.set_cursor(if h.is_some() { CursorIcon::Pointer } else { CursorIcon::Default });
        if h != self.st.hover { self.st.hover = h; self.repaint(); }
    }

    fn close(&mut self) {
        if self.st.listening.is_some() { self.outcome.push_back(FirstRunOutcome::StopListening); }
        self.outcome.push_back(FirstRunOutcome::Closed);
    }

    fn go(&mut self, step: u8) {
        if self.st.listening.is_some() { self.outcome.push_back(FirstRunOutcome::StopListening); }
        // A refusal kept from an ended session goes with any step change.
        else { self.st.listen_message = None; }
        self.outcome.push_back(FirstRunOutcome::StepChanged);
        self.start_motion(Moving::Step);
        self.st.step = step.min(2);
        self.st.focus = None;
        self.st.hover = hit_at(&self.st, self.cursor);
        self.repaint();
    }

    fn activate(&mut self, h: Hit) {
        if self.st.listening.is_none() { self.st.listen_message = None; }
        match h {
            Hit::Close | Hit::Skip => self.close(),
            Hit::Primary => if self.st.step >= 2 { self.close() } else { self.go(self.st.step + 1) },
            Hit::Step(s) => self.go(s),
            Hit::Change | Hit::Keys => {
                let t = Target::Shortcut(HotkeyAction::Capture);
                self.outcome.push_back(if self.st.listening == Some(t) { FirstRunOutcome::StopListening } else { FirstRunOutcome::Listen(t) });
            }
            Hit::HoldKey | Hit::HoldChange => {
                let t = Target::Hold(Hold::Capture);
                self.outcome.push_back(if self.st.listening == Some(t) { FirstRunOutcome::StopListening } else { FirstRunOutcome::Listen(t) });
            }
            Hit::SystemPage => self.outcome.push_back(FirstRunOutcome::OpenSystemPage),
            Hit::OpenFolder => self.outcome.push_back(FirstRunOutcome::OpenFolder),
        }
        self.repaint();
    }

    /// Keys with no session listening (the tray hands a session its keys
    /// first; see `key_do`).
    fn on_key(&mut self, key: Key) {
        match key_do(&self.st, &key, self.mods.shift_key()) {
            KeyDo::Activate(h) => self.activate(h),
            KeyDo::Skip => self.close(),
            KeyDo::Go(step) => self.go(step),
            KeyDo::Focus(h) => {
                self.st.focus = Some(h);
                self.st.focus_visible = true;
                self.repaint();
            }
            KeyDo::Nothing => {}
        }
    }

    fn redraw(&mut self) {
        let phys = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else { return };
        let Ok(surface) = self.surface.get() else { return };
        if surface.resize(w, h).is_err() { return; }
        let Ok(mut frame) = surface.buffer_mut() else { return };
        let (fw, fh) = (w.get() as usize, h.get() as usize);
        let s = self.dpi.s;
        if s != self.base_scale {
            // Moved to a screen of another scale: the picture is made again for it.
            self.base.free();
            self.base_scale = s;
        }
        self.cache.set_scale(s);
        let design = self.dpi.device();
        let (dw, dh) = (design.width as usize, design.height as usize);
        let base = self.base.get(|| base_layer(s));
        let now = std::time::Instant::now();
        // It ends as it runs out, or with the size it was drawn at.
        if self.motion.as_ref().is_some_and(|m| m.over(now) || (fw, fh) != (dw, dh) || m.from.len() != fw * fh) { self.motion = None; }
        if let Some(m) = self.motion.as_mut() {
            let (st, cache, glass) = (&self.st, &mut self.cache, self.glass);
            let to = m.to.get_or_insert_with(|| {
                let mut to = vec![0u32; fw * fh];
                paint(&mut to, fw, base, Some(st), cache, s, glass);
                to
            });
            let t = now.saturating_duration_since(m.since);
            match m.kind {
                Moving::Intro => {
                    let mut pane = [TINT];
                    crate::look::glass::present_at(&mut pane, 1, crate::look::current().glass().opacity, glass, Default::default(), s);
                    firstrun_motion::intro_frame(&mut frame, fw, firstrun_motion::intro_at(t), pane[0], &m.from, to, intro_rows(s), s);
                }
                Moving::Step => firstrun_motion::step_frame(&mut frame, firstrun_motion::step_at(t), &m.from, to),
            }
            let _ = frame.present();
            return;
        }
        if (fw, fh) == (dw, dh) {
            self.scratch = None;
            paint(&mut frame, fw, base, Some(&self.st), &mut self.cache, s, self.glass);
            let _ = frame.present();
            return;
        }
        // Any other size (a scale change before the window is resized
        // back, a window manager's say): the design, clipped, on its
        // own dark, never an undrawn buffer.
        // One scratch frame, kept while the size stays odd.
        let full = self.scratch.get_or_insert_with(Vec::new);
        full.clear();
        full.extend_from_slice(base);
        let mut dev = Pixels::new(full, dw, dh);
        draw(&mut snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (W, H)), &self.st, &mut self.cache);
        copy_clipped(full, (dw, dh), &mut frame, fw, fh);
        let (opaque, dense) = present_faces(&self.st);
        let faces = crate::look::glass::Faces { opaque: &opaque, dense: &dense };
        crate::look::glass::present_at(&mut frame, fw, crate::look::current().glass().opacity, self.glass, faces, s);
        let _ = frame.present();
    }
}

/// What presents denser than Welcome's glass, as in Settings: the controls with a face
/// (opaque: the main button, the quiet buttons and step 2's dark keycaps, so they never take
/// the desktop's colour), then the step's groups (denser glass: step 2's Print Screen card,
/// step 3's tray strip). The light keys of step 1 are bright enough to go opaque by
/// themselves; words, the step labels, Skip and Close stay glass.
fn present_faces(st: &State) -> (Vec<crate::look::glass::Opaque>, Vec<crate::look::glass::Opaque>) {
    use crate::look::spectral::snap::radius::CONTROL;
    let face = |r: (i32, i32, i32, i32), radius: f32| (r.0, r.1, r.2, r.3, radius);
    let mut opaque = vec![face(footer_buttons(st.step).0, CONTROL)];
    let tile = match st.step {
        0 => {
            let (change, page) = step1_buttons(st);
            opaque.push(face(change, CONTROL));
            opaque.extend(page.map(|r| face(r, CONTROL)));
            None
        }
        1 => {
            let (caps, change) = step2_keys(st);
            opaque.extend(caps.into_iter().map(|(_, r)| face(r, crate::look::radius::KEY)));
            opaque.push(face(change, CONTROL));
            let (key, ch) = hold_rects(st);
            opaque.push(face(key, crate::look::radius::KEY));
            opaque.push(face(ch, CONTROL));
            let card = step2_card(st);
            opaque.extend(card.and_then(|(_, b)| b).map(|r| face(r, CONTROL)));
            card.map(|(c, _)| c)
        }
        _ => {
            opaque.push(face(open_folder_rect(st), CONTROL));
            Some(tray_strip_rect())
        }
    };
    let dense = tile.map(|r| face(r, crate::look::radius::TILE)).into_iter().collect();
    (opaque, dense)
}

impl FirstRunView {
    /// Minimized: it then counts as hidden.
    pub fn minimized(&self) -> bool { self.window.is_minimized() == Some(true) }
}

impl crate::resources::Resource for FirstRunView {
    fn name(&self) -> &'static str { "Welcome" }

    fn bytes(&self) -> usize {
        let d = self.dpi.device();
        let base = if self.base.is_kept() { (d.width * d.height) as usize * 4 } else { 0 };
        let moving = self.motion.as_ref().map_or(0, |m| (m.from.len() + m.to.as_ref().map_or(0, Vec::len)) * 4);
        self.cache.bytes() + self.surface.bytes() + base + moving + self.scratch.as_ref().map_or(0, |s| s.capacity() * 4)
    }

    /// Minimized, its sprites, base layer, scratch frame and surface go;
    /// the next frame makes them again.
    fn trim(&mut self, _level: crate::resources::Trim) -> crate::resources::Trimmed {
        let freed = self.bytes();
        self.cache = Sprites::default();
        self.base.free();
        self.scratch = None;
        self.motion = None;
        self.surface.free();
        crate::resources::Trimmed::Freed(freed)
    }
}

// ── drawing ─────────────────────────────────────────────────────────────────

/// The design `full` (`size` device pixels) into a `fw` x `fh` frame: its
/// top left kept, clipped, and the rest the window's dark.
fn copy_clipped(full: &[u32], size: (usize, usize), frame: &mut [u32], fw: usize, fh: usize) {
    frame.fill(TINT);
    let (cw, ch) = (fw.min(size.0), fh.min(size.1));
    for y in 0..ch {
        frame[y * fw..y * fw + cw].copy_from_slice(&full[y * size.0..y * size.0 + cw]);
    }
}

fn white_a(out: &mut dyn PixelWriter, x: i32, y: i32, a: f32) {
    if a <= 0.0005 { return; }
    let u = out.read(x, y);
    out.put(x, y, mix(u, 0xFFFFFF, (a.min(1.0) * 255.0).round() as u32));
}

/// White at `k` times `m`'s coverage over `out`, the mask's top left at the
/// logical `(x, y)`: per device pixel on a scaled frame (`m` made at its
/// scale), so it lies over what is drawn without flattening it.
fn white_mask(out: &mut dyn PixelWriter, m: &Mask, x: i32, y: i32, k: f32) {
    let drawn = snapflare_core::pixels::on_device(out, |dev, s, o| {
        let (dx, dy) = (o.0 + snapflare_core::dpi::to_device(x as f32, s), o.1 + snapflare_core::dpi::to_device(y as f32, s));
        let (fw, fh) = dev.size();
        for my in 0..m.h as i32 { for mx in 0..m.w as i32 {
            let (px, py) = (dx + mx, dy + my);
            if px < 0 || py < 0 || px >= fw || py >= fh { continue; }
            white_a(dev, px, py, m.a[(my * m.w as i32 + mx) as usize] * k);
        } }
    });
    if drawn.is_some() { return; }
    for my in 0..m.h as i32 { for mx in 0..m.w as i32 { white_a(out, x + mx, y + my, m.a[(my * m.w as i32 + mx) as usize] * k); } }
}

/// The frame's light: full along its top (under the window's own light,
/// so there is one light, not a second from the bottom right), fading down
/// and a little toward the sides.
fn head(x: f32, y: f32) -> f32 {
    let (fx, fy, fw, fh) = (FRAME.0 as f32, FRAME.1 as f32, FRAME.2 as f32, FRAME.3 as f32);
    let t = 0.8 * ((y - fy) / fh) + 0.2 * (2.0 * (x - fx) / fw - 1.0).abs();
    let stops = [(0.0, 1.0), (0.28, 0.75), (0.62, 0.12), (1.0, 0.0)];
    let t = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        if t <= w[1].0 { return w[0].1 + (w[1].1 - w[0].1) * (t - w[0].0) / (w[1].0 - w[0].0); }
    }
    0.0
}

/// A square-cornered stroke `sw` wide, centred on the selection's frame line
/// (the 1 px line one pixel outside `FRAME`, as the capture overlay draws
/// it) moved by `(dx, dy)`, in a mask of the region `reg` (device pixels:
/// its origin and size), all at `k` device pixels per logical pixel.
fn frame_ring(reg: (i32, i32, usize, usize), sw: f32, dx: f32, dy: f32, k: f32) -> Mask {
    let (rx, ry, rw, rh) = reg;
    // The line's pixel middles: half a pixel outside the frame's box.
    let (fx, fy) = ((FRAME.0 as f32 - 0.5 + dx) * k - rx as f32, (FRAME.1 as f32 - 0.5 + dy) * k - ry as f32);
    let (fw, fh, sw) = ((FRAME.2 as f32 + 1.0) * k, (FRAME.3 as f32 + 1.0) * k, sw * k);
    let outer = Mask::rrect(rw, rh, (fx - sw / 2.0, fy - sw / 2.0, fw + sw, fh + sw), 0.0);
    let inner = Mask::rrect(rw, rh, (fx + sw / 2.0, fy + sw / 2.0, fw - sw, fh - sw), 0.0);
    outer.minus(&inner)
}

/// The static picture at `s`, `d(W)` by `d(H)` device pixels: the smoked
/// glass lit at its most expressive (Spectral's Onboarding light: its spill,
/// the grain in that light only, the bevels and their fringe), a soft mist
/// and floor light with no grain, and a capture selection drawn as the
/// overlay draws one (its dotted metal line, handles and size readout) in
/// the light's haze and glow. Worked per device pixel at its logical place.
pub(crate) fn base_layer(s: f32) -> Vec<u32> { base_layer_counted(s).0 }

/// [`base_layer`] with what its scaled writer counted (sprites made for
/// another scale, pixels read back through logical blocks): both 0.
fn base_layer_counted(s: f32) -> (Vec<u32>, (u64, u64)) {
    let d = |v: i32| snapflare_core::dpi::to_device(v as f32, s);
    let (dw, dh) = (d(W), d(H));
    let mut buf = vec![0u32; (dw * dh) as usize];
    let mut out = Pixels::new(&mut buf, dw as usize, dh as usize);
    let field = crate::look::base::LightField::new(dw as u32, dh as u32, s, crate::look::base::Expression::Onboarding);
    field.draw(&mut out, TINT);
    for y in 0..dh {
        for x in 0..dw {
            let (u, v) = (x as f32 / s / W as f32, y as f32 / s / H as f32);
            // Mist: radial at (0.3, 0.28), r 0.62 of the box, 7 % white.
            let d1 = ((u - 0.3).powi(2) + (v - 0.28).powi(2)).sqrt() / 0.62;
            let mut a = 0.07 * (1.0 - d1).max(0.0);
            // Floor: radial at (0.5, 1.15), r 0.75, 4 %.
            let d2 = ((u - 0.5).powi(2) + (v - 1.15).powi(2)).sqrt() / 0.75;
            a += 0.04 * (1.0 - d2).max(0.0);
            white_a(&mut out, x, y, a);
        }
    }
    // The frame's region with room for the haze, in device pixels.
    let lreg = (FRAME.0 - 80, FRAME.1 - 80, FRAME.2 + 160, FRAME.3 + 160);
    let reg = (d(lreg.0), d(lreg.1), d(lreg.2) as usize, d(lreg.3) as usize);
    // The head gradient at a device pixel's logical middle.
    let shade = |x: i32, y: i32| head((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
    let put_mask = |out: &mut Pixels, m: &Mask, k: f32, shaded: bool| {
        for my in 0..reg.3 {
            for mx in 0..reg.2 {
                let a = m.a[my * reg.2 + mx];
                if a <= 0.001 { continue; }
                let (x, y) = (reg.0 + mx as i32, reg.1 + my as i32);
                if x < 0 || y < 0 || x >= dw || y >= dh { continue; }
                let sh = if shaded { shade(x, y) } else { 1.0 };
                white_a(out, x, y, (a * k * sh).min(1.0));
            }
        }
    };
    // Fill 1.5 %, square like the selection it pictures.
    let fill = Mask::rrect(reg.2, reg.3, ((FRAME.0 - lreg.0) as f32 * s, (FRAME.1 - lreg.1) as f32 * s, FRAME.2 as f32 * s, FRAME.3 as f32 * s), 0.0);
    put_mask(&mut out, &fill, 0.015, false);
    // The light on the frame: the haze (44 px stroke, blur 22) and the soft
    // glow (6 px, blur 3), under the head gradient.
    let (haze, glow) = (frame_ring(reg, 44.0, 0.0, 0.0, s).blurred(22.0 * s), frame_ring(reg, 6.0, 0.0, 0.0, s).blurred(3.0 * s));
    put_mask(&mut out, &haze, 0.24, true);
    put_mask(&mut out, &glow, 0.5, true);
    // Its grain, as the window's own light lays Spectral's (Onboarding's
    // strength and density): each speck as likely and as strong as the frame
    // light is there against the light's head (its intensity, as the
    // window's spill measures its own), so it is full in the bright haze and
    // gone where it fades (Brandon 2026-11-28: no grain in the light). Laid
    // before the selection, the words and the keys, which stay smooth over it.
    let (m, _) = crate::look::base::Expression::Onboarding.material(W as f32);
    let light: Vec<f32> = (0..reg.2 * reg.3).map(|i| {
        let (x, y) = (reg.0 + (i % reg.2) as i32, reg.1 + (i / reg.2) as i32);
        let sh = shade(x, y);
        let (h, g) = ((haze.a[i] * 0.24 * sh).min(1.0), (glow.a[i] * 0.5 * sh).min(1.0));
        1.0 - (1.0 - h) * (1.0 - g)
    }).collect();
    let peak = m.light.intensity;
    for (i, l) in light.iter().enumerate() {
        let (x, y) = (reg.0 + (i % reg.2) as i32, reg.1 + (i / reg.2) as i32);
        if peak <= 0.0 || x < 0 || y < 0 || x >= dw || y >= dh { continue; }
        if let Some(s) = crate::look::grain::speck_at(x as u32, y as u32, l / peak, &m) {
            let under = out.read(x, y);
            out.put(x, y, mix(under, if s.light { 0xFFFFFF } else { 0x000000 }, (s.alpha * 255.0).round() as u32));
        }
    }
    // The light splitting where it is strongest: a faint cyan line a pixel
    // and a half down and right of the frame line and a magenta one as far
    // up and left (Spectral's dispersion, white dominant, never a rainbow),
    // under the head gradient so the colour fades with the light (Brandon
    // 2026-11-28: the fringe belongs to the light). Each lies a pixel and a
    // half off the line, so the line, its handles and the readout, drawn
    // after, stay the selection's own colourless metal.
    for (ring, colour) in [(frame_ring(reg, 1.0, 1.5, 1.5, s), crate::look::spectral::FRINGE[0]),
                           (frame_ring(reg, 1.0, -1.5, -1.5, s), crate::look::spectral::FRINGE[2])] {
        for (i, a) in ring.a.iter().enumerate() {
            if *a <= 0.001 { continue; }
            let (x, y) = (reg.0 + (i % reg.2) as i32, reg.1 + (i / reg.2) as i32);
            if x < 0 || y < 0 || x >= dw || y >= dh { continue; }
            let k = (a * 0.2 * shade(x, y)).min(1.0);
            let under = out.read(x, y);
            out.put(x, y, mix(under, colour, (k * 255.0) as u32));
        }
    }
    // The selection itself, as the capture overlay draws one over a picture
    // (Brandon 2026-11-28: the picture showed rounded corners and a dot off
    // the corner the real selection never has): its 1 px dotted metal line
    // with square corners, its handles each centred on its point, and the
    // size readout outside the box's top, flush with the line.
    let mut scaled = snapflare_core::pixels::Scaled::at(&mut out, s, (0, 0), (W, H));
    let sel = (FRAME.0, FRAME.1, FRAME.0 + FRAME.2, FRAME.1 + FRAME.3);
    crate::editor::glass::draw_selection(&mut scaled, sel, true, true);
    let (_, ch) = crate::editor::glass::chip_size(FRAME.2 as u32, FRAME.3 as u32);
    // Its left edge on the line's own device column, as the overlay lays it.
    {
        use crate::editor::glass::{draw_chip_px, hair_px, on_frame, td};
        on_frame(&mut scaled, |dev, s, o| {
            let at = (o.0 + td(FRAME.0, s) - hair_px(s), o.1 + td(FRAME.1, s) - td(CHIP_GAP, s) - td(ch, s));
            draw_chip_px(dev, at, FRAME.2 as u32, FRAME.3 as u32, s);
        });
    }
    // The window's edge is DWM's ring and the light's bevels.
    let counts = scaled.counts();
    drop(scaled);
    drop(out);
    (buf, counts)
}

fn out_fill(out: &mut dyn PixelWriter, c: u32) {
    let (w, h) = out.size();
    for y in 0..h { out.fill_run(0, w, y, c); }
}

fn put(out: &mut dyn PixelWriter, x: f32, top: i32, s: &str, style: Style, color: u32) -> f32 {
    x + ui::draw_top(out, x, top, s, style, color, Curve::Light)
}

fn centered_line(out: &mut dyn PixelWriter, top: i32, s: &str, style: Style, color: u32) {
    put(out, ((W as f32 - ui::width(s, style)) / 2.0).round(), top, s, style, color);
}

fn draw(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites) {
    let look = st.look();
    hero(out, st);
    match st.step {
        0 => step1(out, st, cache, look),
        1 => step2(out, st, cache, look),
        _ => step3(out, st, cache, look),
    }
    footer(out, st, cache, look);
    // Close.
    if st.hover == Some(Hit::Close) {
        let slab = widgets::sprite(cache, WKey::Slab { w: CLOSE.2, h: CLOSE.3 }, look);
        lp::blit(out, &slab, CLOSE.0, CLOSE.1, 1.0);
    }
    let mut m = Mask::new_at(12, 12, out.scale());
    strip::stroke(&mut m, (2.5, 2.5), (9.5, 9.5), 1.4);
    strip::stroke(&mut m, (9.5, 2.5), (2.5, 9.5), 1.4);
    icon::blit_mask(out, &m, CLOSE.0 + 10, CLOSE.1 + 10, if st.hover == Some(Hit::Close) { text::PRIMARY } else { text::CAPTION });
    // The keyboard focus.
    if st.focus_visible {
        if let Some(r) = st.focus.and_then(|f| hits(st).into_iter().find(|(h, _)| *h == f)).map(|(_, r)| r) {
            let ring = widgets::sprite(cache, WKey::FocusRing { w: r.2, h: r.3, r: 6 }, look);
            lp::blit(out, &ring, r.0, r.1, 1.0);
        }
    }
}

/// The mark, the step's title and line, centered in the frame.
fn hero(out: &mut dyn PixelWriter, st: &State) {
    let (title, sub) = match st.step {
        0 => ("Welcome to Snapflare", "Capture, mark up and paste, in a couple of seconds."),
        1 => ("Your shortcut", "Change it now, or any time in Settings."),
        _ => ("Find it in the tray", "Snapflare keeps running there, out of your way."),
    };
    let ts = Style::new(40.0, Weight::Bold).tracked(-0.03);
    let ss = Style::new(15.0, Weight::Regular);
    let (th, sh) = (ui::line_height(ts) as i32, ui::line_height(ss) as i32);
    let total = 84 - 6 + 14 + th + 14 + sh;
    let top = FRAME.1 + (FRAME.3 - total) / 2;
    // The mark's drop shadow, then the mark.
    let k = out.scale();
    let mut shadow = Mask::new_at(120, 120, k);
    icon::disc(&mut shadow, 60.0, 66.0, 34.0);
    let shadow = shadow.blurred(9.0 * k);
    let mut sp = Sprite::new_like(&shadow, 0, 0);
    sp.paint(&shadow, &|_, _| Rgba::black(0.6));
    lp::blit(out, &sp, W / 2 - 60, top - 18, 1.0);
    lp::blit(out, strip::logo_at(84, k), (W - 84) / 2, top, 1.0);
    centered_line(out, top + 84 - 6 + 14, title, ts, text::PRIMARY);
    centered_line(out, top + 84 - 6 + 14 + th + 14, sub, ss, text::SUBLINE);
}

/// A light keycap (the board's Print Screen key): `w` wide, its label at
/// the top left, the capture mark at the bottom right on the main key.
fn light_key(out: &mut dyn PixelWriter, x: i32, y: i32, w: i32, h: i32, label: &str, main: bool) {
    // The floor glow under it (sampled at each device pixel's logical place).
    let k = out.scale();
    let mut fl = Mask::new_at((w + 20) as usize, 40, k);
    let (flw, flh) = (fl.w, fl.h);
    for my in 0..flh { for mx in 0..flw {
        let (lx, ly) = (mx as f32 / k, my as f32 / k);
        let (dx, dy) = ((lx - (w + 20) as f32 / 2.0) / ((w - 12) as f32 / 2.0), (ly - 20.0) / 11.0);
        fl.a[my * flw + mx] = (1.0 - (dx * dx + dy * dy).sqrt()).max(0.0) * 0.10;
    } }
    let mut sp = Sprite::new_like(&fl, 0, 0);
    sp.paint(&fl, &|_, _| Rgba::white(1.0));
    lp::blit(out, &sp, x - 10, y + h - 14 + 11 - 20, 1.0);
    let mut body = BoxSpec::new(w as f32, h as f32, 13.0, Rgba::hex(0xB9B9C0), Rgba::hex(0x8C8C94)).at(k);
    body.drop = Some((14, 28.0, Rgba::black(0.6)));
    body.drop2 = Some((2, 0.0, Rgba::black(0.5)));
    lp::blit(out, &body.render(), x, y, 1.0);
    let mut face = BoxSpec::new((w - 10) as f32, (h - 14) as f32, 10.0, Rgba::hex(0xFFFFFF), Rgba::hex(0xE6E6EA)).at(k);
    face.inset_top = Some(Rgba::white(1.0));
    face.inset_bottom = Some(Rgba::black(0.08));
    lp::blit(out, &face.render(), x + 5, y + 3, 1.0);
    let ls = Style::new(if main { 13.0 } else { 12.0 }, Weight::SemiBold).tracked(-0.01);
    ui::draw_top(out, (x + 15) as f32, y + 11, label, ls, 0x17171B, Curve::Linear);
    if main {
        icon::blit_mask(out, &icon::mask_at(Icon::Capture, 16, k), x + w - 5 - 9 - 17, y + h - 11 - 7 - 17, 0x6B6B73);
    }
}

/// Step 1's light keys: each word and its rect, centered on one baseline,
/// modifiers a size smaller.
fn step1_keys(st: &State) -> Vec<(String, (i32, i32, i32, i32))> {
    let words = if listening_shortcut(st) { vec!["Press keys".to_owned()] } else { chord(&st.settings) };
    let sizes: Vec<(i32, i32)> = words.iter().map(|w| {
        if is_modifier_word(w) { ((ui::width(w, Style::new(12.0, Weight::SemiBold)).ceil() as i32 + 34).max(64), 60) }
        else { ((ui::width(w, Style::new(13.0, Weight::SemiBold)).ceil() as i32 + 44).max(86), 76) }
    }).collect();
    let total: i32 = sizes.iter().map(|s| s.0).sum::<i32>() + 12 * (sizes.len() as i32 - 1);
    let mut x = (W - total) / 2;
    words.into_iter().zip(sizes).map(|(w, (kw, kh))| {
        let r = (x, LOWER_Y + 76 - kh, kw, kh);
        x += kw + 12;
        (w, r)
    }).collect()
}

fn step1(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look) {
    // The chord as light keys, modifiers a size smaller, centered.
    for (w, r) in step1_keys(st) {
        light_key(out, r.0, r.1, r.2, r.3, &w, !is_modifier_word(&w));
        if listening_shortcut(st) { ring(out, r, 3, 16.0); }
    }
    let s = Style::new(14.0, Weight::Regular);
    let line_top = LOWER_Y + 76 + 14;
    // Why the last keys were refused, while it listens and after; else, while
    // it listens, what to do; else what the shortcut is for.
    let (a, b, color) = match &st.listen_message {
        Some(m) => (m.clone(), String::new(), look.scheme.warn()),
        None if listening_shortcut(st) => ("Press the keys you want. Esc keeps the ones you have.".into(), String::new(), text::SUBLINE),
        None => step1_line(st),
    };
    if b.is_empty() {
        centered_line(out, line_top, &a, s, color);
    } else {
        // "Press <keys> to take your first capture", the keys brighter.
        let (keys, rest) = b.split_once('|').unwrap_or((&b, ""));
        let ks = Style::new(14.0, Weight::Medium);
        let w = ui::width(&a, s) + ui::width(keys, ks) + ui::width(" ", s) + ui::width(rest, s);
        let mut x = ((W as f32 - w) / 2.0).round();
        x = put(out, x, line_top, &a, s, text::SUBLINE);
        x = put(out, x, line_top, keys, ks, text::PRIMARY);
        x += ui::width(" ", s);
        put(out, x, line_top, rest, s, text::SUBLINE);
    }
    let (change, page) = step1_buttons(st);
    ghost(out, cache, look, change, step1_change_word(st), matches!(st.hover, Some(Hit::Change | Hit::Keys)));
    if let Some(r) = page {
        let page = st.system_page.expect("a button only with a page");
        ghost(out, cache, look, r, page.button, st.hover == Some(Hit::SystemPage));
    }
    // A quiet line of the footer's, midway between the step labels and Skip
    // and on their line: another matter than the shortcut above it. The last
    // step says it whole.
    let (last, skip) = (step_labels()[2].1, footer_buttons(0).1.expect("step 1 has Skip"));
    let (from, to) = (last.0 + last.2, skip.0 + 14);
    let (line, ts) = (tray_short_line(st), Style::new(12.0, Weight::Regular));
    let x = (from as f32 + ((to - from) as f32 - ui::width(line, ts)) / 2.0).round();
    put(out, x, last.1, line, ts, text::CAPTION);
}

/// Where Snapflare is, for someone who skips the rest.
fn tray_short_line(st: &State) -> &'static str {
    match std::env::consts::OS {
        "windows" => "Snapflare lives in your tray, behind the ^ arrow.",
        "macos" => "Snapflare lives in the menu bar at the top right.",
        _ if st.wayland => "Your desktop decides the final capture key.",
        _ => "Snapflare lives in your tray.",
    }
}

fn tray_hint_line(st: &State) -> &'static str {
    match std::env::consts::OS {
        "windows" => "Snapflare lives in your tray. New tray icons hide behind the ^ arrow, so drag it onto the taskbar to keep it in view.",
        "macos" => "Snapflare lives in the menu bar at the top right. It has no Dock icon.",
        _ if st.wayland => "Snapflare lives in your tray. Your desktop decides the final capture key.",
        _ => "Snapflare lives in your tray. GNOME shows it with the AppIndicator extension.",
    }
}

fn ghost(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, r: (i32, i32, i32, i32), word: &str, hover: bool) {
    let g = widgets::sprite(cache, WKey::Ghost { w: r.2, h: r.3, state: if hover { WState::Hover } else { WState::Rest } }, look);
    lp::blit(out, &g, r.0, r.1, 1.0);
    let s = Style::new(12.5, Weight::Medium);
    let tw = ui::width(word, s);
    ui::draw_top(out, r.0 as f32 + ((r.2 as f32 - tw) / 2.0).round(), r.1 + ((r.3 as f32 - ui::line_height(s)) / 2.0).round() as i32, word, s, text::GHOST, Curve::Light);
}

/// A hairline ring around the face `face`, `grow` out from it (from the
/// face's device box, so the gap is even at any scale).
fn ring(out: &mut dyn PixelWriter, face: (i32, i32, i32, i32), grow: i32, radius: f32) {
    lp::ring_around(out, face, grow, radius, Rgba::white(0.9));
}

fn step2(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look) {
    let listening_key = st.listening == Some(Target::Shortcut(HotkeyAction::Capture));
    let (caps, change) = step2_keys(st);
    let ks = Style::new(12.0, Weight::Medium);
    for (w, r) in &caps {
        let k = widgets::sprite(cache, WKey::Key { w: r.2, h: r.3, small: false }, look);
        lp::blit(out, &k, r.0, r.1, 1.0);
        let tw = ui::width(w, ks);
        ui::draw_top(out, r.0 as f32 + ((r.2 as f32 - tw) / 2.0).round(), r.1 + ((25.0 - ui::line_height(ks)) / 2.0).round() as i32, w, ks, text::KEY, Curve::Light);
    }
    if listening_key {
        if let (Some(f), Some(l)) = (caps.first(), caps.last()) { ring(out, (f.1 .0, f.1 .1, l.1 .0 + l.1 .2 - f.1 .0, 26), 3, 7.0); }
    }
    ghost(out, cache, look, change, change_word(st), matches!(st.hover, Some(Hit::Change | Hit::Keys)));
    // The hold line.
    let (key, ch) = hold_rects(st);
    let ss = Style::new(12.5, Weight::Regular);
    let hold_x = key.0 - 6 - ui::width("Hold", ss).ceil() as i32;
    put(out, hold_x as f32, key.1 + 1, "Hold", ss, text::CAPTION);
    let k = widgets::sprite(cache, WKey::Key { w: key.2, h: key.3, small: true }, look);
    lp::blit(out, &k, key.0, key.1, 1.0);
    let hs = Style::new(11.0, Weight::Medium);
    let word = hold_word(st);
    let tw = ui::width(&word, hs);
    ui::draw_top(out, key.0 as f32 + ((key.2 as f32 - tw) / 2.0).round(), key.1 + ((17.0 - ui::line_height(hs)) / 2.0).round() as i32, &word, hs, text::SMALL_KEY, Curve::Light);
    if st.listening == Some(Target::Hold(Hold::Capture)) { ring(out, key, 1, 5.0); }
    put(out, (key.0 + key.2 + 6) as f32, key.1 + 1, hold_tail(st), ss, text::CAPTION);
    let hw = if st.listening == Some(Target::Hold(Hold::Capture)) { "Cancel" } else { "Change" };
    ghost(out, cache, look, ch, hw, st.hover == Some(Hit::HoldChange));
    // The Print Screen card.
    if let Some((card, btn)) = step2_card(st) {
        let t = widgets::sprite(cache, WKey::Tile { w: card.2, h: card.3, on: TINT }, look);
        lp::blit(out, &t, card.0, card.1, 1.0);
        let (line, _, color) = step1_line(st);
        let s = Style::new(13.0, Weight::Medium);
        let room = btn.map_or(card.2 - 32, |b| b.0 - card.0 - 32) as f32;
        put(out, (card.0 + 16) as f32, card.1 + ((card.3 as f32 - ui::line_height(s)) / 2.0).round() as i32, &ui::fit_end(&line, s, room), s, color);
        if let (Some(b), Some(page)) = (btn, st.system_page) { ghost(out, cache, look, b, page.button, st.hover == Some(Hit::SystemPage)); }
    }
    // The rows' message: a refusal while listening, or the system's. It
    // sits under the hold line, or under the card when there is one.
    // A refusal whose cause the card already names isn't said twice.
    let msg = st.listen_message.clone()
        .or_else(|| (st.refused && step2_card(st).is_none()).then(|| "Another app or Windows has this shortcut. Pick another.".to_owned()));
    if let Some(m) = msg {
        let top = if step2_card(st).is_some() { LOWER_Y + 150 } else { LOWER_Y + 76 };
        centered_line(out, top, &m, Style::new(12.5, Weight::Regular), look.scheme.warn());
    }
}

/// Step 3's tray strip.
fn tray_strip_rect() -> (i32, i32, i32, i32) { (FRAME.0, LOWER_Y, FRAME.2, 44) }

/// A drawn strip of this OS's tray area with Snapflare's mark lit.
fn tray_strip(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look) {
    let r = tray_strip_rect();
    let t = widgets::sprite(cache, WKey::Tile { w: r.2, h: r.3, on: TINT }, look);
    lp::blit(out, &t, r.0, r.1, 1.0);
    let small = Style::new(12.0, Weight::Regular).tabular();
    let mark_at;
    match std::env::consts::OS {
        "macos" => {
            put(out, (r.0 + 16) as f32, r.1 + 13, "Finder   File   Edit   View", small, text::HINT);
            put(out, (r.0 + r.2 - 16) as f32 - ui::width("Fri 9:41", small), r.1 + 13, "Fri 9:41", small, text::CAPTION);
            mark_at = (r.0 + r.2 - 16 - ui::width("Fri 9:41", small) as i32 - 34, r.1 + 11);
        }
        "windows" => {
            // The ^ that opens the hidden icons, a few icons, the clock.
            let mut m = Mask::new_at(12, 12, out.scale());
            strip::stroke(&mut m, (2.5, 8.0), (6.0, 4.0), 1.4);
            strip::stroke(&mut m, (6.0, 4.0), (9.5, 8.0), 1.4);
            icon::blit_mask(out, &m, r.0 + r.2 - 150, r.1 + 16, text::CAPTION);
            put(out, (r.0 + r.2 - 16) as f32 - ui::width("9:41 AM", small), r.1 + 13, "9:41 AM", small, text::CAPTION);
            mark_at = (r.0 + r.2 - 120, r.1 + 11);
        }
        _ => {
            put(out, (r.0 + 16) as f32, r.1 + 13, "Activities", small, text::HINT);
            put(out, (r.0 + r.2 - 16) as f32 - ui::width("9:41", small), r.1 + 13, "9:41", small, text::CAPTION);
            mark_at = (r.0 + r.2 - 16 - ui::width("9:41", small) as i32 - 34, r.1 + 11);
        }
    }
    // The mark, lit.
    let k = out.scale();
    let mut glow = Mask::new_at(48, 48, k);
    icon::disc(&mut glow, 24.0, 24.0, 14.0);
    let glow = glow.blurred(5.0 * k);
    white_mask(out, &glow, mark_at.0 - 13, mark_at.1 - 13, 0.30);
    lp::blit(out, strip::logo_at(22, k), mark_at.0, mark_at.1, 1.0);
}

fn step3(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look) {
    tray_strip(out, cache, look);
    centered_line(out, LOWER_Y + 60, tray_hint_line(st), Style::new(13.0, Weight::Regular), text::SUBLINE);
    let r = open_folder_rect(st);
    let s = Style::new(13.0, Weight::Regular);
    let line = saved_line(st);
    put(out, (r.0 - 12) as f32 - ui::width(&line, s), r.1 + ((30.0 - ui::line_height(s)) / 2.0).round() as i32, &line, s, text::CAPTION);
    ghost(out, cache, look, r, "Open folder", st.hover == Some(Hit::OpenFolder));
}

fn footer(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look) {
    let labels = step_labels();
    let line_y = H - 26 - 1;
    lk::lighten(out, 32, line_y, 300, 1, 0.10);
    let lit_end = labels[st.step as usize].1 .0 + labels[st.step as usize].1 .2 + 8;
    // The lit run: brighter toward its head, a hairline (per device pixel on
    // a scaled frame, at its logical place along the run).
    let k = out.scale();
    let mut run = Mask::new_at((lit_end - 32).max(0) as usize, 1, k);
    run.h = lp::hair(k) as usize;
    run.a = vec![0.0; run.w * run.h];
    for x in 0..run.w {
        let lx = if k == 1.0 { x as f32 } else { (x as f32 + 0.5) / k - 0.5 };
        let t = (lx / (lit_end - 32).max(1) as f32).clamp(0.0, 1.0);
        for y in 0..run.h { run.a[y * run.w + x] = 0.05 + 0.95 * t; }
    }
    white_mask(out, &run, 32, line_y, 1.0);
    // The head dot and its glow.
    let mut glow = Mask::new_at(24, 24, k);
    icon::disc(&mut glow, 12.0, 12.0, 6.0);
    let glow = glow.blurred(3.0 * k);
    white_mask(out, &glow, lit_end - 12, line_y - 12, 0.5);
    let mut dot = Mask::new_at(6, 6, k);
    icon::disc(&mut dot, 3.0, 3.0, 3.0);
    icon::blit_mask(out, &dot, lit_end - 3, line_y - 3, 0xFFFFFF);
    for (i, (name, r)) in labels.iter().enumerate() {
        let color = if i as u8 == st.step { text::SELECTED }
            else if (i as u8) < st.step && st.hover == Some(Hit::Step(i as u8)) { text::PRIMARY }
            else if (i as u8) < st.step { text::NAV_IDLE } else { text::STEP_IDLE };
        put(out, r.0 as f32, r.1, name, label_style(), color);
    }
    let (prim, skip) = footer_buttons(st.step);
    if let Some(s) = skip {
        let ss = Style::new(13.0, Weight::Medium);
        let color = if st.hover == Some(Hit::Skip) { text::PRIMARY } else { text::CAPTION };
        put(out, s.0 as f32 + 14.0, s.1 + ((40.0 - ui::line_height(ss)) / 2.0).round() as i32, "Skip for now", ss, color);
    }
    let state = if st.hover == Some(Hit::Primary) { WState::Hover } else { WState::Rest };
    let b = widgets::sprite(cache, WKey::White { w: prim.2, h: prim.3, state }, look);
    lp::blit(out, &b, prim.0, prim.1, 1.0);
    let ps = primary_style();
    ui::draw_top(out, (prim.0 + 18) as f32, prim.1 + ((40.0 - ui::line_height(ps)) / 2.0).round() as i32, primary_label(st.step), ps, look.scheme.on_white(), Curve::Linear);
    // The arrow tile.
    let tile = (prim.0 + prim.2 - 6 - 28, prim.1 + 6, 28, 28);
    let dark = Rgba::hex(crate::look::spectral::SURFACE);
    let t = BoxSpec::new(28.0, 28.0, 5.0, dark, dark).at(k).render();
    lp::blit(out, &t, tile.0, tile.1, 1.0);
    let mut arrow = Mask::new_at(14, 14, k);
    strip::stroke(&mut arrow, (2.5, 7.0), (11.5, 7.0), 1.7);
    strip::stroke(&mut arrow, (8.0, 3.5), (11.5, 7.0), 1.7);
    strip::stroke(&mut arrow, (11.5, 7.0), (8.0, 10.5), 1.7);
    icon::blit_mask(out, &arrow, tile.0 + 7, tile.1 + 7, crate::look::spectral::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(step: u8) -> State {
        State {
            step, settings: AppSettings::default(), folder: "C:\\Users\\you\\Pictures\\Snapflare".into(), wayland: false,
            hover: None, focus: None, focus_visible: false, listening: None, listen_message: None,
            takes: false, rival: None, system_page: crate::system_shortcuts::page(), refused: false,
        }
    }

    /// Every step drawn over the base layer, pixel for pixel as before the
    /// grain and the logos were built in.
    #[test]
    fn welcome_keeps_its_golden_pixels() {
        let base = base_layer(1.0);
        let got: Vec<u64> = (0..3).map(|step| {
            let st = State { system_page: None, ..state(step) };
            let mut buf = base.clone();
            draw(&mut Pixels::new(&mut buf, W as usize, H as usize), &st, &mut Sprites::default());
            crate::look::fingerprint(&buf)
        }).collect();
        // Retaken 2026-11-29 for the white button's new edge (clean silver turning spectral
        // at the top right corner); the base layer is unchanged. Step 1 again the same day, for
        // its Change shortcut button and the tray line in the footer.
        assert_eq!((crate::look::fingerprint(&base), got), (18032046326500936314u64, vec![7833566220082457751u64, 9540627754371696964, 8785827925889574312]), "Welcome's pixels changed");
    }

    /// Every step, hovered and focused, at 150 % (Brandon's) and 175 % (a
    /// fraction that rounds both ways): made at the window's scale, nothing
    /// blended through logical blocks, the picture the size of the window.
    #[test]
    fn every_step_draws_at_every_scale() {
        for s in [1.5f32, 1.75] {
            let (base, counts) = base_layer_counted(s);
            // Its pictured selection and size readout too: drawn on the device
            // frame at full resolution, nothing blended through blocks.
            assert_eq!(counts, (0, 0), "the picture's selection at {s}");
            let (dw, dh) = (snapflare_core::dpi::to_device(W as f32, s) as usize, snapflare_core::dpi::to_device(H as f32, s) as usize);
            assert_eq!(base.len(), dw * dh, "the picture at {s}");
            let mut cache = Sprites::default();
            cache.set_scale(s);
            for step in 0..3u8 {
                for (hover, focus) in [(None, None), (Some(Hit::Primary), Some(Hit::Primary)), (Some(Hit::Close), None)] {
                    let st = State { hover, focus, focus_visible: focus.is_some(), ..state(step) };
                    let mut buf = base.clone();
                    let mut dev = Pixels::new(&mut buf, dw, dh);
                    let mut out = snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (W, H));
                    draw(&mut out, &st, &mut cache);
                    assert_eq!(out.counts(), (0, 0), "step {step} at {s} ({hover:?})");
                }
            }
        }
    }

    #[test]
    fn every_step_lays_out_inside_the_window_and_clear_of_the_footer() {
        for step in 0..3 {
            let st = state(step);
            for (h, r) in hits(&st) {
                assert!(r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= W && r.1 + r.3 <= H, "{h:?} at {r:?}");
                if !matches!(h, Hit::Primary | Hit::Skip | Hit::Step(_) | Hit::Close) {
                    assert!(r.1 + r.3 <= step_labels()[0].1 .1 - 8, "{h:?} runs into the footer");
                }
            }
        }
    }

    #[test]
    fn the_worst_chord_fits_the_hero_width() {
        let mut st = state(0);
        st.settings.set_hotkey_for(HotkeyAction::Capture, Some(snapflare_core::Hotkey {
            modifiers: snapflare_core::Modifiers::CONTROL | snapflare_core::Modifiers::SHIFT | snapflare_core::Modifiers::ALT | snapflare_core::Modifiers::SUPER,
            virtual_key: 0x2C,
        }));
        assert_eq!(chord(&st.settings), ["Ctrl", "Shift", "Alt", "Win", "PrtSc"]);
        // The keys step 1 draws, as it lays them out.
        let keys = step1_keys(&st);
        let (first, last) = (keys[0].1, keys[keys.len() - 1].1);
        assert!(first.0 >= FRAME.0 && last.0 + last.2 <= FRAME.0 + FRAME.2, "{first:?} to {last:?}");
        let (caps, change) = step2_keys(&st);
        assert!(caps[0].1 .0 >= 0 && change.0 + change.2 <= W);
    }

    #[test]
    fn keys_move_through_the_steps_and_tab_reads_in_order() {
        use winit::keyboard::{Key, NamedKey};
        let named = |k: NamedKey| Key::Named(k);
        let st = state(0);
        assert_eq!(key_do(&st, &named(NamedKey::Enter), false), KeyDo::Activate(Hit::Primary));
        assert_eq!(key_do(&st, &named(NamedKey::Escape), false), KeyDo::Skip);
        assert_eq!(key_do(&st, &named(NamedKey::Backspace), false), KeyDo::Nothing, "nothing before the first step");
        assert_eq!(key_do(&st, &named(NamedKey::ArrowRight), false), KeyDo::Nothing, "Enter moves on, not the arrow");
        let st = state(1);
        assert_eq!(key_do(&st, &named(NamedKey::ArrowLeft), false), KeyDo::Go(0));
        // Tab: the step's controls, the past step, Skip, the primary.
        let order = tab_order(&st);
        assert_eq!(&order[..2], &[Hit::Change, Hit::HoldChange]);
        assert_eq!(&order[order.len() - 3..], &[Hit::Step(0), Hit::Skip, Hit::Primary]);
        assert!(!order.contains(&Hit::HoldKey), "one stop for the hold line");
        assert_eq!(key_do(&st, &named(NamedKey::Tab), false), KeyDo::Focus(Hit::Change));
        assert_eq!(key_do(&st, &named(NamedKey::Tab), true), KeyDo::Focus(Hit::Primary));
        // A shown focus is what Enter presses.
        let focused = State { focus: Some(Hit::HoldChange), focus_visible: true, ..state(1) };
        assert_eq!(key_do(&focused, &named(NamedKey::Enter), false), KeyDo::Activate(Hit::HoldChange));
    }

    /// A click acts where it ends, so the window a click closes is not gone
    /// before the click is over (what is underneath got the rest of it).
    #[test]
    fn a_click_acts_as_the_button_goes_up_on_the_same_control() {
        let st = state(0);
        let skip = footer_buttons(0).1.unwrap();
        let on = (skip.0 + 5, skip.1 + 5);
        assert_eq!(released(&st, Some(Hit::Skip), on), Some(Hit::Skip));
        assert_eq!(released(&st, Some(Hit::Skip), (300, 60)), None, "moved off before letting go");
        assert_eq!(released(&st, None, on), None, "pressed elsewhere");
    }

    /// The shortcut can be changed on the very first step: its keycaps and
    /// its button, and both say it listens.
    #[test]
    fn the_first_step_changes_the_shortcut() {
        let mut st = state(0);
        assert_eq!(step1_change_word(&st), "Change shortcut");
        let (key, change) = (step1_keys(&st)[0].1, step1_buttons(&st).0);
        assert_eq!(hit_at(&st, (key.0 + 10, key.1 + 10)), Some(Hit::Keys));
        assert_eq!(hit_at(&st, (change.0 + 10, change.1 + 10)), Some(Hit::Change));
        assert_eq!(tab_order(&st)[0], Hit::Change);
        assert_eq!(tab_order(&st).iter().filter(|h| matches!(h, Hit::Change | Hit::Keys)).count(), 1, "one stop");
        st.listening = Some(Target::Shortcut(HotkeyAction::Capture));
        assert_eq!(step1_change_word(&st), "Cancel");
        assert_eq!(step1_keys(&st)[0].0, "Press keys");
        assert_eq!(step1_buttons(&st).0, change, "the button stays where it is");
    }

    /// While a Welcome session listens, its keys go to the session first:
    /// the window never sees Esc as Skip then.
    #[test]
    fn welcome_keys_go_to_a_listening_session_first() {
        let src = include_str!("tray_loop/app/dialogs.rs");
        let body = &src[src.find("fn welcome_event").unwrap()..];
        let listen = body.find("listening_window_key(Owner::Welcome").expect("the session hears the keys");
        let window = body.find("v.handle_event(ev)").expect("then the window");
        assert!(listen < window);
        assert!(body[listen..window].contains("return"), "a key the session took stops there");
    }

    #[test]
    fn a_refused_capture_key_says_so_on_step_one() {
        let st = State { refused: true, ..state(0) };
        let (line, rest, color) = step1_line(&st);
        assert!(line.starts_with("Another app or Windows has this shortcut") && rest.is_empty(), "{line}");
        assert_eq!(color, st.look().scheme.warn());
        // A known cause says more than the generic line, and matches its button.
        if st.plain_print_screen() {
            let rival = State { refused: true, rival: Some("Greenshot"), ..state(0) };
            assert!(step1_line(&rival).0.starts_with("Greenshot also wants Print Screen"));
            let taken = State { refused: true, takes: true, ..state(0) };
            assert!(step1_line(&taken).0.starts_with("Windows opens the Snipping Tool"));
            assert_eq!(step1_buttons(&taken).1.is_some(), taken.system_page.is_some());
        }
    }

    #[test]
    fn a_taken_key_says_why_and_offers_the_page_only_where_it_helps() {
        let mut st = state(0);
        assert_eq!(step1_line(&st).0, "Press ");
        st.takes = true;
        assert!(step1_line(&st).0.starts_with("Windows opens the Snipping Tool"));
        assert_eq!(step1_buttons(&st).1.is_some(), st.system_page.is_some());
        st.rival = Some("ShareX");
        assert!(step1_line(&st).0.contains("Windows and ShareX"));
        st.takes = false;
        assert!(step1_line(&st).0.starts_with("ShareX also wants"));
        assert!(step1_buttons(&st).1.is_none(), "nothing to open for a rival tool");
    }

    #[test]
    fn past_steps_are_clickable_and_later_ones_are_not() {
        let st = state(1);
        let h = hits(&st);
        assert!(h.iter().any(|(x, _)| *x == Hit::Step(0)));
        assert!(!h.iter().any(|(x, _)| *x == Hit::Step(2)));
        assert!(footer_buttons(2).1.is_none(), "no Skip on the last step");
    }

    /// Each of the pictured selection's corner handles sits exactly on its corner: along both
    /// diagonals through the corner pixel of the frame line, the metal
    /// runs the same two pixels either way and stops at the third (Brandon 2026-11-28: the dot
    /// sat off the corner).
    #[test]
    fn each_handle_sits_on_its_corner() {
        let base = base_layer(1.0);
        let metal = |x: i32, y: i32| {
            let c = base[(y * W + x) as usize];
            ((c >> 16) & 0xFF).min((c >> 8) & 0xFF).min(c & 0xFF) >= 0xB0
        };
        let (l, t, r, b) = (FRAME.0 - 1, FRAME.1 - 1, FRAME.0 + FRAME.2, FRAME.1 + FRAME.3);
        for (cx, cy) in [(l, t), (r, t), (l, b), (r, b)] {
            for (sx, sy) in [(1, 1), (1, -1)] {
                for d in -2..=2 { assert!(metal(cx + sx * d, cy + sy * d), "({cx}, {cy}) at {d}"); }
                for d in [-3, 3] { assert!(!metal(cx + sx * d, cy + sy * d), "({cx}, {cy}) runs on at {d}"); }
            }
        }
    }

    /// Every control with a face presents opaque, as Settings' do; the words and Close stay
    /// glass.
    #[test]
    fn welcomes_controls_present_opaque() {
        for step in 0..3 {
            let st = State { takes: true, ..state(step) };
            let (opaque, _) = present_faces(&st);
            for (h, r) in hits(&st) {
                let faced = matches!(h, Hit::Primary | Hit::Change | Hit::HoldKey | Hit::HoldChange | Hit::SystemPage | Hit::OpenFolder);
                // Step 2's dark caps too; step 1's light ones are bright enough by themselves.
                let faced = faced || (h == Hit::Keys && step == 1);
                assert_eq!(opaque.iter().any(|f| (f.0, f.1, f.2, f.3) == r), faced, "step {step}: {h:?}");
            }
        }
    }

    /// Every step, and step 2 listening, to `target/renders/welcome-*.png`, and each as the
    /// glass shows it over a dark desktop's acrylic sheet to `welcome-*-shown.png`.
    #[test]
    #[ignore]
    fn welcome_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        let cases = || {
            let mut taken = state(0);
            taken.takes = true;
            let mut listening = state(1);
            listening.listening = Some(Target::Shortcut(HotkeyAction::Capture));
            listening.listen_message = Some("Ctrl+Shift+R is already Record".into());
            let mut hover = state(0);
            hover.hover = Some(Hit::Primary);
            let mut first = state(0);
            first.listening = Some(Target::Shortcut(HotkeyAction::Capture));
            let refused = State { listen_message: Some("Ctrl+Shift+R is already Record".into()), listening: first.listening, ..state(0) };
            let mut chord = state(0);
            chord.settings.set_hotkey_for(HotkeyAction::Capture, Some(snapflare_core::Hotkey {
                modifiers: snapflare_core::Modifiers::CONTROL | snapflare_core::Modifiers::SHIFT, virtual_key: 0x53,
            }));
            [("welcome-1", state(0)), ("welcome-1-taken", taken), ("welcome-1-hover", hover), ("welcome-1-listening", first),
             ("welcome-1-refused", refused), ("welcome-1-chord", chord), ("welcome-2", state(1)),
             ("welcome-2-listening", listening), ("welcome-3", state(2))]
        };
        // At 100 %, and at Brandon's 150 % and 200 % for the polish pass.
        for (s, suffix) in [(1.0f32, ""), (1.5, "@150"), (2.0, "@200")] {
            let base = base_layer(s);
            let (dw, dh) = (snapflare_core::dpi::to_device(W as f32, s) as u32, snapflare_core::dpi::to_device(H as f32, s) as u32);
            let mut cache = Sprites::default();
            cache.set_scale(s);
            for (name, st) in cases() {
                let mut buf = base.clone();
                let mut dev = Pixels::new(&mut buf, dw as usize, dh as usize);
                draw(&mut snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (W, H)), &st, &mut cache);
                let save = |px: &[u32], file: String| {
                    let img = image::RgbImage::from_fn(dw, dh, |x, y| {
                        let c = px[(y * dw + x) as usize];
                        image::Rgb([(c >> 16) as u8, (c >> 8) as u8, c as u8])
                    });
                    img.save(dir.join(file)).unwrap();
                };
                save(&buf, format!("{name}{suffix}.png"));
                let (opaque, dense) = present_faces(&st);
                let faces = crate::look::glass::Faces { opaque: &opaque, dense: &dense };
                crate::look::glass::preview_faces_at(&mut buf, dw as usize, st.look().glass().opacity, 0x363636, faces, s);
                save(&buf, format!("{name}{suffix}-shown.png"));
            }
        }
        // The way in at 150 %, over the same dark sheet, and what one frame costs.
        let s = 1.5f32;
        let (dw, dh) = (snapflare_core::dpi::to_device(W as f32, s) as usize, snapflare_core::dpi::to_device(H as f32, s) as usize);
        let (base, st) = (base_layer(s), state(0));
        let mut cache = Sprites::default();
        cache.set_scale(s);
        let (mut under, mut to, mut out) = (vec![0u32; dw * dh], vec![0u32; dw * dh], vec![0u32; dw * dh]);
        paint(&mut under, dw, &base, None, &mut cache, s, true);
        paint(&mut to, dw, &base, Some(&st), &mut cache, s, true);
        let mut pane = [TINT];
        crate::look::glass::present_at(&mut pane, 1, crate::look::current().glass().opacity, true, Default::default(), s);
        for ms in [0u64, 100, 200, 350, 500, 650, 800, 1000, 1350] {
            let t0 = std::time::Instant::now();
            firstrun_motion::intro_frame(&mut out, dw, firstrun_motion::intro_at(std::time::Duration::from_millis(ms)), pane[0], &under, &to, intro_rows(s), s);
            println!("{ms} ms: drawn in {:?}", t0.elapsed());
            let img = image::RgbImage::from_fn(dw as u32, dh as u32, |x, y| {
                let p = out[y as usize * dw + x as usize];
                let k = 255 - (p >> 24);
                let ch = |sh: u32| (((p >> sh) & 0xFF) + 0x36 * k / 255).min(255) as u8;
                image::Rgb([ch(16), ch(8), ch(0)])
            });
            img.save(dir.join(format!("welcome-in-{ms:04}.png"))).unwrap();
        }
    }
}
