#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "ROOT: start-up, child modes and the after-loop flush, before or after the loop on the main thread")]
//! Snapflare: a screenshot, annotation and screen recording tool that lives
//! in the system tray.
//!
//! `startup` runs the start-up duties and then hands over to the tray app
//! (`snapflare_app::run`).
//!
//! Release builds on Windows use the GUI subsystem, so no console window
//! opens next to the tray icon.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod startup;

fn main() -> anyhow::Result<()> { startup::run() }
