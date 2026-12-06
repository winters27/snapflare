//! Snapflare's settings, and the settings.json file that keeps them.
//!
//! The file sits in the per-user config folder (`brand::new_config_dir`:
//! under `%APPDATA%` on Windows, `~/.config` on Linux and
//! `~/Library/Application Support` on macOS); which file a session uses is
//! decided once at start-up (`migrate::resolve`). Its field names, value forms
//! and defaults are a promise to every existing install: a file written by
//! any earlier version, Frame Fang's included, must keep loading to the same
//! values.

use serde::{Deserialize, Serialize};

use crate::theme::ThemeName;

bitflags::bitflags! {
    /// The modifier keys a shortcut needs held. The bits are Win32's
    /// `MOD_*` values on every platform, and settings.json stores the mask
    /// as a plain number.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct Modifiers: u32 {
        const ALT = 0x0001;
        const CONTROL = 0x0002;
        const SHIFT = 0x0004;
        const SUPER = 0x0008;
    }
}

// The mask goes to and from JSON as its number. Bits Snapflare does not
// know are dropped on the way in rather than refusing the file.
impl Serialize for Modifiers {
    fn serialize<S>(&self, out: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.bits().serialize(out)
    }
}

impl<'de> Deserialize<'de> for Modifiers {
    fn deserialize<D>(input: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        u32::deserialize(input).map(Self::from_bits_truncate)
    }
}

/// A keyboard shortcut: some modifiers held plus one key.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    /// The key, as a Win32 virtual-key code on every platform.
    pub virtual_key: u32,
}

/// The region capture shortcut a new install starts with.
///
/// Print Screen (`0x2C`) on Windows and Linux. Mac keyboards have no Print
/// Screen key, and `global-hotkey` would turn `0x2C` into Carbon key code
/// `0x46`, which no Mac keyboard sends, so that shortcut could never fire.
/// The Mac gets Cmd+Shift+7 instead; Cmd+Shift+5 already opens the system's
/// own Screenshot app.
#[cfg(not(target_os = "macos"))]
const FIRST_CAPTURE: Hotkey = Hotkey { modifiers: Modifiers::empty(), virtual_key: 0x2C };
#[cfg(target_os = "macos")]
const FIRST_CAPTURE: Hotkey = Hotkey { modifiers: Modifiers::SUPER.union(Modifiers::SHIFT), virtual_key: 0x37 };

impl Default for Hotkey {
    fn default() -> Self { FIRST_CAPTURE }
}

impl Hotkey {
    /// The shortcut as Settings writes it, such as `"Ctrl + Shift + P"` or
    /// `"Print Screen"`. A key with no name in [`KEYS`] shows as `"(0xNN)"`,
    /// so a user who bound an unusual key can still see that one is set.
    pub fn describe(&self) -> String {
        let key = match vk_label(self.virtual_key) {
            Some(name) => name.to_owned(),
            None => format!("(0x{:02X})", self.virtual_key),
        };
        let held = self.modifiers.describe();
        if held.is_empty() { key } else { format!("{held} + {key}") }
    }
}

/// Modifier names in the order people on this platform say them. They are
/// spelled out, never the Mac's modifier symbols, because all of this is
/// drawn with an ASCII-only 5x7 bitmap font.
#[cfg(not(target_os = "macos"))]
const MODIFIER_NAMES: [(Modifiers, &str); 4] = [
    (Modifiers::CONTROL, "Ctrl"),
    (Modifiers::SHIFT, "Shift"),
    (Modifiers::ALT, "Alt"),
    (Modifiers::SUPER, "Win"),
];
#[cfg(target_os = "macos")]
const MODIFIER_NAMES: [(Modifiers, &str); 4] = [
    (Modifiers::SUPER, "Cmd"),
    (Modifiers::CONTROL, "Ctrl"),
    (Modifiers::ALT, "Opt"),
    (Modifiers::SHIFT, "Shift"),
];

impl Modifiers {
    /// The held modifiers joined with `" + "`, such as `"Ctrl + Shift"` (or
    /// `"Cmd + Shift"` on a Mac); empty when none are held.
    pub fn describe(&self) -> String {
        let names: Vec<&str> = MODIFIER_NAMES
            .iter()
            .filter(|(bit, _)| self.contains(*bit))
            .map(|(_, name)| *name)
            .collect();
        names.join(" + ")
    }
}

/// One key a hotkey can use: its Win32 virtual-key code (the settings.json
/// wire format), the name Settings shows, and whether binding it alone takes
/// nothing from typing.
#[derive(Debug, Clone, Copy)]
pub struct KeyInfo {
    pub vk: u32,
    pub label: &'static str,
    /// A key that is not for typing or moving around (Print Screen, F-keys,
    /// Pause, media keys) is free on its own. A typing key (letters, digits,
    /// punctuation, Space, arrows, the numpad) may be bound alone too, but
    /// then it does nothing else in any app, and Settings says so.
    pub alone: bool,
}

const fn k(vk: u32, label: &'static str, alone: bool) -> KeyInfo { KeyInfo { vk, label, alone } }

/// Every key Settings can bind, in one place: the rebind widget, the labels,
/// the typing key note and the platform registration all read it.
/// Labels are ASCII (the 5x7 bitmap font has nothing else).
pub const KEYS: &[KeyInfo] = &[
    k(0x08, "Backspace", false), k(0x09, "Tab", false), k(0x0D, "Enter", false),
    k(0x13, "Pause", true), k(0x14, "Caps Lock", false), k(0x1B, "Esc", false),
    k(0x20, "Space", false),
    k(0x21, "Page Up", false), k(0x22, "Page Down", false), k(0x23, "End", false), k(0x24, "Home", false),
    k(0x25, "Left", false), k(0x26, "Up", false), k(0x27, "Right", false), k(0x28, "Down", false),
    k(0x2C, "Print Screen", true), k(0x2D, "Insert", true), k(0x2E, "Delete", false),
    k(0x30, "0", false), k(0x31, "1", false), k(0x32, "2", false), k(0x33, "3", false), k(0x34, "4", false),
    k(0x35, "5", false), k(0x36, "6", false), k(0x37, "7", false), k(0x38, "8", false), k(0x39, "9", false),
    k(0x41, "A", false), k(0x42, "B", false), k(0x43, "C", false), k(0x44, "D", false), k(0x45, "E", false),
    k(0x46, "F", false), k(0x47, "G", false), k(0x48, "H", false), k(0x49, "I", false), k(0x4A, "J", false),
    k(0x4B, "K", false), k(0x4C, "L", false), k(0x4D, "M", false), k(0x4E, "N", false), k(0x4F, "O", false),
    k(0x50, "P", false), k(0x51, "Q", false), k(0x52, "R", false), k(0x53, "S", false), k(0x54, "T", false),
    k(0x55, "U", false), k(0x56, "V", false), k(0x57, "W", false), k(0x58, "X", false), k(0x59, "Y", false),
    k(0x5A, "Z", false),
    k(0x5D, "Menu", true), k(0x5F, "Sleep", true),
    k(0x60, "Num 0", false), k(0x61, "Num 1", false), k(0x62, "Num 2", false), k(0x63, "Num 3", false),
    k(0x64, "Num 4", false), k(0x65, "Num 5", false), k(0x66, "Num 6", false), k(0x67, "Num 7", false),
    k(0x68, "Num 8", false), k(0x69, "Num 9", false),
    k(0x6A, "Num *", false), k(0x6B, "Num +", false), k(0x6D, "Num -", false), k(0x6E, "Num .", false),
    k(0x6F, "Num /", false),
    k(0x70, "F1", true), k(0x71, "F2", true), k(0x72, "F3", true), k(0x73, "F4", true),
    k(0x74, "F5", true), k(0x75, "F6", true), k(0x76, "F7", true), k(0x77, "F8", true),
    k(0x78, "F9", true), k(0x79, "F10", true), k(0x7A, "F11", true), k(0x7B, "F12", true),
    k(0x7C, "F13", true), k(0x7D, "F14", true), k(0x7E, "F15", true), k(0x7F, "F16", true),
    k(0x80, "F17", true), k(0x81, "F18", true), k(0x82, "F19", true), k(0x83, "F20", true),
    k(0x84, "F21", true), k(0x85, "F22", true), k(0x86, "F23", true), k(0x87, "F24", true),
    k(0x90, "Num Lock", false), k(0x91, "Scroll Lock", true),
    k(0xA6, "Browser Back", true), k(0xA7, "Browser Forward", true), k(0xA8, "Browser Refresh", true),
    k(0xA9, "Browser Stop", true), k(0xAA, "Browser Search", true), k(0xAB, "Favorites", true),
    k(0xAC, "Browser Home", true),
    k(0xAD, "Mute", true), k(0xAE, "Volume Down", true), k(0xAF, "Volume Up", true),
    k(0xB0, "Next Track", true), k(0xB1, "Previous Track", true), k(0xB2, "Stop", true),
    k(0xB3, "Play/Pause", true),
    k(0xB4, "Mail", true), k(0xB5, "Media", true), k(0xB6, "App 1", true), k(0xB7, "App 2", true),
    k(0xBA, ";", false), k(0xBB, "=", false), k(0xBC, ",", false), k(0xBD, "-", false),
    k(0xBE, ".", false), k(0xBF, "/", false), k(0xC0, "`", false),
    k(0xDB, "[", false), k(0xDC, "\\", false), k(0xDD, "]", false), k(0xDE, "'", false),
    k(0xE2, "<>", false),
];

/// The entry for `vk`, if Settings knows the key.
pub fn key_info(vk: u32) -> Option<&'static KeyInfo> {
    KEYS.iter().find(|i| i.vk == vk)
}

/// The short name Settings shows for a Win32 key code, or `None` for a key
/// missing from [`KEYS`] (callers then show its code).
pub fn vk_label(vk: u32) -> Option<&'static str> {
    key_info(vk).map(|i| i.label)
}

/// Whether `vk` with no modifier is a hotkey that takes nothing from typing.
/// Keys we don't know are treated as special keys.
pub fn bindable_alone(vk: u32) -> bool {
    key_info(vk).map_or(true, |i| i.alone)
}

/// The modifiers that keep a typing key from typing. Shift doesn't count
/// (Shift+S types a capital S), and on macOS neither does Option (Option+S
/// types a symbol).
pub fn typing_safe_modifiers() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::SUPER | Modifiers::CONTROL
    } else {
        Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER
    }
}

/// Whether `hk` takes a key away from typing: a typing key (see
/// [`KeyInfo::alone`]) with none of [`typing_safe_modifiers`]. Allowed
/// (Brandon 2026-11-29: "users should be able to make it whatever theyd
/// like"), said as it is bound, and let go while the editor is open.
pub fn blocks_typing(hk: &Hotkey) -> bool {
    !bindable_alone(hk.virtual_key) && !hk.modifiers.intersects(typing_safe_modifiers())
}

/// `s` with every shortcut that takes a key from typing unset: what is
/// registered while the editor, whose tools and text use those keys, is open.
pub fn without_typing_shortcuts(s: &AppSettings) -> AppSettings {
    let mut s = s.clone();
    for action in crate::hotkeys::HotkeyAction::ALL {
        if s.hotkey_for(action).is_some_and(|hk| blocks_typing(&hk)) { s.set_hotkey_for(action, None); }
    }
    s
}

/// Everything Snapflare remembers between runs.
///
/// Each field is stored under its own name in PascalCase (`last_tool` is
/// `LastTool`), apart from the few renamed below. A field missing from the
/// file takes its value from [`AppSettings::default`], which is how a file
/// from before a setting existed still loads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppSettings {
    /// The tool the editor opens with: a [`crate::tool::Tool::name`].
    pub last_tool: String,

    /// The colour picked last, packed as ARGB in a signed 32-bit number.
    /// Tools now keep their own colours; this is what an unstyled tool
    /// starts from.
    pub last_color_argb: i32,

    /// The stroke width picked last, in pixels. Like the colour, the
    /// starting point for a tool without a style of its own.
    pub last_thickness: f32,

    /// Text tool em-size in px, set from the Text tool's flyout.
    pub last_text_size: f32,

    /// Pixelate block size in px, set from the Pixelate tool's flyout.
    pub pixelate_block: u32,

    /// Every screenshot also goes to the clipboard: the region as soon as it
    /// is picked (and again, finished, when it is saved or pinned), and a
    /// full-screen capture as it is saved. Off by default.
    pub auto_copy: bool,

    /// The editor's Copy (button or Ctrl+C) also closes the editor. On by
    /// default for new installs since 1.7.2: you usually copy right before
    /// sending, as Lightshot assumes. Off, Copy keeps the editor open for
    /// more marks. A settings file from before keeps the value it states.
    pub close_after_copy: bool,

    /// Keep the capture screen open after dragging a region so you can drag
    /// its handles to resize anywhere on screen (LightShot-style) while
    /// annotating. Off: hand off immediately to a detached editor window.
    pub resizable_selection: bool,

    /// Ask before Esc or Close discards unsaved annotations. Off by default:
    /// Esc and Close discard immediately unless turned on.
    pub confirm_on_close: bool,

    /// What a region capture does when the drag is let go: open the editor
    /// (the default), or put the picture on the clipboard and close.
    pub open_editor: bool,

    /// What a scrolling capture does when it is finished, apart from a
    /// region capture's: `"Edit"`, `"CopyAndEdit"` (the default) or
    /// `"CopyOnly"` (see [`AfterCapture`]). A long page is worth a look
    /// even when quick captures only copy (Brandon 2026-11-20: "how do we
    /// even edit these pics? no editor comes up").
    pub scroll_after_capture: String,

    /// The key that, held with the capture key or as the drag is let go,
    /// makes that one capture do the other thing: `"Shift"`, `"Ctrl"` or
    /// `"Alt"` (see [`SwitchKey`]).
    pub switch_key: String,

    /// Screenshots show the mouse pointer where it was when they were
    /// taken. Off by default. Windows only for now.
    pub capture_cursor: bool,

    /// What a click in the capture screen takes, picked in its mode bar and
    /// kept for the next capture: `"Auto"` (drag a region, or click the
    /// window under the cursor), `"Screen"` or `"AllScreens"`.
    pub capture_mode: String,

    /// Each tool's own color and stroke width, keyed by `Tool::name`.
    /// A tool with no entry uses `ToolStyle::default_for`.
    pub tool_styles: std::collections::BTreeMap<String, ToolStyle>,

    /// Where screenshots are saved. Empty means the platform's usual
    /// pictures folder.
    pub save_directory: String,

    /// Where recordings are saved. Empty means the platform's usual videos
    /// folder.
    pub recordings_directory: String,

    /// Region capture's shortcut: a Win32 modifier mask and key code, read
    /// together through [`AppSettings::hotkey`].
    pub hotkey_modifiers: u32,

    pub hotkey_virtual_key: u32,

    /// Full screen capture's shortcut, if the user set one. This and every
    /// later shortcut pair use the same numbers as `HotkeyModifiers` and
    /// `HotkeyVirtualKey`, with a key code of `0` meaning "none". That zero
    /// is also what a file without these fields reads as. `crate::hotkeys`
    /// reads and writes them by action.
    #[serde(rename = "FullScreenHotkeyModifiers")]
    pub fullscreen_hotkey_modifiers: u32,

    #[serde(rename = "FullScreenHotkeyVirtualKey")]
    pub fullscreen_hotkey_virtual_key: u32,

    /// The shortcut that starts a recording, or stops the running one.
    pub record_hotkey_modifiers: u32,

    pub record_hotkey_virtual_key: u32,

    /// Start Snapflare when the user signs in (the name dates from when
    /// only Windows did this).
    pub start_with_windows: bool,

    /// Which colour palette the toolbar shows, as an index into
    /// [`crate::annotation::Palettes::ALL`].
    pub palette_index: i32,

    /// The windows' accent scheme by name (Mono, Pink, Green, Cyan, Yellow,
    /// Orange). Anything else, the older "Light" and "Dark" included, is Mono.
    pub theme: String,

    /// What the windows sit on: "Soft", a charcoal tinted to the scheme
    /// (the default since 1.7.2: pure black made the neon piercing on OLED
    /// screens), or "Black", the look before. Anything else reads as Soft.
    pub background: String,

    /// Which look the stored values were chosen under. Snapflare's look is 2:
    /// a file from before it (missing here, so 0) moves to Mono once, when it
    /// loads ([`AppSettings::migrate_values`]); a scheme picked after that
    /// stays.
    #[serde(default)]
    pub look_version: u32,

    /// Look for a newer Snapflare once a day (Settings > General > Check
    /// for updates). On by default; off, only Check now looks.
    pub check_for_updates: bool,

    /// How opaque the Marker's stroke is, 0 to 255. The default of 200
    /// (about 78 percent) is the look the Marker has always had; the
    /// editor's slider changes it and saves it when the mouse is let go.
    pub marker_opacity: u8,

    /// The sound a recording started from the tray menu takes: "None",
    /// "Mic", "PC" (what the computer plays) or "Both". Chosen with the
    /// menu's Sound chips.
    pub record_sound: String,

    /// How saved screenshots and recordings are named: tokens like
    /// `{yyyy}`, `{date}`, `{app}` (see `crate::file_name`). The default
    /// gives the name every version before this one used.
    pub file_name_pattern: String,

    /// The last pattern that was not one of Settings' presets, kept so
    /// picking a preset and then CUSTOM brings it back.
    pub file_name_custom: String,

    /// What a recording ends as: `"MP4"` or `"GIF"`, Frame Fang's words and
    /// only those (MKV is `RecordContainer`'s; see
    /// [`AppSettings::record_format`]).
    pub record_format: String,

    /// A frame added to every saved or copied screenshot: `"None"`,
    /// `"Border"` or `"Shadow"` (see [`OutputFrame`]).
    pub output_frame: String,

    /// Optional binding: take the last captured rectangle again. Encoding and
    /// "not bound" rule as the other optional hotkeys.
    pub last_region_hotkey_modifiers: u32,

    pub last_region_hotkey_virtual_key: u32,

    /// Optional binding: open the picker in TEXT mode, to copy the words in
    /// a region.
    pub text_hotkey_modifiers: u32,

    pub text_hotkey_virtual_key: u32,

    /// Optional binding: open the picker in QR mode, to read a QR code.
    pub qr_hotkey_modifiers: u32,

    pub qr_hotkey_virtual_key: u32,

    /// Optional binding: open the picker in SCROLL mode.
    pub scroll_hotkey_modifiers: u32,

    pub scroll_hotkey_virtual_key: u32,

    /// How much the Magnify lens enlarges: 2, 3 or 4, set from its flyout.
    pub magnify_zoom: u32,

    /// A QR code that holds a web link opens it in the browser instead of
    /// copying it. Off: every QR code is copied.
    pub open_qr_links: bool,

    /// Held as a QR read is let go, a link does the other thing (opens
    /// instead of copying, or the other way round): `"Shift"`, `"Ctrl"` or
    /// `"Alt"`. Its own key, set apart from the capture switch key.
    pub qr_switch_key: String,

    /// Held as the part to scroll is clicked, a scrolling capture does the
    /// other thing (the editor, or just copying; see `ScrollAfterCapture`).
    /// Its own key, Shift unless set.
    pub scroll_switch_key: String,

    /// How numbered steps look: shape, each part's color, shadow (see
    /// [`crate::step`]). `None` until one is picked: a plain disc in the
    /// Step tool's own color.
    pub step_look: Option<crate::step::StepLook>,

    /// The Highlight tool's look (its color is the tool's own).
    pub highlight_style: crate::mark::MarkStyle,

    /// Keep the last 10 captures (copy-only included) for the tray's RECENT
    /// list. Turning it off deletes them.
    #[serde(rename = "KeepRecentCaptures")]
    pub keep_recent: bool,

    /// What a recording takes: `"Monitor"` (one monitor) or `"All"` (see
    /// [`RecordArea`]).
    pub record_area: String,

    /// Frames per second: 30 or 60.
    pub record_fps: u32,

    /// The short side a recording is scaled down to: `"Source"`, `"1440"`,
    /// `"1080"` or `"720"` (see [`RecordSize`]); never scaled up.
    pub record_size: String,

    /// `"High"`, `"Balanced"` or `"Small"` (see [`RecordQuality`]).
    pub record_quality: String,

    /// `"Auto"`, `"Gpu"` or `"Cpu"` (see [`RecordEncoder`]).
    pub record_encoder: String,

    /// The file a recording ends as while `RecordFormat` is MP4: `"MP4"` or
    /// `"MKV"`. Its own words only (see [`AppSettings::record_format`]).
    pub record_container: String,

    /// A GIF recording's frames per second: 10, 15 or 20.
    pub record_gif_fps: u32,

    /// A GIF recording's width: 640, 960 or 1280, or 0 for the source's.
    pub record_gif_width: u32,

    /// The microphone's id; empty for the system's default.
    pub record_mic_id: String,

    /// The microphone's name, shown while the device is missing.
    pub record_mic_name: String,

    /// The microphone and the computer's sound as separate tracks.
    pub record_tracks: bool,

    /// Sound quality in kbit/s: 128, 160 or 256.
    pub record_audio_kbps: u32,

    /// Seconds counted down before a recording: 0, 3 or 5.
    pub record_countdown: u32,

    /// Clicks show as rings in a recording.
    pub record_clicks: bool,

    /// The pointer shows in a recording.
    pub record_cursor: bool,

    /// Whether the record hotkey takes the sound chosen in the tray
    /// (`RecordSound`). `None` only in a file from before it existed, which
    /// start-up resolves ([`crate::settings_store::from_raw`]).
    pub record_hotkey_follows_sound: Option<bool>,

    /// The first one-monitor recording after an upgrade says so, once.
    pub record_area_notice_pending: bool,

    /// The record hotkey's sound was turned off by the upgrade; said once.
    pub record_hotkey_notice_pending: bool,

    /// Keys this version does not know, kept as they are so a later
    /// version's settings survive a save here.
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Pure red as ARGB: the colour a fresh install had picked before tools
/// kept colours of their own. It sits on no palette, see
/// [`ToolStyle::default_for`].
const FACTORY_COLOR_ARGB: i32 = 0xFFFF_0000_u32 as i32;
/// The starting stroke width in pixels.
const FACTORY_THICKNESS: f32 = 3.0;
/// The starting Pixelate block size in pixels.
const FACTORY_PIXELATE_BLOCK: u32 = 10;

fn default_tool() -> String { crate::tool::Tool::default().name().to_owned() }

pub fn default_file_name_pattern() -> String { crate::file_name::DEFAULT_PATTERN.to_owned() }

/// What a recording ends as. Stored over two keys, each with its own words
/// (`RecordFormat` MP4 or GIF, `RecordContainer` MP4 or MKV), so it has no
/// stored word of its own and an older version reads MKV as MP4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordFormat { Mp4, Mkv, Gif }

impl RecordFormat {
    pub const ALL: [RecordFormat; 3] = [RecordFormat::Mp4, RecordFormat::Mkv, RecordFormat::Gif];

    /// The file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self { RecordFormat::Mp4 => "mp4", RecordFormat::Mkv => "mkv", RecordFormat::Gif => "gif" }
    }
}

/// `word` when it is one of `words` (any case), written as listed; else the
/// first of them, the default.
fn one_of(word: &str, words: &[&'static str]) -> &'static str {
    words.iter().find(|w| w.eq_ignore_ascii_case(word.trim())).copied().unwrap_or(words[0])
}

/// The value of `choices` nearest `v` (the lower one on a tie).
fn nearest(v: u32, choices: &[u32]) -> u32 {
    choices.iter().copied().min_by_key(|c| c.abs_diff(v)).unwrap_or(v)
}

/// What a recording takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordArea {
    /// One monitor: the hotkey's is the one under the pointer.
    Monitor,
    /// Every monitor.
    All,
}

impl RecordArea {
    pub const ALL: [RecordArea; 2] = [RecordArea::Monitor, RecordArea::All];

    /// The stored word. Anything unknown reads as Monitor.
    pub fn parse(s: &str) -> RecordArea {
        RecordArea::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(s.trim())).unwrap_or(RecordArea::Monitor)
    }

    pub fn name(self) -> &'static str {
        match self { RecordArea::Monitor => "Monitor", RecordArea::All => "All" }
    }
}

/// The short side a recording is scaled down to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordSize { Source, P1440, P1080, P720 }

impl RecordSize {
    pub const ALL: [RecordSize; 4] = [RecordSize::Source, RecordSize::P1440, RecordSize::P1080, RecordSize::P720];

    /// The stored word. Anything unknown reads as Source.
    pub fn parse(s: &str) -> RecordSize {
        RecordSize::ALL.into_iter().find(|z| z.name().eq_ignore_ascii_case(s.trim())).unwrap_or(RecordSize::Source)
    }

    pub fn name(self) -> &'static str {
        match self { RecordSize::Source => "Source", RecordSize::P1440 => "1440", RecordSize::P1080 => "1080", RecordSize::P720 => "720" }
    }

    /// The short side in pixels; `None` keeps the source's.
    pub fn short_side(self) -> Option<u32> {
        match self { RecordSize::Source => None, RecordSize::P1440 => Some(1440), RecordSize::P1080 => Some(1080), RecordSize::P720 => Some(720) }
    }
}

/// How much a recording keeps against how small it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordQuality { High, Balanced, Small }

impl RecordQuality {
    pub const ALL: [RecordQuality; 3] = [RecordQuality::High, RecordQuality::Balanced, RecordQuality::Small];

    /// The stored word. Anything unknown reads as Balanced.
    pub fn parse(s: &str) -> RecordQuality {
        RecordQuality::ALL.into_iter().find(|q| q.name().eq_ignore_ascii_case(s.trim())).unwrap_or(RecordQuality::Balanced)
    }

    pub fn name(self) -> &'static str {
        match self { RecordQuality::High => "High", RecordQuality::Balanced => "Balanced", RecordQuality::Small => "Small" }
    }
}

/// Which encoder a recording asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordEncoder { Auto, Gpu, Cpu }

impl RecordEncoder {
    pub const ALL: [RecordEncoder; 3] = [RecordEncoder::Auto, RecordEncoder::Gpu, RecordEncoder::Cpu];

    /// The stored word. Anything unknown reads as Auto.
    pub fn parse(s: &str) -> RecordEncoder {
        RecordEncoder::ALL.into_iter().find(|e| e.name().eq_ignore_ascii_case(s.trim())).unwrap_or(RecordEncoder::Auto)
    }

    pub fn name(self) -> &'static str {
        match self { RecordEncoder::Auto => "Auto", RecordEncoder::Gpu => "Gpu", RecordEncoder::Cpu => "Cpu" }
    }
}

/// `RecordFormat`'s words.
const FORMAT_WORDS: [&str; 2] = ["MP4", "GIF"];
/// `RecordContainer`'s words.
const CONTAINER_WORDS: [&str; 2] = ["MP4", "MKV"];

/// A frame around every saved or copied screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFrame { None, Border, Shadow }

impl OutputFrame {
    pub const ALL: [OutputFrame; 3] = [OutputFrame::None, OutputFrame::Border, OutputFrame::Shadow];

    /// The stored word. Anything unknown reads as None.
    pub fn parse(s: &str) -> OutputFrame {
        OutputFrame::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(s)).unwrap_or(OutputFrame::None)
    }

    pub fn name(self) -> &'static str {
        match self { OutputFrame::None => "None", OutputFrame::Border => "Border", OutputFrame::Shadow => "Shadow" }
    }
}

impl Default for AppSettings {
    /// A fresh install. This is also where every field missing from a file
    /// gets its value, so changing one of these changes how old files load.
    fn default() -> Self {
        let capture = FIRST_CAPTURE;
        AppSettings {
            // Tools and how they draw.
            last_tool: default_tool(),
            last_color_argb: FACTORY_COLOR_ARGB,
            last_thickness: FACTORY_THICKNESS,
            last_text_size: crate::text::DEFAULT_PX,
            pixelate_block: FACTORY_PIXELATE_BLOCK,
            marker_opacity: 200,
            magnify_zoom: 2,
            palette_index: 0,
            tool_styles: Default::default(),
            step_look: None,
            highlight_style: Default::default(),

            // What a capture does.
            open_editor: true,
            auto_copy: false,
            close_after_copy: true,
            resizable_selection: true,
            confirm_on_close: false,
            scroll_after_capture: AfterCapture::CopyAndEdit.name().to_owned(),
            switch_key: SwitchKey::Shift.name(),
            qr_switch_key: SwitchKey::Ctrl.name(),
            scroll_switch_key: SwitchKey::Shift.name(),
            open_qr_links: false,
            capture_cursor: false,
            capture_mode: "Auto".to_owned(),
            keep_recent: true,

            // Files, folders and recording.
            save_directory: String::new(),
            recordings_directory: String::new(),
            file_name_pattern: default_file_name_pattern(),
            file_name_custom: String::new(),
            record_format: FORMAT_WORDS[0].to_owned(),
            record_sound: "None".to_owned(),
            output_frame: OutputFrame::None.name().to_owned(),

            // Recording.
            record_area: RecordArea::Monitor.name().to_owned(),
            record_fps: 60,
            record_size: RecordSize::Source.name().to_owned(),
            record_quality: RecordQuality::Balanced.name().to_owned(),
            record_encoder: RecordEncoder::Auto.name().to_owned(),
            record_container: CONTAINER_WORDS[0].to_owned(),
            record_gif_fps: 15,
            record_gif_width: 1280,
            record_mic_id: String::new(),
            record_mic_name: String::new(),
            record_tracks: false,
            record_audio_kbps: 160,
            record_countdown: 0,
            record_clicks: false,
            record_cursor: true,
            record_hotkey_follows_sound: Some(true),
            record_area_notice_pending: false,
            record_hotkey_notice_pending: false,
            extra: Default::default(),

            // Shortcuts: region capture has one, the rest start unset.
            hotkey_modifiers: capture.modifiers.bits(),
            hotkey_virtual_key: capture.virtual_key,
            fullscreen_hotkey_modifiers: 0,
            fullscreen_hotkey_virtual_key: 0,
            record_hotkey_modifiers: 0,
            record_hotkey_virtual_key: 0,
            last_region_hotkey_modifiers: 0,
            last_region_hotkey_virtual_key: 0,
            text_hotkey_modifiers: 0,
            text_hotkey_virtual_key: 0,
            qr_hotkey_modifiers: 0,
            qr_hotkey_virtual_key: 0,
            scroll_hotkey_modifiers: 0,
            scroll_hotkey_virtual_key: 0,

            // The rest.
            start_with_windows: false,
            theme: "Mono".to_owned(),
            background: "Soft".to_owned(),
            look_version: CURRENT_LOOK,
            check_for_updates: true,
        }
    }
}

/// A key held as a capture is let go to do the other thing: the capture
/// switch key (editor or just copy) and QR's key (open a link or copy it).
/// A modifier, or any other key the user binds (Brandon 2026-11-19: "ppl
/// should be able to bind their own"), stored by its Win32 virtual-key code
/// like the hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchKey { Shift, Ctrl, Alt, Key(u32) }

impl SwitchKey {
    /// The modifiers, the usual picks.
    pub const ALL: [SwitchKey; 3] = [SwitchKey::Shift, SwitchKey::Ctrl, SwitchKey::Alt];

    /// The stored word. Anything unknown reads as Shift.
    pub fn parse(s: &str) -> SwitchKey { SwitchKey::parse_or(s, SwitchKey::Shift) }

    /// The stored word: `Shift`, `Ctrl`, `Alt` or `Key:0x51`; anything
    /// unknown, or a key that can't be held for this, reads as `fallback`.
    pub fn parse_or(s: &str, fallback: SwitchKey) -> SwitchKey {
        if let Some(k) = SwitchKey::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s)) { return k; }
        let hex = s.trim().strip_prefix("Key:").and_then(|h| h.strip_prefix("0x").or(h.strip_prefix("0X")));
        match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
            Some(vk) => SwitchKey::from_vk(vk).unwrap_or(fallback),
            None => fallback,
        }
    }

    /// The key a press of `vk` binds: a modifier (either side) as itself,
    /// another key as itself. `None` for a key the capture screen or the
    /// system already gives a meaning (Tab, Enter, Esc, the Windows keys).
    pub fn from_vk(vk: u32) -> Option<SwitchKey> {
        match vk {
            0x10 | 0xA0 | 0xA1 => Some(SwitchKey::Shift),
            0x11 | 0xA2 | 0xA3 => Some(SwitchKey::Ctrl),
            0x12 | 0xA4 | 0xA5 => Some(SwitchKey::Alt),
            0 | 0x01..=0x07 | 0x09 | 0x0D | 0x1B | 0x5B | 0x5C => None,
            v if v > 0xFE => None,
            v => Some(SwitchKey::Key(v)),
        }
    }

    pub fn name(self) -> String {
        match self {
            SwitchKey::Shift => "Shift".to_owned(),
            SwitchKey::Ctrl => "Ctrl".to_owned(),
            SwitchKey::Alt => "Alt".to_owned(),
            SwitchKey::Key(vk) => format!("Key:0x{vk:02X}"),
        }
    }

    /// The key's name as this platform's keyboards print it (Option on a Mac).
    pub fn label(self) -> String {
        match self {
            SwitchKey::Alt if cfg!(target_os = "macos") => "Opt".to_owned(),
            SwitchKey::Key(vk) => vk_label(vk).map(str::to_owned).unwrap_or_else(|| format!("Key 0x{vk:02X}")),
            k => k.name(),
        }
    }

    /// Its Win32 virtual-key code, to ask whether it is down.
    pub fn vk(self) -> u32 {
        match self { SwitchKey::Shift => 0x10, SwitchKey::Ctrl => 0x11, SwitchKey::Alt => 0x12, SwitchKey::Key(v) => v }
    }

    /// The same key as a hotkey modifier bit; `None` for a key that isn't one.
    pub fn modifier(self) -> Option<Modifiers> {
        match self {
            SwitchKey::Shift => Some(Modifiers::SHIFT),
            SwitchKey::Ctrl => Some(Modifiers::CONTROL),
            SwitchKey::Alt => Some(Modifiers::ALT),
            SwitchKey::Key(_) => None,
        }
    }
}

impl AppSettings {
    pub fn switch_key(&self) -> SwitchKey { SwitchKey::parse(&self.switch_key) }

    /// The key that flips what a QR link does. Anything unknown reads as
    /// its default, Ctrl.
    pub fn qr_switch_key(&self) -> SwitchKey { SwitchKey::parse_or(&self.qr_switch_key, SwitchKey::Ctrl) }

    pub fn scroll_switch_key(&self) -> SwitchKey { SwitchKey::parse_or(&self.scroll_switch_key, SwitchKey::Shift) }

    /// What a recording ends as, read from both keys: GIF wins, then
    /// `RecordContainer` tells MP4 from MKV.
    pub fn record_format(&self) -> RecordFormat {
        if one_of(&self.record_format, &FORMAT_WORDS) == "GIF" { return RecordFormat::Gif; }
        if one_of(&self.record_container, &CONTAINER_WORDS) == "MKV" { RecordFormat::Mkv } else { RecordFormat::Mp4 }
    }

    /// Record as `f`, written to both keys in their own words; a GIF keeps
    /// the container it had.
    pub fn set_record_format(&mut self, f: RecordFormat) {
        let (format, container) = match f {
            RecordFormat::Mp4 => ("MP4", "MP4"),
            RecordFormat::Mkv => ("MP4", "MKV"),
            RecordFormat::Gif => ("GIF", one_of(&self.record_container, &CONTAINER_WORDS)),
        };
        self.record_format = format.to_owned();
        self.record_container = container.to_owned();
    }

    pub fn record_area(&self) -> RecordArea { RecordArea::parse(&self.record_area) }

    pub fn record_size(&self) -> RecordSize { RecordSize::parse(&self.record_size) }

    pub fn record_quality(&self) -> RecordQuality { RecordQuality::parse(&self.record_quality) }

    pub fn record_encoder(&self) -> RecordEncoder { RecordEncoder::parse(&self.record_encoder) }

    /// Whether the record hotkey takes the tray's sound choice.
    pub fn hotkey_follows_sound(&self) -> bool { self.record_hotkey_follows_sound.unwrap_or(true) }

    pub fn output_frame(&self) -> OutputFrame { OutputFrame::parse(&self.output_frame) }

    /// Values a hand edit or an old file can get wrong, put back in range.
    /// Run on every way settings come in (load, import, a patch).
    pub fn clamp(&mut self) {
        if self.file_name_pattern.trim().is_empty() { self.file_name_pattern = default_file_name_pattern(); }
        // Each recording key keeps to its own words: no clamp can put MKV
        // into RecordFormat, which Frame Fang reads.
        self.record_format = one_of(&self.record_format, &FORMAT_WORDS).to_owned();
        self.record_container = one_of(&self.record_container, &CONTAINER_WORDS).to_owned();
        self.record_area = self.record_area().name().to_owned();
        if !matches!(self.record_fps, 30 | 60) { self.record_fps = 60; }
        self.record_size = self.record_size().name().to_owned();
        self.record_quality = self.record_quality().name().to_owned();
        self.record_encoder = self.record_encoder().name().to_owned();
        self.record_gif_fps = nearest(self.record_gif_fps, &[10, 15, 20]);
        if self.record_gif_width != 0 { self.record_gif_width = nearest(self.record_gif_width, &[640, 960, 1280]); }
        self.record_audio_kbps = nearest(self.record_audio_kbps, &[128, 160, 256]);
        self.record_countdown = nearest(self.record_countdown, &[0, 3, 5]);
        self.output_frame = self.output_frame().name().to_owned();
        self.switch_key = self.switch_key().name();
        self.qr_switch_key = self.qr_switch_key().name();
        self.scroll_switch_key = self.scroll_switch_key().name();
        self.scroll_after_capture = self.scroll_after().name().to_owned();
        if !self.last_thickness.is_finite() || self.last_thickness <= 0.0 { self.last_thickness = FACTORY_THICKNESS; }
        if !self.last_text_size.is_finite() || self.last_text_size <= 0.0 { self.last_text_size = crate::text::DEFAULT_PX; }
        if self.pixelate_block < 2 { self.pixelate_block = FACTORY_PIXELATE_BLOCK; }
        self.magnify_zoom = self.magnify_zoom.clamp(2, 4);
        // Copy only copies everything (full-screen shots, and a capture
        // flipped into the editor), as Settings shows it.
        if !self.open_editor { self.auto_copy = true; }
        // Crop is never the tool an editor opens with.
        if crate::tool::Tool::ALL.iter().any(|t| t.name() == self.last_tool && !t.can_open_with()) {
            self.last_tool = default_tool();
        }
    }

    /// Whether a region capture opens the editor, given whether the switch
    /// key was held for it.
    pub fn opens_editor(&self, switch_held: bool) -> bool { self.open_editor != switch_held }

    /// What a capture does, as the one choice Settings offers.
    pub fn after_capture(&self) -> AfterCapture {
        if !self.open_editor { AfterCapture::CopyOnly }
        else if self.auto_copy { AfterCapture::CopyAndEdit }
        else { AfterCapture::Edit }
    }

    pub fn set_after_capture(&mut self, a: AfterCapture) {
        self.open_editor = a != AfterCapture::CopyOnly;
        self.auto_copy = a != AfterCapture::Edit;
    }

    /// What a scrolling capture does, set apart from [`Self::after_capture`].
    pub fn scroll_after(&self) -> AfterCapture { AfterCapture::parse(&self.scroll_after_capture) }

    pub fn set_scroll_after(&mut self, a: AfterCapture) { self.scroll_after_capture = a.name().to_owned(); }

    /// Whether a scrolling capture opens the editor, given whether the
    /// switch key was held as it was picked.
    pub fn scroll_opens_editor(&self, switch_held: bool) -> bool {
        (self.scroll_after() != AfterCapture::CopyOnly) != switch_held
    }

    /// Whether a scrolling capture is copied: always, except Edit opening
    /// the editor (flipped into Copy only, it is copied).
    pub fn scroll_copies(&self, switch_held: bool) -> bool {
        self.scroll_after() != AfterCapture::Edit || !self.scroll_opens_editor(switch_held)
    }
}

/// What a capture does when the drag ends: open the editor; open it with the
/// picture already copied (and copy again on save or pin, and full-screen
/// shots too); or only copy. Stored as `OpenEditor` plus `AutoCopy`
/// (Brandon 2026-11-20: the separate auto-copy switch overlapped Copy only).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AfterCapture { Edit, CopyAndEdit, CopyOnly }

impl AfterCapture {
    pub const ALL: [AfterCapture; 3] = [AfterCapture::Edit, AfterCapture::CopyAndEdit, AfterCapture::CopyOnly];

    pub fn label(self) -> &'static str {
        match self {
            AfterCapture::Edit        => "Edit",
            AfterCapture::CopyAndEdit => "Copy + edit",
            AfterCapture::CopyOnly    => "Copy only",
        }
    }

    /// How it is stored (`ScrollAfterCapture`).
    pub fn name(self) -> &'static str {
        match self {
            AfterCapture::Edit        => "Edit",
            AfterCapture::CopyAndEdit => "CopyAndEdit",
            AfterCapture::CopyOnly    => "CopyOnly",
        }
    }

    /// A stored name back; anything else is the default, Copy + edit.
    pub fn parse(s: &str) -> AfterCapture {
        AfterCapture::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(s.trim())).unwrap_or(AfterCapture::CopyAndEdit)
    }
}

/// One tool's own color and stroke width, so changing one tool never changes
/// another: a yellow highlighter and a red arrow stay that way.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolStyle {
    /// ARGB, the same packing as `LastColorArgb`.
    #[serde(rename = "Color")]
    pub color_argb: i32,
    #[serde(rename = "Thickness")]
    pub thickness: f32,
}

impl ToolStyle {
    /// A tool that has never been styled: the Marker is a thick yellow
    /// highlighter; everything else starts from the last global color and
    /// width, which is what every tool shared before tools had their own.
    /// Both colors are palette colors, so a swatch shows as chosen; the
    /// factory global color (pure red) is on no palette, so it becomes the
    /// Vivid palette's red.
    pub fn default_for(tool: crate::tool::Tool, s: &AppSettings) -> ToolStyle {
        let vivid = &crate::annotation::Palettes::ALL[0].colors;
        match tool {
            crate::tool::Tool::Marker => ToolStyle { color_argb: vivid[3].to_argb(), thickness: 16.0 },
            // A highlighter's yellow.
            crate::tool::Tool::Highlight => ToolStyle {
                color_argb: crate::mark::MarkLook::default().color.to_argb(), thickness: s.last_thickness,
            },
            _ => ToolStyle {
                color_argb: if s.last_color_argb == FACTORY_COLOR_ARGB { vivid[0].to_argb() } else { s.last_color_argb },
                thickness: s.last_thickness,
            },
        }
    }
}

/// The look the stored scheme belongs to (`LookVersion`): 2 is Snapflare's.
pub const CURRENT_LOOK: u32 = 2;

/// The note shown when settings.json is there but can't be understood.
/// `kept` says whether the copy to settings.broken.json worked.
fn unreadable_note(why: &str, kept: bool) -> String {
    let mut note = format!(
        "Snapflare couldn't make sense of settings.json ({why}), so it is running on the default settings."
    );
    if kept {
        note.push_str(" Your file was saved as settings.broken.json.");
    }
    note
}

impl AppSettings {
    /// `tool`'s saved style, or its default.
    pub fn tool_style(&self, tool: crate::tool::Tool) -> ToolStyle {
        self.tool_styles.get(tool.name()).copied()
            .unwrap_or_else(|| ToolStyle::default_for(tool, self))
    }

    pub fn set_tool_style(&mut self, tool: crate::tool::Tool, style: ToolStyle) {
        self.tool_styles.insert(tool.name().to_owned(), style);
    }

    /// The note for a settings.json that would not parse (Snapflare's own or
    /// Frame Fang's), `kept` when it was copied to settings.broken.json.
    pub fn broken_old_note(why: &str, kept: bool) -> String { unreadable_note(why, kept) }

    /// Settings from JSON text. Missing fields take their defaults; anything
    /// that isn't JSON, or a field of the wrong kind, is an error naming the
    /// line and column.
    pub fn parse(text: &str) -> Result<AppSettings, String> {
        Self::parse_migrating(text).map(|(s, _)| s)
    }

    /// The settings exactly as stored, no value moved to a new form: what a
    /// patch is applied to before it is written back, so a migration never
    /// lands in a file by the way (Frame Fang's above all).
    pub fn parse_raw(text: &str) -> Result<AppSettings, String> {
        let mut s: AppSettings = serde_json::from_str(text).map_err(|e| e.to_string())?;
        s.clamp();
        Ok(s)
    }

    /// [`Self::parse`], and whether a stored value was moved to its new form
    /// (see [`Self::migrate_values`]).
    pub fn parse_migrating(text: &str) -> Result<(AppSettings, bool), String> {
        let mut s: AppSettings = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let migrated = s.migrate_values();
        s.clamp();
        Ok((s, migrated))
    }

    /// Values an older version stored that mean something else now: Frame
    /// Fang's default file-name pattern becomes Snapflare's (a pattern
    /// someone typed stays). `true` when anything changed.
    pub fn migrate_values(&mut self) -> bool {
        let mut changed = false;
        // Snapflare's look: everyone starts on Mono once.
        if self.look_version < CURRENT_LOOK {
            self.theme = "Mono".to_owned();
            self.look_version = CURRENT_LOOK;
            changed = true;
        }
        if self.file_name_pattern == crate::brand::old::DEFAULT_PATTERN {
            self.file_name_pattern = crate::file_name::DEFAULT_PATTERN.to_owned();
            changed = true;
        }
        changed
    }

    /// The dialog colour scheme the `Theme` field names.
    pub fn theme(&self) -> ThemeName {
        ThemeName::parse(self.theme.as_str())
    }

    /// The windows sit on pure black rather than the soft charcoal.
    pub fn black_background(&self) -> bool {
        self.background.trim().eq_ignore_ascii_case("Black")
    }

    /// Region capture's shortcut exactly as stored, set or not (see
    /// [`Self::hotkey_for`] for the version that tells them apart).
    pub fn hotkey(&self) -> Hotkey {
        let modifiers = Modifiers::from_bits_truncate(self.hotkey_modifiers);
        Hotkey { modifiers, virtual_key: self.hotkey_virtual_key }
    }

    /// Store `hk` as region capture's shortcut.
    pub fn set_hotkey(&mut self, hk: Hotkey) {
        (self.hotkey_modifiers, self.hotkey_virtual_key) = (hk.modifiers.bits(), hk.virtual_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings as Frame Fang 1.6.2 wrote them with every field changed from
    /// its default, so a field read under the wrong name can't pass by
    /// falling back to the same default.
    const CUSTOM_1_6_2: &str = include_str!("../testdata/settings-1.6.2-custom.json");
    /// A fresh 1.6.2 install's settings.json on Windows and Linux.
    const DEFAULT_1_6_2: &str = include_str!("../testdata/settings-1.6.2-default.json");

    fn unix_lines(text: &str) -> String { text.replace("\r\n", "\n").trim_end().to_owned() }

    /// Keys this version writes that 1.6.2 didn't. Each loads its default
    /// from a 1.6.2 file; nothing else about the file may change.
    const ADDED_SINCE_1_6_2: &[&str] = &["Background", "LookVersion", "CheckForUpdates",
        "RecordArea", "RecordFps", "RecordSize", "RecordQuality", "RecordEncoder", "RecordContainer", "RecordGifFps",
        "RecordGifWidth", "RecordMicId", "RecordMicName", "RecordTracks", "RecordAudioKbps", "RecordCountdown",
        "RecordClicks", "RecordCursor", "RecordHotkeyFollowsSound", "RecordAreaNoticePending",
        "RecordHotkeyNoticePending", "ResizableSelection", "ConfirmOnClose"];

    /// Keys 1.6.2 wrote that this version no longer does: Snapflare runs
    /// only the FFmpeg it ships, so a chosen FFmpeg path is dropped.
    const REMOVED_SINCE_1_6_2: &[&str] = &["FfmpegPath"];

    /// Keys whose default changed since 1.6.2. A 1.6.2 file keeps the value
    /// it states; only a fresh install gets the new one.
    #[cfg(not(target_os = "macos"))]
    const DEFAULT_CHANGED_SINCE_1_6_2: &[&str] = &["CloseAfterCopy", "FileNamePattern", "Theme"];

    /// `json` (pretty, one key per line) without the lines of `keys`, and
    /// without line-ending commas (which depend on what follows).
    fn without(json: &str, keys: &[&str]) -> String {
        json.lines()
            .filter(|line| !keys.iter().any(|k| line.trim_start().starts_with(&format!("\"{k}\":"))))
            .map(|line| line.trim_end_matches(','))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `json` without the keys added since 1.6.2, to compare with what 1.6.2
    /// wrote, order and all.
    fn as_1_6_2_wrote(json: &str) -> String { without(json, ADDED_SINCE_1_6_2) }

    fn reload(s: &AppSettings) -> AppSettings {
        serde_json::from_str(&serde_json::to_string_pretty(s).unwrap()).unwrap()
    }

    fn chord(modifiers: Modifiers, virtual_key: u32) -> Hotkey { Hotkey { modifiers, virtual_key } }

    #[test]
    fn a_1_6_2_file_with_every_field_set_loads_to_the_same_values() {
        let s: AppSettings = serde_json::from_str(CUSTOM_1_6_2).unwrap();
        let mut expected = AppSettings {
            last_tool: "Arrow".into(),
            last_color_argb: 0x7F00FF00,
            last_thickness: 5.5,
            last_text_size: 31.0,
            pixelate_block: 14,
            auto_copy: true,
            close_after_copy: true,
            open_editor: false,
            scroll_after_capture: "Edit".into(),
            switch_key: "Alt".into(),
            capture_cursor: true,
            capture_mode: "Screen".into(),
            save_directory: "D:\\Shots".into(),
            recordings_directory: "D:\\Clips".into(),
            hotkey_modifiers: 6,
            hotkey_virtual_key: 0x50,
            fullscreen_hotkey_modifiers: 2,
            fullscreen_hotkey_virtual_key: 0x46,
            record_hotkey_modifiers: 1,
            record_hotkey_virtual_key: 0x52,
            start_with_windows: true,
            palette_index: 2,
            theme: "Cyan".into(),
            marker_opacity: 99,
            record_sound: "Both".into(),
            file_name_pattern: "{yyyy}-{app}".into(),
            file_name_custom: "{date}_x".into(),
            record_format: "GIF".into(),
            output_frame: "Shadow".into(),
            last_region_hotkey_modifiers: 3,
            last_region_hotkey_virtual_key: 0x4C,
            text_hotkey_modifiers: 6,
            text_hotkey_virtual_key: 0x54,
            qr_hotkey_modifiers: 10,
            qr_hotkey_virtual_key: 0x51,
            scroll_hotkey_modifiers: 12,
            scroll_hotkey_virtual_key: 0x53,
            magnify_zoom: 3,
            open_qr_links: true,
            qr_switch_key: "Shift".into(),
            scroll_switch_key: "Key:0x20".into(),
            step_look: Some(crate::step::StepLook {
                shape: crate::step::StepShape::ALL[8],
                shadow: false,
                ..Default::default()
            }),
            highlight_style: crate::mark::MarkStyle::Glow,
            keep_recent: false,
            // Read raw (no migration): a 1.6.2 file has no LookVersion.
            look_version: 0,
            ..AppSettings::default()
        };
        expected.tool_styles.insert("Arrow".into(), ToolStyle { color_argb: -16776961, thickness: 7.0 });
        // A key this version does not know is kept as it was (start-up's
        // parse drops FfmpegPath on purpose; this one is the plain read).
        expected.extra.insert("FfmpegPath".into(), "C:\\Tools\\ffmpeg.exe".into());
        assert_eq!(s, expected);
        // Keys added since take their defaults.
        assert_eq!(s.background, "Soft");
        // Written back out, it is the same file (same names, order and
        // values) plus only the keys added since; a kept key moves to the end.
        let written = serde_json::to_string_pretty(&s).unwrap();
        assert_eq!(without(&as_1_6_2_wrote(&written), REMOVED_SINCE_1_6_2),
                   without(&unix_lines(CUSTOM_1_6_2), REMOVED_SINCE_1_6_2));
        assert!(written.contains("\"FfmpegPath\": \"C:\\\\Tools\\\\ffmpeg.exe\""));
        assert!(written.contains("\"Background\": \"Soft\""));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_fresh_install_writes_what_1_6_2_wrote_plus_the_new_keys() {
        // The same file, but for the keys added since and the defaults that
        // changed on purpose.
        let written = serde_json::to_string_pretty(&AppSettings::default()).unwrap();
        let skip: Vec<&str> = ADDED_SINCE_1_6_2.iter().chain(DEFAULT_CHANGED_SINCE_1_6_2).copied().collect();
        let then: Vec<&str> = DEFAULT_CHANGED_SINCE_1_6_2.iter().chain(REMOVED_SINCE_1_6_2).copied().collect();
        assert_eq!(without(&written, &skip), without(&unix_lines(DEFAULT_1_6_2), &then));
        // A 1.6.2 file loads to today's defaults, except that it keeps the
        // value it stated for each default that changed.
        let (mut s, migrated) = AppSettings::parse_migrating(DEFAULT_1_6_2).unwrap();
        assert!(!s.close_after_copy, "an existing file keeps Copy as it was");
        assert!(migrated, "Frame Fang's default name pattern is moved");
        assert_eq!(s.file_name_pattern, "snapflare_{yyyy}{MM}{dd}_{HH}{mm}{ss}");
        s.close_after_copy = AppSettings::default().close_after_copy;
        // The retired key is kept by the plain parse; start-up drops it.
        assert_eq!(s.extra.keys().collect::<Vec<_>>(), ["FfmpegPath"]);
        s.extra.clear();
        assert_eq!(s, AppSettings::default());
    }

    #[test]
    fn only_frame_fangs_default_name_pattern_moves() {
        let with = |p: &str| AppSettings { file_name_pattern: p.into(), ..AppSettings::default() };
        let mut old = with("framefang_{yyyy}{MM}{dd}_{HH}{mm}{ss}");
        assert!(old.migrate_values());
        assert_eq!(old.file_name_pattern, "snapflare_{yyyy}{MM}{dd}_{HH}{mm}{ss}");
        assert!(!old.migrate_values(), "once moved, nothing more to do");
        for typed in ["framefang_{date}", "{app} {date} {time}", "snapflare_{yyyy}{MM}{dd}_{HH}{mm}{ss}"] {
            let mut s = with(typed);
            assert!(!s.migrate_values(), "{typed}");
            assert_eq!(s.file_name_pattern, typed);
        }
    }

    #[test]
    fn the_background_reads_black_only_when_it_says_so() {
        let with = |b: &str| AppSettings { background: b.into(), ..AppSettings::default() };
        assert!(!AppSettings::default().black_background(), "Soft is the default");
        assert!(with("Black").black_background() && with(" black ").black_background());
        for other in ["Soft", "", "Grey", "Dark"] {
            assert!(!with(other).black_background(), "{other:?}");
        }
    }

    /// Every key a 1.6.2 file holds, but the removed ones, is still a key
    /// this version writes, on every platform (the Mac's default shortcut
    /// differs, its names don't).
    #[test]
    fn every_1_6_2_key_is_still_written() {
        let now = serde_json::to_value(AppSettings::default()).unwrap();
        let then: serde_json::Value = serde_json::from_str(DEFAULT_1_6_2).unwrap();
        for key in then.as_object().unwrap().keys() {
            let removed = REMOVED_SINCE_1_6_2.contains(&key.as_str());
            assert_eq!(now.get(key).is_some(), !removed, "{key}");
        }
        assert_eq!(now.as_object().unwrap().len(),
            then.as_object().unwrap().len() + ADDED_SINCE_1_6_2.len() - REMOVED_SINCE_1_6_2.len());
        for key in ADDED_SINCE_1_6_2 {
            assert!(now.get(*key).is_some(), "{key} is listed as added but not written");
        }
    }

    #[test]
    fn defaults_come_back_unchanged_from_json() {
        let factory = AppSettings::default();
        assert_eq!(reload(&factory), factory);
    }

    #[test]
    fn a_hand_edit_with_a_typo_is_an_error_that_names_the_line() {
        let e = AppSettings::parse("{\n  \"Theme\": \"Orange\",\n  \"AutoCopy\": nope,\n  \"OpenEditor\": true\n}").unwrap_err();
        assert!(e.contains("line 3"), "{e}");
        let e = AppSettings::parse("{ \"AutoCopy\": \"yes\" }").unwrap_err();
        assert!(e.contains("line 1"), "a field of the wrong kind is refused: {e}");
    }

    #[test]
    fn a_partial_file_fills_the_rest_with_defaults() {
        let s = AppSettings::parse("{ \"Theme\": \"Orange\", \"LookVersion\": 2 }").unwrap();
        assert_eq!(s.theme, "Orange", "a scheme picked under Snapflare's look stays");
        assert_eq!(AppSettings { theme: "Mono".into(), ..s }, AppSettings::default());
    }

    #[test]
    fn every_upgrader_moves_to_mono_once() {
        // Frame Fang never wrote LookVersion: its scheme gives way to Mono.
        let (old, migrated) = AppSettings::parse_migrating("{ \"Theme\": \"Pink\" }").unwrap();
        assert!(migrated);
        assert_eq!((old.theme.as_str(), old.look_version), ("Mono", 2));
        // Saved and loaded again, a Pink picked afterwards stays Pink.
        let mut later = old.clone();
        later.theme = "Pink".into();
        let (again, migrated) = AppSettings::parse_migrating(&serde_json::to_string(&later).unwrap()).unwrap();
        assert!(!migrated);
        assert_eq!(again.theme, "Pink");
    }

    #[test]
    fn the_unreadable_file_note_names_the_reason_and_the_backup() {
        let kept = unreadable_note("expected value at line 3 column 15", true);
        assert!(kept.contains("line 3 column 15") && kept.contains("settings.broken.json"), "{kept}");
        let lost = unreadable_note("expected value", false);
        assert!(!lost.contains("settings.broken.json"), "{lost}");
        assert!(lost.contains("default settings"), "{lost}");
    }

    #[test]
    fn the_key_table_is_unique_ascii_and_guards_typing_keys() {
        let mut seen = std::collections::HashSet::new();
        for i in KEYS {
            assert!(seen.insert(i.vk), "vk 0x{:02X} listed twice", i.vk);
            assert!(i.label.bytes().all(|b| (0x20..=0x7E).contains(&b)), "{} is not ASCII", i.label);
        }
        for vk in [0x2C, 0x13, 0x7C, 0x87, 0x5D, 0xB3, 0x70] {
            assert!(bindable_alone(vk), "0x{vk:02X} should work alone");
        }
        for vk in [0x41, 0x31, 0x20, 0x25, 0x0D, 0x60, 0xBA, 0x08] {
            assert!(!bindable_alone(vk), "0x{vk:02X} is a typing key");
        }
        assert!(bindable_alone(0xE8), "unknown keys are special keys");
        assert_eq!(vk_label(0x7C), Some("F13"));
    }

    #[test]
    fn only_the_shortcuts_that_take_a_typing_key_are_let_go() {
        use crate::hotkeys::HotkeyAction;
        let mut s = AppSettings::default();
        let bare = Hotkey { modifiers: Modifiers::empty(), virtual_key: 0x53 };
        let chord = Hotkey { modifiers: Modifiers::CONTROL | Modifiers::SHIFT, virtual_key: 0x54 };
        s.set_hotkey_for(HotkeyAction::Capture, Some(bare));
        s.set_hotkey_for(HotkeyAction::CaptureText, Some(chord));
        let left = without_typing_shortcuts(&s);
        assert_eq!(left.hotkey_for(HotkeyAction::Capture), None);
        assert_eq!(left.capture_switch_chord(), None, "nor its switch chord");
        assert_eq!(left.hotkey_for(HotkeyAction::CaptureText), Some(chord));
        assert_eq!(s.hotkey_for(HotkeyAction::Capture), Some(bare), "the settings themselves keep it");
    }

    #[test]
    fn a_typing_key_is_one_whose_modifiers_leave_it_typing() {
        let hk = |m: Modifiers, vk: u32| Hotkey { modifiers: m, virtual_key: vk };
        assert!(blocks_typing(&hk(Modifiers::empty(), 0x53)), "S alone types S");
        assert!(blocks_typing(&hk(Modifiers::SHIFT, 0x53)), "Shift+S types a capital S");
        assert!(!blocks_typing(&hk(Modifiers::CONTROL | Modifiers::SHIFT, 0x53)));
        assert!(!blocks_typing(&hk(Modifiers::empty(), 0x2C)), "Print Screen types nothing");
        assert!(!blocks_typing(&hk(Modifiers::SHIFT, 0x7C)), "Shift+F13 is fine");
    }

    #[test]
    fn an_empty_object_reads_as_a_fresh_install() {
        let s = AppSettings::parse("{}").unwrap();
        assert_eq!(s, AppSettings::default());
        assert_eq!((s.last_tool.as_str(), s.theme.as_str()), ("Pen", "Mono"));
        assert_eq!(s.hotkey(), Hotkey::default());
    }

    #[test]
    fn a_modifier_mask_is_written_as_its_number() {
        let text = serde_json::to_string(&(Modifiers::CONTROL | Modifiers::SHIFT)).unwrap();
        assert_eq!(text, "6");
        let back: Modifiers = serde_json::from_str("6").unwrap();
        assert_eq!(back, Modifiers::CONTROL | Modifiers::SHIFT);
        let unknown_bits: Modifiers = serde_json::from_str("4096").unwrap();
        assert_eq!(unknown_bits, Modifiers::empty(), "bits Snapflare doesn't know are dropped");
    }

    #[test]
    fn a_ctrl_shift_p_capture_shortcut_survives_reload() {
        let mut s = AppSettings::default();
        s.set_hotkey(chord(Modifiers::CONTROL | Modifiers::SHIFT, 0x50));
        assert_eq!((s.hotkey_modifiers, s.hotkey_virtual_key), (6, 0x50));
        let back = reload(&s).hotkey();
        assert_eq!(back, chord(Modifiers::CONTROL | Modifiers::SHIFT, 0x50));
        assert_eq!(back.describe(), "Ctrl + Shift + P");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn print_screen_alone_is_the_first_capture_shortcut() {
        let hk = AppSettings::default().hotkey();
        assert_eq!(hk, chord(Modifiers::empty(), 0x2C));
        assert_eq!(hk, Hotkey::default());
        assert_eq!(hk.describe(), "Print Screen");
    }

    /// No Print Screen on a Mac keyboard, and Cmd+Shift+5 is the system's,
    /// so the Mac starts on Cmd+Shift+7.
    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_shift_7_is_the_first_capture_shortcut_on_a_mac() {
        let hk = AppSettings::default().hotkey();
        assert_eq!(hk, chord(Modifiers::SUPER | Modifiers::SHIFT, 0x37));
        assert_eq!(hk, Hotkey::default());
        assert_eq!(hk.describe(), "Cmd + Shift + 7");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_modifier_names_are_spelled_out_in_mac_order() {
        let every = Modifiers::SUPER | Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT;
        assert_eq!(every.describe(), "Cmd + Ctrl + Opt + Shift");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn modifier_names_read_ctrl_shift_alt_win() {
        assert_eq!(Modifiers::all().describe(), "Ctrl + Shift + Alt + Win");
        assert_eq!(Modifiers::empty().describe(), "");
    }

    #[test]
    fn the_first_capture_shortcut_has_a_name_in_plain_ascii() {
        assert!(vk_label(FIRST_CAPTURE.virtual_key).is_some());
        for text in [FIRST_CAPTURE.describe(), Modifiers::all().describe()] {
            assert!(text.is_ascii(), "{text}");
        }
    }

    #[test]
    fn a_key_without_a_name_shows_its_code() {
        assert_eq!(chord(Modifiers::empty(), 0xE8).describe(), "(0xE8)");
        assert_eq!(chord(Modifiers::CONTROL, 0x7).describe(), "Ctrl + (0x07)");
    }

    #[test]
    fn common_keys_have_their_usual_names() {
        let expect = [(0x2C, "Print Screen"), (0x50, "P"), (0x70, "F1"), (0x7B, "F12"), (0x25, "Left")];
        for (vk, name) in expect {
            assert_eq!(vk_label(vk), Some(name), "0x{vk:02X}");
        }
        assert!(vk_label(0xABCD).is_none(), "far outside the key range");
    }

    #[test]
    fn the_marker_starts_at_alpha_200() {
        assert_eq!(200, AppSettings::default().marker_opacity);
    }

    #[test]
    fn marker_opacity_is_written_as_marker_opacity_and_read_back() {
        let faint = AppSettings { marker_opacity: 51, ..AppSettings::default() };
        let text = serde_json::to_string(&faint).unwrap();
        assert!(text.contains("\"MarkerOpacity\":51"), "{text}");
        assert_eq!(reload(&faint).marker_opacity, 51);
    }

    #[test]
    fn each_tool_keeps_its_own_style() {
        use crate::tool::Tool;
        let mut s = AppSettings::default();
        // Unstyled: the marker is yellow and thick, the rest follow the
        // legacy global width, in a color that is on a palette.
        let on_a_palette = |argb: i32| crate::annotation::Palettes::ALL.iter()
            .any(|p| p.colors.iter().any(|c| c.to_argb() == argb));
        assert_eq!(s.tool_style(Tool::Marker).thickness, 16.0);
        assert!(on_a_palette(s.tool_style(Tool::Marker).color_argb));
        assert!(on_a_palette(s.tool_style(Tool::Arrow).color_argb));
        // A global color someone picked before tools had their own is kept.
        let mut picked = AppSettings::default();
        picked.last_color_argb = crate::color::Rgba::new_opaque(0, 180, 80).to_argb();
        assert_eq!(picked.tool_style(Tool::Arrow).color_argb, picked.last_color_argb);
        let blue = crate::color::Rgba::new_opaque(0, 100, 255).to_argb();
        s.set_tool_style(Tool::Arrow, ToolStyle { color_argb: blue, thickness: 6.0 });
        assert_eq!(s.tool_style(Tool::Arrow).color_argb, blue);
        assert_ne!(s.tool_style(Tool::Pen).color_argb, blue, "other tools untouched");
        let back: AppSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.tool_style(Tool::Arrow), ToolStyle { color_argb: blue, thickness: 6.0 });
    }

    #[test]
    fn tool_flyout_values_round_trip_and_default_when_missing() {
        let mut s = AppSettings::default();
        s.last_text_size = 40.0;
        s.pixelate_block = 22;
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"LastTextSize\"") && json.contains("\"PixelateBlock\""));
        let back: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!((back.last_text_size, back.pixelate_block), (40.0, 22));
        // A settings file from before these existed still loads.
        let old: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!((old.last_text_size, old.pixelate_block), (crate::text::DEFAULT_PX, 10));
        assert!(!old.auto_copy, "auto-copy starts off");
        assert!(old.close_after_copy, "Copy closes the editor unless turned off");
        let on: AppSettings = serde_json::from_str("{\"AutoCopy\":true}").unwrap();
        assert!(on.auto_copy);
    }

    #[test]
    fn a_capture_opens_the_editor_unless_set_or_switched_otherwise() {
        // A file from before the setting existed keeps opening the editor.
        let old: AppSettings = serde_json::from_str("{}").unwrap();
        assert!(old.open_editor);
        assert_eq!(old.switch_key(), SwitchKey::Shift);
        assert!(old.opens_editor(false));
        assert!(!old.opens_editor(true), "holding the key skips the editor");
        // Copy-only: holding the key is how to get the editor.
        let copy: AppSettings = serde_json::from_str("{\"OpenEditor\":false,\"SwitchKey\":\"Alt\"}").unwrap();
        assert!(!copy.opens_editor(false));
        assert!(copy.opens_editor(true));
        assert_eq!(copy.switch_key(), SwitchKey::Alt);
        let back: AppSettings = serde_json::from_str(&serde_json::to_string(&copy).unwrap()).unwrap();
        assert_eq!((back.open_editor, back.switch_key()), (false, SwitchKey::Alt));
        // Unknown words fall back to Shift rather than to no key.
        assert_eq!(SwitchKey::parse("Hyper"), SwitchKey::Shift);
        for k in SwitchKey::ALL { assert_eq!(SwitchKey::parse(&k.name()), k); }
    }

    #[test]
    fn after_a_capture_is_one_choice_of_three_over_the_two_stored_fields() {
        // Every file reads as one of the three, and each choice round-trips.
        let read = |json: &str| { let mut s: AppSettings = serde_json::from_str(json).unwrap(); s.clamp(); s };
        assert_eq!(read("{}").after_capture(), AfterCapture::Edit, "the editor, nothing copied, by default");
        assert_eq!(read("{\"AutoCopy\":true}").after_capture(), AfterCapture::CopyAndEdit);
        assert_eq!(read("{\"OpenEditor\":false,\"AutoCopy\":true}").after_capture(), AfterCapture::CopyOnly);
        // An old copy-only file with auto-copy off now copies everything,
        // full-screen shots too, as Copy only says.
        let old = read("{\"OpenEditor\":false}");
        assert_eq!(old.after_capture(), AfterCapture::CopyOnly);
        assert!(old.auto_copy);
        for a in AfterCapture::ALL {
            let mut s = AppSettings::default();
            s.set_after_capture(a);
            s.clamp();
            assert_eq!(s.after_capture(), a);
            assert_eq!(s.opens_editor(false), a != AfterCapture::CopyOnly);
        }
    }

    #[test]
    fn a_scrolling_capture_has_its_own_after_choice_that_opens_the_editor_by_default() {
        let read = |json: &str| { let mut s: AppSettings = serde_json::from_str(json).unwrap(); s.clamp(); s };
        // A copy-only file from before still opens long pages in the editor.
        let old = read("{\"OpenEditor\":false,\"AutoCopy\":true}");
        assert_eq!(old.scroll_after(), AfterCapture::CopyAndEdit);
        assert!(old.scroll_opens_editor(false) && old.scroll_copies(false));
        assert!(!old.scroll_opens_editor(true), "the switch key flips it to copy only");
        assert_eq!(read("{\"ScrollAfterCapture\":\"nonsense\"}").scroll_after_capture, "CopyAndEdit");
        for a in AfterCapture::ALL {
            let mut s = AppSettings::default();
            s.set_scroll_after(a);
            s.clamp();
            assert_eq!(s.scroll_after(), a, "round trip");
            assert_eq!(s.after_capture(), AfterCapture::Edit, "region captures untouched");
            assert_eq!(s.scroll_opens_editor(false), a != AfterCapture::CopyOnly);
            assert_eq!(s.scroll_copies(false), a != AfterCapture::Edit);
            // Flipped, it always ends up copied one way or the other.
            assert!(s.scroll_copies(true) || s.scroll_opens_editor(true));
        }
        assert_eq!(AppSettings::default().scroll_switch_key(), SwitchKey::Shift, "its own key, Shift unless set");
        assert_eq!(read("{\"ScrollSwitchKey\":\"Alt\"}").scroll_switch_key(), SwitchKey::Alt);
        let mut edit = AppSettings::default();
        edit.set_scroll_after(AfterCapture::Edit);
        assert!(!edit.scroll_opens_editor(true) && edit.scroll_copies(true), "Edit flipped: copied only");
    }

    #[test]
    fn any_key_can_be_the_hold_key_but_the_capture_screens_own() {
        // A bound key is stored by its code and read back.
        let q = SwitchKey::Key(0x51);
        assert_eq!(q.name(), "Key:0x51");
        assert_eq!(SwitchKey::parse(&q.name()), q);
        assert_eq!(q.label(), "Q");
        assert_eq!(q.modifier(), None);
        // Either side of a modifier is the modifier.
        assert_eq!(SwitchKey::from_vk(0xA1), Some(SwitchKey::Shift));
        assert_eq!(SwitchKey::from_vk(0xA3), Some(SwitchKey::Ctrl));
        assert_eq!(SwitchKey::from_vk(0x20), Some(SwitchKey::Key(0x20)));
        // Tab, Enter, Esc and the Windows keys already mean something.
        for vk in [0x09, 0x0D, 0x1B, 0x5B, 0x5C, 0] { assert_eq!(SwitchKey::from_vk(vk), None, "{vk:#x}"); }
        assert_eq!(SwitchKey::parse_or("Key:0x09", SwitchKey::Ctrl), SwitchKey::Ctrl, "a hand-edited Tab falls back");
        // QR's key: Ctrl unless set; anything stored is kept through clamp.
        let mut s = AppSettings::default();
        assert_eq!(s.qr_switch_key(), SwitchKey::Ctrl);
        s.qr_switch_key = "Key:0x20".into();
        s.clamp();
        assert_eq!(s.qr_switch_key(), SwitchKey::Key(0x20));
    }

    #[test]
    fn the_record_format_reads_both_keys_and_each_keeps_its_own_words() {
        let read = |json: &str| { let mut s: AppSettings = serde_json::from_str(json).unwrap(); s.clamp(); s };
        assert_eq!(read("{}").record_format(), RecordFormat::Mp4);
        assert_eq!(read("{\"RecordContainer\":\"MKV\"}").record_format(), RecordFormat::Mkv);
        assert_eq!(read("{\"RecordFormat\":\"GIF\",\"RecordContainer\":\"MKV\"}").record_format(), RecordFormat::Gif, "GIF wins");
        // MKV is never RecordFormat's word, and unknown words read as MP4.
        let odd = read("{\"RecordFormat\":\"MKV\",\"RecordContainer\":\"AVI\"}");
        assert_eq!((odd.record_format.as_str(), odd.record_container.as_str()), ("MP4", "MP4"));
        let mut s = AppSettings::default();
        for f in RecordFormat::ALL {
            s.set_record_format(f);
            assert_eq!(read(&serde_json::to_string(&s).unwrap()).record_format(), f, "{f:?} round-trips");
            assert!(matches!(s.record_format.as_str(), "MP4" | "GIF"), "{f:?}: {}", s.record_format);
        }
        s.set_record_format(RecordFormat::Mkv);
        s.set_record_format(RecordFormat::Gif);
        assert_eq!(s.record_container, "MKV", "a GIF keeps the container");
        assert_eq!(RecordFormat::Mkv.extension(), "mkv");
    }

    #[test]
    fn an_mkv_choice_survives_a_patch_of_another_key() {
        let mut mkv = AppSettings::default();
        mkv.set_record_format(RecordFormat::Mkv);
        let mut patch = crate::settings_store::Patch::new();
        patch.insert("Theme".into(), serde_json::Value::String("Cyan".into()));
        let (after, refused) = crate::settings_store::apply(&mkv, &patch);
        assert!(refused.is_empty());
        assert_eq!(after.record_format(), RecordFormat::Mkv);
        let written: serde_json::Value = serde_json::to_value(&after).unwrap();
        assert_eq!((written["RecordFormat"].as_str(), written["RecordContainer"].as_str()), (Some("MP4"), Some("MKV")));
    }

    #[test]
    fn recording_values_out_of_range_come_back_to_their_choices() {
        let read = |json: &str| { let mut s: AppSettings = serde_json::from_str(json).unwrap(); s.clamp(); s };
        let s = read("{\"RecordArea\":\"Everything\",\"RecordFps\":45,\"RecordSize\":\"4K\",\"RecordQuality\":\"Best\",\
            \"RecordEncoder\":\"Npu\",\"RecordGifFps\":12,\"RecordGifWidth\":1000,\"RecordAudioKbps\":200,\"RecordCountdown\":4}");
        assert_eq!((s.record_area(), s.record_fps, s.record_size()), (RecordArea::Monitor, 60, RecordSize::Source));
        assert_eq!((s.record_quality(), s.record_encoder()), (RecordQuality::Balanced, RecordEncoder::Auto));
        assert_eq!((s.record_gif_fps, s.record_gif_width, s.record_audio_kbps, s.record_countdown), (10, 960, 160, 3));
        let kept = read("{\"RecordArea\":\"all\",\"RecordFps\":30,\"RecordSize\":\"720\",\"RecordGifWidth\":0,\"RecordCountdown\":5}");
        assert_eq!((kept.record_area.as_str(), kept.record_fps, kept.record_size()), ("All", 30, RecordSize::P720));
        assert_eq!((kept.record_gif_width, kept.record_countdown), (0, 5), "0 is the source's width, exactly");
        assert_eq!(RecordSize::P1080.short_side(), Some(1080));
        let fresh = AppSettings::default();
        assert_eq!((fresh.record_fps, fresh.record_gif_fps, fresh.record_gif_width, fresh.record_audio_kbps), (60, 15, 1280, 160));
        assert!(fresh.record_cursor && !fresh.record_clicks && !fresh.record_tracks && fresh.hotkey_follows_sound());
    }

    #[test]
    fn a_key_this_version_does_not_know_survives_a_round_trip() {
        let s: AppSettings = serde_json::from_str("{ \"RecordLoudness\": { \"Target\": -16 }, \"Theme\": \"Cyan\" }").unwrap();
        assert_eq!(s.extra["RecordLoudness"]["Target"], -16);
        let back: serde_json::Value = serde_json::to_value(&s).unwrap();
        assert_eq!(back["RecordLoudness"]["Target"], -16);
        assert_eq!(back["Theme"], "Cyan");
    }

    #[test]
    fn a_file_without_marker_opacity_gets_200() {
        let green: AppSettings = serde_json::from_str("{ \"Theme\": \"Green\" }").unwrap();
        assert_eq!(green.marker_opacity, 200);
    }
}
