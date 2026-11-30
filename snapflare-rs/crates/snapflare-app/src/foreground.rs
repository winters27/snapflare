//! Windows: a foreground change, seen as it happens. While the tray menu or
//! a full-screen capture window is open the loop thread holds a WinEvent
//! hook on `EVENT_SYSTEM_FOREGROUND`. Out of context, its callback comes
//! through this thread's own message dispatch, and it only wakes the loop:
//! the wake's pass then looks at the foreground (the menu closes, a capture
//! window behind another holds Esc).

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};

use snapflare_core::log;
use snapflare_platform::wake::Waker;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT};

thread_local! {
    /// The loop's waker, for the callback on this thread.
    static WAKE: RefCell<Option<Waker>> = const { RefCell::new(None) };
}

/// The hook, held while something needs to hear foreground changes; it is
/// removed when dropped.
pub(crate) struct ForegroundHook(HWINEVENTHOOK);

impl ForegroundHook {
    /// Starts hearing foreground changes on this thread, each one a wake of
    /// `waker`. `None` when Windows refused the hook; the pass still looks
    /// at the foreground at every other wake.
    pub(crate) fn hold(waker: &Waker) -> Option<ForegroundHook> {
        WAKE.with(|w| *w.borrow_mut() = Some(waker.clone()));
        let hook = unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(changed), 0, 0, WINEVENT_OUTOFCONTEXT)
        };
        if hook.is_invalid() {
            log!("snapflare: no foreground hook; a window coming in front is seen at the next wake");
            return None;
        }
        Some(ForegroundHook(hook))
    }
}

impl Drop for ForegroundHook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

/// The hook's callback. A panic stops here: an unwind through
/// `extern "system"` would abort the process.
unsafe extern "system" fn changed(_hook: HWINEVENTHOOK, _event: u32, _hwnd: HWND, _object: i32, _child: i32,
                                  _thread: u32, _time: u32) {
    let _ = catch_unwind(AssertUnwindSafe(|| WAKE.with(|w| {
        if let Ok(w) = w.try_borrow() { if let Some(waker) = w.as_ref() { waker.wake(); } }
    })));
}
