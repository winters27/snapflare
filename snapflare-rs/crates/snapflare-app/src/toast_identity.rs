//! Who Snapflare's Windows toasts come from: the identity (AppUserModelID)
//! start-up chose and registered, handed to the app in `Boot`.

#![cfg(target_os = "windows")]

use std::sync::OnceLock;

/// The identity this run sends toasts under, set from `Boot`.
static CHOSEN: OnceLock<&'static str> = OnceLock::new();

/// Keeps start-up's choice for the session. Only the first call counts.
pub(crate) fn set(id: &'static str) { let _ = CHOSEN.set(id); }

/// The identity every toast is sent under (a soak build sends none).
#[cfg_attr(feature = "soak", allow(dead_code))]
pub fn app_id() -> &'static str { CHOSEN.get().copied().unwrap_or(snapflare_core::brand::AUMID) }
