//! Code policy that `cargo test` holds with everything else: Rune's copy
//! (docs/cli-style.md), its lint
//! table against the root workspace's, the Rune dependency pins, the
//! raw-style-literal ratchet over `src/` (docs/design-language.md), the
//! shape ratchets (DEVELOP.md "Shape"), and every motion site's Reduce
//! Motion path.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

mod copy;
mod lints;
mod motion;
mod pins;
mod shape;
mod style;

use std::path::{Path, PathBuf};

/// The Rune client's directory, `clients/rune`.
fn rune() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The repository root, two levels above the client.
fn repo() -> PathBuf {
    rune().join("../..")
}

/// `path`'s text.
fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// `path` parsed as TOML.
fn toml(path: &Path) -> toml::Table {
    read(path)
        .parse()
        .unwrap_or_else(|e| panic!("parsing {}: {e}", path.display()))
}
