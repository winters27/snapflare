//! The one read of the machine's monotonic clock that a recording's
//! processes share: on Windows the performance counter, which every process
//! on the machine reads alike, so a time taken in the session means the
//! same instant in a sound pump child.

/// Now on the performance counter, in ns (`snapflare_core::time::qpc_to_ns`).
#[cfg(windows)]
pub fn qpc_now() -> i64 {
    use std::sync::OnceLock;
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    static FREQ: OnceLock<i64> = OnceLock::new();
    // Both calls cannot fail on Windows XP and later.
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0i64;
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f
    });
    let mut ticks = 0i64;
    let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
    snapflare_core::time::qpc_to_ns(ticks, freq)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_counter_runs_forward_in_ns() {
        let a = qpc_now();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let b = qpc_now();
        assert!(b - a >= 15_000_000 && b - a < 2_000_000_000, "{a} {b}");
    }
}
