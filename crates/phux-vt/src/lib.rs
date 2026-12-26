//! libghostty glue shared by phux's native crates.
//!
//! `phux-protocol` is the published, pure-Rust wire crate; everything that
//! needs a libghostty `Terminal` and is shared by more than one native crate
//! lives here instead. This is a leaf: it depends on the wire and domain
//! crates, never on `phux-client-core`, whose engine adapters build on it.
//!
//! # Crate features
//!
//! - The default build exposes [`input`] conversions between wire atoms and
//!   libghostty's, and [`cell_style`] / [`cell_color`], the one projection of
//!   a libghostty cell style into a [`phux_core::screen::CellStyle`].
//! - **`render-pool`**: `render_pool`, the pooled libghostty render trio,
//!   with no kitty graphics and no png.
//! - **`kitty`**: enables `render-pool`, then adds `sgr`, `kitty_replay`, and
//!   the GHOSTSNP `snapshot` codec, over libghostty's kitty-graphics and png.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

mod cell;
pub mod effects;
pub mod input;

#[cfg(feature = "kitty")]
pub mod kitty_replay;
#[cfg(feature = "render-pool")]
pub mod render_pool;
#[cfg(feature = "kitty")]
pub mod sgr;
#[cfg(feature = "kitty")]
pub mod snapshot;

pub use cell::{cell_color, cell_style};

/// Send what the engine says about its own failures to `tracing`. Call this
/// before the first terminal is made: the engine takes no logger later.
pub fn log_failures() {
    if let Err(error) = libghostty_vt::sys::LOGGER.install(&libghostty_vt::sys::TracingLogger) {
        tracing::warn!(%error, "the terminal engine's failures are not logged");
    }
}

/// A formatter over `selection` of `terminal`.
///
/// libghostty checks only that the selection was made on `terminal`; callers
/// that accept endpoints from elsewhere validate them against the active
/// screen first.
///
/// # Errors
///
/// Returns libghostty's error when the formatter cannot be created or the
/// selection was made on another terminal.
pub fn selection_formatter<'t, 'alloc>(
    terminal: &'t libghostty_vt::Terminal<'alloc>,
    selection: libghostty_vt::selection::Selection<'t>,
) -> Result<libghostty_vt::fmt::Formatter<'t, 'alloc>, libghostty_vt::Error> {
    let mut formatter = libghostty_vt::fmt::Formatter::new(terminal)?;
    formatter.set_selection(Some(selection))?;
    Ok(formatter)
}
