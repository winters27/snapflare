//! Where a sound pump puts each device packet in a part's pipe.
//!
//! Sample 0 of a part's pipe is the part's base B on the monotonic clock.
//! Each packet's capture time is not used raw (it jitters by a few ms, and
//! correcting on it would click): the device position is fitted against
//! the clock, within one contiguous run of packets, and a packet goes where
//! the fitted line puts it. A small difference between that place and the
//! samples written so far is corrected one sample at a time; only a
//! difference over 20 ms (a real discontinuity: a device reset, a resume)
//! is corrected at once, by zeros or by dropping the overlap. While no
//! packets come (loopback sends none during silence), zeros keep the pipe
//! on time up to 50 ms behind now.

use std::collections::VecDeque;

const NS: f64 = 1_000_000_000.0;
/// A difference past this is corrected at once.
const HARD_NS: f64 = 20_000_000.0;
/// Zeros on the schedule stop this far behind now.
const SCHEDULE_LAG_NS: i64 = 50_000_000;
/// The fit starts once its run spans this, and keeps this much at most.
const FIT_FROM_NS: i64 = 2_000_000_000;
const FIT_SPAN_NS: i64 = 20_000_000_000;

/// The line from device position to the clock, fitted within one run.
pub(crate) struct Fit {
    /// ns per device frame, held from one run to the next.
    slope: f64,
    /// The run's points, device position and capture time.
    run: VecDeque<(u64, i64)>,
    /// The previous packet's device position and capture time.
    last: Option<(u64, i64)>,
}

/// One packet's place on the clock, from [`Fit::observe`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Observed {
    /// Where its first frame belongs on the clock; `None` for a packet whose
    /// stamp the device marked wrong, which goes right after the last one.
    pub place_ns: Option<i64>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub new_run: bool,
}

impl Fit {
    pub(crate) fn new(rate: u32) -> Fit {
        Fit { slope: NS / f64::from(rate.max(1)), run: VecDeque::new(), last: None }
    }

    /// The device was reopened: the next packet starts a new run.
    pub(crate) fn break_run(&mut self) {
        self.run.clear();
        self.last = None;
    }

    #[cfg(test)]
    pub(crate) fn slope(&self) -> f64 { self.slope }

    /// Feeds one packet: its capture time, device position, and the two
    /// flags that bear on its place.
    pub(crate) fn observe(&mut self, qpc_ns: i64, devpos: u64, discontinuity: bool, stamp_error: bool) -> Observed {
        if stamp_error {
            return Observed { place_ns: None, new_run: false };
        }
        let new_run = discontinuity || match self.last {
            None => true,
            // The clock ran past what the device counted: it stopped counting.
            Some((pos, at)) => devpos < pos || (qpc_ns - at) as f64 - (devpos - pos) as f64 * self.slope > HARD_NS,
        };
        if new_run { self.run.clear(); }
        self.last = Some((devpos, qpc_ns));
        self.run.push_back((devpos, qpc_ns));
        while self.run.front().is_some_and(|&(_, at)| qpc_ns - at > FIT_SPAN_NS) { self.run.pop_front(); }

        let (x0, y0) = self.run[0];
        let span = qpc_ns - y0;
        if span >= FIT_FROM_NS && self.run.len() >= 2 {
            let n = self.run.len() as f64;
            let (mut sx, mut sy) = (0.0, 0.0);
            for &(x, y) in &self.run { sx += (x - x0) as f64; sy += (y - y0) as f64; }
            let (mx, my) = (sx / n, sy / n);
            let (mut sxy, mut sxx) = (0.0, 0.0);
            for &(x, y) in &self.run {
                let (dx, dy) = ((x - x0) as f64 - mx, (y - y0) as f64 - my);
                sxy += dx * dy;
                sxx += dx * dx;
            }
            if sxx > 0.0 { self.slope = sxy / sxx; }
            let place = y0 as f64 + my + self.slope * ((devpos - x0) as f64 - mx);
            Observed { place_ns: Some(place.round() as i64), new_run }
        } else {
            // Before the fit: the run's first packet's own stamp, and the
            // slope held from before.
            let place = y0 as f64 + self.slope * (devpos - x0) as f64;
            Observed { place_ns: Some(place.round() as i64), new_run }
        }
    }
}

/// How one packet goes into the pipe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Placed {
    /// Zero frames written before it.
    pub zeros: u64,
    /// Frames dropped from its head.
    pub skip: u32,
    /// Copies of its last frame added after it.
    pub repeat: u32,
}

/// One part's sample count against its base.
pub(crate) struct PartClock {
    base_ns: i64,
    rate: f64,
    /// Frames placed so far, real and zero.
    written: u64,
    /// Whether any real frame is placed yet.
    started: bool,
    /// When the last packet came, for the zero schedule.
    last_packet_ns: Option<i64>,
}

impl PartClock {
    pub(crate) fn new(base_ns: i64, rate: u32) -> PartClock {
        PartClock { base_ns, rate: f64::from(rate), written: 0, started: false, last_packet_ns: None }
    }

    #[cfg(test)]
    pub(crate) fn written(&self) -> u64 { self.written }

    /// The frame count at `at_ns`.
    fn frames_at(&self, at_ns: i64) -> f64 { (at_ns - self.base_ns) as f64 * self.rate / NS }

    /// Places a packet of `frames` frames that came at `now_ns`.
    pub(crate) fn place(&mut self, seen: Observed, frames: u32, now_ns: i64) -> Placed {
        self.last_packet_ns = Some(now_ns);
        let Some(place_ns) = seen.place_ns else {
            if self.started { self.written += u64::from(frames); }
            return if self.started { Placed::default() } else { Placed { skip: frames, ..Placed::default() } };
        };
        let diff = self.frames_at(place_ns) - self.written as f64;
        let hard = HARD_NS * self.rate / NS;
        let mut placed = Placed::default();
        if !self.started || diff.abs() > hard {
            // The part's first frames, or a real discontinuity: exactly
            // where the line puts it.
            if diff > 0.0 {
                placed.zeros = diff.round() as u64;
            } else {
                placed.skip = ((-diff).round() as u64).min(u64::from(frames)) as u32;
            }
        } else if diff >= 1.0 {
            placed.repeat = 1;
        } else if diff <= -1.0 && frames > 1 {
            placed.skip = 1;
        }
        // Zeros come only with a packet that is kept whole.
        let kept = u64::from(frames - placed.skip) + u64::from(placed.repeat);
        if kept > 0 { self.started = true; }
        self.written += placed.zeros + kept;
        placed
    }

    /// Zero frames the schedule owes at `now_ns`: while no packet has come
    /// for 50 ms, the pipe is kept on time up to 50 ms behind now.
    pub(crate) fn schedule(&mut self, now_ns: i64) -> u64 {
        if self.last_packet_ns.is_some_and(|at| now_ns - at < SCHEDULE_LAG_NS) { return 0; }
        let target = self.frames_at(now_ns - SCHEDULE_LAG_NS).floor();
        if target <= self.written as f64 { return 0; }
        let owed = target as u64 - self.written;
        self.written += owed;
        self.started = true;
        owed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const MS: i64 = 1_000_000;

    /// A fake device: packets of 480 frames, each fed to the fit and placed
    /// in one part.
    struct Device {
        fit: Fit,
        part: PartClock,
        devpos: u64,
        hard: u32,
        soft: u32,
    }

    impl Device {
        fn new(base_ns: i64) -> Device {
            Device { fit: Fit::new(RATE), part: PartClock::new(base_ns, RATE), devpos: 0, hard: 0, soft: 0 }
        }
        /// One packet captured at `true_ns`, stamped `stamp_ns`, arriving at
        /// `true_ns + 10 ms`.
        fn packet(&mut self, true_ns: i64, stamp_ns: i64) -> Placed {
            let seen = self.fit.observe(stamp_ns, self.devpos, false, false);
            self.devpos += 480;
            let placed = self.part.place(seen, 480, true_ns + 10 * MS);
            if placed.zeros > 0 || placed.skip > 1 { self.hard += 1; }
            if placed.repeat > 0 || placed.skip == 1 { self.soft += 1; }
            placed
        }
        /// Where the next real frame sits in the pipe, in ns from the base.
        fn at_ns(&self) -> i64 { (self.part.written() as f64 * NS / f64::from(RATE)) as i64 }
    }

    #[test]
    fn steady_packets_fill_the_pipe_at_their_own_place() {
        let mut d = Device::new(0);
        let first = d.packet(7 * MS, 7 * MS);
        assert_eq!(first.zeros, 336, "7 ms of zeros from the base to the first packet");
        for i in 1..1000 { d.packet(7 * MS + i * 10 * MS, 7 * MS + i * 10 * MS); }
        assert_eq!(d.part.written(), 336 + 1000 * 480);
        assert_eq!(d.hard, 1, "only the head");
        assert_eq!(d.soft, 0);
    }

    #[test]
    fn a_packet_from_before_the_base_is_trimmed_to_start_at_it() {
        let mut d = Device::new(5 * MS);
        let placed = d.packet(0, 0);
        assert_eq!(placed, Placed { zeros: 0, skip: 240, repeat: 0 }, "its first 5 ms go");
        assert_eq!(d.part.written(), 240);
        // One wholly before the base is dropped and places nothing.
        let mut d = Device::new(50 * MS);
        assert_eq!(d.packet(0, 0).skip, 480);
        assert_eq!(d.part.written(), 0);
        let next = d.packet(10 * MS, 10 * MS);
        assert_eq!(next.skip, 480);
    }

    #[test]
    fn jittered_stamps_for_60_s_fire_no_hard_correction() {
        let mut d = Device::new(0);
        let mut seed = 1u64;
        for i in 0..6000i64 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let jitter = ((seed >> 33) % 4001) as i64 - 2000; // +/-2 ms, in us
            let t = 10 * MS + i * 10 * MS;
            d.packet(t, t + jitter * 1000);
        }
        assert_eq!(d.hard, 1, "the head only");
        let expected = 10 * MS + 6000 * 10 * MS;
        assert!((d.at_ns() - expected).abs() < MS, "{} vs {expected}", d.at_ns());
    }

    #[test]
    fn a_50_ms_jump_fires_exactly_one_hard_correction() {
        let mut d = Device::new(0);
        for i in 0..300i64 { d.packet(i * 10 * MS, i * 10 * MS); }
        let before = d.hard;
        for i in 300..600i64 { d.packet(i * 10 * MS + 50 * MS, i * 10 * MS + 50 * MS); }
        assert_eq!(d.hard - before, 1);
        assert!((d.at_ns() - (600 * 10 * MS + 50 * MS)).abs() < MS);
    }

    #[test]
    fn a_100_ppm_fast_device_stays_on_its_place() {
        let mut d = Device::new(0);
        // 480 device frames take 10 ms minus 100 ppm of real time.
        let step = 10.0 * MS as f64 * (1.0 - 100e-6);
        for i in 0..500 {
            let t = (f64::from(i) * step) as i64;
            d.packet(t, t);
        }
        // The 501st packet would start here.
        let next_place = 500.0 * step;
        assert!((d.at_ns() as f64 - next_place).abs() < MS as f64, "{} vs {next_place}", d.at_ns());
        assert!((d.fit.slope() * f64::from(RATE) / NS - (1.0 - 100e-6)).abs() < 20e-6);
        assert_eq!(d.hard, 0, "the first packet sits on the base");
    }

    #[test]
    fn thirty_seconds_with_no_packets_are_zeros_on_the_schedule() {
        let mut part = PartClock::new(0, RATE);
        let mut owed = 0;
        let mut now = 0;
        while now <= 30_000 * MS {
            owed += part.schedule(now);
            now += 20 * MS;
        }
        let last = now - 20 * MS;
        assert_eq!(owed, ((last - 50 * MS) as f64 * 48_000.0 / NS) as u64);
        assert_eq!(part.written(), owed);
    }

    #[test]
    fn a_silent_loopback_with_a_frozen_position_keeps_its_slope_and_place() {
        let mut d = Device::new(0);
        let step = 10.0 * MS as f64 * (1.0 + 50e-6);
        for i in 0..400 {
            let t = (f64::from(i) * step) as i64;
            d.packet(t, t);
        }
        let slope_before = d.fit.slope();
        // 10 s of silence: no packets, the position frozen, zeros on the
        // schedule.
        let quiet_from = (400.0 * step) as i64;
        let mut now = quiet_from;
        while now < quiet_from + 10_000 * MS {
            now += 20 * MS;
            d.part.schedule(now);
        }
        // The next packet carries on the frozen position, stamped now.
        let seen = d.fit.observe(now, d.devpos, false, false);
        assert!(seen.new_run);
        let placed = d.part.place(seen, 480, now);
        d.devpos += 480;
        assert!(placed.zeros > 0, "the schedule's lag is filled at once");
        let lands = (d.part.written() - 480) as f64 * NS / f64::from(RATE);
        assert!((lands - now as f64).abs() < MS as f64, "{lands} vs {now}");
        assert!((d.fit.slope() - slope_before).abs() / slope_before < 20e-6);
    }

    #[test]
    fn a_discontinuity_flag_starts_a_new_run() {
        let mut fit = Fit::new(RATE);
        assert!(fit.observe(0, 0, false, false).new_run);
        assert!(!fit.observe(10 * MS, 480, false, false).new_run);
        assert!(fit.observe(20 * MS, 960, true, false).new_run);
        assert!(fit.observe(30 * MS, 1440, false, true).place_ns.is_none(), "a stamp error is not placed by its stamp");
    }

    #[test]
    fn a_device_lost_from_10_to_15_s_keeps_the_track_on_the_clock() {
        let mut d = Device::new(0);
        for i in 0..1000i64 { d.packet(i * 10 * MS, i * 10 * MS); }
        let mut now = 10_000 * MS;
        while now < 15_000 * MS {
            now += 20 * MS;
            d.part.schedule(now);
        }
        // Reopened: a new run on a new position.
        d.fit.break_run();
        d.devpos = 0;
        for i in 0..500i64 { d.packet(15_000 * MS + i * 10 * MS, 15_000 * MS + i * 10 * MS); }
        assert!((d.at_ns() - 20_000 * MS).abs() < MS, "{}", d.at_ns());
    }

    #[test]
    fn a_ten_second_late_connect_keeps_the_exact_sample_count() {
        // Packets queue from the base; nothing is written for 10 s. At the
        // connect the count queued is (now - base) x 48000 within 1 ms.
        let base = 3 * MS;
        let mut d = Device::new(base);
        let mut q = super::super::pump_queue::Queue::new(768_000);
        for i in 0..1000i64 {
            let t = i * 10 * MS;
            let placed = d.packet(t, t);
            q.push_zeros(placed.zeros * 8);
            q.push_real(vec![1u8; (480 - placed.skip as usize) * 8]);
        }
        let now = 1000 * 10 * MS;
        let queued_frames = q.queued() / 8;
        let want = (now - base) as f64 * 48_000.0 / NS;
        assert!((queued_frames as f64 - want).abs() <= 48.0, "{queued_frames} vs {want}");
        // The first real sample written after the connect, the head of what
        // overflow kept, sits at its own place within 1 ms.
        let mut skipped = 0u64;
        while let Some(super::super::pump_queue::Head::Zeros(n)) = q.head(1 << 20) {
            skipped += n as u64;
            q.consume(n as u64);
        }
        let first_real_ns = base as f64 + (skipped / 8) as f64 * NS / 48_000.0;
        // Packets start every 10 ms on the clock.
        let packet = (first_real_ns / (10.0 * MS as f64)).round() * 10.0 * MS as f64;
        assert!((first_real_ns - packet).abs() < MS as f64, "{first_real_ns} is not a packet's own place");
        assert!((packet - (now as f64 - 2.0 * NS)).abs() <= 20.0 * MS as f64, "overflow kept the newest 2 s: {packet}");
    }
}
