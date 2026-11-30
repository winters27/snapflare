//! Listening for a new shortcut or hold key: one session at a time, owned
//! by the tray, whichever window asked (Settings, or the welcome window).
//!
//! The tray's settings are the only truth; a session only decides what a
//! key press means and hands back a [`Step`] for the tray to carry out. The
//! newest Change wins: starting a session ends the one before. A session
//! ends on Esc, a bind, its owner closing or changing page, Import, Quit, the
//! update hand-off, or focus leaving its owner for more than [`FOCUS_GRACE`].
//!
//! On Windows, while a shortcut session exists, the raw-input stream is the
//! only source that binds (window key events bind only when raw input could
//! not start), because Windows keeps some chords from the focused window.
//! A chord followed by focus loss within [`TRIAL_WINDOW`] was probably taken
//! by Windows or another app: it is tried with `RegisterHotKey` before it
//! binds. Hold-key sessions use window events (their keys are modifiers).

use std::time::{Duration, Instant};

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::settings::{blocks_typing, vk_label, AppSettings, Hotkey, Modifiers, SwitchKey};

use crate::settings_form::layout::Hold;

/// How long focus may leave the owner window before the session ends.
pub(crate) const FOCUS_GRACE: Duration = Duration::from_millis(500);
/// A chord whose focus loss follows this soon is tried before it binds.
pub(crate) const TRIAL_WINDOW: Duration = Duration::from_millis(300);

/// Which window a session belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner { Settings, Welcome }

/// What is being listened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target { Shortcut(HotkeyAction), Hold(Hold) }

/// Where a key press came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source { Window, Raw }

/// One key going down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyIn {
    /// Its Win32 virtual-key number, if it has one.
    pub vk: Option<u32>,
    pub mods: Modifiers,
    pub escape: bool,
    pub at: Instant,
    pub source: Source,
}

/// What the tray does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Nothing,
    /// Show this in the row's message slot and keep listening.
    Say(String),
    /// Try this chord with `RegisterHotKey` and report with [`Session::trial`].
    Trial(Hotkey),
    /// Bind this shortcut and end.
    BindShortcut(HotkeyAction, Hotkey),
    /// Bind this hold key and end.
    BindHold(Hold, SwitchKey),
    /// End without binding.
    End,
}

/// A live listening session.
#[derive(Debug, Clone)]
pub(crate) struct Session {
    pub gen: u64,
    pub owner: Owner,
    pub target: Target,
    /// Raw input decides (Windows, a shortcut, raw input running).
    pub raw: bool,
    pub message: Option<String>,
    /// A chord waiting out [`TRIAL_WINDOW`] before it binds.
    pending: Option<(Hotkey, Instant)>,
    /// When focus left the owner, while it is away.
    away_since: Option<Instant>,
    /// A Print Screen key-down was seen this session.
    prtsc_down: bool,
}

/// Modifier keys on their own: Shift, Ctrl, Alt (either side), Win, Caps
/// Lock and Num Lock never end a shortcut.
pub(crate) fn is_modifier(vk: u32) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x14 | 0x90)
}

/// "Ctrl+Shift+R is already Record": the chord in its short form, so
/// it fits beside the widest keycaps and only the action's name is cut.
pub(crate) fn taken_message(hk: Hotkey, other: HotkeyAction) -> String {
    format!("{} is already {}", short_chord(hk), other.label())
}

/// What a chord Windows or another app holds says: the chord first, so a
/// narrow row cuts only the tail.
pub(crate) fn refused_message(hk: Hotkey) -> String {
    format!("{} is taken by Windows or another app. Pick another.", short_chord(hk))
}

/// A chord as keycaps would name it, joined with `+`.
pub(crate) fn short_chord(hk: Hotkey) -> String {
    hk.describe().split(" + ").map(crate::settings_form::short_key).collect::<Vec<_>>().join("+")
}

/// What a typing key just bound alone says: it is gone from typing. `None`
/// for any other shortcut, and for the few keys raw input alone hears, which
/// go on doing their usual thing.
pub(crate) fn typing_note(hk: Hotkey) -> Option<String> {
    let taken = blocks_typing(&hk) && !(cfg!(windows) && snapflare_platform::hotkey::raw_only(hk.virtual_key));
    taken.then(|| format!("{} now does only this, in every app.", short_chord(hk)))
}

impl Session {
    pub(crate) fn new(gen: u64, owner: Owner, target: Target, raw_running: bool) -> Session {
        let raw = raw_running && cfg!(windows) && matches!(target, Target::Shortcut(_));
        Session { gen, owner, target, raw, message: None, pending: None, away_since: None, prtsc_down: false }
    }

    /// The owner window is away (focus left it).
    pub(crate) fn away(&self) -> bool { self.away_since.is_some() }

    /// A key went up. On the window fallback, Windows may hand the window
    /// only Print Screen's key-up (spike S7): with no key-down seen this
    /// session, that counts as the press.
    pub(crate) fn key_up(&mut self, k: KeyIn, settings: &AppSettings) -> Step {
        if k.vk == Some(0x2C) && !self.raw && !self.prtsc_down && k.source == Source::Window {
            self.prtsc_down = true;
            return self.key(k, settings);
        }
        Step::Nothing
    }

    /// A key went down. `settings` is the tray's, for conflicts.
    pub(crate) fn key(&mut self, k: KeyIn, settings: &AppSettings) -> Step {
        // Raw input hears keys typed into other windows: only those pressed
        // while the owner was in front count (Esc too), judged by the key's
        // own stamp (the focus event can be handled before it is drained).
        if self.away_since.is_some_and(|away| k.at > away) { return Step::Nothing; }
        if k.escape { return Step::End; }
        // One source decides: raw input when it runs, else window events.
        let wanted = if self.raw { Source::Raw } else { Source::Window };
        if k.source != wanted { return Step::Nothing; }
        if k.vk == Some(0x2C) { self.prtsc_down = true; }
        let Some(vk) = k.vk else { return Step::Nothing };
        match self.target {
            Target::Hold(hold) => match SwitchKey::from_vk(vk) {
                Some(key) => Step::BindHold(hold, key),
                None => {
                    let name = vk_label(vk).unwrap_or("That key");
                    self.say(format!("{name} is in use. Pick another key."))
                }
            },
            Target::Shortcut(action) => {
                if is_modifier(vk) { return Step::Nothing; }
                let hk = Hotkey { modifiers: k.mods, virtual_key: vk };
                let mut trial = settings.clone();
                trial.set_hotkey_for(action, Some(hk));
                if let Some((a, b)) = trial.hotkey_conflict() {
                    // Chord first, so a narrow row cuts only the action's name.
                    let other = if a == action { b } else { a };
                    return self.say(taken_message(hk, other));
                }
                // Print Screen in any form binds at once: Windows never
                // takes focus for it, and the snip switch is shown elsewhere.
                if !self.raw || vk == 0x2C { return Step::BindShortcut(action, hk); }
                // Focus already went right after this key: try it now.
                if let Some(away) = self.away_since {
                    if away.saturating_duration_since(k.at) <= TRIAL_WINDOW { return Step::Trial(hk); }
                }
                self.pending = Some((hk, k.at));
                Step::Nothing
            }
        }
    }

    fn say(&mut self, msg: String) -> Step {
        self.message = Some(msg.clone());
        Step::Say(msg)
    }

    /// The owner window gained or lost focus.
    pub(crate) fn focus(&mut self, focused: bool, at: Instant) -> Step {
        if focused {
            self.away_since = None;
            return Step::Nothing;
        }
        self.away_since.get_or_insert(at);
        // A chord just pressed and then focus went: Windows or another app
        // may have it.
        match self.pending.take() {
            Some((hk, when)) if at.duration_since(when) <= TRIAL_WINDOW => Step::Trial(hk),
            Some((hk, _)) => self.bind_pending(hk),
            None => Step::Nothing,
        }
    }

    fn bind_pending(&mut self, hk: Hotkey) -> Step {
        match self.target {
            Target::Shortcut(a) => Step::BindShortcut(a, hk),
            Target::Hold(_) => Step::Nothing,
        }
    }

    /// The tray's poll: a pending chord binds once its window has passed,
    /// and a session whose owner has been away too long ends.
    pub(crate) fn tick(&mut self, now: Instant) -> Step {
        if let Some((hk, when)) = self.pending {
            if now.duration_since(when) > TRIAL_WINDOW {
                self.pending = None;
                return self.bind_pending(hk);
            }
        }
        if self.away_since.is_some_and(|t| now.duration_since(t) > FOCUS_GRACE) {
            return Step::End;
        }
        Step::Nothing
    }

    /// The answer to a [`Step::Trial`]: refused means Windows or another
    /// app uses it; accepted means it was free after all, so the person was
    /// only switching windows and the session carries on.
    pub(crate) fn trial(&mut self, hk: Hotkey, accepted: bool) -> Step {
        if accepted { return Step::Nothing; }
        self.say(refused_message(hk))
    }

    /// When the next [`Session::tick`] has something to do.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let a = self.pending.map(|(_, t)| t + TRIAL_WINDOW + Duration::from_millis(1));
        let b = self.away_since.map(|t| t + FOCUS_GRACE + Duration::from_millis(1));
        match (a, b) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u32, mods: Modifiers, at: Instant, source: Source) -> KeyIn {
        KeyIn { vk: Some(vk), mods, escape: false, at, source }
    }

    #[test]
    fn a_window_session_binds_a_chord_and_ignores_bare_modifiers() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), false);
        assert_eq!(s.key(key(0x11, Modifiers::CONTROL, t, Source::Window), &s0), Step::Nothing, "Ctrl alone waits");
        let hk = Hotkey { modifiers: Modifiers::CONTROL | Modifiers::SHIFT, virtual_key: 0x54 };
        assert_eq!(s.key(key(0x54, hk.modifiers, t, Source::Window), &s0), Step::BindShortcut(HotkeyAction::CaptureText, hk));
    }

    #[test]
    fn any_key_binds_alone_and_a_typing_key_says_what_it_takes() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        // S, Shift+S, 5, Space, Enter, Left, numpad 7, F9, Delete.
        for (vk, mods) in [(0x53, Modifiers::empty()), (0x53, Modifiers::SHIFT), (0x35, Modifiers::empty()), (0x20, Modifiers::empty()),
                           (0x0D, Modifiers::empty()), (0x25, Modifiers::empty()), (0x67, Modifiers::empty()), (0x78, Modifiers::empty()),
                           (0x2E, Modifiers::empty())] {
            let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), false);
            let hk = Hotkey { modifiers: mods, virtual_key: vk };
            assert_eq!(s.key(key(vk, mods, t, Source::Window), &s0), Step::BindShortcut(HotkeyAction::CaptureText, hk), "0x{vk:02X}");
        }
        let s = Hotkey { modifiers: Modifiers::empty(), virtual_key: 0x53 };
        assert_eq!(typing_note(s).as_deref(), Some("S now does only this, in every app."));
        assert_eq!(typing_note(Hotkey { modifiers: Modifiers::CONTROL, ..s }), None);
        assert_eq!(typing_note(Hotkey { virtual_key: 0x78, ..s }), None, "F9 types nothing");
    }

    #[test]
    fn taken_chords_are_refused_in_the_row() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), false);
        let capture = s0.hotkey_for(HotkeyAction::Capture).unwrap();
        let step = s.key(key(capture.virtual_key, capture.modifiers, t, Source::Window), &s0);
        assert!(matches!(&step, Step::Say(m) if m == &format!("{} is already Capture region", short_chord(capture))), "{step:?}");
        assert_eq!(short_chord(Hotkey { modifiers: Modifiers::CONTROL | Modifiers::SHIFT, virtual_key: 0x2C }), "Ctrl+Shift+PrtSc");
        assert!(s.message.is_some(), "the message stays in the row");
    }

    #[test]
    fn with_raw_input_only_raw_keys_bind_and_wait_out_the_trial_window() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), true);
        if !cfg!(windows) { assert!(!s.raw); return; }
        let hk = Hotkey { modifiers: Modifiers::CONTROL | Modifiers::ALT, virtual_key: 0x54 };
        assert_eq!(s.key(key(0x54, hk.modifiers, t, Source::Window), &s0), Step::Nothing, "window events don't bind");
        assert_eq!(s.key(key(0x54, hk.modifiers, t, Source::Raw), &s0), Step::Nothing, "waits");
        assert_eq!(s.tick(t + Duration::from_millis(200)), Step::Nothing);
        assert_eq!(s.tick(t + Duration::from_millis(301)), Step::BindShortcut(HotkeyAction::CaptureText, hk));
    }

    #[test]
    fn a_chord_that_takes_focus_away_is_tried_first() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), true);
        if !s.raw { return; }
        let win_e = Hotkey { modifiers: Modifiers::SUPER, virtual_key: 0x45 };
        s.key(key(0x45, win_e.modifiers, t, Source::Raw), &s0);
        assert_eq!(s.focus(false, t + Duration::from_millis(120)), Step::Trial(win_e));
        assert!(matches!(s.trial(win_e, false), Step::Say(m) if m == "Win+E is taken by Windows or another app. Pick another."));
        // Accepted: nothing binds, and the session goes on under its grace.
        s.key(key(0x45, win_e.modifiers, t, Source::Raw), &s0);
        let _ = s.focus(false, t + Duration::from_millis(50));
        assert_eq!(s.trial(win_e, true), Step::Nothing);
        assert_eq!(s.focus(true, t + Duration::from_millis(300)), Step::Nothing);
        assert_eq!(s.tick(t + Duration::from_secs(5)), Step::Nothing, "back in front: still listening");
    }

    #[test]
    fn a_raw_chord_drained_after_the_focus_event_is_still_tried() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), true);
        if !s.raw { return; }
        let win_d = Hotkey { modifiers: Modifiers::SUPER, virtual_key: 0x44 };
        // Focus went at t + 40 ms and that event came first; the key was
        // pressed at t.
        assert_eq!(s.focus(false, t + Duration::from_millis(40)), Step::Nothing);
        assert_eq!(s.key(key(0x44, win_d.modifiers, t, Source::Raw), &s0), Step::Trial(win_d));
        // A key pressed after focus left is someone typing elsewhere.
        assert_eq!(s.key(key(0x45, win_d.modifiers, t + Duration::from_millis(90), Source::Raw), &s0), Step::Nothing);
    }

    #[test]
    fn a_lone_print_screen_key_up_counts_as_the_press_on_the_window_fallback() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), false);
        let prt = KeyIn { vk: Some(0x2C), mods: Modifiers::CONTROL, escape: false, at: t, source: Source::Window };
        assert_eq!(s.key_up(prt, &s0), Step::BindShortcut(HotkeyAction::CaptureText, Hotkey { modifiers: Modifiers::CONTROL, virtual_key: 0x2C }));
        // With its key-down seen (a refused one, so the session goes on),
        // the key-up is only a key-up.
        let mut s = Session::new(2, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), false);
        let plain = KeyIn { mods: Modifiers::empty(), ..prt };
        assert!(matches!(s.key(plain, &s0), Step::Say(_)), "PrtSc alone is Capture region's");
        assert_eq!(s.key_up(plain, &s0), Step::Nothing);
        assert_eq!(s.key_up(KeyIn { vk: Some(0x41), ..prt }, &s0), Step::Nothing, "only Print Screen");
    }

    #[test]
    fn print_screen_binds_from_the_raw_key_at_once() {
        let mut s0 = AppSettings::default();
        s0.set_hotkey_for(HotkeyAction::Capture, Some(Hotkey { modifiers: Modifiers::CONTROL, virtual_key: 0x50 }));
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::Capture), true);
        let prt = Hotkey { modifiers: Modifiers::empty(), virtual_key: 0x2C };
        let src = if s.raw { Source::Raw } else { Source::Window };
        assert_eq!(s.key(key(0x2C, prt.modifiers, t, src), &s0), Step::BindShortcut(HotkeyAction::Capture, prt));
    }

    #[test]
    fn focus_away_longer_than_the_grace_ends_the_session_and_esc_always_does() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Welcome, Target::Hold(Hold::Capture), true);
        assert!(!s.raw, "hold keys never use raw input");
        assert_eq!(s.focus(false, t), Step::Nothing);
        assert_eq!(s.tick(t + Duration::from_millis(400)), Step::Nothing);
        assert_eq!(s.tick(t + Duration::from_millis(501)), Step::End);
        let esc = KeyIn { vk: Some(0x1B), mods: Modifiers::empty(), escape: true, at: t, source: Source::Raw };
        assert_eq!(s.key(esc, &s0), Step::End, "Esc from either source");
    }

    /// Esc typed into another window after the owner lost focus is not the
    /// person cancelling here.
    #[test]
    fn an_esc_pressed_elsewhere_after_focus_left_ends_nothing() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::Capture), true);
        assert_eq!(s.focus(false, t), Step::Nothing);
        let later = KeyIn { vk: Some(0x1B), mods: Modifiers::empty(), escape: true, at: t + Duration::from_millis(50), source: Source::Raw };
        assert_eq!(s.key(later, &s0), Step::Nothing);
        let before = KeyIn { at: t - Duration::from_millis(5), ..later };
        assert_eq!(s.key(before, &s0), Step::End, "pressed while it was in front: it counts");
    }

    #[test]
    fn a_hold_session_takes_a_holdable_key_and_names_a_refused_one() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Hold(Hold::Qr), false);
        assert_eq!(s.key(key(0x11, Modifiers::CONTROL, t, Source::Window), &s0), Step::BindHold(Hold::Qr, SwitchKey::Ctrl));
        let refused = s.key(key(0x1B + 0x100, Modifiers::empty(), t, Source::Window), &s0);
        assert!(matches!(refused, Step::Say(m) if m.ends_with("is in use. Pick another key.")));
    }

    #[test]
    fn the_deadline_is_the_sooner_of_the_two_timers() {
        let s0 = AppSettings::default();
        let t = Instant::now();
        let mut s = Session::new(1, Owner::Settings, Target::Shortcut(HotkeyAction::CaptureText), true);
        assert_eq!(s.deadline(), None);
        if !s.raw { return; }
        s.key(key(0x54, Modifiers::CONTROL | Modifiers::ALT, t, Source::Raw), &s0);
        assert_eq!(s.deadline(), Some(t + TRIAL_WINDOW + Duration::from_millis(1)));
    }
}
