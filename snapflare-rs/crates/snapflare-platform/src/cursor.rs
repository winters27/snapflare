//! The mouse pointer in a screenshot: whether this platform can draw it in.
//! A `Grab` job does the drawing (`snapflare_workers::cursor`).

/// Whether this platform can draw the pointer into a capture.
pub const SUPPORTED: bool = cfg!(windows);
