//! The `RecMics` job: the microphones Windows lists, read by a
//! `--audio-pump {"list":"mics"}` child, so the audio stack never loads in
//! Snapflare. The child writes its one `MicList` line into a file of the
//! job's own in `rec-work`; the job holds the child's stdin open, waits for
//! its exit (at most 10 s, then kills it) and reads the file only after, so
//! no pipe read can hold the job.

use std::io::Write as _;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use snapflare_core::log;
use snapflare_core::record::contract::{words_v, BuildLine, ListWhat, MicList, PumpArg, RefusedLine};
use snapflare_platform::child_api::KillSlot;
use snapflare_platform::jobs::MicsJob;
use snapflare_platform::wake::WorkerToken;

/// How long the list may take before the child is killed.
const BOUND: Duration = Duration::from_secs(10);

/// This run's lists so far, which name each list's file.
static LISTS: AtomicU32 = AtomicU32::new(0);

/// The `RecMics` job's body.
pub fn list_mics(_t: &WorkerToken, job: MicsJob) {
    let _ = job.answer.send(read_list());
}

fn failed(why: String) -> MicList {
    log!("snapflare: the microphones could not be listed: {why}");
    MicList::Failed { why }
}

/// What the child's file says: its list, or the refusal of a child of
/// another build.
pub(crate) fn parse(text: &str) -> MicList {
    let line = text.lines().next().unwrap_or_default().trim();
    if serde_json::from_str::<RefusedLine>(line).is_ok() { return failed(words_v::V_RESTART_UPDATE.to_owned()); }
    serde_json::from_str::<MicList>(line).unwrap_or_else(|e| failed(format!("an answer it cannot read ({e})")))
}

fn read_list() -> MicList {
    let Some(env) = super::env() else { return failed("Snapflare has no state folder this run".into()) };
    let dir = env.state.path().join(crate::state::StateSub::RecWork.folder());
    if let Err(e) = std::fs::create_dir_all(&dir) { return failed(format!("{}: {e}", dir.display())); }
    let file = dir.join(format!("mics-{}-list-{}.json", env.run, LISTS.fetch_add(1, Ordering::Relaxed)));
    let out = match std::fs::File::create(&file) {
        Ok(out) => out,
        Err(e) => return failed(format!("{}: {e}", file.display())),
    };
    let arg = serde_json::to_string(&PumpArg::List(ListWhat::Mics)).unwrap_or_default();
    let mut cmd = crate::children::mode_command("--audio-pump");
    cmd.arg(arg).stdin(Stdio::piped()).stdout(out).stderr(Stdio::null());
    let slot = KillSlot::new();
    let mut child = match crate::children::spawn_child(&mut cmd, &slot) {
        Ok(child) => child,
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            return failed(format!("its child couldn't start ({e})"));
        }
    };
    // The build line; the child ends at stdin's end, so stdin stays open
    // until it has exited.
    let mut stdin = child.stdin.take();
    let build = serde_json::to_string(&BuildLine { build: super::pump::build_id().to_owned() }).unwrap_or_default();
    if let Some(s) = stdin.as_mut() { let _ = writeln!(s, "{build}").and_then(|()| s.flush()); }
    let end = Instant::now() + BOUND;
    let exited = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => break false,
        }
    };
    if !exited { let _ = child.kill(); }
    let _ = child.wait();
    drop(stdin);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    if !exited { return failed("the list took over 10 s".into()); }
    parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::record::contract::Mic;

    #[test]
    fn the_childs_one_line_is_its_list_or_its_refusal() {
        let list = MicList::Mics { devices: vec![Mic { id: "{a}".into(), name: "Headset".into(), is_default: true }],
                                   default_id: Some("{a}".into()) };
        let line = serde_json::to_string(&list).unwrap();
        assert_eq!(parse(&format!("{line}\n")), list);
        assert_eq!(parse(r#"{"refused":"build"}"#), MicList::Failed { why: words_v::V_RESTART_UPDATE.into() });
        assert!(matches!(parse(""), MicList::Failed { .. }), "a child that wrote nothing");
    }
}
