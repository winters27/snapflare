//! The signals thread (Windows): the listed `signals` thread's body.
//!
//! It owns two windows for the app's life. The message-only window holds the
//! global hotkeys (our own `RegisterHotKey`, `MOD_NOREPEAT`), raw keyboard
//! input (`raw_keys`), raw mouse input while a recording shows its clicks,
//! the Esc hotkey while a capture window or a countdown needs it, the
//! clipboard's change notices and the sleep and wake notices. The broadcast
//! window is a never-shown `WS_EX_TOOLWINDOW` top-level window, because a
//! message-only window gets no broadcasts: the clock being set, a screen
//! change, a drive appearing, the session's lock and unlock, and the
//! session's end. A WinEvent
//! hook hears the input desktop switch (a UAC prompt's secure desktop), and
//! the sleep notice is held until a recording's running part has ended.
//!
//! The thread waits in `MsgWaitForMultipleObjectsEx` on the command event
//! (the loop's `SignalsCmd`s), the daily update timer, the `settings.json`
//! watch with its debounce timer, and the request channel's pipe instances,
//! and answers through a `WakingSender` of `SignalsEvent`s. The wait has no
//! timeout except while a channel client is being served (its deadline).
//! The two timers are auto-reset, so the wait that returns resets them; the
//! watch's and the channel's events are reset when their next step starts,
//! so the wait never spins.

mod raw_keys;
mod watch;

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::instance::Channel;

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::log;
use snapflare_core::settings::{Hotkey, Modifiers};
use snapflare_platform::hotkey::{raw_only, PressGate};
use snapflare_platform::signals_api::{HotkeyStatus, RawKey, SignalsCmd, SignalsEvent, SignalsShared};
use snapflare_platform::wake::WakingSender;
use snapflare_platform::Error;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::Threading::{CancelWaitableTimer, CreateWaitableTimerW, SetWaitableTimer, INFINITE};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, MsgWaitForMultipleObjectsEx, PeekMessageW,
    RegisterClassW, DBT_DEVICEARRIVAL, DBT_DEVTYP_VOLUME, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_HDR,
    DEV_BROADCAST_VOLUME, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, PBT_APMRESUMEAUTOMATIC,
    PBT_APMSUSPEND, PM_REMOVE, QS_ALLINPUT, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WM_DEVICECHANGE, WM_DISPLAYCHANGE,
    WM_ENDSESSION, WM_HOTKEY, WM_INPUT, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_TIMECHANGE, WM_WTSSESSION_CHANGE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK, EVENT_SYSTEM_DESKTOPSWITCH,
    WINEVENT_OUTOFCONTEXT,
};

/// The first binding's hotkey id; the others follow it.
const FIRST_ID: i32 = 1;
/// The Esc hotkey's id.
const ESC_ID: i32 = 0xE5C;
/// The trial registration's id, a thread hotkey with no window.
const TRIAL_ID: i32 = 0x5F17;
/// Windows' "hot key is already registered" (`ERROR_HOTKEY_ALREADY_REGISTERED`).
const ALREADY_REGISTERED: u32 = 1409;
/// Plain Esc.
const ESC: Hotkey = Hotkey { modifiers: Modifiers::empty(), virtual_key: 0x1B };
/// From 1601-01-01 (a `FILETIME`) to 1970-01-01, in 100 ns steps.
const UNIX_IN_FILETIME: u64 = 116_444_736_000_000_000;

/// What the tests change: raw input is process-wide, and a test never takes
/// a key anybody uses.
struct Options {
    raw_input: bool,
    /// The clipboard listener, whose notices a test of something else
    /// would otherwise get from whatever the desktop copies.
    clipboard: bool,
    esc: Hotkey,
}

/// The thread's turns of its wait since the process started, which the
/// resource probe reports.
pub static TURNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What runs inside `WM_ENDSESSION`, after the loop was told: Windows may
/// end the process once the message returns, so it waits (bounded) for the
/// loop's flush and then ends the process itself.
pub type SessionEndHook = Box<dyn FnOnce() + Send>;

/// What the thread serves besides its windows and timers.
#[derive(Default)]
pub struct Extras {
    /// The request channel, when this process holds `instance.lock`.
    pub channel: Option<Channel>,
    /// The `settings.json` whose folder is watched for hand edits.
    pub settings: Option<PathBuf>,
    /// Run once, at the session's end.
    pub on_session_end: Option<SessionEndHook>,
}

/// The `signals` thread's body: runs until `SignalsCmd::Stop`, or until the
/// loop's handle is gone.
pub fn run(cmds: Receiver<SignalsCmd>, shared: Arc<SignalsShared>, events: WakingSender<SignalsEvent>, extras: Extras) {
    serve(cmds, shared, events, Options { raw_input: true, clipboard: true, esc: ESC }, extras, |_, _| {});
}

/// Everything the window procedure and the commands share on this thread.
struct State {
    events: WakingSender<SignalsEvent>,
    message: Option<HWND>,
    raw_running: bool,
    /// The registered bindings, by hotkey id.
    held: Vec<(i32, HotkeyAction)>,
    /// What raw input listens for.
    raw_bindings: Vec<(HotkeyAction, Hotkey)>,
    held_keys: raw_keys::Held,
    gate: PressGate,
    /// The listening session raw keys go to instead of the bindings.
    listen: Option<u64>,
    esc: Hotkey,
    esc_wanted: bool,
    esc_held: bool,
    /// Raw mouse input is on: each click is told (a recording's rings).
    clicks: bool,
    /// The desktop switch hook, while a recording runs.
    desktop: Option<HWINEVENTHOOK>,
    on_session_end: Option<SessionEndHook>,
}

/// The input desktop switching (the secure desktop of a UAC prompt coming
/// and going) heard while a recording runs, so a paused one retries at
/// once; an idle tray hears nothing. Out of context, its callback comes
/// through this thread's own message dispatch.
fn set_desktop_hook(s: &mut State, on: bool) {
    match (on, s.desktop) {
        (true, None) => {
            let hook = unsafe {
                SetWinEventHook(EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH, None, Some(desktop_switched), 0, 0,
                                WINEVENT_OUTOFCONTEXT)
            };
            if hook.is_invalid() {
                log!("signals: no desktop switch notices; a paused recording retries on its timer");
            } else {
                s.desktop = Some(hook);
            }
        }
        (false, Some(hook)) => {
            unsafe { let _ = UnhookWinEvent(hook); }
            s.desktop = None;
        }
        _ => {}
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `f` on this thread's state, unless it is busy (a message sent to a
/// window while a command runs) or not made yet.
fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(state) = s.as_mut() { f(state); }
        }
    });
}

fn send(event: SignalsEvent) {
    with_state(|s| { let _ = s.events.send(event); });
}

fn serve(
    cmds: Receiver<SignalsCmd>, shared: Arc<SignalsShared>, events: WakingSender<SignalsEvent>, options: Options,
    extras: Extras, on_ready: impl FnOnce(Option<HWND>, Option<HWND>),
) {
    let Extras { mut channel, settings, on_session_end } = extras;
    let mut watch = settings.and_then(|path| watch::SettingsWatch::start(&path)
        .map_err(|e| log!("signals: no watch on {} ({e}); a hand edit takes effect at the next start", path.display()))
        .ok());
    let message = unsafe { make_window(w!("SnapflareRawKeys"), WINDOW_EX_STYLE(0), WINDOW_STYLE(0), Some(HWND_MESSAGE)) }
        .map_err(|e| log!("signals: no message-only window ({e}); the hotkeys are off"))
        .ok();
    let broadcast = unsafe { make_window(w!("SnapflareSignals"), WS_EX_TOOLWINDOW, WS_POPUP, None) }
        .map_err(|e| log!("signals: no broadcast window ({e}); the clock, screen, lock and sign-out notices are off"))
        .ok();
    let raw_running = options.raw_input && message.is_some_and(|hwnd| match raw_keys::listen(hwnd) {
        Ok(()) => true,
        Err(e) => { log!("signals: raw input refused ({e}); hotkeys use RegisterHotKey only"); false }
    });
    shared.set_raw_keys(raw_running);
    let power = message.and_then(|hwnd| {
        unsafe { RegisterSuspendResumeNotification(HANDLE(hwnd.0), DEVICE_NOTIFY_WINDOW_HANDLE) }
            .map_err(|e| log!("signals: no sleep and wake notices ({e})"))
            .ok()
    });
    let sessions = broadcast.is_some_and(|hwnd| {
        unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }
            .map_err(|e| log!("signals: no lock notices ({e})"))
            .is_ok()
    });
    // Without a listener the loop still sees a replaced picture of ours at
    // its next wake, which reads the clipboard's change count.
    let clipboard = message.or(broadcast).filter(|hwnd| options.clipboard && {
        unsafe { AddClipboardFormatListener(*hwnd) }
            .map_err(|e| log!("signals: no clipboard notices ({e}); a replaced picture is let go at the next wake"))
            .is_ok()
    });
    let timer = unsafe { CreateWaitableTimerW(None, false, None) }
        .map_err(|e| log!("signals: no update timer ({e}); the daily check waits for the next start"))
        .ok();
    STATE.with(|s| *s.borrow_mut() = Some(State {
        events, message, raw_running, held: Vec::new(), raw_bindings: Vec::new(),
        held_keys: raw_keys::Held::default(), gate: PressGate::default(), listen: None, esc: options.esc,
        esc_wanted: false, esc_held: false, clicks: false, desktop: None, on_session_end,
    }));
    on_ready(message, broadcast);

    'wait: loop {
        // The command event, the update timer, the watch's change and
        // debounce, then the channel's instances.
        let mut handles = vec![shared.event()];
        handles.extend(timer);
        let watch_at = handles.len();
        if let Some(w) = &watch { handles.extend(w.events()); }
        if let Some(c) = &channel { handles.extend(c.events()); }
        let timeout = channel.as_ref().and_then(Channel::timeout)
            .map_or(INFINITE, |d| d.as_millis().min(u128::from(INFINITE - 1)) as u32);
        let woke = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        TURNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // A timeout (a channel deadline) only moves the channel on below.
        let index = (woke != WAIT_TIMEOUT).then(|| woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize);
        match index {
            Some(0) => loop {
                match cmds.try_recv() {
                    Ok(SignalsCmd::Stop) | Err(TryRecvError::Disconnected) => break 'wait,
                    Ok(SignalsCmd::Closing) => { if let Some(c) = channel.as_mut() { c.set_closing(); } }
                    Ok(cmd) => command(cmd, timer),
                    Err(TryRecvError::Empty) => break,
                }
            },
            Some(1) if timer.is_some() => send(SignalsEvent::UpdateDue),
            Some(i) if watch.is_some() && i == watch_at + 1 => send(SignalsEvent::SettingsEdited),
            Some(i) if i > handles.len() => {
                log!("signals: the wait failed ({woke:?}); the thread ends");
                break 'wait;
            }
            _ => {}
        }
        // Both move on only as far as they go without waiting, so a look
        // after any wake costs a few calls.
        if let Some(Err(e)) = watch.as_mut().map(watch::SettingsWatch::turn) {
            log!("signals: the watch on settings.json stopped ({e}); a hand edit takes effect at the next start");
            watch = None;
        }
        if let Some(c) = channel.as_mut() { c.turn(&mut |kind| send(SignalsEvent::Launch(kind))); }
        pump();
    }
    drop(channel);
    drop(watch);

    // Stop: let everything go.
    with_state(|s| {
        release(s);
        set_esc(s, false);
        set_desktop_hook(s, false);
        if let (true, Some(hwnd)) = (s.clicks, s.message) { let _ = raw_keys::listen_clicks(hwnd, false); }
    });
    shared.set_raw_keys(false);
    STATE.with(|s| *s.borrow_mut() = None);
    unsafe {
        if let Some(t) = timer { let _ = CloseHandle(t); }
        if let Some(p) = power { let _ = UnregisterSuspendResumeNotification(p); }
        if let Some(hwnd) = clipboard { let _ = RemoveClipboardFormatListener(hwnd); }
        if let (true, Some(hwnd)) = (sessions, broadcast) { let _ = WTSUnRegisterSessionNotification(hwnd); }
        for hwnd in [message, broadcast].into_iter().flatten() { let _ = DestroyWindow(hwnd); }
    }
}

/// Every message waiting for this thread's windows. A thread message (the
/// trial's `WM_HOTKEY`, should it fire in its moment) has no window and is
/// dropped.
fn pump() {
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.hwnd.0.is_null() { continue; }
        unsafe { DispatchMessageW(&msg) };
    }
}

unsafe fn make_window(class: PCWSTR, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, parent: Option<HWND>)
    -> windows::core::Result<HWND>
{
    let instance = unsafe { GetModuleHandleW(None) }?;
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    // Registered once per process; a second register fails harmlessly.
    unsafe { RegisterClassW(&wc) };
    unsafe { CreateWindowExW(ex, class, w!(""), style, 0, 0, 0, 0, parent, None, Some(instance.into()), None) }
}

/// The desktop switch hook's callback. A panic stops here: an unwind
/// through `extern "system"` would abort the process.
unsafe extern "system" fn desktop_switched(_hook: HWINEVENTHOOK, _event: u32, _hwnd: HWND, _object: i32, _child: i32,
                                           _thread: u32, _time: u32) {
    let _ = catch_unwind(AssertUnwindSafe(|| send(SignalsEvent::DesktopSwitch)));
}

/// Both windows' procedure. A panic stops here: an unwind through
/// `extern "system"` would abort the process.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, wparam, lparam))) {
        Ok(Some(answer)) => answer,
        Ok(None) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        Err(_) => {
            log!("signals: a window message ({msg:#x}) panicked");
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

/// What one message does; `None` leaves it to `DefWindowProcW`.
fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_INPUT => {
            match unsafe { raw_keys::read_input(lparam) } {
                Some(raw_keys::Raw::Key(vk, down)) => with_state(|s| raw_key(s, vk, down)),
                // placed where the pointer is as Windows reports the press
                Some(raw_keys::Raw::Click) => with_state(|s| {
                    let mut at = POINT::default();
                    if s.clicks && unsafe { GetCursorPos(&mut at) }.is_ok() {
                        let _ = s.events.send(SignalsEvent::Click { x: at.x, y: at.y });
                    }
                }),
                None => {}
            }
            // DefWindowProcW frees the input.
            None
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            with_state(|s| {
                if id == ESC_ID {
                    let _ = s.events.send(SignalsEvent::Esc);
                } else if let Some(&(_, action)) = s.held.iter().find(|(held, _)| *held == id) {
                    press(s, action);
                }
            });
            Some(LRESULT(0))
        }
        WM_CLIPBOARDUPDATE => { send(SignalsEvent::ClipboardChanged); Some(LRESULT(0)) }
        // Broadcast to top-level windows only, so the broadcast window hears
        // it; only a volume's arrival matters (a held copy's drive).
        WM_DEVICECHANGE => {
            if wparam.0 as u32 == DBT_DEVICEARRIVAL {
                if let Some(drives) = unsafe { arrived_volume(lparam) } { send(SignalsEvent::VolumeArrived { drives }); }
            }
            None
        }
        WM_TIMECHANGE => { send(SignalsEvent::ClockChanged); None }
        WM_DISPLAYCHANGE => { send(SignalsEvent::DisplayChanged); None }
        WM_WTSSESSION_CHANGE => {
            match wparam.0 as u32 {
                WTS_SESSION_LOCK => send(SignalsEvent::Lock { locked: true }),
                WTS_SESSION_UNLOCK => send(SignalsEvent::Lock { locked: false }),
                _ => {}
            }
            None
        }
        WM_POWERBROADCAST => {
            // The message-only window has these by registration; the
            // broadcast window, as a top-level window, gets them too and
            // stays quiet unless there is no message-only window.
            let mut ours = false;
            with_state(|s| ours = s.message.is_none_or(|m| m == hwnd));
            if ours {
                match wparam.0 as u32 {
                    // Windows sleeps once this returns: a recording's part is
                    // given its moment to end (`q`, then killed at 1 s).
                    PBT_APMSUSPEND => {
                        send(SignalsEvent::Suspending);
                        crate::record::awake::hold_sleep_for_part(crate::record::awake::SUSPEND_HOLD);
                    }
                    PBT_APMRESUMEAUTOMATIC => send(SignalsEvent::Resumed),
                    _ => {}
                }
            }
            Some(LRESULT(1))
        }
        // The session may end: nothing here holds it up.
        WM_QUERYENDSESSION => Some(LRESULT(1)),
        WM_ENDSESSION => {
            // wParam FALSE: the end was cancelled. TRUE: the loop flushes
            // and ends, and the hook holds this message until it has (or its
            // bound), since Windows may end us once it returns.
            if wparam.0 != 0 {
                send(SignalsEvent::SessionEnd);
                let mut hook = None;
                with_state(|s| hook = s.on_session_end.take());
                if let Some(hook) = hook { hook(); }
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// The drive letters a `DBT_DEVICEARRIVAL` brought, when it is a volume's.
///
/// # Safety
/// `lparam` is the message's: a `DEV_BROADCAST_HDR` Windows keeps alive for
/// the message, or null.
unsafe fn arrived_volume(lparam: LPARAM) -> Option<u32> {
    let header = lparam.0 as *const DEV_BROADCAST_HDR;
    if header.is_null() { return None; }
    // SAFETY: Windows hands a header at least this long; the volume's
    // fields are read only once the header says it is one.
    let header = unsafe { &*header };
    if header.dbch_devicetype != DBT_DEVTYP_VOLUME || (header.dbch_size as usize) < size_of::<DEV_BROADCAST_VOLUME>() {
        return None;
    }
    let volume = unsafe { &*(lparam.0 as *const DEV_BROADCAST_VOLUME) };
    (volume.dbcv_unitmask != 0).then_some(volume.dbcv_unitmask)
}

/// One press of a binding, unless it is the same press again.
fn press(s: &mut State, action: HotkeyAction) {
    if s.gate.admit(action, Instant::now()) {
        let _ = s.events.send(SignalsEvent::Pressed(action));
    }
}

/// One raw key going down or up anywhere on the desktop.
fn raw_key(s: &mut State, vk: u16, down: bool) {
    let now = Instant::now();
    if !s.held_keys.new_press(vk, down, now) { return; }
    let mods = raw_keys::held_modifiers();
    // A listening session hears the key instead of the bindings.
    if let Some(session) = s.listen {
        let _ = s.events.send(SignalsEvent::Key(RawKey { session, vk, mods, at: now }));
        return;
    }
    // Esc wanted while another app holds it as a hotkey: raw input hears it.
    if s.esc_wanted && !s.esc_held && raw_keys::matches(&s.esc, vk, mods) {
        let _ = s.events.send(SignalsEvent::Esc);
        return;
    }
    let hit = s.raw_bindings.iter().find(|(_, hk)| raw_keys::matches(hk, vk, mods)).map(|(a, _)| *a);
    if let Some(action) = hit {
        raw_keys::take_focus();
        press(s, action);
    }
}

/// One of the loop's commands.
fn command(cmd: SignalsCmd, timer: Option<HANDLE>) {
    match cmd {
        SignalsCmd::Bindings { keys, no_raw } => with_state(|s| {
            release(s);
            let statuses = keys.into_iter().zip(FIRST_ID..).map(|((action, hotkey), id)| {
                let result = if s.raw_running && raw_only(hotkey.virtual_key) {
                    // No grab for this key: raw input alone hears it.
                    Ok(())
                } else {
                    register(s.message, id, hotkey).inspect(|()| s.held.push((id, action)))
                };
                if result.is_ok() && s.raw_running && !no_raw.contains(&action) {
                    s.raw_bindings.push((action, hotkey));
                }
                HotkeyStatus { binding: (action, hotkey), result }
            }).collect();
            let _ = s.events.send(SignalsEvent::Hotkeys(statuses));
        }),
        SignalsCmd::Release => with_state(release),
        SignalsCmd::Esc(on) => with_state(|s| set_esc(s, on)),
        SignalsCmd::Clicks(on) => with_state(|s| {
            if on == s.clicks { return; }
            let Some(hwnd) = s.message else { return };
            match raw_keys::listen_clicks(hwnd, on) {
                Ok(()) => s.clicks = on,
                Err(e) => log!("signals: raw mouse input refused ({e}); the recording shows no click rings"),
            }
        }),
        SignalsCmd::DesktopSwitch(on) => with_state(|s| set_desktop_hook(s, on)),
        SignalsCmd::Trial { gen, hotkey } => {
            let free = unsafe { RegisterHotKey(None, TRIAL_ID, modifiers(hotkey), hotkey.virtual_key) }.is_ok();
            if free { unsafe { let _ = UnregisterHotKey(None, TRIAL_ID); } }
            send(SignalsEvent::Trial { gen, hotkey, free });
        }
        SignalsCmd::Listen(session) => with_state(|s| s.listen = session),
        SignalsCmd::ClaimRawKeys => with_state(|s| {
            let Some(hwnd) = s.message.filter(|_| s.raw_running) else { return };
            if let Err(e) = raw_keys::listen(hwnd) {
                log!("signals: raw keyboard input not taken back ({e}); keys are heard by RegisterHotKey only");
            }
        }),
        SignalsCmd::UpdateDue(due) => {
            let Some(timer) = timer else { return };
            match due {
                Some(at) => {
                    let due = filetime(at);
                    if let Err(e) = unsafe { SetWaitableTimer(timer, &due, 0, None, None, false) } {
                        log!("signals: the update timer refused its time ({e})");
                    }
                }
                None => unsafe { let _ = CancelWaitableTimer(timer); },
            }
        }
        SignalsCmd::Stop | SignalsCmd::Closing => {}
    }
}

fn modifiers(hk: Hotkey) -> HOT_KEY_MODIFIERS { HOT_KEY_MODIFIERS(hk.modifiers.bits()) | MOD_NOREPEAT }

/// Registers `hotkey` on the message-only window as hotkey `id`.
fn register(window: Option<HWND>, id: i32, hotkey: Hotkey) -> Result<(), Error> {
    let Some(hwnd) = window else {
        return Err(Error::Hotkey(format!("couldn't register {}: the hotkey window didn't start", hotkey.describe())));
    };
    unsafe { RegisterHotKey(Some(hwnd), id, modifiers(hotkey), hotkey.virtual_key) }.map_err(|e| {
        if e.code() == windows::core::HRESULT::from_win32(ALREADY_REGISTERED) {
            Error::Hotkey(format!("{} is already in use by Windows or another app", hotkey.describe()))
        } else {
            Error::Hotkey(format!("couldn't register {} ({e})", hotkey.describe()))
        }
    })
}

/// Lets every binding go.
fn release(s: &mut State) {
    for (id, _) in s.held.drain(..) {
        unsafe { let _ = UnregisterHotKey(s.message, id); }
    }
    s.raw_bindings.clear();
}

/// Holds Esc as a hotkey, or lets it go. When another app holds it, raw
/// input hears it instead.
fn set_esc(s: &mut State, on: bool) {
    s.esc_wanted = on;
    if on == s.esc_held { return; }
    if on {
        s.esc_held = s.message.is_some()
            && unsafe { RegisterHotKey(s.message, ESC_ID, modifiers(s.esc), s.esc.virtual_key) }.is_ok();
    } else {
        unsafe { let _ = UnregisterHotKey(s.message, ESC_ID); }
        s.esc_held = false;
    }
}

/// `at` as an absolute `SetWaitableTimer` due time (UTC, 100 ns since 1601).
fn filetime(at: SystemTime) -> i64 {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let steps = UNIX_IN_FILETIME.saturating_add((since.as_nanos() / 100).min(u128::from(u64::MAX)) as u64);
    i64::try_from(steps).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::signals_api::Signals;
    use snapflare_platform::wake::{waking_channel, WakingReceiver, Waker};
    use std::sync::Mutex;
    use std::time::Duration;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW};

    /// Chords no keyboard shortcut anywhere uses: every modifier with the
    /// top function keys.
    const ODD: Modifiers = Modifiers::all();
    const ODD_A: Hotkey = Hotkey { modifiers: ODD, virtual_key: 0x87 }; // F24
    const ODD_B: Hotkey = Hotkey { modifiers: ODD, virtual_key: 0x86 }; // F23
    const ODD_ESC: Hotkey = Hotkey { modifiers: ODD, virtual_key: 0x85 }; // F22
    const WAIT: Duration = Duration::from_secs(5);

    /// One signals thread at a time: the hotkeys are the desktop's.
    static ONE: Mutex<()> = Mutex::new(());

    struct Running {
        signals: Option<Signals>,
        events: WakingReceiver<SignalsEvent>,
        message: isize,
        broadcast: isize,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Running {
        fn start() -> Running { Running::start_with(Extras::default()) }

        fn start_with(extras: Extras) -> Running { Running::start_full(extras, false) }

        fn start_full(extras: Extras, clipboard: bool) -> Running { Running::start_opts(extras, clipboard, false) }

        fn start_opts(extras: Extras, clipboard: bool, raw_input: bool) -> Running {
            let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
            let signals = Signals::new(cmd_tx).unwrap();
            let shared = signals.thread_side();
            let (tx, events) = waking_channel(&Waker::new());
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let thread = std::thread::spawn(move || {
                let options = Options { raw_input, clipboard, esc: ODD_ESC };
                serve(cmd_rx, shared, tx, options, extras, |m, b| {
                    let raw = |h: Option<HWND>| h.map_or(0, |h| h.0 as isize);
                    let _ = ready_tx.send((raw(m), raw(b)));
                });
            });
            let (message, broadcast) = ready_rx.recv_timeout(WAIT).unwrap();
            assert!(message != 0 && broadcast != 0, "both windows are made");
            Running { signals: Some(signals), events, message, broadcast, thread: Some(thread) }
        }

        fn send(&self, cmd: SignalsCmd) { self.signals.as_ref().unwrap().send(cmd); }

        fn post(&self, to: isize, msg: u32, wparam: usize) {
            unsafe { PostMessageW(Some(HWND(to as *mut _)), msg, WPARAM(wparam), LPARAM(0)) }.unwrap();
        }

        /// Sent, not posted: Windows refuses to post a message whose
        /// lParam is a pointer (`ERROR_MESSAGE_SYNC_ONLY`). Returns once the
        /// thread has handled it.
        fn send_message(&self, to: isize, msg: u32, wparam: usize, lparam: isize) {
            unsafe { SendMessageW(HWND(to as *mut _), msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
        }

        fn next(&self) -> SignalsEvent {
            let end = Instant::now() + WAIT;
            loop {
                if let Ok(e) = self.events.try_recv() { return e; }
                assert!(Instant::now() < end, "no event");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn trial(&self, hotkey: Hotkey) -> bool {
            self.send(SignalsCmd::Trial { gen: 9, hotkey });
            match self.next() {
                SignalsEvent::Trial { gen: 9, hotkey: h, free } if h == hotkey => free,
                other => panic!("{other:?}"),
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.signals = None;
            if let Some(t) = self.thread.take() { let _ = t.join(); }
        }
    }

    #[test]
    fn a_hotkey_message_on_the_window_is_the_bindings_press() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start();
        r.send(SignalsCmd::Bindings { keys: vec![(HotkeyAction::CaptureText, ODD_A)], no_raw: vec![] });
        match r.next() {
            SignalsEvent::Hotkeys(s) => {
                assert_eq!(s.len(), 1);
                assert_eq!(s[0].binding, (HotkeyAction::CaptureText, ODD_A));
                assert!(s[0].result.is_ok(), "{:?}", s[0].result);
            }
            other => panic!("{other:?}"),
        }
        r.post(r.message, WM_HOTKEY, FIRST_ID as usize);
        assert!(matches!(r.next(), SignalsEvent::Pressed(HotkeyAction::CaptureText)));
        // The same press again at once is the same press.
        r.post(r.message, WM_HOTKEY, FIRST_ID as usize);
        r.send(SignalsCmd::Release);
        assert!(r.trial(ODD_A), "released");
        assert!(r.events.try_recv().is_err(), "one press");
    }

    #[test]
    fn a_chord_someone_holds_is_reported_in_use() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start();
        unsafe { RegisterHotKey(None, 77, modifiers(ODD_B), ODD_B.virtual_key) }.unwrap();
        r.send(SignalsCmd::Bindings { keys: vec![(HotkeyAction::Capture, ODD_B)], no_raw: vec![] });
        let status = match r.next() {
            SignalsEvent::Hotkeys(mut s) => s.remove(0),
            other => panic!("{other:?}"),
        };
        let why = status.result.unwrap_err().to_string();
        assert!(why.contains("already in use"), "{why}");
        assert!(!r.trial(ODD_B), "the trial finds it taken too");
        unsafe { UnregisterHotKey(None, 77) }.unwrap();
        assert!(r.trial(ODD_B), "and free once let go");
    }

    #[test]
    fn esc_is_held_and_let_go_by_command() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start();
        r.send(SignalsCmd::Esc(true));
        assert!(!r.trial(ODD_ESC), "held");
        r.post(r.message, WM_HOTKEY, ESC_ID as usize);
        assert!(matches!(r.next(), SignalsEvent::Esc));
        r.send(SignalsCmd::Esc(false));
        assert!(r.trial(ODD_ESC), "let go");
    }

    #[test]
    fn the_update_timer_fires_at_its_time() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start();
        r.send(SignalsCmd::UpdateDue(Some(SystemTime::now() + Duration::from_millis(200))));
        assert!(matches!(r.next(), SignalsEvent::UpdateDue));
        // Off: nothing fires.
        r.send(SignalsCmd::UpdateDue(Some(SystemTime::now() + Duration::from_millis(200))));
        r.send(SignalsCmd::UpdateDue(None));
        std::thread::sleep(Duration::from_millis(400));
        assert!(r.events.try_recv().is_err());
    }

    #[test]
    fn broadcasts_reach_the_loop() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start();
        r.post(r.broadcast, WM_DISPLAYCHANGE, 0);
        assert!(matches!(r.next(), SignalsEvent::DisplayChanged));
        r.post(r.broadcast, WM_TIMECHANGE, 0);
        assert!(matches!(r.next(), SignalsEvent::ClockChanged));
        r.post(r.broadcast, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        assert!(matches!(r.next(), SignalsEvent::Lock { locked: true }));
        // A cancelled end says nothing; a real one does.
        r.post(r.broadcast, WM_ENDSESSION, 0);
        r.post(r.broadcast, WM_ENDSESSION, 1);
        assert!(matches!(r.next(), SignalsEvent::SessionEnd));
        // Sleep and wake come to the message-only window only.
        r.post(r.broadcast, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize);
        r.post(r.message, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize);
        assert!(matches!(r.next(), SignalsEvent::Resumed));
        std::thread::sleep(Duration::from_millis(100));
        assert!(r.events.try_recv().is_err(), "one wake");
    }

    /// A volume's arrival on the broadcast window is told with its drive
    /// letters; another device's arrival, a removal and an empty mask are
    /// not.
    #[test]
    fn a_drive_appearing_reaches_the_loop_with_its_letters() {
        use windows::Win32::UI::WindowsAndMessaging::{DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE, DEV_BROADCAST_VOLUME_FLAGS};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start();
        let volume = |unitmask: u32, kind| DEV_BROADCAST_VOLUME {
            dbcv_size: size_of::<DEV_BROADCAST_VOLUME>() as u32, dbcv_devicetype: kind, dbcv_reserved: 0,
            dbcv_unitmask: unitmask, dbcv_flags: DEV_BROADCAST_VOLUME_FLAGS(0),
        };
        // Kept alive until the thread has read them.
        let e_and_g = Box::new(volume(1 << 4 | 1 << 6, DBT_DEVTYP_VOLUME.0));
        let interface = Box::new(volume(1 << 4, DBT_DEVTYP_DEVICEINTERFACE.0));
        let empty = Box::new(volume(0, DBT_DEVTYP_VOLUME.0));
        let at = |v: &DEV_BROADCAST_VOLUME| v as *const DEV_BROADCAST_VOLUME as isize;
        r.send_message(r.broadcast, WM_DEVICECHANGE, DBT_DEVICEARRIVAL as usize, at(&interface));
        r.send_message(r.broadcast, WM_DEVICECHANGE, DBT_DEVICEARRIVAL as usize, at(&empty));
        r.send_message(r.broadcast, WM_DEVICECHANGE, DBT_DEVICEREMOVECOMPLETE as usize, at(&e_and_g));
        r.send_message(r.broadcast, WM_DEVICECHANGE, DBT_DEVICEARRIVAL as usize, 0);
        r.send_message(r.broadcast, WM_DEVICECHANGE, DBT_DEVICEARRIVAL as usize, at(&e_and_g));
        assert!(matches!(r.next(), SignalsEvent::VolumeArrived { drives } if drives == 0b101_0000), "E: and G:");
        std::thread::sleep(Duration::from_millis(100));
        assert!(r.events.try_recv().is_err(), "nothing for the others");
        drop((e_and_g, interface, empty));
    }

    /// A real session end tells the loop and then runs the hook, once, inside
    /// the message; a cancelled one does neither.
    #[test]
    fn the_session_end_tells_the_loop_and_holds_its_message_in_the_hook() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (ran, hook_ran) = std::sync::mpsc::channel();
        let hook: SessionEndHook = Box::new(move || { let _ = ran.send(Instant::now()); });
        let r = Running::start_with(Extras { on_session_end: Some(hook), ..Extras::default() });
        r.post(r.broadcast, WM_ENDSESSION, 0);
        std::thread::sleep(Duration::from_millis(100));
        assert!(r.events.try_recv().is_err(), "a cancelled end says nothing");
        assert!(hook_ran.try_recv().is_err());
        r.post(r.broadcast, WM_ENDSESSION, 1);
        r.post(r.broadcast, WM_ENDSESSION, 1);
        assert!(matches!(r.next(), SignalsEvent::SessionEnd));
        hook_ran.recv_timeout(WAIT).expect("the hook ran");
        assert!(matches!(r.next(), SignalsEvent::SessionEnd), "a second end is told too");
        assert!(hook_ran.recv_timeout(Duration::from_millis(200)).is_err(), "the hook runs once");
    }

    #[test]
    fn a_clipboard_change_reaches_the_loop() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start_full(Extras::default(), true);
        r.post(r.message, WM_CLIPBOARDUPDATE, 0);
        assert!(matches!(r.next(), SignalsEvent::ClipboardChanged));
    }

    #[test]
    fn a_hand_edit_of_settings_json_raises_one_event_and_other_files_none() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("snapflare-watch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.json");
        std::fs::write(&settings, b"{}").unwrap();
        let r = Running::start_with(Extras { settings: Some(settings.clone()), ..Extras::default() });
        // A save that truncates and then writes, in two steps, is one edit.
        std::fs::write(&settings, b"").unwrap();
        std::fs::write(&settings, b"{\"KeepRecent\":3}").unwrap();
        assert!(matches!(r.next(), SignalsEvent::SettingsEdited));
        std::thread::sleep(Duration::from_millis(600));
        assert!(r.events.try_recv().is_err(), "one event");
        // Another file in the folder (a temp name, state of our own) is not it.
        std::fs::write(dir.join("state.json"), b"{}").unwrap();
        std::fs::write(dir.join(".settings.json.tmp"), b"{}").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert!(r.events.try_recv().is_err(), "no event for other files");
        drop(r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Which window has the keyboard's raw input, and its flags.
    fn keyboard_target() -> Option<(isize, u32)> {
        use windows::Win32::UI::Input::{GetRegisteredRawInputDevices, RAWINPUTDEVICE};
        let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
        let mut devices = [RAWINPUTDEVICE::default(); 8];
        let mut n = devices.len() as u32;
        let got = unsafe { GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut n, size) };
        if got == u32::MAX { return None; }
        devices[..got as usize].iter().find(|d| d.usUsagePage == 0x01 && d.usUsage == 0x06)
            .map(|d| (d.hwndTarget.0 as isize, d.dwFlags.0))
    }

    /// winit claims the keyboard's raw input as the event loop is made, so a
    /// shortcut being changed heard no key and stayed on "Press keys".
    #[test]
    fn raw_keys_taken_by_another_window_are_taken_back() {
        use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Running::start_opts(Extras::default(), false, true);
        let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
        let device = |flags, hwnd| RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: flags, hwndTarget: HWND(hwnd as *mut _) };
        assert_eq!(keyboard_target().map(|t| t.0), Some(r.message));
        unsafe { RegisterRawInputDevices(&[device(RIDEV_DEVNOTIFY, r.broadcast)], size) }.unwrap();
        assert_eq!(keyboard_target().map(|t| t.0), Some(r.broadcast), "one window has it, the last to ask");
        r.send(SignalsCmd::ClaimRawKeys);
        assert!(r.trial(ODD_A), "the claim is done");
        let (target, flags) = keyboard_target().unwrap();
        assert_eq!(target, r.message);
        assert_eq!(flags & RIDEV_INPUTSINK.0, RIDEV_INPUTSINK.0, "from any window");
        unsafe { RegisterRawInputDevices(&[device(RIDEV_REMOVE, 0)], size) }.unwrap();
    }

    #[test]
    fn the_thread_ends_on_stop() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = Running::start();
        r.send(SignalsCmd::Bindings { keys: vec![(HotkeyAction::Capture, ODD_A)], no_raw: vec![] });
        let _ = r.next();
        r.send(SignalsCmd::Stop);
        let thread = r.thread.take().unwrap();
        let end = Instant::now() + WAIT;
        while !thread.is_finished() {
            assert!(Instant::now() < end, "still running");
            std::thread::sleep(Duration::from_millis(5));
        }
        thread.join().unwrap();
        // Its hotkeys went with it.
        unsafe { RegisterHotKey(None, 78, modifiers(ODD_A), ODD_A.virtual_key) }.unwrap();
        unsafe { UnregisterHotKey(None, 78) }.unwrap();
    }
}
