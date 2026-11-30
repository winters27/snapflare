//! The loop's side of the signals thread (Windows).
//!
//! One listed thread, `signals` (its body is `snapflare_workers::signals`),
//! holds the hotkeys, raw keyboard input, the Esc hotkey, the daily update
//! timer, the system's broadcasts, the request channel later launches reach
//! us through and the watch on `settings.json`. The loop holds a [`Signals`] and sends
//! it [`SignalsCmd`]s; the thread answers with [`SignalsEvent`]s through a
//! `WakingSender`. Sending is a channel send and an event set, so it never
//! waits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::settings::{Hotkey, Modifiers};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};

/// What the loop asks of the signals thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalsCmd {
    /// Register exactly these bindings, each on its own, and answer with one
    /// [`SignalsEvent::Hotkeys`]. Raw input hears them too, apart from the
    /// actions in `no_raw` (a key Windows hands to something else first).
    Bindings { keys: Vec<(HotkeyAction, Hotkey)>, no_raw: Vec<HotkeyAction> },
    /// Let every binding go, with no answer: a key is being listened for.
    Release,
    /// Hold Esc as a hotkey (a capture window open but not in front), or let
    /// it go.
    Esc(bool),
    /// Hear every mouse click on the desktop by raw input, answered with a
    /// [`SignalsEvent::Click`] each (a recording's click rings), or stop.
    Clicks(bool),
    /// Hear the input desktop switching (a UAC prompt's secure desktop
    /// coming and going), answered with a [`SignalsEvent::DesktopSwitch`]
    /// each, while a recording runs; or stop, so an idle tray hears none.
    DesktopSwitch(bool),
    /// Whether `hotkey` is free right now, for listening session `gen`:
    /// answered with [`SignalsEvent::Trial`].
    Trial { gen: u64, hotkey: Hotkey },
    /// Hand every key going down to listening session `gen` as
    /// [`SignalsEvent::Key`] instead of matching bindings; `None` ends it.
    Listen(Option<u64>),
    /// Take the keyboard's raw input again: one window per process has it,
    /// and winit claims it as the event loop is made, after this thread did.
    ClaimRawKeys,
    /// When the daily update check is next due, or `None` with checks off.
    UpdateDue(Option<SystemTime>),
    /// The app is quitting for good: later launches are answered `Closing`.
    Closing,
    /// Let everything go and end the thread.
    Stop,
}

/// One registration's result.
#[derive(Debug)]
pub struct HotkeyStatus {
    pub binding: (HotkeyAction, Hotkey),
    pub result: Result<(), crate::Error>,
}

/// One key going down while a listening session is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    pub session: u64,
    pub vk: u16,
    pub mods: Modifiers,
    pub at: Instant,
}

/// What the signals thread tells the loop.
#[derive(Debug)]
pub enum SignalsEvent {
    /// A binding was pressed (by its hotkey or through raw input, one press
    /// whichever came first).
    Pressed(HotkeyAction),
    /// The answer to a [`SignalsCmd::Bindings`], in its order.
    Hotkeys(Vec<HotkeyStatus>),
    /// Esc, while it is held as a hotkey.
    Esc,
    /// A mouse button went down, the pointer at `(x, y)` in desktop pixels,
    /// while clicks are heard.
    Click { x: i32, y: i32 },
    /// The answer to a [`SignalsCmd::Trial`]: `free` when Windows let the
    /// chord be registered.
    Trial { gen: u64, hotkey: Hotkey, free: bool },
    /// A key for the listening session.
    Key(RawKey),
    /// The update timer reached its due time.
    UpdateDue,
    /// The clock was set (`WM_TIMECHANGE`).
    ClockChanged,
    /// The PC is going to sleep.
    Suspending,
    /// The PC woke up.
    Resumed,
    /// A screen was added, removed or changed size (`WM_DISPLAYCHANGE`).
    DisplayChanged,
    /// The session was locked or unlocked.
    Lock { locked: bool },
    /// The input desktop switched (`EVENT_SYSTEM_DESKTOPSWITCH`: a UAC
    /// prompt's secure desktop came or went, or the lock screen's).
    DesktopSwitch,
    /// The person is signing out or the PC is shutting down
    /// (`WM_ENDSESSION` with wParam TRUE). The thread then holds the message
    /// in its session-end hook, so Windows does not end the process before
    /// the loop's flush.
    SessionEnd,
    /// A later launch's request reached us over the request channel (its
    /// reply already said `Done`).
    Launch(snapflare_core::run::RequestKind),
    /// `settings.json` changed on disk, 250 ms after the last change seen:
    /// a hand edit, or one of our own writes (its stamp tells them apart).
    SettingsEdited,
    /// The clipboard changed (`WM_CLIPBOARDUPDATE`): a picture of ours it
    /// held may be owed its release.
    ClipboardChanged,
    /// A drive appeared (`WM_DEVICECHANGE` with `DBT_DEVICEARRIVAL` for a
    /// volume): its letters as Windows' unit mask gives them, bit 0 for A:.
    /// Held copies for it may now be released.
    VolumeArrived { drives: u32 },
}

/// What the signals thread and the loop's handle share: the command event
/// and whether raw input is running.
pub struct SignalsShared {
    /// The auto-reset event set after every command, kept as its raw value
    /// so the struct can cross threads.
    event: isize,
    raw_keys: AtomicBool,
}

impl SignalsShared {
    /// The command event, which the thread waits on.
    pub fn event(&self) -> HANDLE { HANDLE(self.event as *mut _) }

    /// The thread says whether raw input runs.
    pub fn set_raw_keys(&self, running: bool) { self.raw_keys.store(running, Ordering::Release); }
}

impl Drop for SignalsShared {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.event()); }
    }
}

/// The loop's handle on the signals thread. Dropping it ends the thread.
pub struct Signals {
    cmds: Sender<SignalsCmd>,
    shared: Arc<SignalsShared>,
}

impl Signals {
    /// A handle sending on `cmds`, whose receiver the thread reads.
    pub fn new(cmds: Sender<SignalsCmd>) -> std::io::Result<Signals> {
        let event = unsafe { CreateEventW(None, false, false, None) }.map_err(std::io::Error::other)?;
        let shared = Arc::new(SignalsShared { event: event.0 as isize, raw_keys: AtomicBool::new(false) });
        Ok(Signals { cmds, shared })
    }

    /// What the thread needs of this handle.
    pub fn thread_side(&self) -> Arc<SignalsShared> { self.shared.clone() }

    /// Sends `cmd` and wakes the thread. A thread that has ended drops it.
    pub fn send(&self, cmd: SignalsCmd) {
        if self.cmds.send(cmd).is_ok() {
            unsafe { let _ = SetEvent(self.shared.event()); }
        }
    }

    /// Whether raw input runs, so listening for a new shortcut can hear
    /// chords Windows keeps from the focused window.
    pub fn raw_keys(&self) -> bool { self.shared.raw_keys.load(Ordering::Acquire) }
}

impl Drop for Signals {
    fn drop(&mut self) { self.send(SignalsCmd::Stop); }
}
