//! Windows: snap tap through a low-level keyboard hook, no driver needed.

#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod hook;
pub mod scancode;

#[cfg(windows)]
pub use hook::run;
