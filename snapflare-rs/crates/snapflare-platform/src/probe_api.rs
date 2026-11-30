//! What the loop sends the opt-in resource probe (`SNAPFLARE_RESOURCE_LOG=1`).
//!
//! The loop only stamps a sample and adds what it alone can read (its
//! owners' `bytes()` and its own wakes); the `probe-write` thread, which
//! exists only while the probe is on, does every OS read and the file
//! write.

/// The variable that turns the probe on, set to `1`.
pub const PROBE_ENV: &str = "SNAPFLARE_RESOURCE_LOG";

/// The probe's file in the state folder.
pub const PROBE_FILE: &str = "resource.log";

/// The probe's file rotates once it reaches this size, keeping one old
/// file beside it.
pub const PROBE_FILE_CAP: u64 = 1024 * 1024;

/// Why a sample was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    /// A window closed or a capture ended.
    Event,
    /// 5 s after an event.
    After5,
    /// 11 s after an event.
    After11,
    /// Once a minute.
    Minute,
    /// The first of a mark's two baseline readings.
    Base1,
    /// The second, 6 s later: its module list is the baseline the next
    /// lines compare with.
    Base2,
}

impl SampleKind {
    /// The kind as a line writes it.
    pub fn word(self) -> &'static str {
        match self {
            SampleKind::Event => "event",
            SampleKind::After5 => "+5s",
            SampleKind::After11 => "+11s",
            SampleKind::Minute => "minute",
            SampleKind::Base1 => "B1",
            SampleKind::Base2 => "B2",
        }
    }
}

/// The loop's wakes since the last sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopWakes {
    /// winit's first wake.
    pub init: u64,
    /// A window or device event, or another thread's wake, ended a wait.
    pub events: u64,
    /// A deadline the loop armed came.
    pub timer: u64,
    /// Another thread woke the loop (`user_event`).
    pub woken: u64,
}

/// One sample, stamped on the loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeSample {
    pub kind: SampleKind,
    /// The mark's label for its event and its baseline, else `None`.
    pub label: Option<String>,
    /// Each owner's `bytes()`, read on the loop without a lock.
    pub owners: Vec<(&'static str, usize)>,
    pub wakes: LoopWakes,
}

/// What `probe-write` is sent.
#[derive(Debug)]
pub enum ProbeMsg {
    /// A sample to read the OS for and write.
    Sample(ProbeSample),
    /// A line for the soak run's log, written as it is.
    Line(String),
    /// The soak run saves the clipboard again (someone copied during a
    /// pause).
    SaveClipboard,
}
