//! File pickers and message boxes, each a `Dialog` job: on Windows the
//! `--file-dialog` child shows it, so the loop never waits on the person
//! and the shell's picker code never loads into our process. A window that
//! asks holds the [`Asked`] and reads its answer on its tick; dropping it
//! (the window closed) kills the dialog.

use snapflare_platform::child_api::KillSlot;
use snapflare_platform::jobs::{DialogAnswer, DialogAsk, DialogEvent, DialogJob};
use snapflare_platform::wake::{waking_channel, WakingReceiver};
use winit::window::WindowId;

use crate::wake::{start_job, DialogOwner, WorkerKind};

/// A dialog on its way: its events, and the slot that kills it.
pub(crate) struct Asked {
    rx: WakingReceiver<DialogEvent>,
    stop: KillSlot,
}

impl Asked {
    /// The events since the last call: `Spawned`, then `Done`.
    pub(crate) fn events(&self) -> Vec<DialogEvent> { self.rx.try_iter().collect() }

    /// The answer, once it came; `Spawned` is passed over.
    pub(crate) fn answer(&self) -> Option<DialogAnswer> {
        self.events().into_iter().find_map(|e| match e {
            DialogEvent::Done(a) => Some(a),
            DialogEvent::Spawned { .. } => None,
        })
    }
}

impl Drop for Asked {
    fn drop(&mut self) { self.stop.kill_all(); }
}

/// Asks `ask` for `window`; one dialog of a window waits behind another.
/// `None` before the loop's job table exists (tests).
pub(crate) fn ask(window: WindowId, ask: DialogAsk) -> Option<Asked> {
    start(DialogOwner::Window(window), ask).map(|(rx, stop)| Asked { rx, stop })
}

/// Asks `ask` for the tray, which has no window of its own.
pub(crate) fn ask_tray(ask: DialogAsk) -> Option<Asked> {
    start(DialogOwner::Tray, ask).map(|(rx, stop)| Asked { rx, stop })
}

/// A message with an OK button, behind any other message still up. Nobody
/// waits for its answer, and nothing closes it but the person.
pub(crate) fn show_box(title: &str, body: &str, error: bool) {
    let ask = DialogAsk::Message { title: title.to_owned(), body: body.to_owned(), error };
    let _ = start(DialogOwner::Boxes, ask);
}

fn start(owner: DialogOwner, ask: DialogAsk) -> Option<(WakingReceiver<DialogEvent>, KillSlot)> {
    let (workers, waker) = crate::wake::loop_jobs()?;
    let (events, rx) = waking_channel(waker);
    let stop = KillSlot::new();
    let failed = events.clone();
    let job = DialogJob { ask, stop: stop.clone(), events };
    let _ = start_job(WorkerKind::Dialog(owner), workers.dialog, job, move |why| {
        let _ = failed.send(DialogEvent::Done(DialogAnswer::Failed(why)));
    });
    Some((rx, stop))
}
