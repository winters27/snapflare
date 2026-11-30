//! When each step of a capture's opening ran, from the key press to the
//! overlay on screen, for the frame log. Off unless `SNAPFLARE_FRAME_LOG`
//! ([`crate::brand::FRAME_LOG_ENV`]) is set: then a mark is one look at a
//! flag.

use std::sync::OnceLock;
use std::time::Instant;

use crate::sync::ShortLock;

static MARKS: ShortLock<Vec<(&'static str, Instant)>> = ShortLock::new(Vec::new());

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(crate::brand::FRAME_LOG_ENV).is_some())
}

/// The key press: the marks start over.
pub fn begin() {
    if on() { MARKS.hold(|m| { m.clear(); m.push(("press", Instant::now())); }); }
}

/// The step `name` is done. Only a capture that [`begin`]s has marks.
pub fn mark(name: &'static str) {
    if on() { MARKS.hold(|m| if !m.is_empty() { m.push((name, Instant::now())); }); }
}

/// The marks as one log line, each step's own time in ms then the whole, and
/// the marks are let go; `None` with none.
pub fn take_line() -> Option<String> {
    if !on() { return None; }
    line(&MARKS.hold(std::mem::take))
}

fn line(marks: &[(&'static str, Instant)]) -> Option<String> {
    let (first, last) = (marks.first()?.1, marks.last()?.1);
    let ms = |a: Instant, b: Instant| b.duration_since(a).as_secs_f32() * 1000.0;
    let steps: Vec<String> = marks.windows(2).map(|p| format!("{}={:.1}", p[1].0, ms(p[0].1, p[1].1))).collect();
    Some(format!("opening {} total={:.1}\n", steps.join(" "), ms(first, last)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_line_gives_each_steps_own_time_and_the_whole() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let marks = [("press", t), ("screens", at(40)), ("window", at(55))];
        assert_eq!(line(&marks).unwrap(), "opening screens=40.0 window=15.0 total=55.0\n");
        assert_eq!(line(&[]), None);
    }
}
