//! The screen of a Mac, or one window on it, as a film.
//!
//! `Film` is what `Of` says, seen by `ScreenCaptureKit`: macOS says when something
//! changed and hands over the pixels, already scaled, so nothing is asked for
//! that is not new. `Picture` is one of its pictures, and makes a JPEG or a PNG
//! of itself. `windows` says what is open, and `session` whether the screen is.
//!
//! This is a crate of its own because Apple's frameworks cannot be called
//! without `unsafe`, which `phux-window` has none of. Nothing unsafe is in what
//! it offers. On other systems it is empty.

#![deny(missing_docs, unsafe_code)]

#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "Apple's frameworks; each block says why it holds"
)]
mod film;
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "Apple's frameworks; each block says why it holds"
)]
mod picture;
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "Apple's frameworks; each block says why it holds"
)]
mod session;
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "Apple's frameworks; each block says why it holds"
)]
mod windows;

#[cfg(target_os = "macos")]
pub use film::{Film, Of};
#[cfg(target_os = "macos")]
pub use picture::Picture;
#[cfg(target_os = "macos")]
pub use session::is_locked;
#[cfg(target_os = "macos")]
pub use windows::{Window, is_open, windows};
