//! The tray icon's menu on Windows, drawn by the app in the look (board:
//! Tray, 2026-11-20), since a native Win32 menu can't be styled. macOS and
//! Linux keep their native menus.
//!
//! A borderless, always-on-top window opened over the taskbar where the icon
//! was clicked: a header with the mark, captions over rows with icons and
//! keycaps, option rows of chips, and the update and quit rows. It closes
//! when it loses focus, on Esc, or when a row is picked; the tray loop then
//! runs the picked action through the same code as the native menu's events.
//! The Format and Sound chips only choose and leave it open. Every state is
//! the same height.
//!
//! It is kept out of screenshots and recordings, so a capture started from it
//! never shows it.
//!
//! With recent captures kept, a Recent pane on its right shows them as
//! thumbnails, newest first: a click copies one, Shift+click opens it in the
//! editor.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use softbuffer::{Context, Surface};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId, WindowLevel};

use snapflare_core::pixels::{PixelWriter, Pixels};
use snapflare_core::text::ui::{self, Curve, Style, Weight};
use snapflare_core::settings::RecordFormat;
use snapflare_platform::recorder::RecordingOptions;
use crate::tray::{AttKey, AttPick, TrayEvent};

use crate::look::base::{Expression, LightField};
use crate::look::icon::{self, Icon};
use crate::look::paint::{self as lp, Rgba};
use crate::look::widgets::{self, Key as WKey, Sprites, State as WState};
use crate::look::{self as lk, strip, text, Look};

/// The menu's width, and its inner padding.
/// Windows: how long after opening a foreground change is still the
/// click's own and does not close a menu that never had focus.
const FOREGROUND_GRACE: Duration = Duration::from_millis(150);

const W: i32 = 340;
/// The room between the window's edge and a section's panel, and under the last row.
const PAD: i32 = 8;
const HEADER_H: i32 = 48;
/// A section title's band above its panel: the first under the header, then
/// the others a step taller (the room after the panel before), so a new
/// section reads further off than the next row.
const CAP_H: i32 = 26;
const CAP_GAP_H: i32 = 36;
/// A title's text ends this far above its panel.
const CAP_ABOVE: i32 = 5;
/// A panel's room above its first row and below its last.
const TILE_PAD: i32 = 4;
/// A row's inset from its panel's sides (the hover slab's too).
const ROW_INSET: i32 = 3;
const ROW_H: i32 = 32;
const OPT_H: i32 = 28;
const SEP_H: i32 = 17;
const CHIP_H: i32 = 22;
/// Where captions, option captions and icons start.
const TEXT_X: i32 = PAD + 10;
/// An option row's caption column.
const CAPTION_W: i32 = 50;
const LABEL_X: i32 = TEXT_X + 15 + 10;
/// The right edge everything in a row ends at.
const RIGHT: i32 = W - PAD - 10;
/// Room between a row's label and its keys.
const KEY_GAP: i32 = 12;
/// Space between the menu and the taskbar or the screen's edge.
const GAP: i32 = 10;

const QUIT: &str = "Quit Snapflare";

fn row_style() -> Style { Style::new(13.0, Weight::Medium) }
/// A section title is never quieter than the labels it heads.
fn cap_style() -> Style { Style::new(12.0, Weight::SemiBold) }
fn opt_style() -> Style { Style::new(12.0, Weight::Regular) }
fn chip_style() -> Style { Style::new(11.5, Weight::Medium) }
fn key_style() -> Style { Style::new(11.0, Weight::Medium) }

/// What the menu shows: the keys as set in Settings and what is going on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuState {
    pub capture_key: Option<String>,
    pub full_key: Option<String>,
    pub record_key: Option<String>,
    /// Where a recording is: the Record panel's first row.
    pub record: RecordRow,
    /// A delayed capture counts down: the Capture row cancels it.
    pub capture_counting: bool,
    /// A stopped recording is being finished on the finish queue: its row
    /// says so in Annotate's place (there is nothing new to annotate yet).
    pub saving: bool,
    /// Which sound a recording started here takes.
    pub sound: RecordingOptions,
    /// A region has been captured, so "Last region" has one to take.
    pub last_region: bool,
    /// What recordings end as (a GIF has no sound).
    pub format: RecordFormat,
    /// The update row's words when not "Check for updates" ("Update to
    /// 1.8.1", "Updating to 1.8.1..."), and whether it carries the dot.
    pub update: Option<String>,
    pub update_dot: bool,
    /// Snapflare is quitting: the menu is only what is finishing, and
    /// "Quit now" once it is offered.
    pub finishing: Option<Finishing>,
    /// What needs the person, first first: each row's picks under it.
    pub attention: Vec<AttentionItem>,
    /// The held copies' line (`HELD_TRAY_ROW`), while copies are kept until
    /// a restart.
    pub held_line: Option<String>,
    /// The attention row whose Discard asks whether to delete the
    /// unconfirmed final too.
    pub asking: Option<AttKey>,
}

/// One attention row: what it is about, its line, its picks, and for an
/// unconfirmed final its Discard's question (`DISCARD_UNCONFIRMED`, its
/// drive filled; its `<name>` reads "copy", the file being the row's title
/// above it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttentionItem {
    pub key: AttKey,
    /// The file's name, or a drive's.
    pub label: String,
    pub picks: Vec<AttPick>,
    pub ask: Option<String>,
}

/// The most attention rows the menu shows at once; the section's title
/// counts them all, and the next shows once one is answered.
pub const ATTENTION_SHOWN: usize = 2;

/// The room between two attention rows' groups (a row and its picks).
const ITEM_GAP: i32 = 6;
/// An asked question's own line under its row's title, and the quiet "<n>
/// more after these" line under the last row shown.
const ASK_H: i32 = 20;
const MORE_H: i32 = 18;
/// The warning mark in an attention row's icon column.
const WARN_MARK: usize = 14;
/// What a finish under way says at Annotate's right.
pub const FINISHING_SHORT: &str = "Finishing...";

/// "1 more after these", "2 more after these".
fn more_words(n: usize) -> String { format!("{n} more after these") }

/// The section title: `ATTENTION_ROW`'s words for `n`.
fn attention_title(n: usize) -> String {
    if n == 1 { return "1 save needs your attention".to_owned(); }
    snapflare_core::record::contract::words::ATTENTION_ROW.replace("<n>", &n.to_string())
}

/// Where a recording is, as the Record panel's first row shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordRow {
    /// Nothing records: Record, which opens the record picker.
    Idle,
    /// A recording's countdown runs: Cancel countdown.
    Counting,
    /// From the press until the session says it started.
    Starting,
    /// Recording or paused: Stop recording.
    Recording,
    /// Stop was asked and the session is ending its file.
    Stopping,
    /// The last recording is becoming a GIF: Cancel GIF.
    MakingGif,
}

/// The words of the rows that only say what is under way.
pub const STARTING: &str = "Starting the recording...";
pub const FINISHING: &str = "Finishing the recording...";
pub const CANCEL_COUNTDOWN: &str = "Cancel countdown";

/// What a quitting Snapflare's menu shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finishing {
    /// "Finishing the recording...", and the like.
    pub label: &'static str,
    pub quit_now: bool,
}

/// The quitting menu's one action: the tray's Quit, which then means
/// "Quit now".
const QUIT_NOW: &str = "Quit now";

pub enum MenuOutcome {
    Closed,
    Run(TrayEvent),
    /// Recent capture `index` (newest first): copy it, or edit it.
    Recent { index: usize, edit: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Run(TrayEvent),
    Sound(RecordingOptions),
    /// Record as this format.
    Format(RecordFormat),
    /// Recent capture `n`.
    Recent(usize),
    /// An unconfirmed final's Discard: its question first.
    Ask(AttKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Row,
    Chip,
    /// A recent capture's thumbnail in the Recent pane.
    Recent,
}

/// The Recent pane: its cells (2 across, 5 down) and the room between.
const CELL: (i32, i32) = (crate::recent::THUMB.0 as i32 + 4, crate::recent::THUMB.1 as i32 + 4);
const CELL_GAP: i32 = 8;
const RECENT_COLS: usize = 2;
const COL_W: i32 = 2 * 16 + 2 * CELL.0 + CELL_GAP;

#[derive(Debug, Clone)]
struct Item {
    kind: Kind,
    /// x, y, width, height in the window.
    rect: (i32, i32, i32, i32),
    label: String,
    icon: Option<Icon>,
    /// The keycaps at the row's right, or "Not set".
    keys: Option<Keys>,
    act: Act,
    enabled: bool,
}

/// A row's keys as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Keys {
    /// One cap per key.
    Caps(Vec<String>),
    /// Too wide beside the label: one compact cap ("Ctrl+Shift+PrtSc").
    Compact(String),
    NotSet,
    /// What is under way, quiet, where the keys would be ("Finishing...").
    Status(&'static str),
    /// The row opens a page elsewhere: a ">" at the right edge.
    Chevron,
}

#[derive(Debug, Clone, Default)]
struct Layout {
    items: Vec<Item>,
    /// Section titles: their text's top, text.
    captions: Vec<(i32, String)>,
    /// Option rows' captions: row top, text.
    opt_captions: Vec<(i32, &'static str)>,
    /// A line of quiet text in a chip row's place: row top, text.
    notes: Vec<(i32, &'static str)>,
    /// A quiet line at the label's x: its band's top and height, its words
    /// and their ink (an asked question, "1 more after these").
    lines: Vec<(i32, i32, String, u32)>,
    /// Separators: their line's y.
    seps: Vec<i32>,
    /// Each section's panel: x, y, width, height.
    tiles: Vec<(i32, i32, i32, i32)>,
    h: i32,
}

fn chip_w(label: &str) -> i32 { ui::width(label, chip_style()).ceil() as i32 + 18 }

/// The keys for a row whose label is `label`, from a chord as `describe`
/// writes it ("Ctrl + Shift + R"): one cap with its keys joined by `+` when
/// it fits beside the full label with [`KEY_GAP`] between, else one compact
/// cap.
fn keys_for(label: &str, chord: Option<&str>) -> Keys {
    let Some(chord) = chord else { return Keys::NotSet };
    let words: Vec<String> = chord.split(" + ").map(|w| crate::settings_form::short_key(w).to_owned()).collect();
    let room = RIGHT - (LABEL_X + ui::width(label, row_style()).ceil() as i32 + KEY_GAP);
    let refs: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
    if chord_w(&refs) <= room { return Keys::Caps(words); }
    let compact = words.join("+");
    Keys::Compact(ui::fit_middle(&compact, key_style(), (room - 2 * CAP_PAD as i32).max(20) as f32))
}

fn layout(s: &MenuState) -> Layout {
    let mut l = Layout::default();
    let mut y = HEADER_H;
    // A section: its title, then its panel, open until `close` (the panel's top is kept in
    // `top`).
    let mut top = 0;
    let caption = |l: &mut Layout, y: &mut i32, top: &mut i32, text: &str| {
        let band = if l.captions.is_empty() { CAP_H } else { CAP_GAP_H };
        l.captions.push((*y + band - CAP_ABOVE - ui::line_height(cap_style()).round() as i32, text.to_owned()));
        *y += band;
        *top = *y;
        *y += TILE_PAD;
    };
    let close = |l: &mut Layout, y: &mut i32, top: i32| {
        *y += TILE_PAD;
        l.tiles.push((PAD, top, W - 2 * PAD, *y - top));
    };
    let row = |l: &mut Layout, y: &mut i32, label: String, icon: Icon, keys: Option<Keys>, act: Act, enabled: bool| {
        let x = PAD + ROW_INSET;
        l.items.push(Item { kind: Kind::Row, rect: (x, *y, W - 2 * x, ROW_H), label, icon: Some(icon), keys, act, enabled });
        *y += ROW_H;
    };
    let chips = |l: &mut Layout, y: &mut i32, caption: &'static str, list: &[(&'static str, Act, bool)]| {
        l.opt_captions.push((*y, caption));
        let mut x = TEXT_X + CAPTION_W + 6;
        for &(label, act, enabled) in list {
            let w = chip_w(label);
            l.items.push(Item { kind: Kind::Chip, rect: (x, *y + (OPT_H - CHIP_H) / 2, w, CHIP_H), label: label.to_owned(), icon: None, keys: None, act, enabled });
            x += w + 6;
        }
        *y += OPT_H;
    };
    let keys = |label: &str, k: &Option<String>| Some(keys_for(label, k.as_deref()));

    // Quitting: what still finishes, and the way out once there is one.
    if let Some(f) = s.finishing {
        caption(&mut l, &mut y, &mut top, "Quitting");
        let icon = if f.label.contains("update") { Icon::Update }
            else if f.label.contains("recording") || f.label.contains("GIF") { Icon::Record }
            else { Icon::Capture };
        row(&mut l, &mut y, f.label.into(), icon, None, Act::Run(TrayEvent::None), false);
        close(&mut l, &mut y, top);
        if f.quit_now {
            l.seps.push(y + 8);
            y += SEP_H;
            row(&mut l, &mut y, QUIT_NOW.into(), Icon::Quit, None, Act::Run(TrayEvent::Exit), true);
        }
        l.h = y + PAD;
        return l;
    }

    // What needs the person: each row's line (a click shows its notice
    // again), its picks under it at the line's start.
    if !s.attention.is_empty() {
        caption(&mut l, &mut y, &mut top, &attention_title(s.attention.len()));
        let room = (RIGHT - LABEL_X) as f32;
        for (n, it) in s.attention.iter().take(ATTENTION_SHOWN).enumerate() {
            // A new file reads further off than its own picks.
            if n > 0 { y += ITEM_GAP; }
            let asking = s.asking == Some(it.key) && it.ask.is_some();
            // The title is the file's name in every state, keeping its ends
            // (its date and its extension). The warning mark in the icon
            // column is drawn for its act.
            let x = PAD + ROW_INSET;
            l.items.push(Item { kind: Kind::Row, rect: (x, y, W - 2 * x, ROW_H), label: ui::fit_middle(&it.label, row_style(), room),
                                icon: None, keys: None, act: Act::Run(TrayEvent::AttentionNotice(it.key)), enabled: true });
            y += ROW_H;
            // Asked, the question goes on its own quiet line under the title
            // (the file is the title, so the question says "copy").
            if let (Some(ask), true) = (&it.ask, asking) {
                let words = ui::fit_end(&ask.replace("<name>", "copy"), opt_style(), room);
                l.lines.push((y, ASK_H, words, text::SUBLINE));
                y += ASK_H;
            }
            // Keep it comes first: the answer that loses nothing is the default.
            let picks: Vec<(String, Act)> = if asking {
                vec![("Keep it".to_owned(), Act::Run(TrayEvent::Attention(it.key, AttPick::Discard { delete_unconfirmed: false }))),
                     ("Delete it".to_owned(), Act::Run(TrayEvent::Attention(it.key, AttPick::Discard { delete_unconfirmed: true })))]
            } else {
                it.picks.iter().map(|p| {
                    let act = match p {
                        AttPick::Discard { .. } if it.ask.is_some() => Act::Ask(it.key),
                        _ => Act::Run(TrayEvent::Attention(it.key, *p)),
                    };
                    (p.label().to_owned(), act)
                }).collect()
            };
            // Under the line; from the icon's column when they would not fit.
            let total: i32 = picks.iter().map(|(t, _)| chip_w(t) + 6).sum::<i32>() - 6;
            let mut x = if LABEL_X + total <= RIGHT { LABEL_X } else { TEXT_X };
            for (label, act) in picks {
                let w = chip_w(&label);
                l.items.push(Item { kind: Kind::Chip, rect: (x, y + (OPT_H - CHIP_H) / 2, w, CHIP_H), label, icon: None, keys: None, act, enabled: true });
                x += w + 6;
            }
            y += OPT_H;
        }
        // More than shown: how many wait after these, quiet, under the last.
        let more = s.attention.len().saturating_sub(ATTENTION_SHOWN);
        if more > 0 {
            y += ITEM_GAP;
            l.lines.push((y, MORE_H, more_words(more), text::HINT));
            y += MORE_H;
        }
        close(&mut l, &mut y, top);
    }

    caption(&mut l, &mut y, &mut top, "Capture");
    if s.capture_counting {
        // A capture asked during the count is dropped: the row ends the count.
        row(&mut l, &mut y, CANCEL_COUNTDOWN.into(), Icon::Cancel, None, Act::Run(TrayEvent::CancelPending), true);
    } else {
        row(&mut l, &mut y, "Capture".into(), Icon::Capture, keys("Capture", &s.capture_key), Act::Run(TrayEvent::Capture), true);
    }
    row(&mut l, &mut y, "Capture full screen".into(), Icon::FullScreen, keys("Capture full screen", &s.full_key),
        Act::Run(TrayEvent::CaptureFullScreen), true);
    chips(&mut l, &mut y, "Delay", &[
        ("3s", Act::Run(TrayEvent::CaptureDelayed(3)), true),
        ("5s", Act::Run(TrayEvent::CaptureDelayed(5)), true),
        ("10s", Act::Run(TrayEvent::CaptureDelayed(10)), true),
    ]);
    chips(&mut l, &mut y, "Also", &[
        ("Last region", Act::Run(TrayEvent::CaptureLastRegion), s.last_region),
        ("Scroll", Act::Run(TrayEvent::CaptureScroll), crate::scroll::supported()),
    ]);
    chips(&mut l, &mut y, "Read", &[
        ("Text", Act::Run(TrayEvent::CaptureText), true),
        ("QR code", Act::Run(TrayEvent::CaptureQr), true),
    ]);
    close(&mut l, &mut y, top);

    caption(&mut l, &mut y, &mut top, "Record");
    let idle = s.record == RecordRow::Idle;
    let none = Act::Run(TrayEvent::None);
    match s.record {
        RecordRow::Recording => row(&mut l, &mut y, "Stop recording".into(), Icon::Stop, keys("Stop recording", &s.record_key),
                                    Act::Run(TrayEvent::StopRecording), true),
        // Esc, the record key again or this row: the recording never starts.
        RecordRow::Counting => row(&mut l, &mut y, CANCEL_COUNTDOWN.into(), Icon::Cancel, None, Act::Run(TrayEvent::CancelPending), true),
        RecordRow::Starting => row(&mut l, &mut y, STARTING.into(), Icon::Record, None, none, false),
        RecordRow::Stopping => row(&mut l, &mut y, FINISHING.into(), Icon::Record, None, none, false),
        RecordRow::MakingGif => row(&mut l, &mut y, "Cancel GIF".into(), Icon::Cancel, None, Act::Run(TrayEvent::CancelGif), true),
        // The record picker: a region, a screen or all of them.
        RecordRow::Idle => row(&mut l, &mut y, "Record".into(), Icon::Record, keys("Record", &s.record_key),
                               Act::Run(TrayEvent::StartRecording(s.sound)), true),
    }
    chips(&mut l, &mut y, "Format", &[
        ("MP4", Act::Format(RecordFormat::Mp4), idle),
        ("MKV", Act::Format(RecordFormat::Mkv), idle),
        ("GIF", Act::Format(RecordFormat::Gif), idle),
    ]);
    if s.format == RecordFormat::Gif {
        l.opt_captions.push((y, "Sound"));
        l.notes.push((y, "GIF has no sound"));
        y += OPT_H;
    } else {
        chips(&mut l, &mut y, "Sound", &[
            ("None", Act::Sound(RecordingOptions::NONE), idle),
            ("Mic", Act::Sound(RecordingOptions::MIC_ONLY), idle),
            ("PC", Act::Sound(RecordingOptions::SYSTEM_ONLY), idle),
            ("Both", Act::Sound(RecordingOptions::MIC_AND_SYS), idle),
        ]);
    }
    if s.saving {
        // Annotate keeps its row, dimmed as news, and says why at its right.
        row(&mut l, &mut y, "Annotate last recording".into(), Icon::Annotate, Some(Keys::Status(FINISHING_SHORT)), none, false);
    } else {
        row(&mut l, &mut y, "Annotate last recording".into(), Icon::Annotate, None, Act::Run(TrayEvent::AnnotateLastRecording), true);
    }
    close(&mut l, &mut y, top);

    caption(&mut l, &mut y, &mut top, "Files");
    chips(&mut l, &mut y, "Open", &[
        ("Screenshots", Act::Run(TrayEvent::OpenSaveFolder), true),
        ("Recordings", Act::Run(TrayEvent::OpenRecordingsFolder), true),
    ]);
    chips(&mut l, &mut y, "Convert", &[
        ("Image", Act::Run(TrayEvent::ConvertImage), true),
        ("Video", Act::Run(TrayEvent::ConvertVideo), true),
    ]);
    // Copies kept on this computer until a restart: Settings' held rows.
    // It is news with its own mark, and its ">" says it opens Settings.
    if let Some(line) = &s.held_line {
        let line = ui::fit_end(line, row_style(), (RIGHT - LABEL_X - CHEVRON_ROOM) as f32);
        row(&mut l, &mut y, line, Icon::Info, Some(Keys::Chevron), Act::Run(TrayEvent::HeldKept), true);
    }
    close(&mut l, &mut y, top);

    l.seps.push(y + 8);
    y += SEP_H;
    row(&mut l, &mut y, "Settings".into(), Icon::Settings, None, Act::Run(TrayEvent::Settings), true);
    row(&mut l, &mut y, s.update.clone().unwrap_or_else(|| "Check for updates".into()), Icon::Update, None,
        Act::Run(TrayEvent::CheckForUpdates), true);
    row(&mut l, &mut y, QUIT.into(), Icon::Quit, None, Act::Run(TrayEvent::Exit), true);
    l.h = y + PAD;
    l
}

/// The room a row's ">" takes at the right: the 10 px chevron and a gap.
const CHEVRON_ROOM: i32 = 14;

/// The menu's layout with the Recent pane's cells, one per kept capture
/// (`recent`: how many, or `None` without the pane).
fn full_layout(s: &MenuState, recent: Option<usize>) -> Layout {
    let mut l = layout(s);
    if let Some(n) = recent {
        let (x0, y0) = (W + 16, HEADER_H + CAP_H);
        for i in 0..n.min(crate::recent::KEEP) {
            let (c, r) = ((i % RECENT_COLS) as i32, (i / RECENT_COLS) as i32);
            l.items.push(Item { kind: Kind::Recent, rect: (x0 + c * (CELL.0 + CELL_GAP), y0 + r * (CELL.1 + CELL_GAP), CELL.0, CELL.1),
                                label: String::new(), icon: None, keys: None, act: Act::Recent(i), enabled: true });
        }
    }
    l
}

/// Where the line under the Recent grid goes: its top.
fn recent_caption_y() -> i32 {
    let rows = crate::recent::KEEP.div_ceil(RECENT_COLS) as i32;
    HEADER_H + CAP_H + rows * (CELL.1 + CELL_GAP) + 4
}

/// Where the menu's top left goes for a click at `click`, given its `size`
/// and the work area (`left, top, right, bottom`) of that screen: above the
/// pointer when there is room (a taskbar at the bottom), otherwise below it,
/// starting at the pointer and flipped to end there near the right edge, and
/// always on screen.
fn place(click: (i32, i32), size: (i32, i32), work: (i32, i32, i32, i32), gap: i32) -> (i32, i32) {
    let ((cx, cy), (w, h), (l, t, r, b)) = (click, size, work);
    let above = cy.min(b) - gap - h;
    let y = if above >= t + gap { above } else { cy.max(t) + gap };
    let x = if cx + w <= r - gap { cx } else { cx - w };
    (x.clamp(l + gap, (r - gap - w).max(l + gap)), y.clamp(t + gap, (b - gap - h).max(t + gap)))
}

/// A click inside the work area (`left, top, right, bottom`) came from
/// Windows' hidden-icons popup, which closes as soon as the menu takes focus:
/// it is moved onto the edge the taskbar stands on (where the work area stops
/// short of the `monitor`), so the menu stands on the taskbar like any tray
/// menu instead of floating where the popup was. A click on the taskbar, or
/// with no taskbar edge (auto-hide), is kept.
fn onto_taskbar(click: (i32, i32), work: (i32, i32, i32, i32), monitor: (i32, i32, i32, i32)) -> (i32, i32) {
    let ((cx, cy), (l, t, r, b), (ml, mt, mr, mb)) = (click, work, monitor);
    if !(cx >= l && cx < r && cy >= t && cy < b) { return click; }
    if b < mb { (cx, b) } else if t > mt { (cx, t) } else if l > ml { (l, cy) } else if r < mr { (r, cy) } else { click }
}

pub struct TrayMenu {
    window: Rc<Window>,
    _ctx: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    state: MenuState,
    layout: Layout,
    hover: Option<usize>,
    cache: Sprites,
    /// Focus came at least once, so losing it means the user went elsewhere.
    had_focus: bool,
    /// The foreground window when the menu opened (the taskbar), for the
    /// case where Windows never hands the menu focus: a change means the user
    /// went elsewhere.
    #[cfg(windows)]
    fg_at_open: isize,
    opened: Instant,
    /// The recent captures, newest first; `None` while keeping them is off.
    recent: Option<Arc<Vec<crate::recent::Entry>>>,
    /// Shift is down: a recent capture opens in the editor.
    shift: bool,
    pub outcome: Option<MenuOutcome>,
    /// The window was made transparent for the acrylic glass.
    glass: bool,
    /// The glass's light for the window's size, worked out once.
    field: Option<LightField>,
    /// A Sound chip was clicked (the record hotkey follows Sound from then).
    sound_touched: bool,
    /// The menu opened above the click (a bottom taskbar): when a question
    /// makes it taller, it grows upward, its bottom kept.
    grows_up: bool,
    /// Its scale (the clicked screen's) and logical size.
    dpi: crate::chrome::Dpi,
    /// The Recent thumbnails at the device size for the scale they were made
    /// at, made at the first frame that shows them.
    thumbs: Option<(f32, Vec<image::RgbaImage>)>,
}

impl TrayMenu {
    /// Open the menu for a tray click at `click` (physical screen pixels),
    /// with the Recent pane when `recent` is there.
    pub fn new(loop_target: &ActiveEventLoop, click: (i32, i32), state: MenuState,
               recent: Option<Arc<Vec<crate::recent::Entry>>>) -> Result<Self> {
        let lay = full_layout(&state, recent.as_ref().map(|r| r.len()));
        let width = W + if recent.is_some() { COL_W } else { 0 };
        let (work, monitor) = screen_areas(loop_target, click);
        let click = onto_taskbar(click, work, monitor);
        // At the clicked screen's scale: every length placed here is device pixels.
        let mut dpi = crate::chrome::Dpi::plan(crate::chrome::scale_at(click), (width as u32, lay.h as u32), Some(work));
        let size = dpi.device();
        let (dw, dh) = (size.width as i32, size.height as i32);
        let (x, y) = place(click, (dw, dh), work, dpi.px(GAP));
        let grows_up = y + dh <= click.1;
        let (attrs, glass) = crate::look::glass::attrs(crate::chrome::frameless(WindowAttributes::default())
            .with_title("Snapflare")
            .with_resizable(false)
            .with_visible(false)
            .with_inner_size(size)
            .with_position(PhysicalPosition::new(x, y))
            .with_window_level(WindowLevel::AlwaysOnTop));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        let window = loop_target.create_window(attrs).map(Rc::new)
            .map_err(|e| anyhow!("create_window (tray menu): {e}"))?;
        dpi.after_create(&window);
        crate::chrome::finish(&window);
        if glass { crate::look::glass::apply(&window); }
        #[cfg(windows)]
        let _ = crate::recording_indicator::exclude_from_capture(&window);
        window.set_cursor(CursorIcon::Default);
        crate::reveal::cloak(&window);
        window.set_visible(true);
        let ctx = Context::new(window.clone()).map_err(|e| anyhow!("softbuffer Context::new (tray menu): {e}"))?;
        let surface = Surface::new(&ctx, window.clone()).map_err(|e| anyhow!("softbuffer Surface::new (tray menu): {e}"))?;
        let mut me = TrayMenu {
            window, _ctx: ctx, surface, state, layout: lay, hover: None, cache: Sprites::default(), had_focus: false,
            glass, field: None, sound_touched: false, grows_up, dpi, thumbs: None,
            #[cfg(windows)]
            fg_at_open: foreground(),
            opened: Instant::now(),
            recent, shift: false,
            outcome: None,
        };
        me.redraw();
        crate::reveal::uncloak(&me.window);
        me.window.focus_window();
        Ok(me)
    }

    pub fn window_id(&self) -> WindowId { self.window.id() }

    /// The sound chosen here, kept by the tray for the next time it opens.
    pub fn sound(&self) -> RecordingOptions { self.state.sound }

    /// A Sound chip was clicked, its value new or not.
    pub fn sound_touched(&self) -> bool { self.sound_touched }

    /// The format chosen here.
    pub fn format(&self) -> RecordFormat { self.state.format }

    /// Close when the user went to another window although the menu never
    /// had focus (Windows can refuse it to a background app). Runs on every
    /// pass of the loop; a foreground change wakes one (`foreground`).
    pub fn tick(&mut self) {
        #[cfg(windows)]
        if !self.had_focus && self.outcome.is_none() && self.opened.elapsed() > FOREGROUND_GRACE {
            let fg = foreground();
            if fg != self.fg_at_open && fg != self.hwnd() {
                self.outcome = Some(MenuOutcome::Closed);
            }
        }
        #[cfg(not(windows))]
        let _ = (self.opened, Duration::ZERO);
    }

    /// The end of the moment after opening when a foreground change is the
    /// click's own: the foreground is looked at once more then, in case it
    /// changed meanwhile.
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        let looked = self.opened + FOREGROUND_GRACE + Duration::from_millis(1);
        (cfg!(windows) && !self.had_focus && self.outcome.is_none() && looked > now).then_some(looked)
    }

    #[cfg(windows)]
    fn hwnd(&self) -> isize {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match self.window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    pub fn handle_event(&mut self, event: WindowEvent) {
        // Moved to a screen of another scale: the light and the thumbnails are made again.
        if self.dpi.on_event(&self.window, &event) { self.field = None; self.thumbs = None; }
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::Focused(true) => self.had_focus = true,
            WindowEvent::Focused(false) => if self.had_focus { self.close() },
            WindowEvent::ModifiersChanged(m) => self.shift = m.state().shift_key(),
            WindowEvent::KeyboardInput { event: winit::event::KeyEvent { logical_key, state: ElementState::Pressed, .. }, .. } => {
                match logical_key {
                    Key::Named(NamedKey::Escape) => self.close(),
                    Key::Named(NamedKey::Tab) => self.step(if self.shift { -1 } else { 1 }),
                    Key::Named(NamedKey::ArrowDown) => self.step(1),
                    Key::Named(NamedKey::ArrowUp) => self.step(-1),
                    Key::Named(NamedKey::ArrowRight) => self.step(1),
                    Key::Named(NamedKey::ArrowLeft) => self.step(-1),
                    Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                        if let Some(i) = self.hover { self.activate(i); }
                    }
                    _ => {}
                }
            }
            WindowEvent::CursorLeft { .. } => self.set_hover(None),
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = self.dpi.to_logical(position);
                let hit = self.hit(x, y);
                self.window.set_cursor(if hit.is_some() { CursorIcon::Pointer } else { CursorIcon::Default });
                self.set_hover(hit);
            }
            // Picked as the button comes up, like a native menu.
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if let Some(i) = self.hover { self.activate(i); }
            }
            WindowEvent::Resized(_) | WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn close(&mut self) {
        if self.outcome.is_none() { self.outcome = Some(MenuOutcome::Closed); }
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.layout.items.iter().position(|it| {
            let (ix, iy, iw, ih) = it.rect;
            it.enabled && x >= ix && x < ix + iw && y >= iy && y < iy + ih
        })
    }

    fn set_hover(&mut self, h: Option<usize>) {
        if h != self.hover {
            self.hover = h;
            self.window.request_redraw();
        }
    }

    /// Move the keyboard highlight `dir` places through the enabled items.
    fn step(&mut self, dir: i32) {
        let n = self.layout.items.len() as i32;
        if n == 0 { return; }
        let mut i = match self.hover { Some(i) => i as i32, None => if dir > 0 { -1 } else { n } };
        for _ in 0..n {
            i = (i + dir).rem_euclid(n);
            if self.layout.items[i as usize].enabled {
                self.set_hover(Some(i as usize));
                return;
            }
        }
    }

    fn activate(&mut self, i: usize) {
        let Some(it) = self.layout.items.get(i) else { return };
        if !it.enabled || self.outcome.is_some() { return; }
        let recent_n = self.recent.as_ref().map(|r| r.len());
        match it.act {
            Act::Run(ev) => self.outcome = Some(MenuOutcome::Run(ev)),
            Act::Recent(index) => self.outcome = Some(MenuOutcome::Recent { index, edit: self.shift }),
            Act::Sound(o) => {
                self.state.sound = o;
                self.sound_touched = true;
                // The record rows carry the sound, so lay out again.
                self.layout = full_layout(&self.state, recent_n);
                self.window.request_redraw();
            }
            Act::Format(format) => {
                self.state.format = format;
                // GIF swaps the Sound chips for a note; the height is the same.
                self.layout = full_layout(&self.state, recent_n);
                self.window.request_redraw();
            }
            // The row asks its question on a line of its own under its title:
            // the menu grows by that line (upward when it opened above the
            // click), and Keep it, the default, takes the keyboard.
            Act::Ask(key) => {
                self.state.asking = Some(key);
                let before = self.layout.h;
                self.layout = full_layout(&self.state, recent_n);
                if self.layout.h != before {
                    // In device pixels: the window grows by its new height less its
                    // old, so its bottom stays to the pixel when it grows upward.
                    let old = self.dpi.device().height as i32;
                    let logical = (self.dpi.logical().0, self.layout.h as u32);
                    let new = crate::chrome::Dpi::plan(self.dpi.s as f64, logical, None).device().height as i32;
                    if self.grows_up {
                        if let Ok(at) = self.window.outer_position() {
                            self.window.set_outer_position(PhysicalPosition::new(at.x, at.y - (new - old)));
                        }
                    }
                    self.dpi.set_logical(&self.window, logical);
                    self.field = None;
                }
                let keep = self.layout.items.iter().position(|i| i.label == "Keep it");
                self.set_hover(keep);
                self.window.request_redraw();
            }
        }
    }

    fn redraw(&mut self) {
        let phys = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else { return; };
        if self.surface.resize(w, h).is_err() { return; }
        let Ok(mut buf) = self.surface.buffer_mut() else { return; };
        let (fw, fh) = (w.get() as usize, h.get() as usize);
        let s = self.dpi.s;
        let mut dev = Pixels::new(&mut buf, fw, fh);
        let look = lk::current();
        let (pw, ph) = (phys.width, phys.height);
        let field = match self.field.take() {
            Some(f) if f.fits(pw, ph, s, Expression::Menu) => f,
            _ => LightField::new(pw, ph, s, Expression::Menu),
        };
        self.cache.set_scale(s);
        // The Recent thumbnails at this scale's device size, made once.
        if let Some(recent) = self.recent.as_deref() {
            if self.thumbs.as_ref().is_none_or(|(at, _)| *at != s) {
                self.thumbs = Some((s, recent.iter().map(|e| device_thumb(&e.thumb, s)).collect()));
            }
        }
        let thumbs = self.thumbs.as_ref().map(|(_, t)| t.as_slice());
        let logical = self.dpi.logical();
        let mut out = snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (logical.0 as i32, logical.1 as i32));
        draw_with(&mut out, &mut self.cache, look, &field, &self.layout, self.hover, &self.state, self.recent.as_deref().map(|v| v.as_slice()), thumbs);
        self.field = Some(field);
        drop(out);
        drop(dev);
        crate::look::glass::present_at(&mut buf, fw, look.menu_glass().opacity, self.glass,
                                       crate::look::glass::Faces::opaque(&opaque_rects(&self.layout, &self.state)), s);
        let _ = buf.present();
    }
}

/// What presents opaque in the menu: the chips, the keycaps and the Recent tiles (their
/// thumbnails are pictures, shown as they are); only the glass carries the desktop.
fn opaque_rects(l: &Layout, s: &MenuState) -> Vec<crate::look::glass::Opaque> {
    let key = crate::look::radius::KEY;
    l.items.iter().filter_map(|it| match (&it.kind, &it.keys) {
        (Kind::Chip, _) => {
            // A disabled, unpicked chip draws no face (only its words).
            let picked = it.act == Act::Sound(s.sound) || it.act == Act::Format(s.format);
            (it.enabled || picked).then_some((it.rect.0, it.rect.1, it.rect.2, it.rect.3, key))
        }
        (Kind::Recent, _) => Some((it.rect.0, it.rect.1, it.rect.2, it.rect.3, crate::look::radius::TILE)),
        (Kind::Row, Some(Keys::Caps(words))) => {
            let refs: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
            let w = chord_w(&refs);
            Some((RIGHT - w, it.rect.1 + (it.rect.3 - 20) / 2, w, 20, key))
        }
        (Kind::Row, Some(Keys::Compact(t))) => {
            let w = chord_w(&[t.as_str()]);
            Some((RIGHT - w, it.rect.1 + (it.rect.3 - 20) / 2, w, 20, key))
        }
        _ => None,
    }).collect()
}

/// The menu's body: graphite glass with the tray's own light at the top (its grain only
/// inside it, a faint fringe at its head), and each section's panel laid on the smooth glass
/// (no grain under the rows). DWM draws the ring and rounds the corners.
fn body(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, field: &LightField, l: &Layout) {
    let tint = look.menu_glass().tint;
    field.draw(out, tint);
    for &(x, y, w, h) in &l.tiles {
        field.draw_smooth(out, tint, (x, y, w, h));
        lp::blit(out, &widgets::sprite(cache, WKey::Tile { w, h, on: tint }, look), x, y, 1.0);
    }
}

/// The first section title's top (the Recent pane's title sits level with it).
fn first_caption_top() -> i32 { HEADER_H + CAP_H - CAP_ABOVE - ui::line_height(cap_style()).round() as i32 }

fn top_of(band_y: i32, band_h: i32, style: Style) -> i32 {
    band_y + ((band_h as f32 - ui::line_height(style)) / 2.0).round() as i32
}

/// Draw `s` with its line's top at `top`; returns where it ends.
fn put(out: &mut dyn PixelWriter, x: f32, top: i32, s: &str, style: Style, color: u32) -> f32 {
    x + ui::draw_top(out, x, top, s, style, color, Curve::Light)
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
fn draw(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, field: &LightField, l: &Layout, hover: Option<usize>,
        s: &MenuState, recent: Option<&[crate::recent::Entry]>) {
    let thumbs: Option<Vec<image::RgbaImage>> = recent.map(|r| r.iter().map(|e| device_thumb(&e.thumb, out.scale())).collect());
    draw_with(out, cache, look, field, l, hover, s, recent, thumbs.as_deref());
}

/// The menu into `out`, the Recent thumbnails (`thumbs`, one per entry, at
/// `out`'s device size: [`device_thumb`]) drawn 1:1 on the device frame.
#[allow(clippy::too_many_arguments)]
fn draw_with(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, field: &LightField, l: &Layout, hover: Option<usize>,
             s: &MenuState, recent: Option<&[crate::recent::Entry]>, thumbs: Option<&[image::RgbaImage]>) {
    body(out, cache, look, field, l);
    let (w, _) = out.size();
    let k = out.scale();
    // The header: the mark, the name and the version at the menu's right, in
    // the light (no line under it: the light and the first panel mark it).
    lp::blit(out, strip::logo_at(22, k), TEXT_X, (HEADER_H - 22) / 2, 1.0);
    let name = Style::new(14.0, Weight::SemiBold);
    put(out, (TEXT_X + 22 + 9) as f32, top_of(0, HEADER_H, name), "Snapflare", name, text::PRIMARY);
    let vs = Style::new(11.0, Weight::Regular).tabular();
    let v = crate::SHOWN_VERSION;
    // At the header's right end: the menu's, or the Recent pane's.
    let right = if w > W { w - 16 - 1 } else { RIGHT };
    put(out, right as f32 - ui::width(v, vs), top_of(0, HEADER_H, vs), v, vs, text::CAPTION);

    for (y, t) in &l.captions { put(out, TEXT_X as f32, *y, t, cap_style(), text::SUBLINE); }
    for &(y, t) in &l.opt_captions { put(out, TEXT_X as f32, top_of(y, OPT_H, opt_style()), t, opt_style(), text::CAPTION); }
    for &(y, t) in &l.notes { put(out, (TEXT_X + CAPTION_W + 6) as f32, top_of(y, OPT_H, opt_style()), t, opt_style(), text::CAPTION); }
    for (y, h, t, ink) in &l.lines { put(out, LABEL_X as f32, top_of(*y, *h, opt_style()), t, opt_style(), *ink); }
    for &y in &l.seps { lk::lighten(out, PAD, y, W - 2 * PAD, 1, 0.06); }

    for (i, it) in l.items.iter().enumerate() {
        let hot = hover == Some(i) && it.enabled;
        let (x, y, iw, ih) = it.rect;
        match it.kind {
            Kind::Row => {
                if hot {
                    let slab = widgets::sprite(cache, WKey::Slab { w: iw, h: ih }, look);
                    lp::blit(out, &slab, x, y, 1.0);
                }
                let quit = it.label == QUIT;
                // A row that only says what is under way (Starting,
                // Finishing) reads as news, a step quieter than an action,
                // never as a row that is off.
                let status = !it.enabled && it.act == Act::Run(TrayEvent::None);
                // The held copies' line is news too, though it opens Settings.
                let news = it.act == Act::Run(TrayEvent::HeldKept);
                let color = if status || news { text::SUBLINE } else if !it.enabled { text::DISABLED } else if quit { text::SUBLINE } else { text::MENU };
                // Stop recording's mark in the recording red, the same
                // signal as the recording panel's dot: the one row that ends
                // something already running.
                let stop = it.act == Act::Run(TrayEvent::StopRecording);
                let icon_color = if status { text::HINT } else if !it.enabled { text::DISABLED }
                    else if stop { lk::spectral::snap::REC_RED }
                    else if hot { text::SELECTED } else { text::CAPTION };
                if let Some(ic) = it.icon {
                    icon::blit_mask(out, &icon::mask_at(ic, 15, k), TEXT_X, y + (ih - 15) / 2, icon_color);
                }
                // A row that needs the person: the Updates cards' warning
                // mark in the icon column.
                if matches!(it.act, Act::Run(TrayEvent::AttentionNotice(_))) {
                    let m = WARN_MARK as i32;
                    crate::settings_form::paint::mark(out, TEXT_X, y + (ih - m) / 2, WARN_MARK, true, look.scheme.warn());
                }
                let end = put(out, LABEL_X as f32, top_of(y, ih, row_style()), &it.label, row_style(), color);
                if it.act == Act::Run(TrayEvent::CheckForUpdates) && s.update_dot {
                    let mut m = lp::Mask::new_at(6, 6, k);
                    icon::disc(&mut m, 3.0, 3.0, 3.0);
                    icon::blit_mask(out, &m, end.ceil() as i32 + 8, y + ih / 2 - 3, 0xFFFFFF);
                }
                match &it.keys {
                    Some(Keys::NotSet) => {
                        let ns = Style::new(11.5, Weight::Regular);
                        put(out, RIGHT as f32 - ui::width("Not set", ns), top_of(y, ih, ns), "Not set", ns, text::CAPTION);
                    }
                    Some(Keys::Caps(words)) => {
                        let words: Vec<&str> = words.iter().map(|w| w.as_ref()).collect();
                        chord(out, cache, look, RIGHT, y + (ih - 20) / 2, &words);
                    }
                    Some(Keys::Compact(t)) => chord(out, cache, look, RIGHT, y + (ih - 20) / 2, &[t.as_ref()]),
                    Some(Keys::Status(t)) => {
                        let ns = Style::new(11.5, Weight::Regular);
                        put(out, RIGHT as f32 - ui::width(t, ns), top_of(y, ih, ns), t, ns, text::HINT);
                    }
                    Some(Keys::Chevron) => {
                        let ink = if hot { text::SELECTED } else { text::CAPTION };
                        crate::settings_form::paint::chevron_right(out, RIGHT - 10, y + (ih - 10) / 2, ink);
                    }
                    None => {}
                }
            }
            Kind::Chip => {
                let picked = it.act == Act::Sound(s.sound) || it.act == Act::Format(s.format);
                // A chosen chip keeps its look while it can't change (a
                // recording running), at 40 %.
                // Disabled, a picked chip keeps its fill at 60 % and its words a step down, so
                // what is being recorded with still reads; an unpicked one loses its fill.
                let state = if !it.enabled { WState::Disabled } else if hot { WState::Hover } else { WState::Rest };
                let chip = widgets::sprite(cache, WKey::PanelChip { w: iw, h: ih, picked, state }, look);
                lp::blit(out, &chip, x, y, 1.0);
                let color = if picked && it.enabled { text::PRIMARY }
                    else if picked { text::HINT }
                    else if !it.enabled { text::DISABLED } else { text::CHIP };
                let curve = Curve::Light;
                let tw = ui::width(&it.label, chip_style());
                ui::draw_top(out, x as f32 + ((iw as f32 - tw) / 2.0).round(), top_of(y, ih, chip_style()), &it.label, chip_style(), color, curve);
            }
            Kind::Recent => {}
        }
    }
    if let (Some(list), Some(thumbs)) = (recent, thumbs) { draw_recent(out, cache, look, l, hover, list, thumbs); }
}

/// `thumb` (made at twice its box, or at the box by an older Snapflare) at
/// the device size it is drawn at on a frame of scale `s`: fitted to
/// [`crate::recent::THUMB`] logical pixels, then that many device pixels,
/// averaged down (a picture is never stretched up past its own pixels).
fn device_thumb(thumb: &image::RgbaImage, s: f32) -> image::RgbaImage {
    let (tw, th) = thumb.dimensions();
    let (bw, bh) = crate::recent::THUMB;
    let k = (bw as f32 / tw.max(1) as f32).min(bh as f32 / th.max(1) as f32).min(1.0);
    let logical = |v: u32| ((v as f32 * k).round() as u32).max(1);
    let device = |v: u32| (snapflare_core::dpi::to_device(logical(v) as f32, s) as u32).clamp(1, v.max(1));
    let (dw, dh) = (device(tw), device(th));
    if (dw, dh) == (tw, th) { return thumb.clone(); }
    averaged(thumb, dw, dh)
}

/// Where a thumbnail `laid` device pixels big goes in the tile `tile`
/// (logical) on a frame of scale `s` whose origin is `o`: centred in the
/// tile's device box by the size it is drawn at.
fn thumb_spot(tile: (i32, i32, i32, i32), laid: (u32, u32), s: f32, o: (i32, i32)) -> (i32, i32) {
    let d = |v: i32| snapflare_core::dpi::to_device(v as f32, s);
    let (x, y, w, h) = tile;
    (o.0 + d(x) + (d(x + w) - d(x) - laid.0 as i32) / 2, o.1 + d(y) + (d(y + h) - d(y) - laid.1 as i32) / 2)
}

/// `img` averaged down to `w` by `h`: each pixel the alpha-weighted mean of
/// the area of `img` it covers.
fn averaged(img: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    let (sw, sh) = img.dimensions();
    let (kx, ky) = (sw as f32 / w as f32, sh as f32 / h as f32);
    image::RgbaImage::from_fn(w, h, |x, y| {
        let (x0, x1, y0, y1) = (x as f32 * kx, (x + 1) as f32 * kx, y as f32 * ky, (y + 1) as f32 * ky);
        let mut sum = [0.0f32; 4];
        let mut area = 0.0;
        for sy in y0.floor() as u32..(y1.ceil() as u32).min(sh) {
            let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
            for sx in x0.floor() as u32..(x1.ceil() as u32).min(sw) {
                let wgt = wy * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                let p = img.get_pixel(sx, sy).0;
                let a = p[3] as f32 / 255.0 * wgt;
                for c in 0..3 { sum[c] += p[c] as f32 * a; }
                sum[3] += a;
                area += wgt;
            }
        }
        let alpha = if area > 0.0 { sum[3] / area } else { 0.0 };
        let ch = |c: usize| if sum[3] > 0.0 { (sum[c] / sum[3]).round().clamp(0.0, 255.0) as u8 } else { 0 };
        image::Rgba([ch(0), ch(1), ch(2), (alpha * 255.0).round().clamp(0.0, 255.0) as u8])
    })
}

/// Between a chord's keys in its cap: a `+` with this much room either side.
const CHORD_GAP: f32 = 4.0;
/// A cap's room either side of its legend.
const CAP_PAD: f32 = 7.0;

/// A chord's width as one cap: its keys, a `+` between each two, the cap's
/// padding; at least as wide as tall.
fn chord_w(words: &[&str]) -> i32 {
    let plus = ui::width("+", key_style());
    let keys: f32 = words.iter().map(|w| ui::width(w, key_style())).sum();
    let between = (words.len().saturating_sub(1)) as f32 * (2.0 * CHORD_GAP + plus);
    ((keys + between + 2.0 * CAP_PAD).ceil() as i32).max(20)
}

/// A chord as Flashrail draws it: one quiet cap whose right edge is at
/// `right` and top at `y`, the keys in the legend's grey joined by a quieter
/// `+`.
fn chord(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, right: i32, y: i32, words: &[&str]) {
    let cw = chord_w(words);
    let x = right - cw;
    let cap = widgets::sprite(cache, WKey::Key { w: cw, h: 20, small: true }, look);
    lp::blit(out, &cap, x, y, 1.0);
    let keys: f32 = words.iter().map(|w| ui::width(w, key_style())).sum();
    let plus = ui::width("+", key_style());
    let inner = keys + (words.len().saturating_sub(1)) as f32 * (2.0 * CHORD_GAP + plus);
    let mut pen = x as f32 + ((cw as f32 - inner) / 2.0).round();
    let top = top_of(y, 19, key_style());
    for (i, word) in words.iter().enumerate() {
        if i > 0 {
            pen = put(out, pen + CHORD_GAP, top, "+", key_style(), text::CAPTION) + CHORD_GAP;
        }
        pen = put(out, pen, top, word, key_style(), text::SMALL_KEY);
    }
}

/// The Recent pane right of the menu: a hairline apart, its caption, the
/// thumbnails in tiles (the pointed-at one ringed), and under them the
/// pointed-at capture's time and size, or what a click does. With nothing
/// kept yet, it says so.
#[allow(clippy::too_many_arguments)]
fn draw_recent(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, l: &Layout, hover: Option<usize>,
               recent: &[crate::recent::Entry], thumbs: &[image::RgbaImage]) {
    let x0 = W;
    lk::lighten(out, x0, HEADER_H + 8, 1, l.h - HEADER_H - 16, 0.06);
    put(out, (x0 + 16) as f32, first_caption_top(), "Recent", cap_style(), text::SUBLINE);
    let mut hovered: Option<&crate::recent::Entry> = None;
    for (i, it) in l.items.iter().enumerate() {
        let Act::Recent(n) = it.act else { continue };
        let Some(e) = recent.get(n) else { continue };
        let hot = hover == Some(i);
        if hot { hovered = Some(e); }
        let (x, y, cw, ch) = it.rect;
        let tile = widgets::sprite(cache, WKey::Tile { w: cw, h: ch, on: look.menu_glass().tint }, look);
        lp::blit(out, &tile, x, y, 1.0);
        // The thumbnail centered in its tile: placed in logical pixels, laid
        // 1:1 on the device frame at its device size.
        let Some(thumb) = thumbs.get(n) else { continue };
        let (tw, th) = (e.thumb.width(), e.thumb.height());
        let (bw, bh) = crate::recent::THUMB;
        let k = (bw as f32 / tw.max(1) as f32).min(bh as f32 / th.max(1) as f32).min(1.0);
        let (lw, lh) = (((tw as f32 * k).round() as i32).max(1), ((th as f32 * k).round() as i32).max(1));
        let (tx, ty) = (x + (cw - lw) / 2, y + (ch - lh) / 2);
        // On a scaled frame it is centred in the tile's device box by the size
        // it is drawn at (a small capture's is never stretched up to its slot).
        let centred = |s: f32, o: (i32, i32)| thumb_spot((x, y, cw, ch), thumb.dimensions(), s, o);
        let lay = |dev: &mut dyn PixelWriter, tx: i32, ty: i32| {
            let (fw, fh) = dev.size();
            for (px, py, p) in thumb.enumerate_pixels() {
                let (bx, by) = (tx + px as i32, ty + py as i32);
                if bx >= 0 && by >= 0 && bx < fw && by < fh {
                    let under = dev.read(bx, by);
                    let c = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
                    dev.put(bx, by, snapflare_core::pixels::mix(under, c, p[3] as u32));
                }
            }
        };
        let laid = snapflare_core::pixels::on_device(out, |dev, s, o| {
            let (dx, dy) = centred(s, o);
            lay(dev, dx, dy);
        });
        if laid.is_none() { lay(out, tx, ty); }
        if hot {
            let ring = widgets::sprite(cache, WKey::FocusRing { w: cw, h: ch, r: 8 }, look);
            lp::blit(out, &ring, x, y, 1.0);
            lp::blit(out, &ring, x, y, 1.0);
        }
    }
    let cy = recent_caption_y();
    let ss = Style::new(12.0, Weight::Regular);
    match hovered {
        Some(e) => { put(out, (x0 + 16) as f32, cy, &e.caption().replace("  ", " \u{00B7} "), ss, text::SUBLINE); }
        None if recent.is_empty() => {
            let gy = HEADER_H + CAP_H;
            put(out, (x0 + 16) as f32, gy + 4, "Nothing yet", row_style(), text::MENU);
            put(out, (x0 + 16) as f32, gy + 4 + 17 + 4, "Captures you copy or save show here.", ss, text::CAPTION);
        }
        None => {
            // "Click copies, [Shift] + click edits".
            let mut x = put(out, (x0 + 16) as f32, cy, "Click copies,", ss, text::CAPTION) + 6.0;
            let cw = chord_w(&["Shift"]);
            chord(out, cache, look, x as i32 + cw, cy - 2, &["Shift"]);
            x += cw as f32 + 6.0;
            put(out, x, cy, "+ click edits", ss, text::CAPTION);
        }
    }
}

/// The work area (screen minus taskbar) of the screen holding `p`, as
/// `left, top, right, bottom`.
pub(crate) fn work_area(loop_target: &ActiveEventLoop, p: (i32, i32)) -> (i32, i32, i32, i32) { screen_areas(loop_target, p).0 }

/// A screen rectangle: `left, top, right, bottom`.
type Area = (i32, i32, i32, i32);

/// The work area and the whole monitor of the screen nearest `p`.
#[cfg(windows)]
fn screen_areas(_loop_target: &ActiveEventLoop, p: (i32, i32)) -> (Area, Area) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    unsafe {
        let mon = MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let (w, m) = (mi.rcWork, mi.rcMonitor);
            return ((w.left, w.top, w.right, w.bottom), (m.left, m.top, m.right, m.bottom));
        }
    }
    ((0, 0, 1920, 1080), (0, 0, 1920, 1080))
}

/// The work area as the monitor too: winit knows no taskbar here.
#[cfg(not(windows))]
fn screen_areas(loop_target: &ActiveEventLoop, p: (i32, i32)) -> (Area, Area) {
    let area = monitor_area(loop_target, p);
    (area, area)
}

#[cfg(not(windows))]
fn monitor_area(loop_target: &ActiveEventLoop, p: (i32, i32)) -> (i32, i32, i32, i32) {
    let rect = |m: &winit::monitor::MonitorHandle| {
        let (pos, size) = (m.position(), m.size());
        (pos.x, pos.y, pos.x + size.width as i32, pos.y + size.height as i32)
    };
    loop_target.available_monitors().map(|m| rect(&m))
        .find(|&(l, t, r, b)| p.0 >= l && p.0 < r && p.1 >= t && p.1 < b)
        .or_else(|| loop_target.primary_monitor().map(|m| rect(&m)))
        .unwrap_or((0, 0, 1920, 1080))
}

#[cfg(windows)]
fn foreground() -> isize {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> MenuState {
        MenuState {
            capture_key: Some("Print Screen".into()),
            full_key: None,
            record_key: Some("Ctrl + Shift + R".into()),
            record: RecordRow::Idle,
            capture_counting: false,
            saving: false,
            sound: RecordingOptions::NONE,
            last_region: true,
            format: RecordFormat::Mp4,
            update: None,
            update_dot: false,
            finishing: None,
            attention: Vec::new(),
            held_line: None,
            asking: None,
        }
    }

    /// Two recordings parked on the person and a held copy told of.
    fn attention() -> Vec<AttentionItem> {
        use snapflare_core::record::contract::RecId;
        vec![
            AttentionItem { key: AttKey::Parked(RecId(1)), label: "Snapflare 2026-11-27 at 21.14.03.mp4".into(),
                            picks: vec![AttPick::TryAgain, AttPick::SaveElsewhere, AttPick::Discard { delete_unconfirmed: false }],
                            ask: Some("Also delete the unconfirmed <name> on NAS?".into()) },
            AttentionItem { key: AttKey::Parked(RecId(2)), label: "demo.mkv".into(),
                            picks: vec![AttPick::PutBack, AttPick::Discard { delete_unconfirmed: false }], ask: None },
            AttentionItem { key: AttKey::Held(3), label: "notes.png".into(),
                            picks: vec![AttPick::PutBack, AttPick::DeleteCopy], ask: None },
        ]
    }

    /// The attention group lists what needs the person, first first, each
    /// row's picks under it inside the menu; its title counts every row;
    /// a row's line shows its notice; an unconfirmed final's Discard asks
    /// first, in the row's own place, and its answers carry the choice.
    #[test]
    fn the_attention_group_lists_each_row_with_its_picks() {
        let s = MenuState { attention: attention(), ..state() };
        let l = layout(&s);
        assert_eq!(l.captions[0].1, "3 saves need your attention");
        assert_eq!(l.captions[1].1, "Capture");
        assert_eq!(find(&l, "demo.mkv").act, Act::Run(TrayEvent::AttentionNotice(AttKey::Parked(snapflare_core::record::contract::RecId(2)))));
        assert!(l.items.iter().all(|i| i.label != "notes.png"), "two rows at most");
        assert_eq!(find(&l, "Discard").act, Act::Ask(AttKey::Parked(snapflare_core::record::contract::RecId(1))));
        assert_eq!(find(&l, "Put it back").act, Act::Run(TrayEvent::Attention(AttKey::Parked(snapflare_core::record::contract::RecId(2)), AttPick::PutBack)));
        for it in l.items.iter().filter(|i| i.kind == Kind::Chip) { assert!(it.rect.0 + it.rect.2 <= RIGHT, "{} past the edge", it.label); }
        // two rows shown, then how many more wait after them
        assert_eq!(l.lines, [(l.lines[0].0, MORE_H, "1 more after these".to_owned(), text::HINT)]);
        assert_eq!(l.h, layout(&state()).h + CAP_GAP_H + 2 * TILE_PAD + 2 * (ROW_H + OPT_H) + 2 * ITEM_GAP + MORE_H);
        let asked = layout(&MenuState { asking: Some(AttKey::Parked(snapflare_core::record::contract::RecId(1))), ..s.clone() });
        assert_eq!(asked.h, l.h + ASK_H, "the question has a line of its own");
        let key = AttKey::Parked(snapflare_core::record::contract::RecId(1));
        assert_eq!(find(&asked, "Delete it").act, Act::Run(TrayEvent::Attention(key, AttPick::Discard { delete_unconfirmed: true })));
        assert_eq!(find(&asked, "Keep it").act, Act::Run(TrayEvent::Attention(key, AttPick::Discard { delete_unconfirmed: false })));
        assert!(find(&asked, "Keep it").rect.0 < find(&asked, "Delete it").rect.0, "Keep it, the default, first");
        // the title stays the file's name; the question is its own quiet line under it
        assert_eq!(find(&asked, "Snapflare 2026-11-27 at 21.14.03.mp4").act, Act::Run(TrayEvent::AttentionNotice(key)));
        let title_y = find(&asked, "Snapflare 2026-11-27 at 21.14.03.mp4").rect.1;
        assert_eq!(asked.lines[0], (title_y + ROW_H, ASK_H, "Also delete the unconfirmed copy on NAS?".to_owned(), text::SUBLINE));
        let one = layout(&MenuState { attention: attention()[1..2].to_vec(), ..state() });
        assert_eq!(one.captions[0].1, "1 save needs your attention");
        assert!(one.lines.is_empty(), "nothing more after it");
        assert_eq!(more_words(2), "2 more after these");
        // the held line sits last in Files, whole, and opens Settings' rows
        let held = layout(&MenuState { held_line: Some("2 files kept on this computer until a restart".into()), ..state() });
        let line = find(&held, "2 files kept on this computer until a restart");
        assert_eq!((line.act, line.icon, line.keys.clone()), (Act::Run(TrayEvent::HeldKept), Some(Icon::Info), Some(Keys::Chevron)));
        assert_eq!(held.h, layout(&state()).h + ROW_H);
    }

    fn field(w: usize, h: usize) -> LightField { LightField::new(w as u32, h as u32, 1.0, Expression::Menu) }

    fn find<'a>(l: &'a Layout, label: &str) -> &'a Item {
        l.items.iter().find(|i| i.label == label).unwrap_or_else(|| panic!("no {label}"))
    }

    /// The menu plain, hovered and with recents, pixel for pixel as before
    /// the logos were built in.
    #[test]
    fn the_menu_keeps_its_golden_pixels() {
        let entries: Vec<crate::recent::Entry> = (0..3).map(|i| crate::recent::Entry {
            id: format!("{i}"), ms: 1_795_140_000_000 + i as u64 * 60_000, size: (1280, 720),
            thumb: image::RgbaImage::from_pixel(96, 54, image::Rgba([40, 90 + i as u8 * 40, 160, 255])),
        }).collect();
        type Case = (MenuState, Option<&'static str>, Option<Vec<crate::recent::Entry>>);
        let cases: Vec<Case> = vec![
            (state(), None, None),
            (MenuState { record: RecordRow::Recording, ..state() }, Some("Stop recording"), None),
            (state(), None, Some(entries)),
        ];
        let got: Vec<u64> = cases.into_iter().map(|(s, hover_label, recent)| {
            let l = full_layout(&s, recent.as_ref().map(|r| r.len()));
            let (w, h) = ((W + if recent.is_some() { COL_W } else { 0 }) as usize, l.h as usize);
            let mut buf = vec![0u32; w * h];
            let hover = hover_label.and_then(|t| l.items.iter().position(|i| i.label == t));
            draw(&mut Pixels::new(&mut buf, w, h), &mut Sprites::default(), Look::EDITOR, &field(w, h), &l, hover, &s, recent.as_deref());
            crate::look::fingerprint(&buf)
        }).collect();
        assert_eq!(got, [11055703856528089823u64, 16999598856146315331, 92900786940433495], "the tray menu's pixels changed");
    }

    #[test]
    fn stop_recordings_mark_is_the_recording_red_and_no_other_icon_is() {
        let s = MenuState { record: RecordRow::Recording, ..state() };
        let l = full_layout(&s, None);
        let (w, h) = (W as usize, l.h as usize);
        let mut buf = vec![0u32; w * h];
        draw(&mut Pixels::new(&mut buf, w, h), &mut Sprites::default(), Look::EDITOR, &field(w, h), &l, None, &s, None);
        let red = |p: u32| (p >> 16 & 0xFF) > 0xC0 && (p >> 8 & 0xFF) < 0x60;
        for it in l.items.iter().filter(|i| i.kind == Kind::Row && i.icon.is_some()) {
            let (_, y, _, ih) = it.rect;
            let any = (y..y + ih).any(|py| (TEXT_X..TEXT_X + 15).any(|px| red(buf[py as usize * w + px as usize])));
            assert_eq!(any, it.label == "Stop recording", "{}", it.label);
        }
    }

    #[test]
    fn every_state_is_the_same_height_and_fits_a_small_screen() {
        let base = layout(&state()).h;
        let mut every: Vec<MenuState> = [RecordRow::Counting, RecordRow::Starting, RecordRow::Recording, RecordRow::Stopping,
                                         RecordRow::MakingGif]
            .into_iter().map(|record| MenuState { record, ..state() }).collect();
        every.extend([MenuState { format: RecordFormat::Gif, ..state() }, MenuState { format: RecordFormat::Mkv, ..state() },
                      MenuState { capture_counting: true, ..state() }, MenuState { saving: true, ..state() },
                      MenuState { update: Some("Updating to 1.8.1...".into()), ..state() }]);
        for s in every {
            assert_eq!(layout(&s).h, base, "{s:?}");
        }
        assert!(base + 2 * GAP <= 720 - 48, "{base} px tall");
        // 48 header, one 26 px title band and two 36 px ones, three panels'
        // top and bottom room, seven rows, seven option rows, the separator
        // and the bottom padding: 615.
        assert_eq!(base, HEADER_H + CAP_H + 2 * CAP_GAP_H + 3 * 2 * TILE_PAD + 7 * ROW_H + 7 * OPT_H + SEP_H + PAD);
        assert_eq!(base, 615);
    }

    #[test]
    fn labels_are_never_cut_and_keys_collapse_when_they_would_be() {
        let worst = "Ctrl + Shift + Alt + Win + Print Screen";
        for label in ["Capture", "Capture full screen", "Record", "Stop recording"] {
            match keys_for(label, Some(worst)) {
                Keys::Caps(words) => {
                    let refs: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
                    assert!(LABEL_X + ui::width(label, row_style()).ceil() as i32 + KEY_GAP + chord_w(&refs) <= RIGHT, "{label}");
                }
                Keys::Compact(t) => {
                    assert!(LABEL_X + ui::width(label, row_style()).ceil() as i32 + KEY_GAP + chord_w(&[&t]) <= RIGHT, "{label}: {t}");
                }
                Keys::NotSet | Keys::Status(_) | Keys::Chevron => unreachable!(),
            }
        }
        assert_eq!(keys_for("Capture", Some("Print Screen")), Keys::Caps(vec!["PrtSc".into()]));
        assert_eq!(keys_for("Capture", None), Keys::NotSet);
        assert!(matches!(keys_for("Capture full screen", Some(worst)), Keys::Compact(t) if t.contains('+')));
    }

    #[test]
    fn gif_swaps_the_sound_chips_for_a_note_and_converting_offers_cancel() {
        let gif = layout(&MenuState { format: RecordFormat::Gif, ..state() });
        assert!(gif.items.iter().all(|i| !matches!(i.act, Act::Sound(_))), "no sound chips for a GIF");
        assert_eq!(gif.notes.len(), 1);
        let busy = layout(&MenuState { record: RecordRow::MakingGif, ..state() });
        assert_eq!(find(&busy, "Cancel GIF").act, Act::Run(TrayEvent::CancelGif));
        assert!(busy.items.iter().all(|i| i.label != "Record"), "Cancel GIF takes the Record row");
        assert!(busy.items.iter().filter(|i| i.kind == Kind::Chip && matches!(i.act, Act::Format(_))).all(|i| !i.enabled));
        assert_eq!(find(&layout(&state()), "GIF").act, Act::Format(RecordFormat::Gif), "GIF is always a choice");
        // MKV keeps the sound chips and lights its own chip.
        let mkv = layout(&MenuState { format: RecordFormat::Mkv, ..state() });
        assert!(mkv.items.iter().any(|i| matches!(i.act, Act::Sound(_))));
        assert_eq!(find(&mkv, "MKV").act, Act::Format(RecordFormat::Mkv));
        assert!(!find(&layout(&MenuState { last_region: false, ..state() }), "Last region").enabled);
    }

    /// The Record panel's first row follows the recording: Cancel countdown
    /// while it counts, a quiet Starting until it went, Stop while it runs, a
    /// quiet Finishing once stopped; a finish under way takes Annotate's row.
    #[test]
    fn the_record_row_follows_the_recording_from_the_press_to_the_finish() {
        let at = |record| layout(&MenuState { record, ..state() });
        assert_eq!(find(&at(RecordRow::Counting), CANCEL_COUNTDOWN).act, Act::Run(TrayEvent::CancelPending));
        assert!(find(&at(RecordRow::Counting), CANCEL_COUNTDOWN).enabled);
        assert!(!find(&at(RecordRow::Starting), STARTING).enabled);
        assert!(!find(&at(RecordRow::Stopping), FINISHING).enabled);
        for r in [RecordRow::Counting, RecordRow::Starting, RecordRow::Stopping] {
            let l = at(r);
            assert!(l.items.iter().all(|i| i.label != "Record" && i.label != "Stop recording"), "{r:?}");
        }
        let saving = layout(&MenuState { saving: true, ..state() });
        let annotate = find(&saving, "Annotate last recording");
        assert!(!annotate.enabled && annotate.act == Act::Run(TrayEvent::None), "dimmed as news while the finish runs");
        assert_eq!((annotate.icon, annotate.keys.clone()), (Some(Icon::Annotate), Some(Keys::Status(FINISHING_SHORT))));
        assert!(find(&saving, "Record").enabled, "a finish never holds the next recording");
        let counting = layout(&MenuState { capture_counting: true, ..state() });
        assert_eq!(find(&counting, CANCEL_COUNTDOWN).act, Act::Run(TrayEvent::CancelPending));
        assert!(counting.items.iter().all(|i| i.label != "Capture"));
    }

    /// One Record row: idle it opens the record picker (with the record
    /// shortcut's keycap), while recording the same row stops.
    #[test]
    fn one_record_row_opens_the_picker_and_stops_a_recording() {
        let idle = layout(&state());
        let row = find(&idle, "Record");
        assert_eq!((row.act, row.icon, row.enabled), (Act::Run(TrayEvent::StartRecording(RecordingOptions::NONE)), Some(Icon::Record), true));
        assert!(matches!(&row.keys, Some(Keys::Caps(k)) if k.last().is_some_and(|c| c == "R")), "{:?}", row.keys);
        let l = layout(&MenuState { record: RecordRow::Recording, ..state() });
        assert_eq!(find(&l, "Stop recording").act, Act::Run(TrayEvent::StopRecording));
        assert!(l.items.iter().all(|i| i.label != "Record"));
        // The picker picks the area: no second row for a region, in any state.
        for record in [RecordRow::Idle, RecordRow::Counting, RecordRow::Starting, RecordRow::Recording, RecordRow::Stopping, RecordRow::MakingGif] {
            let l = layout(&MenuState { record, ..state() });
            assert!(l.items.iter().all(|i| i.label != "Record region" && i.label != "Record screen"), "{record:?}");
        }
    }

    /// Quitting, the menu is the one disabled row saying what finishes, and
    /// "Quit now" (the tray's Quit) only once it is offered.
    #[test]
    fn a_quitting_menu_is_what_finishes_and_then_quit_now() {
        let finishing = |quit_now| MenuState { finishing: Some(Finishing { label: "Finishing the recording...", quit_now }), ..state() };
        let waiting = layout(&finishing(false));
        assert_eq!(waiting.items.len(), 1);
        assert!(!find(&waiting, "Finishing the recording...").enabled);
        let offered = layout(&finishing(true));
        assert_eq!(offered.items.len(), 2);
        assert_eq!(find(&offered, QUIT_NOW).act, Act::Run(TrayEvent::Exit));
        assert!(find(&offered, QUIT_NOW).enabled);
        assert!(offered.h > waiting.h && offered.h < layout(&state()).h);
    }

    #[test]
    fn the_chosen_sound_rides_on_the_record_row() {
        let l = layout(&MenuState { sound: RecordingOptions::MIC_AND_SYS, ..state() });
        assert_eq!(find(&l, "Record").act, Act::Run(TrayEvent::StartRecording(RecordingOptions::MIC_AND_SYS)));
    }

    #[test]
    fn the_update_row_follows_what_is_known() {
        assert_eq!(find(&layout(&state()), "Check for updates").act, Act::Run(TrayEvent::CheckForUpdates));
        let l = layout(&MenuState { update: Some("Update to 1.8.1".into()), update_dot: true, ..state() });
        assert_eq!(find(&l, "Update to 1.8.1").act, Act::Run(TrayEvent::CheckForUpdates));
    }

    #[test]
    fn every_item_is_inside_the_window_and_none_overlap() {
        let l = full_layout(&state(), Some(crate::recent::KEEP));
        for it in &l.items {
            let (x, y, w, h) = it.rect;
            assert!(x >= 0 && y >= HEADER_H && x + w <= W + COL_W && y + h <= l.h, "{} at {:?}", it.label, it.rect);
            if it.kind == Kind::Chip { assert!(x + w <= RIGHT, "{} past the right edge", it.label); }
        }
        for (i, a) in l.items.iter().enumerate() {
            for b in &l.items[i + 1..] {
                let (ax, ay, aw, ah) = a.rect;
                let (bx, by, bw, bh) = b.rect;
                assert!(ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay, "{} overlaps {}", a.label, b.label);
            }
        }
        assert!(recent_caption_y() + 20 <= l.h, "the Recent caption clears the foot");
    }

    #[test]
    fn the_menu_opens_above_a_bottom_taskbar_and_stays_on_screen() {
        let work = (0, 0, 1920, 1032);
        assert_eq!(place((1800, 1050), (340, 620), work, GAP), (1460, 1032 - 10 - 620));
        let top_bar = (0, 40, 1920, 1080);
        assert_eq!(place((100, 20), (340, 620), top_bar, GAP).1, 50);
        assert_eq!(place((5, 1050), (340, 620), work, GAP).0, 10);
        // On the 4K screen at 150 %: the menu and its gap in device pixels.
        let big = (0, 0, 3840, 2088);
        assert_eq!(place((3500, 2088), (510, 923), big, 15), (3500 - 510, 2088 - 15 - 923), "ends at the click near the right edge");
    }

    /// The menu at 125 to 200 %: plain, hovered, recording and with recents
    /// (thumbnails made at twice their box), everything made at the window's
    /// scale and nothing blended through logical blocks; a thumbnail is drawn
    /// at its device size, averaged down from the one made at 2x.
    #[test]
    fn the_menu_draws_at_every_scale() {
        let entries: Vec<crate::recent::Entry> = (0..crate::recent::KEEP).map(|i| crate::recent::Entry {
            id: format!("{i}"), ms: 1_795_140_000_000 + i as u64 * 60_000, size: (1280, 720),
            thumb: image::RgbaImage::from_pixel(192, if i % 2 == 0 { 108 } else { 120 }, image::Rgba([40, 90, 160, 255])),
        }).collect();
        let cases: Vec<(MenuState, Option<&str>, Option<&[crate::recent::Entry]>)> = vec![
            (state(), Some("Capture full screen"), None),
            (MenuState { record: RecordRow::Recording, update_dot: true, ..state() }, Some("Stop recording"), None),
            (MenuState { attention: attention(), ..state() }, Some("Try again"), None),
            (state(), None, Some(&entries)),
        ];
        for s in [1.25f32, 1.5, 1.75, 2.0] {
            let mut cache = Sprites::default();
            cache.set_scale(s);
            for (st, hover_label, recent) in &cases {
                let l = full_layout(st, recent.map(|r| r.len()));
                let lw = W + if recent.is_some() { COL_W } else { 0 };
                let d = |v: i32| snapflare_core::dpi::to_device(v as f32, s) as usize;
                let (w, h) = (d(lw), d(l.h));
                let mut buf = vec![0u32; w * h];
                let hover = hover_label.and_then(|t| l.items.iter().position(|i| i.label == t));
                let field = LightField::new(w as u32, h as u32, s, Expression::Menu);
                let mut dev = Pixels::new(&mut buf, w, h);
                let mut out = snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (lw, l.h));
                draw(&mut out, &mut cache, Look::EDITOR, &field, &l, hover, st, *recent);
                assert_eq!(out.counts(), (0, 0), "at {s}: {hover_label:?}");
            }
            let t = device_thumb(&entries[0].thumb, s);
            assert_eq!(t.dimensions(), (snapflare_core::dpi::to_device(96.0, s) as u32, snapflare_core::dpi::to_device(54.0, s) as u32));
        }
        // An older 96 px thumbnail at 100 % is drawn as it is.
        let old = image::RgbaImage::from_pixel(96, 54, image::Rgba([1, 2, 3, 255]));
        assert_eq!(device_thumb(&old, 1.0), old);
        // A small capture's thumbnail (never stretched) sits in the middle of
        // its tile at 150 %, by the size it is drawn at.
        let small = device_thumb(&image::RgbaImage::from_pixel(100, 50, image::Rgba([1, 2, 3, 255])), 1.5);
        assert_eq!(small.dimensions(), (100, 50));
        let tile = (10, 20, 100, 64);
        let (tx, ty) = thumb_spot(tile, small.dimensions(), 1.5, (0, 0));
        assert_eq!((tx - 15, 15 + 150 - (tx + 100)), (25, 25), "centred across");
        assert_eq!((ty - 30, 30 + 96 - (ty + 50)), (23, 23), "centred down");
    }

    /// A click in Windows' hidden-icons popup (inside the work area) opens
    /// the menu on the taskbar, not above the popup, which closes as the menu
    /// takes focus. A click on the taskbar itself, or a screen with no
    /// taskbar edge, is kept as it was.
    #[test]
    fn a_click_in_the_hidden_icons_popup_opens_the_menu_on_the_taskbar() {
        let monitor = (0, 0, 3840, 2160);
        let bottom = (0, 0, 3840, 2088);
        // the popup stands about 200 px above the taskbar
        let from_popup = onto_taskbar((3500, 1880), bottom, monitor);
        assert_eq!(from_popup, (3500, 2088));
        assert_eq!(place(from_popup, (340, 620), bottom, GAP), (3160, 2088 - 10 - 620), "on the taskbar, right edge kept");
        assert_eq!(onto_taskbar((3500, 2120), bottom, monitor), (3500, 2120), "a taskbar click");
        assert_eq!(onto_taskbar((100, 300), (0, 72, 3840, 2160), monitor), (100, 72), "a top taskbar");
        assert_eq!(onto_taskbar((300, 900), (72, 0, 3840, 2160), monitor), (72, 900), "a left taskbar");
        assert_eq!(onto_taskbar((3500, 900), (0, 0, 3768, 2160), monitor), (3768, 900), "a right taskbar");
        assert_eq!(onto_taskbar((3500, 1880), monitor, monitor), (3500, 1880), "auto-hide: no edge to move to");
    }

    /// Writes the menu, plain, hovered, recording and with recents, to
    /// `target/renders/tray-*.png` for the polish pass.
    #[test]
    #[ignore]
    fn tray_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        let entries: Vec<crate::recent::Entry> = (0..crate::recent::KEEP).map(|i| {
            let shade = [(40u8, 90u8, 160u8), (200, 200, 205), (30, 30, 34), (150, 60, 90), (240, 240, 240)][i % 5];
            crate::recent::Entry {
                id: format!("{i}"), ms: 1_795_140_000_000 + i as u64 * 60_000, size: (1280, 720),
                thumb: image::RgbaImage::from_pixel(96, if i % 2 == 0 { 54 } else { 60 }, image::Rgba([shade.0, shade.1, shade.2, 255])),
            }
        }).collect();
        let full = MenuState { full_key: Some("Ctrl + Shift + Alt + Print Screen".into()), sound: RecordingOptions::MIC_ONLY,
                               update: Some("Update to 1.8.1".into()), update_dot: true, ..state() };
        let cases: Vec<(&str, MenuState, Option<&str>, Option<Vec<crate::recent::Entry>>)> = vec![
            ("tray-plain", state(), None, None),
            ("tray-hover", full.clone(), Some("Capture full screen"), None),
            ("tray-recording", MenuState { record: RecordRow::Recording, ..full.clone() }, Some("Stop recording"), None),
            ("tray-gif", MenuState { format: RecordFormat::Gif, ..state() }, Some("GIF"), None),
            ("tray-mkv", MenuState { format: RecordFormat::Mkv, ..full.clone() }, None, None),
            ("tray-counting", MenuState { record: RecordRow::Counting, ..full.clone() }, Some(CANCEL_COUNTDOWN), None),
            ("tray-starting", MenuState { record: RecordRow::Starting, ..full.clone() }, None, None),
            ("tray-stopping", MenuState { record: RecordRow::Stopping, ..full.clone() }, None, None),
            ("tray-finishing", MenuState { saving: true, ..full.clone() }, None, None),
            ("tray-making-gif", MenuState { record: RecordRow::MakingGif, format: RecordFormat::Gif, ..state() }, Some("Cancel GIF"), None),
            ("tray-capture-counting", MenuState { capture_counting: true, ..state() }, None, None),
            ("tray-recent", full.clone(), None, Some(entries)),
            ("tray-recent-empty", state(), None, Some(Vec::new())),
            ("tray-quitting", MenuState { finishing: Some(Finishing { label: "Finishing the recording...", quit_now: false }), ..state() }, None, None),
            ("tray-quit-now", MenuState { finishing: Some(Finishing { label: "Finishing the GIF...", quit_now: true }), ..state() }, Some(QUIT_NOW), None),
            ("tray-attention", MenuState { attention: attention(), held_line: Some("2 files kept on this computer until a restart".into()), ..state() },
             Some("Try again"), None),
            ("tray-attention-ask", MenuState { attention: attention(), asking: Some(AttKey::Parked(snapflare_core::record::contract::RecId(1))), ..state() },
             Some("Keep it"), None),
            ("tray-attention-one", MenuState { attention: attention()[2..].to_vec(), ..state() }, Some("notes.png"), None),
        ];
        // At 100 %, and at Brandon's 150 % and 200 % for the polish pass.
        for (k, suffix) in [(1.0f32, ""), (1.5, "@150"), (2.0, "@200")] {
            let mut cache = Sprites::default();
            cache.set_scale(k);
            for (name, s, hover_label, recent) in &cases {
                let l = full_layout(s, recent.as_ref().map(|r| r.len()));
                let lw = W + if recent.is_some() { COL_W } else { 0 };
                let d = |v: i32| snapflare_core::dpi::to_device(v as f32, k) as usize;
                let (w, h) = (d(lw), d(l.h));
                let mut buf = vec![0u32; w * h];
                let hover = hover_label.and_then(|t| l.items.iter().position(|i| i.label == t))
                    .or_else(|| recent.as_ref().filter(|r| !r.is_empty()).and_then(|_| l.items.iter().position(|i| i.act == Act::Recent(2))));
                let field = LightField::new(w as u32, h as u32, k, Expression::Menu);
                let mut dev = Pixels::new(&mut buf, w, h);
                draw(&mut snapflare_core::pixels::Scaled::at(&mut dev, k, (0, 0), (lw, l.h)), &mut cache, Look::EDITOR, &field, &l, hover, s,
                     recent.as_deref());
                let img = image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = buf[y as usize * w + x as usize];
                    image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
                });
                img.save(dir.join(format!("{name}{suffix}.png"))).unwrap();
            }
        }
    }
}
