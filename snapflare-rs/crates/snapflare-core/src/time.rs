//! Monotonic time in nanoseconds, one unit on every OS.
//!
//! A recording's sound pumps and its session share one clock: on Windows
//! the performance counter (QPC), which is valid in every process on the
//! machine. Every conversion of a counter reading to nanoseconds goes
//! through here, in `i128`: `ticks * 1e9` in `i64` overflows after about 15
//! minutes of uptime at 10 MHz.

/// A performance-counter reading `ticks` at `freq` ticks a second, in ns.
pub fn qpc_to_ns(ticks: i64, freq: i64) -> i64 {
    if freq <= 0 {
        return 0;
    }
    (i128::from(ticks) * 1_000_000_000 / i128::from(freq)) as i64
}

/// A time in WASAPI's 100 ns units (its packets' QPC position) in ns.
pub fn hns_to_ns(hns: u64) -> i64 {
    (i128::from(hns) * 100).min(i128::from(i64::MAX)) as i64
}

/// 1601-01-01 to 1970-01-01, in 100 ns units.
const FILETIME_TO_UNIX: u64 = 116_444_736_000_000_000;

/// A process creation time as a `FILETIME` (100 ns units since 1601) in ns
/// since 1970: ns since 1601 pass `i64::MAX` in 1893, so the count starts
/// at the Unix epoch instead. Both ends of a comparison use this one form.
pub fn filetime_to_ns(filetime: u64) -> i64 {
    hns_to_ns(filetime.saturating_sub(FILETIME_TO_UNIX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60;

    #[test]
    fn thirty_days_of_uptime_convert_without_overflow() {
        for freq in [10_000_000i64, 24_000_000] {
            let ticks = 30 * DAY * freq;
            assert_eq!(qpc_to_ns(ticks, freq), 30 * DAY * 1_000_000_000, "{freq}");
        }
    }

    #[test]
    fn a_reading_goes_to_ns_and_back_within_one_tick() {
        for freq in [10_000_000i64, 24_000_000, 3_579_545] {
            for ticks in [0i64, 1, 12_345_678_901, 30 * DAY * freq + 7] {
                let ns = qpc_to_ns(ticks, freq);
                let back = (i128::from(ns) * i128::from(freq) / 1_000_000_000) as i64;
                assert!((back - ticks).abs() <= 1, "{ticks} at {freq}: {back}");
            }
        }
    }

    #[test]
    fn wasapi_and_filetime_units_are_100_ns() {
        assert_eq!(hns_to_ns(1), 100);
        assert_eq!(hns_to_ns(30 * DAY as u64 * 10_000_000), 30 * DAY * 1_000_000_000);
        // 2025-01-01 as a FILETIME, and as ns since 1970.
        assert_eq!(filetime_to_ns(133_801_632_000_000_000), 1_735_689_600_000_000_000);
        assert_eq!(filetime_to_ns(5), 0);
        assert_eq!(qpc_to_ns(5, 0), 0);
    }
}
