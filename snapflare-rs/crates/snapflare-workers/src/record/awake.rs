//! While a recording's part records: Windows held awake (idle sleep and
//! idle display-off only; the lid, the power button and Win+L still act),
//! and the sleep notice held until the part has ended, so FFmpeg is gone
//! before the machine sleeps.
//!
//! The power request belongs to each part, not the session: Windows ends
//! requests at a sleep the person asked for, so each part's spawn sets it
//! again and each part's end clears it, and a recording left paused holds
//! nothing.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use snapflare_core::log;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerSetRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
};
use windows::Win32::System::Threading::{REASON_CONTEXT, REASON_CONTEXT_0, POWER_REQUEST_CONTEXT_SIMPLE_STRING};

/// The parts whose FFmpeg runs now (one recording at a time, but each
/// session counts only its own).
static PARTS_LIVE: AtomicU32 = AtomicU32::new(0);

/// How long the sleep notice is held at most: inside the 2 s Windows gives
/// an app, past the session's 1 s from `q` to the kill.
pub(crate) const SUSPEND_HOLD: Duration = Duration::from_millis(1500);

/// The signals thread, at the sleep notice (after telling the loop): waits
/// for a running part to end, at most `bound`.
pub(crate) fn hold_sleep_for_part(bound: Duration) {
    let end = Instant::now() + bound;
    while PARTS_LIVE.load(Ordering::Acquire) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The session's power request, made at its first part and closed with it.
pub(crate) struct Awake {
    request: Option<HANDLE>,
    set: bool,
    /// This session's part is counted in [`PARTS_LIVE`].
    live: bool,
}

impl Awake {
    pub(crate) fn new() -> Awake { Awake { request: None, set: false, live: false } }

    /// A part's FFmpeg started: held awake, and the sleep notice waits for it.
    pub(crate) fn part_started(&mut self) {
        if !std::mem::replace(&mut self.live, true) { PARTS_LIVE.fetch_add(1, Ordering::AcqRel); }
        if self.set { return; }
        if self.request.is_none() {
            let mut reason: Vec<u16> = "Snapflare is recording".encode_utf16().chain([0]).collect();
            // (DIAGNOSTIC_REASON_VERSION is 0)
            let context = REASON_CONTEXT { Version: 0, Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                                           Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(reason.as_mut_ptr()) } };
            // SAFETY: the context and its string live across the call, which
            // copies the string.
            match unsafe { PowerCreateRequest(&context) } {
                Ok(h) => self.request = Some(h),
                Err(e) => return log!("snapflare: the recording can't hold Windows awake ({e})"),
            }
        }
        let Some(h) = self.request else { return };
        // SAFETY: `h` is our open request handle.
        let held = unsafe { PowerSetRequest(h, PowerRequestSystemRequired).and(PowerSetRequest(h, PowerRequestDisplayRequired)) };
        match held {
            Ok(()) => self.set = true,
            Err(e) => log!("snapflare: the recording can't hold Windows awake ({e})"),
        }
    }

    /// The part's FFmpeg is gone (it ended, or was killed).
    pub(crate) fn part_ended(&mut self) {
        if std::mem::take(&mut self.live) { PARTS_LIVE.fetch_sub(1, Ordering::AcqRel); }
        if !std::mem::take(&mut self.set) { return; }
        if let Some(h) = self.request {
            // SAFETY: `h` is our open request handle.
            unsafe {
                let _ = PowerClearRequest(h, PowerRequestSystemRequired);
                let _ = PowerClearRequest(h, PowerRequestDisplayRequired);
            }
        }
    }
}

impl Drop for Awake {
    /// Every end path: the request cleared and its handle closed.
    fn drop(&mut self) {
        self.part_ended();
        if let Some(h) = self.request.take() {
            // SAFETY: closed once, here.
            unsafe { let _ = CloseHandle(h); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // (the count is the process's: the session tests running beside this
    // one add their own parts, so only what they cannot change is asserted)
    #[test]
    fn a_part_holds_the_sleep_notice_to_its_bound_and_its_request_is_set_and_cleared() {
        let mut awake = Awake::new();
        awake.part_started();
        assert!(awake.request.is_some() && awake.set, "Windows takes a request from a desktop process");
        let at = Instant::now();
        hold_sleep_for_part(Duration::from_millis(60));
        let held = at.elapsed();
        assert!(held >= Duration::from_millis(60) && held < Duration::from_secs(1), "held while the part runs: {held:?}");
        awake.part_ended();
        assert!(!awake.set);
        // a second part sets it again on the same handle
        let first = awake.request;
        awake.part_started();
        assert!(awake.set && awake.request == first);
    }
}
