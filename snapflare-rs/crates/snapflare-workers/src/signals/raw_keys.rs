//! A second way to hear the capture keys on Windows: raw keyboard input.
//!
//! `RegisterHotKey` is checked late in Windows' keyboard path. A program that
//! holds a low-level keyboard hook (remote desktop and VM windows, some games
//! and their anti-cheat, other screenshot and macro tools) can swallow a key
//! before it gets there, and a game that registers raw input with
//! `RIDEV_NOHOTKEYS` turns every hotkey off while it is focused. Either way the
//! press never reaches us and Print Screen "does nothing in that app".
//!
//! Raw input with `RIDEV_INPUTSINK` is delivered to every listener, focused or
//! not, by a path those programs cannot suppress (it is how voice chat and
//! streaming apps hear their push-to-talk keys). The signals thread's
//! message-only window listens there and matches the same bindings
//! `RegisterHotKey` holds; one press gate keeps one press to one capture
//! whichever path reports it first.
//!
//! What it cannot hear: keys typed into an elevated (administrator) window,
//! which Windows withholds from non-elevated listeners. `RegisterHotKey` still
//! fires there, so the two together cover both.

use std::time::{Duration, Instant};

use snapflare_core::settings::{Hotkey, Modifiers};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};

/// `RAWKEYBOARD.Flags`: the key went up.
const RI_KEY_BREAK: u16 = 1;
/// A virtual key no keyboard sends. Raw input reports it for the fake shift
/// around some extended keys, and we inject it ourselves (see `take_focus`).
const VK_NONE: u16 = 0xFF;
/// Marks our own injected key so nothing mistakes it for typing.
const OURS: usize = 0x4652_4647; // "FRFG"

/// Longer than Windows' longest key-repeat delay (one second).
const STALE: Duration = Duration::from_millis(1100);

/// Sends every key on the desktop to `hwnd` as `WM_INPUT`.
pub(super) fn listen(hwnd: HWND) -> windows::core::Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 0x01, // generic desktop
        usUsage: 0x06,     // keyboard
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    unsafe { RegisterRawInputDevices(&[device], std::mem::size_of::<RAWINPUTDEVICE>() as u32) }
}

/// The keys currently down and when each was last reported, so auto-repeat
/// is one press. A key whose release we never saw (let go while an elevated
/// window had the keyboard) would otherwise read as held for good; repeats
/// arrive every few dozen ms after at most a second, so a "repeat" older than
/// `STALE` is a new press.
#[derive(Default)]
pub(super) struct Held(Vec<(u16, Instant)>);

impl Held {
    /// Whether `vk` going down (or up) at `now` is a new press.
    pub(super) fn new_press(&mut self, vk: u16, down: bool, now: Instant) -> bool {
        if !down {
            self.0.retain(|&(k, _)| k != vk);
            return false;
        }
        if let Some(entry) = self.0.iter_mut().find(|(k, _)| *k == vk) {
            let repeat = now.duration_since(entry.1) < STALE;
            entry.1 = now;
            return !repeat;
        }
        self.0.push((vk, now));
        true
    }
}

/// The buttons whose press is a click: left, right and middle.
const BUTTONS_DOWN: u16 = 0x0001 | 0x0004 | 0x0010;

/// Sends every mouse event on the desktop to `hwnd` as `WM_INPUT` (a
/// recording's click rings), or stops.
pub(super) fn listen_clicks(hwnd: HWND, on: bool) -> windows::core::Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 0x01, // generic desktop
        usUsage: 0x02,     // mouse
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    unsafe { RegisterRawInputDevices(&[device], std::mem::size_of::<RAWINPUTDEVICE>() as u32) }
}

/// One raw input event.
pub(super) enum Raw {
    /// A key's virtual key, and whether it went down.
    Key(u16, bool),
    /// A mouse button went down.
    Click,
}

/// What one `WM_INPUT` says.
pub(super) unsafe fn read_input(lparam: LPARAM) -> Option<Raw> {
    let mut raw = RAWINPUT::default();
    let mut size = std::mem::size_of::<RAWINPUT>() as u32;
    let got = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut core::ffi::c_void),
            RID_INPUT,
            Some(std::ptr::from_mut(&mut raw).cast()),
            &mut size,
            std::mem::size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if got == u32::MAX || got == 0 { return None; }
    if raw.header.dwType == RIM_TYPEMOUSE.0 {
        let flags = unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags };
        return (flags & BUTTONS_DOWN != 0).then_some(Raw::Click);
    }
    if raw.header.dwType != RIM_TYPEKEYBOARD.0 { return None; }
    let kb = unsafe { raw.data.keyboard };
    if kb.VKey == VK_NONE || kb.ExtraInformation as usize == OURS { return None; }
    Some(Raw::Key(kb.VKey, kb.Flags & RI_KEY_BREAK == 0))
}

/// Whether `vk` with `mods` held is exactly the binding `hk`.
pub(super) fn matches(hk: &Hotkey, vk: u16, mods: Modifiers) -> bool {
    hk.virtual_key == vk as u32 && hk.modifiers == mods
}

pub(super) fn held_modifiers() -> Modifiers {
    let down = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000 != 0;
    let mut m = Modifiers::empty();
    if down(VK_CONTROL) { m |= Modifiers::CONTROL; }
    if down(VK_MENU) { m |= Modifiers::ALT; }
    if down(VK_SHIFT) { m |= Modifiers::SHIFT; }
    if down(VK_LWIN) || down(VK_RWIN) { m |= Modifiers::SUPER; }
    m
}

/// Let the capture window come to the front. Windows only hands focus to the
/// process that received the last input, and a raw-input listener does not
/// count, so without this the overlay could open behind the focused app's
/// keyboard. A key no keyboard has, down and up, makes us that process and
/// means nothing to any program.
pub(super) fn take_focus() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(VK_NONE), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: OURS },
        },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binding_matches_only_its_exact_chord() {
        let prt = Hotkey { modifiers: Modifiers::empty(), virtual_key: 0x2C };
        assert!(matches(&prt, 0x2C, Modifiers::empty()));
        assert!(!matches(&prt, 0x2C, Modifiers::CONTROL), "Ctrl+PrtSc is a different chord");
        assert!(!matches(&prt, 0x2D, Modifiers::empty()));
        let chord = Hotkey { modifiers: Modifiers::CONTROL | Modifiers::SHIFT, virtual_key: 0x53 };
        assert!(matches(&chord, 0x53, Modifiers::CONTROL | Modifiers::SHIFT));
        assert!(!matches(&chord, 0x53, Modifiers::CONTROL));
    }

    #[test]
    fn a_held_key_is_one_press_until_its_repeats_go_stale() {
        let mut held = Held::default();
        let t0 = Instant::now();
        assert!(held.new_press(0x2C, true, t0));
        assert!(!held.new_press(0x2C, true, t0 + Duration::from_millis(500)), "a repeat");
        assert!(held.new_press(0x2C, true, t0 + Duration::from_millis(500) + STALE), "a release never seen");
        assert!(!held.new_press(0x2C, false, t0 + Duration::from_secs(5)));
        assert!(held.new_press(0x2C, true, t0 + Duration::from_secs(5)));
    }
}
