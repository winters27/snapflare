//! Where everything in Settings goes: the sidebar, each page's title, groups,
//! tiles and rows, the controls in them, and the footer. Pure geometry from
//! the board (Main, 2026-11-20), measured with Geist, so tests can sum every
//! page and check every control fits.
//!
//! Coordinates are the window's own, strip included.

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::settings::{AfterCapture, OutputFrame};
use snapflare_core::text::ui::{self, Style, Weight};

use crate::look::strip::SETTINGS_H;
use crate::look::Scheme;

pub(crate) type Rect = (i32, i32, i32, i32);

pub(crate) fn inside(r: Rect, p: (i32, i32)) -> bool {
    p.0 >= r.0 && p.0 < r.0 + r.2 && p.1 >= r.1 && p.1 < r.1 + r.3
}

pub(crate) const WIN_W: i32 = 960;
/// The tallest the window gets (a 720 px screen with a panel).
pub(crate) const MAX_H: i32 = 672;
pub(crate) const SIDEBAR_W: i32 = 208;
const NAV_PAD_Y: i32 = 14;
const NAV_PAD_X: i32 = 12;
pub(crate) const NAV_ROW_H: i32 = 34;
const NAV_GAP: i32 = 2;
/// The main pane: padding 26 / 32 / 22 inside the sidebar's 1 px rule.
pub(crate) const MAIN_X: i32 = SIDEBAR_W + 1 + 32;
pub(crate) const MAIN_W: i32 = WIN_W - MAIN_X - 32;
const PAD_TOP: i32 = 26;
const PAD_BOTTOM: i32 = 22;
pub(crate) const STACK_GAP: i32 = 20;
pub(crate) const GROUP_LABEL_H: i32 = 17;
pub(crate) const GROUP_LABEL_GAP: i32 = 8;
pub(crate) const ROW_H: i32 = 56;
pub(crate) const SHORTCUT_ROW_H: i32 = 48;
pub(crate) const ROW_PAD_X: i32 = 18;
pub(crate) const FOOTER_H: i32 = 16;
/// The Updates page's notes never get shorter than this.
pub(crate) const NOTES_MIN: i32 = 182;
pub(crate) const CARD_H: i32 = 64;
pub(crate) const PRINT_SCREEN_CARD_H: i32 = 80;

pub(crate) fn title_style() -> Style { Style::new(22.0, Weight::SemiBold).tracked(-0.015) }
pub(crate) fn subline_style() -> Style { Style::new(13.0, Weight::Regular) }
/// A group's heading: the rows' size and a weight above theirs, so it never reads quieter than
/// the labels it heads (Brandon's brief, section 10).
pub(crate) fn group_style() -> Style { Style::new(13.0, Weight::SemiBold) }
pub(crate) fn label_style() -> Style { Style::new(13.5, Weight::Medium) }
pub(crate) fn sub_style() -> Style { Style::new(12.0, Weight::Regular) }
pub(crate) fn nav_style() -> Style { Style::new(13.0, Weight::Medium) }
pub(crate) fn ghost_style() -> Style { Style::new(12.5, Weight::Medium) }
pub(crate) fn key_style() -> Style { Style::new(12.0, Weight::Medium) }
pub(crate) fn small_key_style() -> Style { Style::new(11.0, Weight::Medium) }
pub(crate) fn footer_style() -> Style { Style::new(12.0, Weight::Regular) }
pub(crate) fn button_style() -> Style { Style::new(13.0, Weight::SemiBold) }

/// Title and subline: a 22 px line (28), 4 px, a 13 px line (17).
pub(crate) const TITLE_LINE: i32 = 28;
const TITLE_BLOCK: i32 = TITLE_LINE + 4 + 17;

/// A page of Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Page { General, Capture, Recording, Files, Shortcuts, Updates, About }

impl Page {
    pub(crate) const ALL: [Page; 7] = [Page::General, Page::Capture, Page::Recording, Page::Files, Page::Shortcuts, Page::Updates, Page::About];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Capture => "Capture",
            Page::Recording => "Recording",
            Page::Files => "Files",
            Page::Shortcuts => "Shortcuts",
            Page::Updates => "Updates",
            Page::About => "About",
        }
    }

    pub(crate) fn subline(self) -> &'static str {
        match self {
            Page::General => "How Snapflare looks, starts and behaves after a capture.",
            Page::Capture => "What goes into a capture and what happens to it.",
            Page::Recording => "How screen recordings are made.",
            Page::Files => "Where captures and recordings are saved, and what they are called.",
            Page::Shortcuts => "Keys that work from anywhere while Snapflare runs.",
            Page::Updates => "New versions of Snapflare, and what changed in them.",
            Page::About => "",
        }
    }

    /// The next page up or down the sidebar, wrapping.
    pub(crate) fn step(self, by: i32) -> Page {
        let i = Page::ALL.iter().position(|p| *p == self).unwrap_or(0) as i32;
        Page::ALL[(i + by).rem_euclid(Page::ALL.len() as i32) as usize]
    }
}

/// The key that flips one capture between a page's two choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Hold { Capture, Qr, Scroll }

/// A segmented control and its choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Seg {
    Background, Frame, QrLinks, RecordFormat, FileNames,
    // The Recording page's.
    FrameRate, Quality, Size, Countdown, Area, Encoder, AudioKbps, GifFps, GifWidth,
}

impl Seg {
    pub(crate) fn choices(self) -> Vec<&'static str> {
        match self {
            Seg::Background => vec!["Soft", "Black"],
            Seg::Frame => OutputFrame::ALL.iter().map(|f| f.name()).collect(),
            Seg::QrLinks => vec!["Copy", "Open in browser"],
            Seg::RecordFormat => vec!["MP4", "MKV", "GIF"],
            Seg::FrameRate => vec!["30 fps", "60 fps"],
            Seg::Quality => vec!["High", "Balanced", "Small"],
            Seg::Size => vec!["Source", "1440p", "1080p", "720p"],
            Seg::Countdown => vec!["Off", "3 s", "5 s"],
            Seg::Area => vec!["This monitor", "All monitors"],
            Seg::Encoder => vec!["Auto", "Graphics card", "Processor"],
            Seg::AudioKbps => vec!["128 kbps", "160 kbps", "256 kbps"],
            Seg::GifFps => vec!["10 fps", "15 fps", "20 fps"],
            Seg::GifWidth => vec!["640", "960", "1280", "Source"],
            Seg::FileNames => {
                let mut v: Vec<&'static str> = snapflare_core::file_name::PRESETS.iter().map(|(w, _)| preset_label(w)).collect();
                v.push("Custom");
                v
            }
        }
    }
}

/// A file-name preset's word as Settings shows it.
pub(crate) fn preset_label(word: &str) -> &'static str {
    match word {
        "DATE" => "Date",
        "APP + DATE" => "App + date",
        _ => "Snapflare",
    }
}

/// A dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Drop { AfterCapture, ScrollAfter, Mic }

/// The most rows an open list shows; a longer one scrolls.
pub(crate) const DROP_MAX_ROWS: usize = 8;
/// The Microphone dropdown's width: room for a device's name.
const MIC_DROP_W: i32 = 260;

/// The words for an After a capture choice.
pub(crate) fn after_label(a: AfterCapture) -> &'static str {
    match a {
        AfterCapture::Edit => "Open the editor",
        AfterCapture::CopyAndEdit => "Copy and open the editor",
        AfterCapture::CopyOnly => "Copy only",
    }
}

/// A switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Toggle {
    CloseAfterCopy, ResizableSelection, ConfirmOnClose, StartWithOs, CheckUpdates, CaptureCursor, KeepRecent, Tracks,
    Clicks, RecordCursor,
}

/// A value a row shows in its control's place, with no control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Shown {
    /// "Looking for microphones..." in the Microphone dropdown's box while
    /// the list is read.
    LookingForMics,
}

/// A pick on a held copy's row (Files, under Recordings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum HeldPick { PutBack, DeleteCopy, Keep }

impl HeldPick {
    pub(crate) fn label(self) -> &'static str {
        match self { HeldPick::PutBack => "Put it back", HeldPick::DeleteCopy => "Delete copy", HeldPick::Keep => "Keep" }
    }

    /// A row's picks: a drive not seen for a while (`unseen`) keeps or
    /// deletes its copies; a copy whose saved file went missing or changed
    /// is put back or deleted.
    pub(crate) fn of(unseen: bool) -> &'static [HeldPick] {
        if unseen { &[HeldPick::Keep, HeldPick::DeleteCopy] } else { &[HeldPick::PutBack, HeldPick::DeleteCopy] }
    }
}

/// The most held-copy rows the Files page shows at once.
pub(crate) const HELD_ROWS: usize = 3;

/// The most drives whose kept copies the Files page shows at once.
pub(crate) const KEPT_ROWS: u8 = 2;

/// The Recording page's sublines, worked out when drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RecSub { Mic, Tracks, Resolution, Countdown, Clicks, Area, Encoder, SoundQuality }

/// A folder picked with Browse....
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Folder { Screenshots, Recordings }

/// A button on the Updates status card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum UpdateBtn { UpdateNow, Download, CopyCommand, SeeReleases, TryAgain, CheckNow, RestartNow, Restart }

impl UpdateBtn {
    pub(crate) fn label(self) -> &'static str {
        match self {
            UpdateBtn::UpdateNow => "Update now",
            UpdateBtn::Download => "Download",
            UpdateBtn::CopyCommand => "Copy command",
            UpdateBtn::SeeReleases => "See all releases",
            UpdateBtn::TryAgain => "Try again",
            UpdateBtn::CheckNow => "Check now",
            UpdateBtn::RestartNow => "Restart now",
            UpdateBtn::Restart => "Restart",
        }
    }
}

/// A link on About.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Link { MadeBy, Source }

/// Everything that can be pointed at or focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Ctl {
    Nav(Page),
    Swatch(Scheme),
    Seg(Seg, u8),
    Drop(Drop),
    Switch(Toggle),
    HoldKey(Hold),
    HoldChange(Hold),
    Browse(Folder),
    Keycaps(HotkeyAction),
    Change(HotkeyAction),
    Clear(HotkeyAction),
    /// The system's own shortcut page (Windows' Print Screen card, or the
    /// macOS / Linux line).
    SystemPage,
    OpenJson,
    Import,
    Export,
    Update(UpdateBtn),
    Notes,
    Link(Link),
    StripMinimize,
    StripClose,
    /// The Recording page's "More recording options" row, all of it.
    More,
    /// The Encoder row's Try again.
    ProbeRetry,
    /// A pick on held-copy row `n`.
    Held(u8, HeldPick),
    /// Delete on kept-copies row `n`: that drive's copies not yet told.
    Kept(u8),
    /// A value drawn in a control's place; never pointed at or focused.
    Value(Shown),
}

impl Ctl {
    /// Whether `self` scrolls with the page (everything but the sidebar,
    /// the strip's buttons and the footer's links).
    pub(crate) fn on_page(self) -> bool {
        !matches!(self, Ctl::Nav(_) | Ctl::StripClose | Ctl::StripMinimize | Ctl::OpenJson | Ctl::Import | Ctl::Export)
    }
}

/// What a row's second line says, worked out when drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sub {
    None,
    Text(&'static str),
    /// "Hold [key] Change to ..." with the key and its Change button.
    HoldLine(Hold),
    /// A folder's path.
    Path(Folder),
    /// The next file name.
    NextName,
    /// A shortcut row's message slot.
    Shortcut(HotkeyAction),
    /// A Recording page row's line.
    Rec(RecSub),
    /// Held-copy row `n`'s line.
    Held(u8),
    /// Kept-copies row `n`'s line (`HELD_SETTINGS_ROW`); its label is the
    /// drive's name.
    Kept(u8),
}

/// One row in a tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub rect: Rect,
    pub label: &'static str,
    pub sub: Sub,
}

/// One group: its label (empty for none) and its tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub label: &'static str,
    pub label_at: (i32, i32),
    pub tile: Rect,
    pub rows: Vec<Row>,
}

/// The status card and notes pane on Updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdatesBox {
    pub facts_y: i32,
    pub card: Rect,
    pub notes: Rect,
}

/// A page laid out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    pub page: Page,
    pub title_y: i32,
    pub groups: Vec<Group>,
    pub ctls: Vec<(Ctl, Rect)>,
    /// The Print Screen card or the system line, under the shortcuts.
    pub system: Option<Rect>,
    pub updates: Option<UpdatesBox>,
    /// About's block: the logo's top-left.
    pub about_logo: Option<(i32, i32)>,
    pub footer_y: i32,
    /// How tall the page's own content wants the window (strip included),
    /// unscrolled.
    pub natural_h: i32,
    /// Where the page shows between the strip and the footer: only there
    /// are its controls drawn and hit.
    pub viewport: Rect,
}

impl Layout {
    /// How far the page scrolls: what it wants past the window.
    pub(crate) fn max_scroll(&self, height: i32) -> i32 { (self.natural_h - height).max(0) }
}

/// What decides which rows a page has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Facts {
    pub scroll: bool,
    pub cursor: bool,
    /// Windows' Print Screen card shows (Windows, capture key plain PrtSc).
    pub print_screen_card: bool,
    /// The macOS / Linux system-shortcut line shows.
    pub system_line: bool,
    pub windows: bool,
    /// Recordings end as GIF: the GIF rows show.
    pub gif: bool,
    /// "More recording options" is open.
    pub more_open: bool,
    /// The microphones are being listed: the row says so in its dropdown's
    /// place.
    pub mics_looking: bool,
    /// The graphics card could not be used: the Encoder row offers Try again.
    pub probe_retry: bool,
    /// How far the page is scrolled.
    pub page_scroll: i32,
    /// The held-copy rows on Files, each `Some(unseen)`.
    pub held: [Option<bool>; HELD_ROWS],
    /// The drives with copies kept until a restart, up to `KEPT_ROWS`.
    pub kept: u8,
    /// A recording runs: the Recording page says its changes wait, on a
    /// line of its own under the page's description.
    pub recording: bool,
}

/// The Recording page's "Changes apply to the next recording" line under
/// the description while one records: its 17 px line and 4 px above it.
pub(crate) const REC_NOTE_H: i32 = 17 + 4;

impl Facts {
    pub(crate) fn here(print_screen_card: bool) -> Facts {
        let page = crate::system_shortcuts::page();
        Facts {
            scroll: crate::scroll::supported(),
            cursor: snapflare_platform::cursor::SUPPORTED,
            print_screen_card,
            system_line: page.is_some_and(|p| !p.is_windows()),
            windows: cfg!(windows),
            ..Facts::plain()
        }
    }

    /// The Recording page closed and at rest, nothing scrolled.
    pub(crate) fn plain() -> Facts {
        Facts { scroll: false, cursor: false, print_screen_card: false, system_line: false, windows: false, gif: false,
                more_open: false, mics_looking: false, probe_retry: false, page_scroll: 0, held: [None; HELD_ROWS], kept: 0,
                recording: false }
    }
}

/// The sidebar rows: every page from the top, About pinned to the foot.
pub(crate) fn nav(height: i32) -> Vec<(Page, Rect)> {
    let x = NAV_PAD_X;
    let w = SIDEBAR_W - 2 * NAV_PAD_X;
    let mut y = SETTINGS_H + NAV_PAD_Y;
    let mut out = Vec::new();
    for p in Page::ALL {
        if p == Page::About {
            out.push((p, (x, height - NAV_PAD_Y - NAV_ROW_H, w, NAV_ROW_H)));
        } else {
            out.push((p, (x, y, w, NAV_ROW_H)));
            y += NAV_ROW_H + NAV_GAP;
        }
    }
    out
}

/// The footer's links, left to right, at `y`.
pub(crate) fn footer_links(y: i32) -> Vec<(Ctl, &'static str, Rect)> {
    let mut x = MAIN_X;
    let mut out = Vec::new();
    for (ctl, word) in [(Ctl::OpenJson, "Edit settings.json"), (Ctl::Import, "Import..."), (Ctl::Export, "Export...")] {
        let w = ui::width(word, footer_style()).ceil() as i32;
        out.push((ctl, word, (x, y, w, FOOTER_H)));
        x += w + 18;
    }
    out
}

/// A ghost button's width for `word`.
pub(crate) fn ghost_w(word: &str) -> i32 { ui::width(word, ghost_style()).ceil() as i32 + 24 }

/// A white button's width for `word`.
pub(crate) fn white_w(word: &str) -> i32 { ui::width(word, button_style()).ceil() as i32 + 32 }

/// A segmented control's segments, right-aligned to `right`, centered on
/// `mid`: the well, then each segment.
pub(crate) fn segments(seg: Seg, right: i32, mid: i32) -> (Rect, Vec<Rect>) {
    crate::look::widgets::segment_rects(&seg.choices(), right, mid)
}

/// A dropdown's closed button, right-aligned.
pub(crate) fn dropdown(d: Drop, right: i32, mid: i32) -> Rect {
    let w = match d {
        Drop::Mic => MIC_DROP_W,
        Drop::AfterCapture | Drop::ScrollAfter => {
            let widest = AfterCapture::ALL.iter().map(|a| ui::width(after_label(*a), ghost_style()).ceil() as i32).max().unwrap_or(0);
            (widest + 24 + 18).max(168)
        }
    };
    (right - w, mid - 15, w, 30)
}

/// The keycaps of `chord`'s keys, right-aligned to `right`.
pub(crate) fn keycap_rects(keys: &[String], right: i32, mid: i32) -> Vec<Rect> {
    let widths: Vec<i32> = keys.iter().map(|k| ui::width(k, key_style()).ceil() as i32 + 18).collect();
    let total: i32 = widths.iter().sum::<i32>() + 4 * (widths.len() as i32 - 1).max(0);
    let mut x = right - total;
    widths.iter().map(|w| { let r = (x, mid - 13, *w, 26); x += w + 4; r }).collect()
}

/// Lay out `page`. `keys` gives each shortcut's keycap words (for the
/// width of the keycaps), `height` the window's height.
pub(crate) fn build(page: Page, facts: Facts, keys: &dyn Fn(HotkeyAction) -> Vec<String>, height: i32) -> Layout {
    let footer_y = height - PAD_BOTTOM - FOOTER_H;
    // A page taller than the window scrolls under the strip and above the
    // footer; everything else stays put.
    let scroll = facts.page_scroll.max(0);
    let mut l = Layout {
        page, title_y: SETTINGS_H + PAD_TOP - scroll, groups: Vec::new(), ctls: Vec::new(), system: None, updates: None,
        about_logo: None, footer_y, natural_h: 0,
        viewport: (SIDEBAR_W + 1, SETTINGS_H, WIN_W - SIDEBAR_W - 1, footer_y - VIEW_FOOT_GAP - SETTINGS_H),
    };
    for (p, r) in nav(height) { l.ctls.push((Ctl::Nav(p), r)); }
    for (ctl, _, r) in footer_links(l.footer_y) { l.ctls.push((ctl, r)); }
    let mut y = l.title_y + TITLE_BLOCK + STACK_GAP;
    if page == Page::Recording && facts.recording { y += REC_NOTE_H; }
    let right = MAIN_X + MAIN_W - ROW_PAD_X;

    // A group of rows: its label, a tile, each row's controls.
    let group = |l: &mut Layout, y: &mut i32, label: &'static str, rows: Vec<(&'static str, Sub, Vec<RowCtl>)>, row_h: i32| {
        let label_at = (MAIN_X + 2, *y);
        if !label.is_empty() { *y += GROUP_LABEL_H + GROUP_LABEL_GAP; }
        let n = rows.len() as i32;
        let tile = (MAIN_X, *y, MAIN_W, n * row_h + (n - 1).max(0) + 2);
        let mut ry = *y + 1;
        let mut out = Vec::new();
        for (label, sub, ctls) in rows {
            let rect = (MAIN_X, ry, MAIN_W, row_h);
            let mid = ry + row_h / 2;
            let mut x = right;
            for c in ctls.into_iter().rev() {
                let r = match c {
                    RowCtl::Switch(t) => { let r = (x - 38, mid - 11, 38, 22); l.ctls.push((Ctl::Switch(t), r)); r }
                    RowCtl::Seg(s) => {
                        let (well, segs) = segments(s, x, mid);
                        for (i, r) in segs.into_iter().enumerate() { l.ctls.push((Ctl::Seg(s, i as u8), r)); }
                        well
                    }
                    RowCtl::Drop(d) => { let r = dropdown(d, x, mid); l.ctls.push((Ctl::Drop(d), r)); r }
                    // Looking for microphones keeps the dropdown's own box.
                    RowCtl::Value(Shown::LookingForMics) => {
                        let r = dropdown(Drop::Mic, x, mid);
                        l.ctls.push((Ctl::Value(Shown::LookingForMics), r));
                        r
                    }
                    // The whole row is the control (the disclosure).
                    RowCtl::Whole(ctl) => { l.ctls.push((ctl, rect)); (x, mid, 0, 0) }
                    RowCtl::Swatches => {
                        let mut sx = x - (6 * 22 + 5 * 10);
                        let first = sx;
                        for s in Scheme::ALL { l.ctls.push((Ctl::Swatch(s), (sx, mid - 11, 22, 22))); sx += 32; }
                        (first, mid - 11, 6 * 22 + 5 * 10, 22)
                    }
                    RowCtl::Ghost(ctl, word) => { let w = ghost_w(word); let r = (x - w, mid - 15, w, 30); l.ctls.push((ctl, r)); r }
                    // An empty slot, so a row without a control keeps its
                    // neighbors in the same column as the rows that have it.
                    RowCtl::Space(w) => (x - w, mid, w, 0),
                    RowCtl::Keycaps(a) => {
                        let caps = keycap_rects(&keys(a), x, mid);
                        let r = match (caps.first(), caps.last()) {
                            (Some(f), Some(t)) => (f.0, f.1, t.0 + t.2 - f.0, 26),
                            _ => (x, mid - 13, 0, 26),
                        };
                        l.ctls.push((Ctl::Keycaps(a), r));
                        r
                    }
                };
                x = r.0 - 10;
            }
            out.push(Row { rect, label, sub });
            ry += row_h + 1;
        }
        *y = tile.1 + tile.3 + STACK_GAP;
        l.groups.push(Group { label, label_at, tile, rows: out });
    };

    use RowCtl as C;
    match page {
        Page::General => {
            group(&mut l, &mut y, "Appearance", vec![
                ("Accent", Sub::Text("Switches, the main button and focus"), vec![C::Swatches]),
                ("Background", Sub::Text("Smoked glass, or true black for OLED"), vec![C::Seg(Seg::Background)]),
            ], ROW_H);
            group(&mut l, &mut y, "Capture", vec![
                ("After a capture", Sub::HoldLine(Hold::Capture), vec![C::Drop(Drop::AfterCapture)]),
                ("Close the editor after copying", Sub::Text("Copying is the last step: the editor gets out of the way"), vec![C::Switch(Toggle::CloseAfterCopy)]),
            ], ROW_H);
            let start = if facts.windows { "Start with Windows" } else { "Start at login" };
            group(&mut l, &mut y, "Startup", vec![
                (start, Sub::None, vec![C::Switch(Toggle::StartWithOs)]),
                ("Check for updates", Sub::Text("Once a day, from GitHub"), vec![C::Switch(Toggle::CheckUpdates)]),
            ], ROW_H);
        }
        Page::Capture => {
            if facts.scroll {
                group(&mut l, &mut y, "Scrolling captures", vec![
                    ("After a scrolling capture", Sub::HoldLine(Hold::Scroll), vec![C::Drop(Drop::ScrollAfter)]),
                ], ROW_H);
            }
            let mut picture = Vec::new();
            if facts.cursor {
                picture.push(("Include the mouse pointer", Sub::None, vec![C::Switch(Toggle::CaptureCursor)]));
            }
            picture.push(("Frame", Sub::Text("Around images you save or copy"), vec![C::Seg(Seg::Frame)]));
            picture.push(("Resize selection before editing", Sub::Text("Keep handles on screen so you can adjust the area"), vec![C::Switch(Toggle::ResizableSelection)]));
            picture.push(("Confirm before discarding", Sub::Text("Ask before Esc or Close throws away unsaved marks"), vec![C::Switch(Toggle::ConfirmOnClose)]));
            group(&mut l, &mut y, "The picture", picture, ROW_H);
            group(&mut l, &mut y, "QR codes", vec![
                ("Links in QR codes", Sub::HoldLine(Hold::Qr), vec![C::Seg(Seg::QrLinks)]),
            ], ROW_H);
        }
        Page::Recording => {
            // Closed, every state is the same height: rows are fixed, and a
            // row that does not apply is dimmed with its reason, never gone.
            // Recording as GIF, Frame rate offers the GIF's own rates.
            let frame_rate = ("Frame rate", Sub::None, vec![C::Seg(if facts.gif { Seg::GifFps } else { Seg::FrameRate })]);
            group(&mut l, &mut y, "Video", vec![
                ("Record as", Sub::None, vec![C::Seg(Seg::RecordFormat)]),
                frame_rate,
                ("Quality", Sub::None, vec![C::Seg(Seg::Quality)]),
            ], ROW_H);
            let mic = if facts.mics_looking {
                C::Value(Shown::LookingForMics)
            } else {
                C::Drop(Drop::Mic)
            };
            group(&mut l, &mut y, "Sound", vec![
                ("Microphone", Sub::Rec(RecSub::Mic), vec![mic]),
                ("Separate tracks", Sub::Rec(RecSub::Tracks), vec![C::Switch(Toggle::Tracks)]),
            ], ROW_H);
            let mut more = vec![("More recording options", Sub::None, vec![C::Whole(Ctl::More)])];
            if facts.more_open {
                let encoder = if facts.probe_retry {
                    vec![C::Ghost(Ctl::ProbeRetry, "Try again"), C::Seg(Seg::Encoder)]
                } else {
                    vec![C::Seg(Seg::Encoder)]
                };
                more.extend([
                    ("Resolution", Sub::Rec(RecSub::Resolution), vec![C::Seg(Seg::Size)]),
                    ("Countdown", Sub::Rec(RecSub::Countdown), vec![C::Seg(Seg::Countdown)]),
                    ("Highlight clicks", Sub::Rec(RecSub::Clicks), vec![C::Switch(Toggle::Clicks)]),
                    ("Capture area", Sub::Rec(RecSub::Area), vec![C::Seg(Seg::Area)]),
                    ("Encoder", Sub::Rec(RecSub::Encoder), encoder),
                    ("Sound quality", Sub::Rec(RecSub::SoundQuality), vec![C::Seg(Seg::AudioKbps)]),
                    ("Include the mouse pointer", Sub::None, vec![C::Switch(Toggle::RecordCursor)]),
                ]);
                if facts.gif {
                    more.push(("GIF width", Sub::None, vec![C::Seg(Seg::GifWidth)]));
                }
            }
            group(&mut l, &mut y, "", more, ROW_H);
        }
        Page::Files => {
            group(&mut l, &mut y, "Screenshots", vec![
                ("Screenshots folder", Sub::Path(Folder::Screenshots), vec![C::Ghost(Ctl::Browse(Folder::Screenshots), "Browse...")]),
                ("File names", Sub::NextName, vec![C::Seg(Seg::FileNames)]),
            ], ROW_H);
            let mut recordings = vec![
                ("Recordings folder", Sub::Path(Folder::Recordings), vec![C::Ghost(Ctl::Browse(Folder::Recordings), "Browse...")]),
            ];
            // Copies kept on this computer that wait for the person's pick.
            for (n, unseen) in facts.held.iter().enumerate().filter_map(|(n, h)| h.map(|u| (n as u8, u))) {
                let picks = HeldPick::of(unseen).iter().map(|p| C::Ghost(Ctl::Held(n, *p), p.label())).collect();
                recordings.push(("Kept on this computer", Sub::Held(n), picks));
            }
            // Copies kept until a restart, per drive: Delete removes the
            // ones not yet told (a told copy has its own row above).
            for n in 0..facts.kept.min(KEPT_ROWS) {
                recordings.push(("", Sub::Kept(n), vec![C::Ghost(Ctl::Kept(n), "Delete")]));
            }
            group(&mut l, &mut y, "Recordings", recordings, ROW_H);
            group(&mut l, &mut y, "History", vec![
                ("Keep the last 10 captures", Sub::Text("For the tray's Recent list"), vec![C::Switch(Toggle::KeepRecent)]),
            ], ROW_H);
        }
        Page::Shortcuts => {
            let rows = HotkeyAction::ALL.iter().map(|a| {
                let mut c = vec![C::Keycaps(*a), C::Ghost(Ctl::Change(*a), "Change")];
                c.push(if a.is_optional() { C::Ghost(Ctl::Clear(*a), "Clear") } else { C::Space(ghost_w("Clear")) });
                (a.label(), Sub::Shortcut(*a), c)
            }).collect();
            group(&mut l, &mut y, "", rows, SHORTCUT_ROW_H);
            if facts.print_screen_card || facts.system_line {
                let h = if facts.print_screen_card { PRINT_SCREEN_CARD_H } else { ROW_H };
                let r = (MAIN_X, y, MAIN_W, h);
                l.system = Some(r);
                y += h + STACK_GAP;
            }
        }
        Page::Updates => {
            let facts_y = y;
            y += 17 + 16; // the 12.5 px facts line, then 16
            let card = (MAIN_X, y, MAIN_W, CARD_H);
            y += CARD_H + 16;
            let bottom = l.footer_y - STACK_GAP;
            let notes = (MAIN_X, y, MAIN_W, (bottom - y).max(NOTES_MIN));
            l.ctls.push((Ctl::Notes, notes));
            y += NOTES_MIN + STACK_GAP;
            l.updates = Some(UpdatesBox { facts_y, card, notes });
        }
        Page::About => {
            l.about_logo = Some((MAIN_X, l.title_y));
            // Logo 64, 18, the name's line, 4, version 17, 12, description
            // 17, 20, then the items tile.
            y = l.title_y + 64 + 18 + TITLE_LINE + 4 + 17 + 12 + 17 + STACK_GAP;
            group(&mut l, &mut y, "", vec![
                ("Made by", Sub::None, vec![]),
                ("Source", Sub::None, vec![]),
                ("License", Sub::None, vec![]),
                ("Uses", Sub::None, vec![]),
            ], SHORTCUT_ROW_H);
            let g = l.groups.last().cloned();
            if let Some(g) = g {
                for (i, link) in [(0, Link::MadeBy), (1, Link::Source)] {
                    let r = g.rows[i].rect;
                    let word = if link == Link::MadeBy { "winters27" } else { "github.com/winters27/snapflare" };
                    let w = ui::width(word, sub_style()).ceil() as i32;
                    l.ctls.push((Ctl::Link(link), (right - w, r.1 + r.3 / 2 - 9, w, 18)));
                }
            }
        }
    }
    // Strip buttons.
    for (b, r) in crate::look::strip::buttons(WIN_W, SETTINGS_H) {
        l.ctls.push((match b { crate::look::strip::Button::Minimize => Ctl::StripMinimize, _ => Ctl::StripClose }, r));
    }
    // `y` already holds the gap after the last block; unscrolled.
    l.natural_h = y + scroll + FOOTER_H + PAD_BOTTOM;
    l
}

/// How far above the footer a scrolled page still shows.
const VIEW_FOOT_GAP: i32 = 8;

/// A control in a row, right to left.
enum RowCtl {
    Switch(Toggle),
    Seg(Seg),
    Drop(Drop),
    Swatches,
    Ghost(Ctl, &'static str),
    Keycaps(HotkeyAction),
    Space(i32),
    /// A value shown in a control's place.
    Value(Shown),
    /// The whole row is the control.
    Whole(Ctl),
}

/// The window's height: the tallest page in every state it can be in,
/// capped at [`MAX_H`]. "More recording options" opens a page that
/// scrolls, so the Recording page counts closed.
pub(crate) fn window_height(facts: Facts, keys: &dyn Fn(HotkeyAction) -> Vec<String>) -> i32 {
    // (a recording's line under the Recording page's description may scroll
    // that page a little; it never sizes the window)
    let tall = Facts { print_screen_card: facts.windows || facts.print_screen_card, more_open: false, page_scroll: 0,
                       recording: false, ..facts };
    Page::ALL.iter().map(|p| build(*p, tall, keys, MAX_H).natural_h).max().unwrap_or(MAX_H).min(MAX_H)
}

/// The control under `p`, last laid out first (strip buttons, then controls
/// over their rows). A page's control counts only inside the viewport.
pub(crate) fn hit(l: &Layout, p: (i32, i32)) -> Option<Ctl> {
    let in_view = inside(l.viewport, p);
    l.ctls.iter().rev()
        .find(|(c, r)| inside(*r, p) && (in_view || !c.on_page()) && !matches!(c, Ctl::Value(_)))
        .map(|(c, _)| *c)
}

/// The controls in reading order for Tab: the sidebar's page first, then the
/// page's controls top to bottom, left to right, then the footer.
pub(crate) fn tab_order(l: &Layout) -> Vec<Ctl> {
    let mut page: Vec<(Ctl, Rect)> = l.ctls.iter().copied()
        .filter(|(c, _)| !matches!(c, Ctl::Nav(_) | Ctl::StripClose | Ctl::StripMinimize | Ctl::OpenJson | Ctl::Import | Ctl::Export
                                    | Ctl::Notes | Ctl::Value(_)))
        .collect();
    page.sort_by_key(|(_, r)| (r.1 + r.3 / 2, r.0));
    let mut out = vec![Ctl::Nav(l.page)];
    out.extend(page.into_iter().map(|(c, _)| c));
    if l.ctls.iter().any(|(c, _)| *c == Ctl::Notes) { out.push(Ctl::Notes); }
    out.extend([Ctl::OpenJson, Ctl::Import, Ctl::Export]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worst_keys(_: HotkeyAction) -> Vec<String> { vec!["Ctrl".into(), "Shift".into(), "Alt".into(), "PrtSc".into()] }

    fn every_facts() -> Vec<Facts> {
        let mut v = Vec::new();
        for scroll in [false, true] { for cursor in [false, true] { for card in [false, true] { for line in [false, true] {
            for gif in [false, true] {
                v.push(Facts { scroll, cursor, print_screen_card: card, system_line: line && !card, windows: card, gif,
                               mics_looking: gif, probe_retry: !gif, ..Facts::plain() });
            }
        } } } }
        v
    }

    fn rows_of(l: &Layout) -> String {
        l.groups.iter().map(|g| format!("{} [{}]", g.label, g.rows.iter().map(|r| r.label).collect::<Vec<_>>().join(", ")))
            .collect::<Vec<_>>().join("; ")
    }

    /// The Recording page closed is exactly 640 px in every state, summed
    /// from the rows `build` lays out: the strip 52, padding 26, the title
    /// block 49, 20, Video (17 + 8 label, three 56 px rows) 197, 20, Sound
    /// (label, two rows) 140, 20, the disclosure tile 58, 20, the footer 16,
    /// 22.
    #[test]
    fn the_recording_page_closed_is_640_in_every_state() {
        for f in every_facts() {
            let l = build(Page::Recording, f, &worst_keys, 665);
            assert_eq!(l.natural_h, 640, "{f:?}: {}", rows_of(&l));
            assert_eq!(l.max_scroll(665), 0);
        }
        // Open, it scrolls: seven more rows, and GIF width for a GIF (its
        // frame rate is on the Frame rate row).
        let open = |gif| build(Page::Recording, Facts { more_open: true, gif, ..Facts::plain() }, &worst_keys, 665);
        assert_eq!(open(false).natural_h, 640 + 7 * (ROW_H + 1), "{}", rows_of(&open(false)));
        assert_eq!(open(true).natural_h, 640 + 8 * (ROW_H + 1), "{}", rows_of(&open(true)));
        // Recording, the page's changes-wait line takes a line under its description.
        let rec = build(Page::Recording, Facts { recording: true, ..Facts::plain() }, &worst_keys, 665);
        assert_eq!(rec.natural_h, 640 + REC_NOTE_H);
        assert!(open(true).max_scroll(665) > 0);
        // Files gained the recordings folder and still fits.
        let files = build(Page::Files, Facts::plain(), &worst_keys, 665);
        assert!(files.natural_h <= 665, "{}: {}", files.natural_h, rows_of(&files));
    }

    /// Scrolled, the page's rows move and its controls are hit only inside
    /// the viewport; the sidebar stays.
    #[test]
    fn a_scrolled_page_moves_its_rows_and_hits_only_in_view() {
        let f = Facts { more_open: true, gif: true, ..Facts::plain() };
        let top = build(Page::Recording, f, &worst_keys, 665);
        let down = build(Page::Recording, Facts { page_scroll: 300, ..f }, &worst_keys, 665);
        let at = |l: &Layout, c: Ctl| l.ctls.iter().find(|(k, _)| *k == c).map(|(_, r)| *r).unwrap();
        assert_eq!(at(&down, Ctl::More).1, at(&top, Ctl::More).1 - 300);
        assert_eq!(at(&down, Ctl::Nav(Page::General)), at(&top, Ctl::Nav(Page::General)));
        assert_eq!(down.natural_h, top.natural_h, "the content's height is its own");
        // The first row's control, scrolled under the strip, is not hit there.
        let fmt = at(&down, Ctl::Seg(Seg::RecordFormat, 0));
        assert!(fmt.1 < SETTINGS_H);
        assert_eq!(hit(&down, (fmt.0 + 2, fmt.1.max(0) + 2)), None);
        // The GIF width row is in view at the foot.
        let w = at(&down, Ctl::Seg(Seg::GifWidth, 0));
        assert!(inside(down.viewport, (w.0, w.1)) || w.1 > down.viewport.1, "{w:?}");
    }

    /// Tab reaches every control of the open page, GIF width last.
    #[test]
    fn tab_reaches_gif_width_with_the_disclosure_open() {
        let l = build(Page::Recording, Facts { more_open: true, gif: true, ..Facts::plain() }, &worst_keys, 665);
        let order = tab_order(&l);
        let more = order.iter().position(|c| *c == Ctl::More).unwrap();
        let width = order.iter().position(|c| *c == Ctl::Seg(Seg::GifWidth, 3)).unwrap();
        assert!(more < width);
        assert!(order.iter().all(|c| !matches!(c, Ctl::Value(_))));
    }

    #[test]
    fn the_window_fits_its_tallest_page_and_a_720_screen() {
        for f in every_facts() {
            let h = window_height(f, &worst_keys);
            assert!(h <= MAX_H, "{h}");
            for p in Page::ALL {
                let l = build(p, f, &worst_keys, h);
                assert!(l.natural_h <= h, "{p:?} wants {} in {h} ({f:?})", l.natural_h);
                // Everything sits above the footer.
                for g in &l.groups { assert!(g.tile.1 + g.tile.3 <= l.footer_y - 8, "{p:?} {} runs into the footer", g.label); }
                if let Some(u) = &l.updates { assert!(u.notes.3 >= NOTES_MIN, "notes only {}", u.notes.3); }
            }
        }
        // General with today's rows, at Chrome's line heights: strip 52,
        // padding 26, title block 49, gap 20, three groups of label 17 + 8
        // + tile 115 with 20 between, 20 to the footer, footer 16, 22.
        let f = Facts { scroll: true, cursor: true, print_screen_card: true, system_line: false, windows: true, ..Facts::plain() };
        assert_eq!(build(Page::General, f, &worst_keys, MAX_H).natural_h, 665);
        assert_eq!(window_height(f, &worst_keys), 665);
    }

    #[test]
    fn every_control_sits_in_its_row_clear_of_the_label() {
        for f in every_facts() {
            for p in Page::ALL {
                let l = build(p, f, &worst_keys, 663);
                for g in &l.groups {
                    for row in &g.rows {
                        let label_end = MAIN_X + ROW_PAD_X + ui::width(row.label, label_style()).ceil() as i32;
                        for (c, r) in l.ctls.iter().filter(|(_, r)| r.1 >= row.rect.1 && r.1 + r.3 <= row.rect.1 + row.rect.3) {
                            if matches!(c, Ctl::Nav(_) | Ctl::StripClose | Ctl::StripMinimize | Ctl::More) { continue; }
                            assert!(r.0 >= label_end + 12, "{p:?} {}: {c:?} at {} overlaps the label ending {label_end}", row.label, r.0);
                            assert!(r.0 + r.2 <= MAIN_X + MAIN_W - ROW_PAD_X, "{p:?}: {c:?} runs past the row");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn change_sits_in_one_column_on_every_shortcut_row() {
        let f = Facts { scroll: true, cursor: true, print_screen_card: false, system_line: false, windows: true, ..Facts::plain() };
        let l = build(Page::Shortcuts, f, &|a| if a == HotkeyAction::Capture { vec!["PrtSc".into()] } else { vec!["Not set".into()] }, 663);
        let xs: Vec<i32> = l.ctls.iter().filter_map(|(c, r)| matches!(c, Ctl::Change(_)).then_some(r.0)).collect();
        assert_eq!(xs.len(), HotkeyAction::ALL.len());
        assert!(xs.windows(2).all(|w| w[0] == w[1]), "{xs:?}");
    }

    #[test]
    fn the_sidebar_pins_about_to_the_foot() {
        let n = nav(663);
        assert_eq!(n[0], (Page::General, (12, 52 + 14, 184, 34)));
        assert_eq!(n[1].1 .1, 52 + 14 + 36);
        let about = n.iter().find(|(p, _)| *p == Page::About).unwrap().1;
        assert_eq!(about.1 + about.3, 663 - 14);
    }

    #[test]
    fn pages_step_round_the_sidebar() {
        assert_eq!(Page::General.step(1), Page::Capture);
        assert_eq!(Page::General.step(-1), Page::About);
        assert_eq!(Page::About.step(1), Page::General);
    }

    #[test]
    fn tab_goes_through_a_page_in_reading_order() {
        let f = Facts { scroll: true, cursor: true, print_screen_card: false, system_line: false, windows: true, ..Facts::plain() };
        let order = tab_order(&build(Page::General, f, &worst_keys, 663));
        assert_eq!(order[0], Ctl::Nav(Page::General));
        assert_eq!(order[1], Ctl::Swatch(Scheme::Mono));
        let bg = order.iter().position(|c| *c == Ctl::Seg(Seg::Background, 0)).unwrap();
        let after = order.iter().position(|c| *c == Ctl::Drop(Drop::AfterCapture)).unwrap();
        let start = order.iter().position(|c| *c == Ctl::Switch(Toggle::StartWithOs)).unwrap();
        assert!(bg < after && after < start);
        assert_eq!(&order[order.len() - 3..], &[Ctl::OpenJson, Ctl::Import, Ctl::Export]);
    }
}
