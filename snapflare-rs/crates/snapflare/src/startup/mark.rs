//! `snapflare --resource-mark <label>`: tells the running copy's resource
//! probe to take its baseline now and to name the next window close or
//! capture end `label`. Scripts run it before a row Brandon drives; it
//! exits 0 once the running copy took the mark, and 1 when no Snapflare
//! runs or it did not answer.

use std::time::Duration;

use snapflare_core::log;
use snapflare_core::run::{Answer, BuildStamp, LaunchRequest, RequestKind};
use snapflare_platform::child_api::StateDir;
use snapflare_workers::instance::{self, Launched};

/// The flag this mode is asked for by.
const FLAG: &str = "--resource-mark";

/// The label when this launch asks for a mark (an empty one when the flag
/// has none), else `None`.
pub fn asked() -> Option<String> {
    let mut args = std::env::args().skip(1);
    (args.next()? == FLAG).then(|| args.next().unwrap_or_default())
}

/// Sends the mark to the copy that runs in this machine's state folder:
/// the exit code.
pub fn run(label: String) -> u32 {
    match snapflare_workers::state::resolve() {
        Ok(dir) => send(&dir, label),
        Err(no) => {
            log!("{}", no.words());
            1
        }
    }
}

/// Sends the mark to the copy holding `dir`'s instance lock: 0 when it
/// took it, 1 otherwise.
pub fn send(dir: &StateDir, label: String) -> u32 {
    let request = LaunchRequest {
        kind: RequestKind::Mark { label }, build: BuildStamp::this(), from: snapflare_workers::state::draw_token(),
    };
    match instance::launch(dir, &request, instance::LAUNCH_BUDGET, Duration::ZERO) {
        // The lock was free: nobody runs. It goes again with `_held`.
        Launched::Holder { held: _held, .. } => {
            log!("No Snapflare is running, so the mark wasn't written.");
            1
        }
        Launched::Answered(reply) if reply.answer == Answer::Done => 0,
        Launched::Answered(reply) => {
            log!("Snapflare didn't take the mark ({:?}).", reply.answer);
            1
        }
        Launched::NotAnswering => {
            log!("Snapflare is running but isn't answering, so the mark wasn't written.");
            1
        }
        Launched::Unreachable { why } => {
            log!("Snapflare couldn't be reached ({why}), so the mark wasn't written.");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    /// With nothing holding the state folder's lock the mark exits 1.
    #[test]
    fn a_mark_with_no_snapflare_running_exits_1() {
        let path = std::env::temp_dir().join(format!("snapflare-mark-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let dir = snapflare_workers::state::at(&path).unwrap();
        assert_eq!(super::send(&dir, "settings close".into()), 1);
        drop(dir);
        let _ = std::fs::remove_dir_all(&path);
    }
}
