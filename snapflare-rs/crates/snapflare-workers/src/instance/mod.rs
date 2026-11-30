//! Keeping Snapflare to one running copy per account and machine, and
//! letting a later launch hand its request to it.
//!
//! Without a guard, launching Snapflare again (the desktop icon, a duplicate
//! sign-in entry, `snapflare` typed in a shell) would give a second tray
//! icon, hotkeys Windows refuses twice and two recorders. So the running copy
//! holds a byte-range lock on `instance.lock` in its state folder, which the
//! kernel ends with the process however it ends, and serves a named pipe
//! beside it. A later launch finds the lock held, sends its request through
//! the pipe, reads the answer and exits; the running copy does what was
//! asked (a plain launch captures, `--settings` shows Settings).
//!
//! The lock of the app Snapflare was before its rename, which start-up also
//! takes so the two never run together, is in [`frame_fang`].

#[cfg(windows)]
mod channel;
pub mod frame_fang;

#[cfg(windows)]
pub use channel::{connect, launch, take, Channel, Launched, Took, LAUNCH_BUDGET, LOGIN_BUDGET};
/// Our account's SID, which the sound pumps' pipes are made for too.
#[cfg(windows)]
pub(crate) use channel::user_sid;
