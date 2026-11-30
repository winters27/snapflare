//! `snapflare --audio-pump <json>`: one sound source of one recording, in a
//! child process of its own, so the audio stack's modules and threads never
//! load in Snapflare and a driver fault or a panic ends only the child.
//!
//! The one argument is a [`PumpArg`]. The first stdin line is the session's
//! build; a child of another build refuses (`{"refused":"build"}`) and
//! exits. Then `{"open":..}` reads [`PumpRequest`]s until stdin's end,
//! `{"list":"mics"}` writes one `MicList` line, and `{"soak":"idle"}` (the
//! soak build only) waits for stdin's end.

use std::ffi::OsString;
use std::io::{BufRead, Write};

use snapflare_core::record::contract::{BuildLine, PumpArg, PumpReport, RefusedLine, RefusedWhat};

/// The build every pump line pair must share.
pub fn build_id() -> &'static str { env!("CARGO_PKG_VERSION") }

/// A refused argument or build.
pub const EXIT_REFUSED: i32 = 2;

fn refuse(what: RefusedWhat) -> i32 {
    let line = serde_json::to_string(&RefusedLine { refused: what }).unwrap_or_default();
    eprintln!("audio-pump: refused: {line}");
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    EXIT_REFUSED
}

/// The child mode's body: its exit code.
pub fn run_pump(arg: Option<OsString>) -> i32 {
    // A panic on any of the child's threads ends the child with a word,
    // never a child that lives on with a dead thread.
    std::panic::set_hook(Box::new(|info| {
        let line = serde_json::to_string(&PumpReport::Fatal { why: format!("panic: {info}") }).unwrap_or_default();
        eprintln!("audio-pump: {line}");
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        std::process::exit(5);
    }));
    let Some(arg) = arg.as_ref().and_then(|a| a.to_str()).and_then(|a| serde_json::from_str::<PumpArg>(a).ok()) else {
        eprintln!("audio-pump: no argument it can read");
        return EXIT_REFUSED;
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let build = lines.next().and_then(Result::ok).and_then(|l| serde_json::from_str::<BuildLine>(l.trim()).ok());
    if build.is_none_or(|b| b.build != build_id()) {
        return refuse(RefusedWhat::Build);
    }
    match arg {
        PumpArg::Soak(_) if cfg!(feature = "soak") => {
            for line in lines { if line.is_err() { break; } }
            0
        }
        PumpArg::Soak(_) => refuse(RefusedWhat::Soak),
        PumpArg::List(_) => list(),
        PumpArg::Open(open) => open_source(open, lines),
    }
}

#[cfg(windows)]
fn list() -> i32 {
    let answer = super::pump_windows::list_mics();
    let mut out = std::io::stdout().lock();
    let line = serde_json::to_string(&answer).unwrap_or_default();
    i32::from(writeln!(out, "{line}").and_then(|()| out.flush()).is_err())
}

#[cfg(windows)]
fn open_source(open: snapflare_core::record::contract::PumpOpen,
               lines: impl Iterator<Item = std::io::Result<String>>) -> i32 {
    super::pump_windows::run_open(open, lines)
}

#[cfg(not(windows))]
fn list() -> i32 { EXIT_REFUSED }

#[cfg(not(windows))]
fn open_source(_open: snapflare_core::record::contract::PumpOpen,
               _lines: impl Iterator<Item = std::io::Result<String>>) -> i32 {
    EXIT_REFUSED
}
