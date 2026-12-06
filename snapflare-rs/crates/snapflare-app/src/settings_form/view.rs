//! The Settings window: a sidebar of pages, each a stack of tiles, drawn in
//! the look (`crate::look`), with General, Capture, Recording, Files,
//! Shortcuts, Updates and About.
//!
//! The tray owns an `Option<SettingsView>`, hands it each `WindowEvent` for
//! its window, and drains `take_outcomes` after. There is no Save button:
//! each change goes to the tray as it happens (`SettingsOutcome::Patch`).
//! Listening for a key belongs to the tray (`crate::rebind`); this window
//! asks for a session and shows what the tray says about it.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId};

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::settings::{AfterCapture, RecordArea, RecordEncoder, RecordFormat, RecordQuality, RecordSize};
use snapflare_core::AppSettings;
use snapflare_platform::jobs::{DialogAnswer, DialogAsk};

use super::layout::{self, Ctl, Drop, Facts, Folder, Layout, Page, Seg, Toggle, UpdateBtn};
use super::updates::UpdatesInfo;
use crate::look::{self, widgets::Sprites, Look, Scheme};
use crate::rebind::Target;

/// What the window tells the tray, collected by `take_outcomes`.
#[derive(Debug)]
pub enum SettingsOutcome {
    /// Settings changed here: only what changed.
    Patch(snapflare_core::settings_store::Patch),
    /// Import: these settings, all of them, replace the file.
    Replace(AppSettings),
    /// The window was closed.
    Closed,
    /// Edit settings.json.
    OpenJson,
    /// Export: write these settings to the file picked; the answer comes
    /// back through `exported`.
    Export(PathBuf, AppSettings),
    /// Import: read the file picked; the answer comes back through
    /// `imported`.
    Import(PathBuf),
    /// Start listening for a key (the tray owns the session).
    Listen(Target),
    /// Stop listening (a click elsewhere, a page change, Import).
    StopListening,
    /// A button on the Updates page.
    Update(UpdateBtn),
    /// Open a web page.
    OpenUrl(String),
    /// Open the system's own shortcuts page; a failure comes back through
    /// `set_system_error`.
    OpenSystemPage(crate::system_shortcuts::Page),
    /// The Updates page was opened by hand: a fetch is due if the daily
    /// check is on and nothing is known yet.
    VisitedUpdates,
    /// Look at the folders again (the window came forward); the answer
    /// comes back through `set_folders`.
    FindFolders,
    /// The Recording page opened: the encoders are checked and the
    /// microphones listed; the answers come back through
    /// `set_recording_shown`.
    RecordingOpened,
    /// The Encoder row's Try again: the probe's rests end and it runs again.
    ProbeTryAgain,
    /// A pick on held-copy row `n` (of those `set_held` gave).
    HeldPick(usize, layout::HeldPick),
    /// Delete on kept-copies row `n` (of those `set_kept` gave): that
    /// drive's copies not yet told.
    KeptDelete(usize),
}

/// A drive's copies kept on this computer until a restart, not yet told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRow {
    pub drive: String,
    pub files: usize,
    pub bytes: u64,
}

impl KeptRow {
    /// The row's line: `HELD_SETTINGS_ROW`, or its Fast Startup form.
    pub(crate) fn words(&self, fast_startup: bool) -> String {
        use snapflare_core::record::contract::words;
        let text = if fast_startup { words::HELD_SETTINGS_ROW_FAST_STARTUP } else { words::HELD_SETTINGS_ROW };
        files_words(text, self.files).replace("<size>", &snapflare_core::run::size_words(self.bytes))
    }
}

/// `text`'s "<n> files" for `n` files, one file said as such.
pub(crate) fn files_words(text: &str, n: usize) -> String {
    if n == 1 { text.replace("<n> files", "1 file") } else { text.replace("<n>", &n.to_string()) }
}

/// What the loop knows for the Recording page: the encoder probe's newest
/// summary and whether it runs, the microphones and whether they are being
/// listed, and whether a recording runs now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecordingShown {
    pub summary: Option<snapflare_core::record::contract::ProbeResult>,
    pub probing: bool,
    pub mics: Option<snapflare_core::record::contract::MicList>,
    pub listing_mics: bool,
    pub recording: bool,
}

impl RecordingShown {
    /// The microphones as listed, or none yet.
    pub(crate) fn devices(&self) -> &[snapflare_core::record::contract::Mic] {
        match &self.mics {
            Some(snapflare_core::record::contract::MicList::Mics { devices, .. }) => devices,
            _ => &[],
        }
    }

    /// The probe could not use the graphics card: Try again is offered.
    pub(crate) fn probe_failed(&self) -> bool {
        use snapflare_core::record::contract::ProbeResult;
        !self.probing && matches!(self.summary, Some(ProbeResult::Summary { best: None, .. }))
    }
}

/// The system shortcut page's facts (Windows' Print Screen card, or the
/// macOS / Linux line).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SystemShown {
    pub page: Option<crate::system_shortcuts::Page>,
    pub takes: bool,
    pub rival: Option<&'static str>,
    pub switch_name: String,
    pub switch_page: &'static str,
    pub error: Option<String>,
}

/// Everything drawn, apart from the window.
pub(crate) struct State {
    pub draft: AppSettings,
    pub page: Page,
    pub layout: Layout,
    pub facts: Facts,
    pub height: i32,
    pub hover: Option<Ctl>,
    pub hover_since: Instant,
    pub pressed: Option<Ctl>,
    pub focus: Option<Ctl>,
    pub focus_visible: bool,
    pub open_drop: Option<(Drop, usize)>,
    /// The key being listened for and the row's message.
    pub listening: Option<Target>,
    pub listen_message: Option<String>,
    /// Shortcuts the system refused after binding.
    pub refused: Vec<HotkeyAction>,
    /// A refusal left from a session that ended, shown until the next
    /// action.
    pub left: Option<(Target, String)>,
    /// Shortcuts go through the desktop's portal, which has the last word.
    pub portal: bool,
    pub system: SystemShown,
    /// What the last Import or Export did; `true` for a failure.
    pub footer_status: Option<(String, bool)>,
    pub updates: UpdatesInfo,
    pub notes_scroll: i32,
    /// A failed update while Settings was open lights the Updates nav row.
    pub updates_dot: bool,
    /// Where screenshots and recordings go, as the tray last resolved them.
    pub folders: snapflare_platform::jobs::Folders,
    /// "More recording options" is open (while Settings is, never saved).
    pub more_open: bool,
    /// How far the page is scrolled.
    pub page_scroll: i32,
    /// The pointer is over the page's scrollbar.
    pub bar_hover: bool,
    /// An open list's first row shown, when it scrolls.
    pub drop_top: usize,
    pub rec: RecordingShown,
    /// Held copies waiting for a pick, as the tray has them.
    pub held: Vec<snapflare_core::run::HeldNotice>,
    /// The drives with copies kept until a restart, and whether Fast
    /// Startup is on (their words say to choose Restart).
    pub kept: Vec<KeptRow>,
    pub fast_startup: bool,
}

impl State {
    pub(crate) fn new(draft: AppSettings, page: Page, facts: Facts, updates: UpdatesInfo) -> State {
        let height = layout::window_height(facts, &|a| chord_words(&draft, a));
        let layout = layout::build(page, facts, &|a| chord_words(&draft, a), height);
        let mut st = State {
            draft, page, layout, facts, height, hover: None, hover_since: Instant::now(), pressed: None, focus: None,
            focus_visible: false, open_drop: None, listening: None, listen_message: None, refused: Vec::new(), left: None, portal: false,
            system: SystemShown { page: None, takes: false, rival: None, switch_name: String::new(), switch_page: "", error: None },
            footer_status: None, updates, notes_scroll: 0, updates_dot: false, folders: Default::default(),
            more_open: false, page_scroll: 0, bar_hover: false, drop_top: 0, rec: RecordingShown::default(), held: Vec::new(),
            kept: Vec::new(), fast_startup: false,
        };
        st.relayout();
        st
    }

    pub(crate) fn look(&self) -> Look { Look::from_settings(&self.draft) }

    /// Recordings end as GIF.
    pub(crate) fn gif(&self) -> bool { self.draft.record_format() == RecordFormat::Gif }

    /// The tray's Sound is Both (separate tracks need both sources).
    pub(crate) fn sound_both(&self) -> bool { self.draft.record_sound.trim().eq_ignore_ascii_case("both") }

    pub(crate) fn relayout(&mut self) {
        let draft = &self.draft;
        self.facts.print_screen_card = shows_print_screen_card(self.system.page, draft);
        self.facts.gif = draft.record_format() == RecordFormat::Gif;
        self.facts.more_open = self.more_open;
        self.facts.mics_looking = self.rec.listing_mics && self.rec.mics.is_none();
        self.facts.recording = self.rec.recording;
        self.facts.probe_retry = self.rec.probe_failed() && draft.record_encoder() != snapflare_core::settings::RecordEncoder::Cpu;
        self.facts.page_scroll = 0;
        self.facts.held = [None; layout::HELD_ROWS];
        for (slot, n) in self.facts.held.iter_mut().zip(&self.held) {
            *slot = Some(matches!(n, snapflare_core::run::HeldNotice::Unseen { .. }));
        }
        self.facts.kept = self.kept.len().min(usize::from(layout::KEPT_ROWS)) as u8;
        // The scroll is kept inside what the page has now.
        let natural = layout::build(self.page, self.facts, &|a| chord_words(draft, a), self.height);
        self.page_scroll = self.page_scroll.clamp(0, natural.max_scroll(self.height));
        self.facts.page_scroll = self.page_scroll;
        self.layout = if self.page_scroll == 0 { natural } else { layout::build(self.page, self.facts, &|a| chord_words(draft, a), self.height) };
        // A focused row that went (the format switched from the tray) hands
        // its focus to Record as.
        if self.page == Page::Recording && self.focus.is_some_and(|f| f.on_page() && !self.layout.ctls.iter().any(|(c, _)| *c == f)) {
            self.focus = Some(Ctl::Seg(Seg::RecordFormat, 0));
        }
        // Controls whose place depends on what they say: hold keys and their
        // Change, the system card's button, the Updates card's buttons. Put
        // before the strip buttons, which stay last (they win a tie).
        let mut extra = Vec::new();
        for g in &self.layout.groups {
            for row in &g.rows {
                if let layout::Sub::HoldLine(h) = row.sub {
                    let (key, change) = super::paint::hold_hits(self, h, layout::MAIN_X + layout::ROW_PAD_X, super::paint::hold_top(row.rect.1));
                    extra.push((Ctl::HoldKey(h), key));
                    extra.push((Ctl::HoldChange(h), change));
                }
            }
        }
        if let Some(r) = super::paint::system_button(self) { extra.push((Ctl::SystemPage, r)); }
        for (b, r, _) in super::paint::card_buttons(self) { extra.push((Ctl::Update(b), r)); }
        let at = self.layout.ctls.iter().position(|(c, _)| matches!(c, Ctl::StripMinimize | Ctl::StripClose)).unwrap_or(self.layout.ctls.len());
        for (i, e) in extra.into_iter().enumerate() { self.layout.ctls.insert(at + i, e); }
    }

    /// The selected choice of a segmented control.
    pub(crate) fn seg_value(&self, seg: Seg) -> usize {
        let d = &self.draft;
        match seg {
            Seg::Background => usize::from(d.black_background()),
            Seg::Frame => snapflare_core::settings::OutputFrame::ALL.iter()
                .position(|f| f.name().eq_ignore_ascii_case(&d.output_frame)).unwrap_or(0),
            Seg::QrLinks => usize::from(d.open_qr_links),
            Seg::RecordFormat => RecordFormat::ALL.iter().position(|f| *f == d.record_format()).unwrap_or(0),
            Seg::FileNames => snapflare_core::file_name::preset_index(&d.file_name_pattern)
                .unwrap_or(snapflare_core::file_name::PRESETS.len()),
            Seg::FrameRate => usize::from(d.record_fps == 60),
            Seg::Quality => RecordQuality::ALL.iter().position(|q| *q == d.record_quality()).unwrap_or(1),
            Seg::Size => RecordSize::ALL.iter().position(|z| *z == d.record_size()).unwrap_or(0),
            Seg::Countdown => COUNTDOWNS.iter().position(|c| *c == d.record_countdown).unwrap_or(0),
            Seg::Area => RecordArea::ALL.iter().position(|a| *a == d.record_area()).unwrap_or(0),
            Seg::Encoder => RecordEncoder::ALL.iter().position(|e| *e == d.record_encoder()).unwrap_or(0),
            Seg::AudioKbps => AUDIO_KBPS.iter().position(|k| *k == d.record_audio_kbps).unwrap_or(1),
            Seg::GifFps => GIF_FPS.iter().position(|f| *f == d.record_gif_fps).unwrap_or(1),
            Seg::GifWidth => GIF_WIDTHS.iter().position(|w| *w == d.record_gif_width).unwrap_or(2),
        }
    }

    /// An open list's words, top to bottom.
    pub(crate) fn drop_choices(&self, d: Drop) -> Vec<String> {
        match d {
            Drop::AfterCapture | Drop::ScrollAfter => AfterCapture::ALL.iter().map(|a| layout::after_label(*a).to_owned()).collect(),
            Drop::Mic => {
                let mut v = vec![self.default_mic_words()];
                v.extend(self.rec.devices().iter().map(|m| m.name.clone()));
                v
            }
        }
    }

    /// The choice a list has now, if it is one of its rows (a saved
    /// microphone that is not connected is none).
    pub(crate) fn drop_index(&self, d: Drop) -> Option<usize> {
        match d {
            Drop::AfterCapture => AfterCapture::ALL.iter().position(|a| *a == self.draft.after_capture()),
            Drop::ScrollAfter => AfterCapture::ALL.iter().position(|a| *a == self.draft.scroll_after()),
            Drop::Mic => {
                let id = self.draft.record_mic_id.trim();
                if id.is_empty() { return Some(0); }
                self.rec.devices().iter().position(|m| m.id == id).map(|i| i + 1)
            }
        }
    }

    /// The closed button's words.
    pub(crate) fn drop_words(&self, d: Drop) -> String {
        match d {
            Drop::AfterCapture => layout::after_label(self.draft.after_capture()).to_owned(),
            Drop::ScrollAfter => layout::after_label(self.draft.scroll_after()).to_owned(),
            Drop::Mic => match self.drop_index(d) {
                Some(i) => self.drop_choices(d).swap_remove(i),
                None => self.saved_mic_name(),
            },
        }
    }

    /// The system default microphone's row: whichever Windows has as its
    /// default when a recording starts.
    fn default_mic_words(&self) -> String { "Windows default".to_owned() }

    /// The saved microphone's name, for a device that is not listed.
    pub(crate) fn saved_mic_name(&self) -> String {
        let name = self.draft.record_mic_name.trim();
        if name.is_empty() { "Saved microphone".to_owned() } else { name.to_owned() }
    }

    /// A saved microphone the list was read without.
    pub(crate) fn mic_missing(&self) -> bool {
        matches!(self.rec.mics, Some(snapflare_core::record::contract::MicList::Mics { .. }))
            && !self.draft.record_mic_id.trim().is_empty() && self.drop_index(Drop::Mic).is_none()
    }

    pub(crate) fn switch_value(&self, t: Toggle) -> bool {
        let d = &self.draft;
        match t {
            Toggle::CloseAfterCopy => d.close_after_copy,
            Toggle::ResizableSelection => d.resizable_selection,
            Toggle::ConfirmOnClose => d.confirm_on_close,
            Toggle::StartWithOs => d.start_with_windows,
            Toggle::CheckUpdates => d.check_for_updates,
            Toggle::CaptureCursor => d.capture_cursor,
            Toggle::KeepRecent => d.keep_recent,
            Toggle::Tracks => d.record_tracks,
            Toggle::Clicks => d.record_clicks,
            Toggle::RecordCursor => d.record_cursor,
        }
    }

    /// Whether `ctl` can be used now (disabled ones draw dimmed). A GIF has
    /// no sound, and separate tracks need the tray's Sound at Both.
    pub(crate) fn enabled(&self, ctl: Ctl) -> bool {
        match ctl {
            // Nothing set: nothing to clear.
            Ctl::Clear(a) => self.draft.hotkey_for(a).is_some(),
            Ctl::Switch(Toggle::Tracks) => !self.gif() && self.sound_both(),
            Ctl::Seg(Seg::AudioKbps, _) | Ctl::Drop(Drop::Mic) => !self.gif(),
            Ctl::Value(_) => false,
            _ => true,
        }
    }
}

/// The Countdown row's seconds, the Sound quality row's kbit/s, the GIF
/// rows' frame rates and widths (0: the source's), in their segments' order.
const COUNTDOWNS: [u32; 3] = [0, 3, 5];
const AUDIO_KBPS: [u32; 3] = [128, 160, 256];
const GIF_FPS: [u32; 3] = [10, 15, 20];
const GIF_WIDTHS: [u32; 4] = [640, 960, 1280, 0];

/// The words on a shortcut's keycaps: each modifier, then the key.
pub(crate) fn chord_words(s: &AppSettings, a: HotkeyAction) -> Vec<String> {
    match s.hotkey_for(a) {
        None => vec!["Not set".to_owned()],
        Some(hk) => {
            let mut v: Vec<String> = hk.modifiers.describe().split(" + ").filter(|w| !w.is_empty()).map(str::to_owned).collect();
            v.push(snapflare_core::settings::vk_label(hk.virtual_key).map_or_else(|| format!("0x{:02X}", hk.virtual_key), |l| short_key(l).to_owned()));
            v
        }
    }
}

/// A key's name as a keycap shows it: the short form keyboards print.
pub(crate) fn short_key(label: &str) -> &str {
    match label {
        "Print Screen" => "PrtSc",
        "Page Up" => "PgUp",
        "Page Down" => "PgDn",
        "Insert" => "Ins",
        "Delete" => "Del",
        "Escape" => "Esc",
        "Scroll Lock" => "ScrLk",
        "Backspace" => "Bksp",
        other => other,
    }
}

/// Windows' Print Screen card shows only on Windows, while the capture key
/// is plain Print Screen (the one key the switch affects).
pub(crate) fn shows_print_screen_card(page: Option<crate::system_shortcuts::Page>, s: &AppSettings) -> bool {
    cfg!(windows) && page.is_some_and(|p| p.is_windows())
        && s.hotkey_for(HotkeyAction::Capture).is_some_and(|hk| hk.virtual_key == 0x2C && hk.modifiers.is_empty())
}

/// How long the pointer rests on a swatch before its name shows.
pub(crate) const TIP_DELAY: Duration = Duration::from_millis(450);

/// The open Settings window.
pub struct SettingsView {
    window: Rc<Window>,
    /// Its scale and logical size (the screen it is on decides the scale).
    dpi: crate::chrome::Dpi,
    /// Let go while minimized, with the sprites.
    surface: crate::resources::WindowSurface,
    pub(crate) st: State,
    cache: Sprites,
    /// The settings the tray last gave this window; changes are sent as the
    /// difference from these.
    baseline: AppSettings,
    imported: bool,
    held_mods: ModifiersState,
    cursor: (i32, i32),
    outcome: std::collections::VecDeque<SettingsOutcome>,
    /// A picker that is up, and what it picks for.
    picking: Option<(Pick, crate::file_dialog::Asked)>,
    /// The swatch tip was up in the last frame.
    tip_drawn: bool,
    /// The window was made transparent for the acrylic glass.
    glass: bool,
    /// The glass's light for the window's size, made on the first frame.
    field: Option<crate::look::base::LightField>,
}

/// What a picker in Settings picks for.
#[derive(Clone, Copy)]
enum Pick {
    Folder(Folder),
    Export,
    Import,
}

impl SettingsView {
    /// Open Settings on `page`.
    pub fn new(loop_target: &ActiveEventLoop, current: AppSettings, page: Page, updates: UpdatesInfo) -> Result<Self> {
        let system_page = crate::system_shortcuts::page();
        let facts = Facts::here(shows_print_screen_card(system_page, &current));
        let mut st = State::new(current.clone(), page, facts, updates);
        st.system = SystemShown {
            page: system_page, takes: false, rival: None,
            switch_name: crate::system_shortcuts::switch_name(),
            switch_page: crate::system_shortcuts::windows_page_path(), error: None,
        };
        st.relayout();
        let monitor = loop_target.primary_monitor().or_else(|| loop_target.available_monitors().next());
        let rect = monitor.as_ref().map(|m| (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32));
        let work = rect.and_then(|r| crate::chrome::work_area_at((r.0 + r.2 / 2, r.1 + r.3 / 2)));
        let dpi = crate::chrome::Dpi::plan(monitor.as_ref().map_or(1.0, |m| m.scale_factor()), (layout::WIN_W as u32, st.height as u32), work);
        let size = dpi.device();
        let (left, top) = centred_origin(rect, size.width, size.height);
        let (attrs, glass) = crate::look::glass::attrs(crate::chrome::frameless(WindowAttributes::default())
            .with_title("Snapflare: Settings")
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(PhysicalPosition::new(left, top))
            .with_window_icon(crate::brand_icon::shared()));
        let window = Rc::new(loop_target.create_window(attrs).map_err(|e| anyhow!("settings window: {e}"))?);
        let mut dpi = dpi;
        dpi.after_create(&window);
        crate::chrome::finish(&window);
        let glass = crate::look::glass::apply_window(&window, glass);
        // Made invisible, then cloaked and shown, and uncloaked once its first
        // frame is on the glass, so the bare acrylic never shows.
        crate::reveal::cloak(&window);
        window.set_visible(true);
        // The app lives in the tray, so with no Dock icon to click this
        // window could open behind the one in front: ask for focus.
        window.focus_window();
        window.set_cursor(CursorIcon::Default);
        let surface = crate::resources::WindowSurface::new(&window).map_err(|e| anyhow!("settings drawing surface: {e}"))?;
        let mut view = SettingsView {
            dpi,
            window, surface, st, cache: Sprites::default(), baseline: current, imported: false,
            held_mods: ModifiersState::empty(), cursor: (0, 0), outcome: Default::default(), picking: None, tip_drawn: false,
            glass, field: None,
        };
        view.refresh_system_takes();
        if page == Page::Updates { view.outcome.push_back(SettingsOutcome::VisitedUpdates); }
        if page == Page::Recording { view.outcome.push_back(SettingsOutcome::RecordingOpened); }
        view.redraw();
        crate::reveal::uncloak(&view.window);
        Ok(view)
    }

    pub fn window_id(&self) -> WindowId { self.window.id() }

    pub fn take_outcomes(&mut self) -> Vec<SettingsOutcome> { self.outcome.drain(..).collect() }

    /// Show `page` and bring the window forward (restoring it if minimized).
    pub fn open_page(&mut self, page: Page) {
        self.window.set_minimized(false);
        self.window.focus_window();
        self.switch_page(page);
    }

    /// The settings as the tray now has them.
    pub fn replace_draft(&mut self, s: AppSettings) {
        self.baseline = s.clone();
        self.imported = false;
        if s == self.st.draft { return; }
        self.st.draft = s;
        self.st.relayout();
        self.refresh_system_takes();
        self.window.request_redraw();
    }

    /// What the tray knows about updates now.
    pub fn set_updates(&mut self, info: UpdatesInfo) {
        if info == self.st.updates { return; }
        if matches!(info.run, Some(super::updates::RunShown::Failed { .. })) && self.st.page != Page::Updates {
            self.st.updates_dot = true;
        }
        let buttons_moved = super::updates::card(&info).buttons != super::updates::card(&self.st.updates).buttons;
        self.st.updates = info;
        if buttons_moved { self.st.relayout(); }
        if self.st.page == Page::Updates || self.st.updates_dot { self.window.request_redraw(); }
    }

    /// The listening session as the tray has it: its target (or none) and
    /// the row's message.
    pub fn set_listening(&mut self, target: Option<Target>, message: Option<String>) {
        if (target, &message) == (self.st.listening, &self.st.listen_message) { return; }
        self.st.listening = target;
        self.st.listen_message = message;
        self.st.relayout();
        self.window.request_redraw();
    }

    /// A refusal left in its row by a session that ended.
    pub fn set_left_message(&mut self, left: Option<(Target, String)>) {
        if left == self.st.left { return; }
        self.st.left = left;
        self.window.request_redraw();
    }

    /// Where screenshots and recordings go now.
    pub fn set_folders(&mut self, folders: snapflare_platform::jobs::Folders) {
        if folders == self.st.folders { return; }
        self.st.folders = folders;
        self.window.request_redraw();
    }

    /// The held copies waiting for a pick now.
    pub fn set_held(&mut self, held: Vec<snapflare_core::run::HeldNotice>) {
        if held == self.st.held { return; }
        self.st.held = held;
        self.st.relayout();
        self.window.request_redraw();
    }

    /// The drives with copies kept until a restart now.
    pub fn set_kept(&mut self, kept: Vec<KeptRow>, fast_startup: bool) {
        if kept == self.st.kept && fast_startup == self.st.fast_startup { return; }
        (self.st.kept, self.st.fast_startup) = (kept, fast_startup);
        self.st.relayout();
        self.window.request_redraw();
    }

    /// What the loop knows for the Recording page now.
    pub fn set_recording_shown(&mut self, shown: RecordingShown) {
        if shown == self.st.rec { return; }
        self.st.rec = shown;
        self.st.relayout();
        if self.st.page == Page::Recording { self.window.request_redraw(); }
    }

    /// Why the system's shortcuts page did not open.
    pub fn set_system_error(&mut self, why: String) {
        self.st.system.error = Some(why);
        self.window.request_redraw();
    }

    /// Shortcuts go through the desktop's portal.
    pub fn set_portal(&mut self, portal: bool) {
        if portal == self.st.portal { return; }
        self.st.portal = portal;
        self.window.request_redraw();
    }

    /// Shortcuts the system refused.
    pub fn set_refused(&mut self, refused: Vec<HotkeyAction>) {
        if refused == self.st.refused { return; }
        self.st.refused = refused;
        self.window.request_redraw();
    }

    /// The swatch tip is up at `now`: the pointer has rested on a swatch
    /// `TIP_DELAY`.
    fn tip_up(&self, now: Instant) -> bool {
        matches!(self.st.hover, Some(Ctl::Swatch(_))) && now.saturating_duration_since(self.st.hover_since) >= TIP_DELAY
    }

    /// When the swatch tip comes up, while the pointer rests on a swatch.
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        let up = self.st.hover_since + TIP_DELAY;
        (matches!(self.st.hover, Some(Ctl::Swatch(_))) && !self.tip_drawn && up > now).then_some(up)
    }

    /// The loop's pass: a picker's answer, and the swatch tip coming up.
    pub fn tick(&mut self) {
        if let Some(answer) = self.picking.as_ref().and_then(|(_, asked)| asked.answer()) {
            if let Some((what, _)) = self.picking.take() { self.picked(what, answer); }
        }
        if self.tip_up(Instant::now()) != self.tip_drawn { self.window.request_redraw(); }
    }

    fn refresh_system_takes(&mut self) {
        let takes = self.st.draft.hotkey_for(HotkeyAction::Capture).is_some_and(|hk| crate::system_shortcuts::system_takes(&hk));
        let rival = self.st.facts.print_screen_card.then_some(self.st.folders.rival.map(|r| r.name)).flatten();
        if (takes, rival) != (self.st.system.takes, self.st.system.rival) {
            self.st.system.takes = takes;
            self.st.system.rival = rival;
            self.window.request_redraw();
        }
    }

    /// Hand the tray what changed, if `before` differs from the draft.
    fn report_change(&mut self, before: &AppSettings) {
        if self.st.draft == *before { return; }
        if std::mem::take(&mut self.imported) {
            self.outcome.push_back(SettingsOutcome::Replace(self.st.draft.clone()));
        } else {
            let patch = snapflare_core::settings_store::diff(&self.baseline, &self.st.draft);
            if !patch.is_empty() { self.outcome.push_back(SettingsOutcome::Patch(patch)); }
        }
        self.baseline = self.st.draft.clone();
        self.st.relayout();
    }

    fn switch_page(&mut self, p: Page) {
        self.st.left = None;
        if self.st.listening.is_some() { self.outcome.push_back(SettingsOutcome::StopListening); }
        self.st.open_drop = None;
        if p == self.st.page { self.window.request_redraw(); return; }
        self.st.page = p;
        self.st.notes_scroll = 0;
        self.st.page_scroll = 0;
        if p == Page::Updates {
            self.st.updates_dot = false;
            self.outcome.push_back(SettingsOutcome::VisitedUpdates);
        }
        if p == Page::Recording { self.outcome.push_back(SettingsOutcome::RecordingOpened); }
        self.st.relayout();
        self.st.hover = layout::hit(&self.st.layout, self.cursor);
        if self.st.focus.is_some_and(|f| !matches!(f, Ctl::Nav(_))) { self.st.focus = Some(Ctl::Nav(p)); }
        self.window.request_redraw();
    }

    pub fn handle_event(&mut self, event: WindowEvent) {
        // Moved to a screen of another scale: the light is made again for it.
        if self.dpi.on_event(&self.window, &event) { self.field = None; }
        match event {
            WindowEvent::CloseRequested => self.outcome.push_back(SettingsOutcome::Closed),
            WindowEvent::Focused(true) => {
                self.refresh_system_takes();
                self.outcome.push_back(SettingsOutcome::FindFolders);
            }
            WindowEvent::Focused(false) => {
                if self.st.open_drop.take().is_some() { self.window.request_redraw(); }
            }
            WindowEvent::ModifiersChanged(m) => self.held_mods = m.state(),
            WindowEvent::CursorLeft { .. } => self.set_hover(None),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = self.dpi.to_logical(position);
                let under = if let Some((d, _)) = self.st.open_drop {
                    super::paint::drop_item_at(&self.st, d, self.cursor).map(|i| { self.st.open_drop = Some((d, i)); Ctl::Drop(d) })
                } else {
                    layout::hit(&self.st.layout, self.cursor)
                };
                let bar = super::paint::over_scrollbar(&self.st, self.cursor);
                if bar != self.st.bar_hover { self.st.bar_hover = bar; self.window.request_redraw(); }
                self.set_hover(under);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => self.on_press(),
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if self.st.pressed.take().is_some() { self.window.request_redraw(); }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, l) => (l * 3.0 * 18.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => self.dpi.wheel(p.y) as i32,
                };
                // An open list scrolls itself; else the page, or the notes.
                if let Some((d, _)) = self.st.open_drop {
                    let n = self.st.drop_choices(d).len();
                    let rows = n.min(layout::DROP_MAX_ROWS);
                    let by = if dy < 0 { 1 } else if dy > 0 { -1 } else { 0 };
                    self.st.drop_top = (self.st.drop_top as i32 + by).clamp(0, (n - rows) as i32) as usize;
                    self.window.request_redraw();
                } else if self.st.layout.max_scroll(self.st.height) > 0 {
                    self.scroll_page(-dy);
                } else if self.st.page == Page::Updates {
                    self.scroll_notes(-dy);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.on_key(event.logical_key),
            ref ev @ WindowEvent::Resized(_) if crate::resources::minimizes(ev) => {
                use crate::resources::Resource as _;
                self.trim(crate::resources::Trim::Hidden);
            }
            WindowEvent::Resized(_) => { crate::chrome::finish(&self.window); self.redraw(); }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    /// Minimized: it then counts as hidden.
    pub fn minimized(&self) -> bool { self.window.is_minimized() == Some(true) }

    fn set_hover(&mut self, under: Option<Ctl>) {
        let clickable = under.is_some_and(|c| self.st.enabled(c));
        self.window.set_cursor(if clickable { CursorIcon::Pointer } else { CursorIcon::Default });
        if under != self.st.hover {
            self.st.hover = under;
            self.st.hover_since = Instant::now();
            self.window.request_redraw();
        }
    }

    fn on_press(&mut self) {
        self.st.focus_visible = false;
        self.st.left = None;
        // An open list takes the click: a row picks, anywhere else closes it
        // and is swallowed.
        if let Some((d, _)) = self.st.open_drop.take() {
            if let Some(i) = super::paint::drop_item_at(&self.st, d, self.cursor) { self.pick_drop(d, i); }
            self.window.request_redraw();
            return;
        }
        let hit = layout::hit(&self.st.layout, self.cursor);
        // A click anywhere but a listening control ends the listening.
        let on_listener = match (hit, self.st.listening) {
            (Some(Ctl::Change(a)) | Some(Ctl::Keycaps(a)), Some(Target::Shortcut(b))) => a == b,
            (Some(Ctl::HoldKey(h)) | Some(Ctl::HoldChange(h)), Some(Target::Hold(g))) => h == g,
            _ => false,
        };
        if self.st.listening.is_some() && !on_listener { self.outcome.push_back(SettingsOutcome::StopListening); }
        match hit {
            Some(c) if self.st.enabled(c) => {
                self.st.pressed = Some(c);
                self.st.focus = Some(c);
                self.activate(c);
            }
            Some(_) => {}
            None => {
                // Empty space in the strip drags the window.
                if self.cursor.1 < look::strip::SETTINGS_H { let _ = self.window.drag_window(); }
            }
        }
        self.window.request_redraw();
    }

    fn activate(&mut self, c: Ctl) {
        let before = self.st.draft.clone();
        match c {
            Ctl::StripClose => { self.outcome.push_back(SettingsOutcome::Closed); return; }
            Ctl::StripMinimize => { self.window.set_minimized(true); return; }
            Ctl::Nav(p) => { self.switch_page(p); return; }
            Ctl::Swatch(s) => self.st.draft.theme = s.name().to_owned(),
            Ctl::Seg(seg, i) => self.pick_seg(seg, i as usize),
            Ctl::Drop(dr) => {
                let at = self.st.drop_index(dr).unwrap_or(0);
                let n = self.st.drop_choices(dr).len();
                self.st.drop_top = at.saturating_sub(layout::DROP_MAX_ROWS - 1).min(n.saturating_sub(layout::DROP_MAX_ROWS));
                self.st.open_drop = Some((dr, at));
            }
            Ctl::Switch(t) => {
                let d = &mut self.st.draft;
                match t {
                    Toggle::CloseAfterCopy => d.close_after_copy ^= true,
                    Toggle::ResizableSelection => d.resizable_selection ^= true,
                    Toggle::ConfirmOnClose => d.confirm_on_close ^= true,
                    Toggle::StartWithOs => d.start_with_windows ^= true,
                    Toggle::CheckUpdates => d.check_for_updates ^= true,
                    Toggle::CaptureCursor => d.capture_cursor ^= true,
                    Toggle::KeepRecent => d.keep_recent ^= true,
                    Toggle::Tracks => d.record_tracks ^= true,
                    Toggle::Clicks => d.record_clicks ^= true,
                    Toggle::RecordCursor => d.record_cursor ^= true,
                }
            }
            Ctl::More => {
                self.st.more_open ^= true;
                self.st.relayout();
                self.st.hover = layout::hit(&self.st.layout, self.cursor);
                return;
            }
            Ctl::ProbeRetry => { self.outcome.push_back(SettingsOutcome::ProbeTryAgain); return; }
            Ctl::Held(n, pick) => { self.outcome.push_back(SettingsOutcome::HeldPick(n as usize, pick)); return; }
            Ctl::Kept(n) => { self.outcome.push_back(SettingsOutcome::KeptDelete(n as usize)); return; }
            Ctl::Value(_) => return,
            Ctl::HoldKey(h) | Ctl::HoldChange(h) => {
                let t = Target::Hold(h);
                self.outcome.push_back(if self.st.listening == Some(t) { SettingsOutcome::StopListening } else { SettingsOutcome::Listen(t) });
            }
            Ctl::Keycaps(_) => {}
            Ctl::Change(a) => {
                let t = Target::Shortcut(a);
                self.outcome.push_back(if self.st.listening == Some(t) { SettingsOutcome::StopListening } else { SettingsOutcome::Listen(t) });
            }
            Ctl::Clear(a) => self.st.draft.set_hotkey_for(a, None),
            Ctl::Browse(f) => self.browse(f),
            Ctl::SystemPage => {
                if let Some(page) = self.st.system.page {
                    self.st.system.error = None;
                    self.outcome.push_back(SettingsOutcome::OpenSystemPage(page));
                }
            }
            Ctl::OpenJson => { self.outcome.push_back(SettingsOutcome::OpenJson); self.st.footer_status = None; return; }
            Ctl::Import => { self.import(); return; }
            Ctl::Export => { self.export(); return; }
            Ctl::Update(b) => { self.outcome.push_back(SettingsOutcome::Update(b)); return; }
            Ctl::Notes => {}
            Ctl::Link(l) => {
                let url = match l {
                    layout::Link::MadeBy => "https://github.com/winters27".to_owned(),
                    layout::Link::Source => format!("https://github.com/{}", snapflare_core::brand::REPO),
                };
                self.outcome.push_back(SettingsOutcome::OpenUrl(url));
                return;
            }
        }
        self.report_change(&before);
    }

    fn pick_seg(&mut self, seg: Seg, i: usize) {
        let d = &mut self.st.draft;
        match seg {
            Seg::Background => d.background = if i == 1 { "Black" } else { "Soft" }.to_owned(),
            Seg::Frame => d.output_frame = snapflare_core::settings::OutputFrame::ALL[i.min(2)].name().to_owned(),
            Seg::QrLinks => d.open_qr_links = i == 1,
            Seg::RecordFormat => d.set_record_format(RecordFormat::ALL[i.min(2)]),
            Seg::FrameRate => d.record_fps = if i == 1 { 60 } else { 30 },
            Seg::Quality => d.record_quality = RecordQuality::ALL[i.min(2)].name().to_owned(),
            Seg::Size => d.record_size = RecordSize::ALL[i.min(3)].name().to_owned(),
            Seg::Countdown => d.record_countdown = COUNTDOWNS[i.min(2)],
            Seg::Area => d.record_area = RecordArea::ALL[i.min(1)].name().to_owned(),
            Seg::Encoder => d.record_encoder = RecordEncoder::ALL[i.min(2)].name().to_owned(),
            Seg::AudioKbps => d.record_audio_kbps = AUDIO_KBPS[i.min(2)],
            Seg::GifFps => d.record_gif_fps = GIF_FPS[i.min(2)],
            Seg::GifWidth => d.record_gif_width = GIF_WIDTHS[i.min(3)],
            Seg::FileNames => {
                use snapflare_core::file_name::{preset_index, PRESETS};
                let custom_now = preset_index(&d.file_name_pattern).is_none();
                if i < PRESETS.len() {
                    if custom_now { d.file_name_custom = d.file_name_pattern.clone(); }
                    d.file_name_pattern = PRESETS[i].1.to_owned();
                } else {
                    if !custom_now {
                        let kept = d.file_name_custom.clone();
                        d.file_name_pattern = if kept.trim().is_empty() { d.file_name_pattern.clone() } else { kept };
                        d.file_name_custom = d.file_name_pattern.clone();
                    }
                    // The pattern is edited in settings.json; saved first.
                    let before = self.baseline.clone();
                    self.report_change(&before);
                    self.outcome.push_back(SettingsOutcome::OpenJson);
                }
            }
        }
    }

    fn pick_drop(&mut self, d: Drop, i: usize) {
        let before = self.st.draft.clone();
        let a = AfterCapture::ALL[i.min(2)];
        match d {
            Drop::AfterCapture => self.st.draft.set_after_capture(a),
            Drop::ScrollAfter => self.st.draft.set_scroll_after(a),
            Drop::Mic => pick_mic(&mut self.st.draft, &self.st.rec, i),
        }
        self.report_change(&before);
    }

    /// Scroll the page by `dy`, kept inside it.
    fn scroll_page(&mut self, dy: i32) {
        let max = self.st.layout.max_scroll(self.st.height);
        let to = (self.st.page_scroll + dy).clamp(0, max);
        if to == self.st.page_scroll { return; }
        self.st.page_scroll = to;
        self.st.relayout();
        self.st.hover = layout::hit(&self.st.layout, self.cursor);
        self.window.request_redraw();
    }

    /// The focused control scrolled into view, clear of the edges' fades.
    fn reveal_focus(&mut self) {
        let Some(f) = self.st.focus.filter(|f| f.on_page()) else { return };
        let Some(r) = self.st.layout.ctls.iter().find(|(c, _)| *c == f).map(|(_, r)| *r) else { return };
        let dy = reveal_by(self.st.layout.viewport, r, super::paint::FADE);
        if dy != 0 { self.scroll_page(dy); }
    }

    fn browse(&mut self, f: Folder) {
        let (chosen, sys, title) = match f {
            Folder::Screenshots => (&self.st.draft.save_directory, &self.st.folders.pictures, "Snapflare: Screenshots folder"),
            Folder::Recordings => (&self.st.draft.recordings_directory, &self.st.folders.videos, "Snapflare: Recordings folder"),
        };
        let start = folder_dialog_start(chosen, sys.clone());
        self.pick(Pick::Folder(f), DialogAsk::Folder { title: title.to_owned(), start });
    }

    /// Starts a picker for `what`, unless one is up already; `tick` takes
    /// its answer.
    fn pick(&mut self, what: Pick, ask: DialogAsk) {
        if self.picking.is_some() { return; }
        self.picking = crate::file_dialog::ask(self.window.id(), ask).map(|asked| (what, asked));
    }

    /// What a picker answered, put where it was asked for.
    fn picked(&mut self, what: Pick, answer: DialogAnswer) {
        let path = match answer {
            DialogAnswer::Picked(paths) => paths.into_iter().next(),
            DialogAnswer::Failed(why) => {
                self.st.footer_status = Some((why, true));
                None
            }
            DialogAnswer::Cancelled | DialogAnswer::Button(_) => None,
        };
        if let Some(path) = path {
            let before = self.st.draft.clone();
            let text = path.to_string_lossy().into_owned();
            match what {
                Pick::Folder(Folder::Screenshots) => self.st.draft.save_directory = text,
                Pick::Folder(Folder::Recordings) => self.st.draft.recordings_directory = text,
                Pick::Export => self.outcome.push_back(SettingsOutcome::Export(path, self.st.draft.clone())),
                Pick::Import => self.outcome.push_back(SettingsOutcome::Import(path)),
            }
            self.report_change(&before);
        }
        self.window.request_redraw();
    }

    /// Export: the file is written by the tray's `Files` job, which answers
    /// through `exported`.
    fn export(&mut self) {
        let dir = self.st.folders.documents.clone().unwrap_or_else(std::env::temp_dir);
        self.pick(Pick::Export, DialogAsk::Save {
            title: "Snapflare: Export settings".to_owned(), start: dir, file_name: "Snapflare settings.json".to_owned(),
            filters: vec![("Settings (JSON)".to_owned(), vec!["json".to_owned()])],
        });
    }

    /// What an Export wrote, or why it could not.
    pub fn exported(&mut self, path: &std::path::Path, result: Result<(), String>) {
        self.st.footer_status = Some(match result {
            Ok(()) => (format!("Exported to {}", path.display()), false),
            Err(e) => (format!("Couldn't export: {e}"), true),
        });
        self.window.request_redraw();
    }

    /// Import: the file is read by the tray's `Files` job, which answers
    /// through `imported`.
    fn import(&mut self) {
        let dir = self.st.folders.documents.clone().unwrap_or_else(std::env::temp_dir);
        self.pick(Pick::Import, DialogAsk::Open {
            title: "Snapflare: Import settings".to_owned(), start: dir,
            filters: vec![("Settings (JSON)".to_owned(), vec!["json".to_owned()])],
        });
    }

    /// The settings an Import read, or why it could not.
    pub fn imported(&mut self, path: &std::path::Path, result: Result<AppSettings, String>) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match result {
            Ok(s) => {
                if self.st.listening.is_some() { self.outcome.push_back(SettingsOutcome::StopListening); }
                let before = self.st.draft.clone();
                self.st.draft = s;
                self.imported = true;
                self.report_change(&before);
                self.refresh_system_takes();
                self.st.footer_status = Some((format!("Imported {name}"), false));
            }
            Err(e) => self.st.footer_status = Some((format!("Couldn't import {name}: {e}"), true)),
        }
        self.window.request_redraw();
    }

    fn on_key(&mut self, key: Key) {
        let ctrl = self.held_mods.control_key();
        let shift = self.held_mods.shift_key();
        // An open list: Up/Down move, Enter picks, Esc closes only the list.
        if let Some((d, i)) = self.st.open_drop {
            let last = self.st.drop_choices(d).len().saturating_sub(1);
            let to = match key {
                Key::Named(NamedKey::ArrowDown) => Some((i + 1).min(last)),
                Key::Named(NamedKey::ArrowUp) => Some(i.saturating_sub(1)),
                Key::Named(NamedKey::Home) => Some(0),
                Key::Named(NamedKey::End) => Some(last),
                Key::Named(NamedKey::Enter | NamedKey::Space) => { self.st.open_drop = None; self.pick_drop(d, i); None }
                Key::Named(NamedKey::Escape | NamedKey::Tab) => { self.st.open_drop = None; None }
                _ => None,
            };
            if let Some(to) = to {
                self.st.open_drop = Some((d, to));
                // The highlighted row stays in the list's window.
                let rows = layout::DROP_MAX_ROWS;
                if to < self.st.drop_top { self.st.drop_top = to; }
                if to >= self.st.drop_top + rows { self.st.drop_top = to + 1 - rows; }
            }
            self.window.request_redraw();
            return;
        }
        match key {
            Key::Named(NamedKey::Tab) if ctrl => self.switch_page(self.st.page.step(if shift { -1 } else { 1 })),
            Key::Named(NamedKey::Tab) => {
                let order = layout::tab_order(&self.st.layout);
                let at = self.st.focus.and_then(|f| order.iter().position(|c| *c == f));
                let next = match at {
                    None => if shift { order.len() - 1 } else { 0 },
                    Some(i) if shift => (i + order.len() - 1) % order.len(),
                    Some(i) => (i + 1) % order.len(),
                };
                self.st.focus = Some(order[next]);
                self.st.focus_visible = true;
                self.reveal_focus();
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) if matches!(self.st.focus, Some(Ctl::Nav(_)) | None) => {
                let by = if key == Key::Named(NamedKey::ArrowDown) { 1 } else { -1 };
                let p = self.st.page.step(by);
                self.switch_page(p);
                self.st.focus = Some(Ctl::Nav(p));
                self.st.focus_visible = true;
            }
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                let by: i32 = if key == Key::Named(NamedKey::ArrowRight) { 1 } else { -1 };
                match self.st.focus {
                    Some(Ctl::Seg(seg, _)) if self.st.enabled(Ctl::Seg(seg, 0)) => {
                        let n = seg.choices().len() as i32;
                        let i = (self.st.seg_value(seg) as i32 + by).clamp(0, n - 1) as usize;
                        let before = self.st.draft.clone();
                        self.pick_seg(seg, i);
                        self.st.focus = Some(Ctl::Seg(seg, i as u8));
                        self.report_change(&before);
                    }
                    Some(Ctl::Swatch(s)) => {
                        let i = (Scheme::ALL.iter().position(|x| *x == s).unwrap_or(0) as i32 + by).clamp(0, 5) as usize;
                        self.st.focus = Some(Ctl::Swatch(Scheme::ALL[i]));
                        self.activate(Ctl::Swatch(Scheme::ALL[i]));
                    }
                    _ => {}
                }
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                if let Some(f) = self.st.focus { if self.st.enabled(f) { self.activate(f); } }
            }
            Key::Named(NamedKey::ArrowDown) if matches!(self.st.focus, Some(Ctl::Drop(_))) => {
                if let Some(f) = self.st.focus { self.activate(f); }
            }
            Key::Named(NamedKey::PageDown) if self.st.focus == Some(Ctl::Notes) => self.scroll_notes(240),
            Key::Named(NamedKey::PageUp) if self.st.focus == Some(Ctl::Notes) => self.scroll_notes(-240),
            Key::Named(NamedKey::Home) if self.st.focus == Some(Ctl::Notes) => self.scroll_notes(-1_000_000),
            Key::Named(NamedKey::End) if self.st.focus == Some(Ctl::Notes) => self.scroll_notes(1_000_000),
            // A page that scrolls: PageUp, PageDown, Home and End move it.
            Key::Named(NamedKey::PageDown | NamedKey::PageUp | NamedKey::Home | NamedKey::End)
                if self.st.layout.max_scroll(self.st.height) > 0 =>
            {
                let page = self.st.layout.viewport.3 - 2 * super::paint::FADE;
                let dy = match key {
                    Key::Named(NamedKey::PageDown) => page,
                    Key::Named(NamedKey::PageUp) => -page,
                    Key::Named(NamedKey::Home) => -1_000_000,
                    _ => 1_000_000,
                };
                self.scroll_page(dy);
            }
            _ => return,
        }
        self.window.request_redraw();
    }

    fn scroll_notes(&mut self, dy: i32) {
        let limit = super::paint::notes_overflow(&self.st);
        self.st.notes_scroll = (self.st.notes_scroll + dy).clamp(0, limit);
        self.window.request_redraw();
    }

    fn redraw(&mut self) {
        self.tip_drawn = self.tip_up(Instant::now());
        let phys = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else { return };
        let surface = match self.surface.get() {
            Ok(s) => s,
            Err(e) => { snapflare_core::log!("settings: could not make the surface again: {e}"); return; }
        };
        if let Err(e) = surface.resize(w, h) { snapflare_core::log!("settings: could not resize the surface: {e}"); return; }
        let mut frame = match surface.buffer_mut() {
            Ok(b) => b,
            Err(e) => { snapflare_core::log!("settings: could not get a frame buffer: {e}"); return; }
        };
        let (fw, fh) = (w.get() as usize, h.get() as usize);
        let s = self.dpi.s;
        let expression = crate::look::base::Expression::Primary;
        if !self.field.as_ref().is_some_and(|f| f.fits(fw as u32, fh as u32, s, expression)) {
            self.field = Some(crate::look::base::LightField::new(fw as u32, fh as u32, s, expression));
        }
        let Some(field) = self.field.as_ref() else { return };
        self.cache.set_scale(s);
        let mut dev = snapflare_core::pixels::Pixels::new(&mut frame, fw, fh);
        let (lw, lh) = self.dpi.logical();
        let mut out = snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (lw as i32, lh as i32));
        super::paint::frame(&mut out, &self.st, &mut self.cache, field);
        drop(out);
        let (controls, groups) = present_faces(&self.st);
        let faces = crate::look::glass::Faces { opaque: &controls, dense: &groups };
        crate::look::glass::present_at(&mut frame, fw, self.st.look().glass().opacity, self.glass, faces, s);
        if let Err(e) = frame.present() { snapflare_core::log!("settings: could not present the frame: {e}"); }
    }
}

/// What presents denser than Settings' glass: the faces of the controls (opaque), then the
/// groups (denser glass).
///
/// Controls with a face present opaque: only the glass and the groups carry the desktop.
/// Controls drawn as words or icons on the glass (pages, links, the strip's buttons, the round
/// swatches) stay glass, and so does a segmented control's track around its picked face. An
/// open list is drawn over the controls under it: it replaces them, as one face. The groups
/// (and the Shortcuts and Updates cards) present as denser glass, as much of each as shows in
/// the page's viewport.
pub(crate) fn present_faces(st: &State) -> (Vec<crate::look::glass::Opaque>, Vec<crate::look::glass::Opaque>) {
    use super::layout::Ctl;
    use crate::look::spectral::snap;
    let list = st.open_drop.and_then(|(d, _)| super::paint::drop_rect(st, d));
    let overlaps = |r: &super::layout::Rect, l: &super::layout::Rect| r.0 < l.0 + l.2 && l.0 < r.0 + r.2 && r.1 < l.1 + l.3 && l.1 < r.1 + r.3;
    // A scrolled page's controls show only inside its viewport.
    let view = st.layout.viewport;
    let mut controls: Vec<crate::look::glass::Opaque> = st.layout.ctls.iter()
        .filter(|(c, _)| !matches!(c, Ctl::Nav(_) | Ctl::Swatch(_) | Ctl::SystemPage | Ctl::OpenJson | Ctl::Import
            | Ctl::Export | Ctl::Notes | Ctl::Link(_) | Ctl::StripMinimize | Ctl::StripClose | Ctl::More | Ctl::Value(_)))
        .filter(|(_, r)| !list.as_ref().is_some_and(|l| overlaps(r, l)))
        .filter(|(c, r)| !c.on_page() || (r.1 >= view.1 && r.1 + r.3 <= view.1 + view.3))
        .filter(|(c, _)| !matches!(c, Ctl::Seg(s, j) if st.seg_value(*s) != *j as usize))
        .map(|(c, r)| {
            let radius = match c {
                Ctl::Switch(_) => r.3 as f32 / 2.0,
                Ctl::HoldKey(_) | Ctl::Keycaps(_) => crate::look::radius::KEY,
                Ctl::Seg(..) => snap::radius::SEGMENT,
                _ => snap::radius::CONTROL,
            };
            (r.0, r.1, r.2, r.3, radius)
        })
        .collect();
    if let Some(l) = list { controls.push((l.0, l.1, l.2, l.3, crate::look::radius::MENU)); }
    let l = &st.layout;
    let groups = l.groups.iter().map(|g| g.tile)
        .chain(l.system).chain(l.updates.as_ref().map(|u| u.card))
        .filter_map(|r| super::paint::meet(r, view))
        .map(|r| (r.0, r.1, r.2, r.3, crate::look::radius::TILE))
        .collect();
    (controls, groups)
}

impl crate::resources::Resource for SettingsView {
    fn name(&self) -> &'static str { "Settings" }

    fn bytes(&self) -> usize {
        self.cache.bytes() + self.surface.bytes() + self.field.as_ref().map_or(0, |f| f.bytes())
    }

    /// Minimized, its sprites, its light and its surface go; the next frame makes them.
    fn trim(&mut self, _level: crate::resources::Trim) -> crate::resources::Trimmed {
        let freed = self.cache.bytes() + self.field.take().map_or(0, |f| f.bytes()) + self.surface.free();
        self.cache = Sprites::default();
        crate::resources::Trimmed::Freed(freed)
    }
}

/// A microphone list's pick: the first row is the system default (no id),
/// the others the devices as listed, each kept with its name for when it is
/// not connected.
pub(crate) fn pick_mic(d: &mut AppSettings, rec: &RecordingShown, i: usize) {
    match i.checked_sub(1).and_then(|n| rec.devices().get(n)) {
        Some(m) => { d.record_mic_id = m.id.clone(); d.record_mic_name = m.name.clone(); }
        None => { d.record_mic_id.clear(); d.record_mic_name.clear(); }
    }
}

/// How far to scroll so `r` shows inside `view`, `margin` clear of its
/// top and bottom: up (negative), down, or not at all.
fn reveal_by(view: layout::Rect, r: layout::Rect, margin: i32) -> i32 {
    let (top, bottom) = (view.1 + margin, view.1 + view.3 - margin);
    if r.1 < top { r.1 - top } else if r.1 + r.3 > bottom { r.1 + r.3 - bottom } else { 0 }
}

/// Top left for a `w` x `h` window centred on `monitor`, kept on it; with
/// no monitor, a 1920 x 1080 screen at the origin.
fn centred_origin(monitor: Option<(i32, i32, i32, i32)>, w: u32, h: u32) -> (i32, i32) {
    let (mx, my, mw, mh) = monitor.unwrap_or((0, 0, 1920, 1080));
    (mx + ((mw - w as i32) / 2).max(0), my + ((mh - h as i32) / 2).max(0))
}

/// Where a folder dialog opens: at the folder already chosen, or else the
/// system's folder for that kind of file, or the temp folder.
fn folder_dialog_start(chosen: &str, system_dir: Option<PathBuf>) -> PathBuf {
    if !chosen.is_empty() { return PathBuf::from(chosen); }
    system_dir.unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_centres_on_its_monitor_and_never_starts_off_it() {
        assert_eq!(centred_origin(Some((0, 0, 1920, 1080)), 960, 663), (480, 208));
        assert_eq!(centred_origin(Some((-1280, 0, 1280, 1024)), 960, 663), (-1120, 180));
        assert_eq!(centred_origin(Some((0, 0, 800, 600)), 960, 663), (0, 0));
        assert_eq!(centred_origin(None, 960, 663), (480, 208));
    }

    fn rec_state(s: AppSettings) -> State {
        State::new(s, Page::Recording, Facts::plain(), UpdatesInfo::empty())
    }

    /// The Microphone list: the default first, then each device; a pick
    /// keeps the device's id and name, the default clears both, and a saved
    /// device that is not listed is named with the default in use.
    #[test]
    fn a_microphone_pick_keeps_its_id_and_name() {
        use snapflare_core::record::contract::{Mic, MicList};
        let mut st = rec_state(AppSettings::default());
        st.rec.mics = Some(MicList::Mics {
            devices: vec![Mic { id: "{a}".into(), name: "Desk".into(), is_default: true },
                          Mic { id: "{b}".into(), name: "Headset".into(), is_default: false }],
            default_id: Some("{a}".into()),
        });
        assert_eq!(st.drop_choices(Drop::Mic), ["Windows default", "Desk", "Headset"]);
        assert_eq!(st.drop_index(Drop::Mic), Some(0));
        pick_mic(&mut st.draft, &st.rec.clone(), 2);
        assert_eq!((st.draft.record_mic_id.as_str(), st.draft.record_mic_name.as_str()), ("{b}", "Headset"));
        assert_eq!((st.drop_index(Drop::Mic), st.drop_words(Drop::Mic).as_str()), (Some(2), "Headset"));
        assert!(!st.mic_missing());
        st.draft.record_mic_id = "{gone}".into();
        st.draft.record_mic_name.clear();
        assert!(st.mic_missing());
        assert_eq!(st.drop_words(Drop::Mic), "Saved microphone");
        pick_mic(&mut st.draft, &st.rec.clone(), 0);
        assert!(st.draft.record_mic_id.is_empty() && st.draft.record_mic_name.is_empty());
    }

    /// Each Recording control shows the setting it changes, and what does
    /// not apply now is off: a GIF has no sound, separate tracks need Both.
    #[test]
    fn the_recording_rows_show_their_settings_and_dim_what_does_not_apply() {
        use snapflare_core::settings::RecordFormat;
        let mut s = AppSettings::default();
        s.set_record_format(RecordFormat::Mkv);
        s.record_fps = 30;
        s.record_countdown = 5;
        s.record_gif_width = 0;
        let st = rec_state(s.clone());
        assert_eq!([st.seg_value(Seg::RecordFormat), st.seg_value(Seg::FrameRate), st.seg_value(Seg::Countdown),
                    st.seg_value(Seg::GifWidth), st.seg_value(Seg::Quality)], [1, 0, 2, 3, 1]);
        assert!(!st.enabled(Ctl::Switch(Toggle::Tracks)), "Sound None");
        s.record_sound = "Both".into();
        let st = rec_state(s.clone());
        assert!(st.enabled(Ctl::Switch(Toggle::Tracks)) && st.enabled(Ctl::Drop(Drop::Mic)));
        s.set_record_format(RecordFormat::Gif);
        let st = rec_state(s);
        assert!(!st.enabled(Ctl::Switch(Toggle::Tracks)) && !st.enabled(Ctl::Drop(Drop::Mic))
                && !st.enabled(Ctl::Seg(Seg::AudioKbps, 0)));
        // Frame rate offers the GIF's rates itself, live, and More has no second GIF frame rate row.
        assert!(st.enabled(Ctl::Seg(Seg::GifFps, 0)), "the GIF's frame rates are on the Frame rate row");
        assert!(st.layout.ctls.iter().all(|(c, _)| !matches!(c, Ctl::Seg(Seg::FrameRate, _))));
        let open = st.layout.groups.iter().flat_map(|g| &g.rows).filter(|r| r.label == "Frame rate").count();
        assert_eq!(open, 1);
    }

    #[test]
    fn a_control_is_scrolled_just_into_view() {
        let view = (209, 52, 751, 567);
        assert_eq!(reveal_by(view, (300, 100, 50, 30), 12), 0);
        assert_eq!(reveal_by(view, (300, 40, 50, 30), 12), 40 - 64);
        assert_eq!(reveal_by(view, (300, 600, 50, 30), 12), 630 - (52 + 567 - 12));
    }

    #[test]
    fn chords_read_as_one_keycap_per_key() {
        let s = AppSettings::default();
        assert_eq!(chord_words(&s, HotkeyAction::Capture), ["PrtSc"]);
        let mut t = s.clone();
        t.set_hotkey_for(HotkeyAction::CaptureText, None);
        assert_eq!(chord_words(&t, HotkeyAction::CaptureText), ["Not set"]);
        t.set_hotkey_for(HotkeyAction::CaptureText, Some(snapflare_core::Hotkey {
            modifiers: snapflare_core::Modifiers::CONTROL | snapflare_core::Modifiers::SHIFT, virtual_key: 0x54 }));
        assert_eq!(chord_words(&t, HotkeyAction::CaptureText), ["Ctrl", "Shift", "T"]);
    }
}
