#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "TESTS: an integration test, never part of the app")]
//! The `--audio-pump` child, run as a real child of the built `snapflare`
//! image: its refusals, its microphone list, and (opt-in) a real recording's
//! sound through a part's pipe into our own FFmpeg.
#![cfg(windows)]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use snapflare_core::record::contract::{MicList, PumpSource};
use snapflare_platform::child_api::{AppJob, KillSlot};

/// The pump with `arg`, told `build` on its first line: its first stdout
/// line and its exit code.
fn ask(arg: &str, build: &str) -> (String, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_snapflare"))
        .args(["--audio-pump", arg])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{{\"build\":\"{build}\"}}").unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    drop(stdin);
    let code = child.wait().unwrap().code().unwrap_or(-1);
    (line.trim().to_owned(), code)
}

fn our_build() -> &'static str { snapflare_workers::record::pump::build_id() }

#[test]
fn a_pump_of_another_build_refuses() {
    assert_eq!(ask(r#"{"list":"mics"}"#, "0.0.0-another"), (r#"{"refused":"build"}"#.to_owned(), 2));
}

#[test]
fn the_soak_pump_is_refused_outside_the_soak_build() {
    assert_eq!(ask(r#"{"soak":"idle"}"#, our_build()), (r#"{"refused":"soak"}"#.to_owned(), 2));
}

#[test]
fn the_list_mode_answers_one_mic_list() {
    let (line, code) = ask(r#"{"list":"mics"}"#, our_build());
    let list: MicList = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
    assert_eq!(code, 0);
    if let MicList::Mics { devices, default_id } = list {
        assert_eq!(devices.iter().filter(|m| m.is_default).count(), usize::from(default_id.is_some()));
    }
}

/// Opt-in: a real pump on the system sound feeds a part's pipe, and our own
/// FFmpeg (the one the build put beside the binary, a build with no `tcp`)
/// reads 2 s of it, whole, from the pipe.
#[test]
#[ignore = "opens the playback device and runs the local FFmpeg"]
fn a_real_pump_feeds_our_ffmpeg_through_the_pipe() {
    let ffmpeg = PathBuf::from(env!("CARGO_BIN_EXE_snapflare")).with_file_name("ffmpeg.exe");
    assert!(ffmpeg.is_file(), "{ffmpeg:?} (build with SNAPFLARE_FFMPEG set)");
    snapflare_workers::children::install(PathBuf::from(env!("CARGO_BIN_EXE_snapflare")), AppJob::new().ok());
    let slot = KillSlot::new();
    let mut pump = snapflare_workers::record::pump_client::PumpChild::start(PumpSource::System, &slot).unwrap();
    let base = snapflare_platform::time::qpc_now();
    let pipe = pump.start_part(1, 1, base).unwrap();
    let mut reader = Command::new(&ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "wav", "-max_size", "4096", "-i", &pipe, "-t", "2", "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (pid, created) = snapflare_workers::record::pump_client::client_of(&reader);
    pump.client(pid, created);
    let mut got = Vec::new();
    reader.stdout.take().unwrap().read_to_end(&mut got).unwrap();
    assert!(reader.wait().unwrap().success());
    pump.stop();
    assert_eq!(got.len(), 2 * 48_000 * 8, "2 s of stereo float, every sample");
}
