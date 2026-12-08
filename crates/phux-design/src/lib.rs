//! The phux design language, shared by every Rust client.
//!
//! The tokens are authored in `tokens/src` and generated into constants
//! ([`tokens`]) by `just design-gen`; never edit the generated file. This
//! crate wraps them with what every port must compute the same way:
//!
//! - [`derive()`]: one terminal theme to the full role set,
//!   bit for bit with the generator's `tools/src/design/derive.ts`;
//! - [`tone_of`], [`plural`] and [`word`]: the status vocabulary;
//! - [`verify()`]: the floor checks, as the generator runs them;
//! - [`vocabulary::old_names`]: the retired layout nouns prose must not say;
//! - [`catalog()`]: the unified theme catalog (`tokens/src/themes.json`);
//! - [`extended()`]: palette entries 16 to 255 generated from a theme.
//!
//! `tests/vectors.rs` spot-checks it against the generated subset of the
//! golden vectors (the generator's tests run the full set). The
//! crate has no dependencies and no I/O, so it builds for `wasm32` as is.

#[rustfmt::skip]
mod generated;

pub mod catalog;
mod color;
mod extended;
pub mod palette;
mod roles;
pub mod solve;
mod status;
mod verify;
pub mod vocabulary;

/// The generated constants: the house look, its variants and every
/// non-colour group (type, radius, space, motion, elevation, materials…).
pub use generated::tokens;

pub use catalog::{Catalog, CatalogTheme, catalog};
pub use color::{Mode, Rgb8, Rgba8};
pub use extended::extended;
pub use roles::{Layer, Roles, ToneInk};
pub use solve::{Theme, contrast_more, derive};
pub use status::{Agent, Link, State, Tone, ToneInput, plural, plural_message, tone_of, word};
pub use tokens::Params;
pub use verify::{Check, Severity, Violation, floor_surfaces, tier_surfaces, verify};

impl Params {
    /// The solver parameters the generator fitted from the house look.
    #[must_use]
    pub const fn house() -> Self {
        tokens::DERIVE
    }
}

/// The design version these tokens came from (`tokens/src/version.txt`).
pub const DESIGN_VERSION: &str = tokens::META.design_version;
