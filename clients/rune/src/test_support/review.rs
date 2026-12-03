//! The visual review bundle (`clients/rune/VISUAL_REVIEW.md`). `just
//! rune-review DIR` claims a fresh `DIR` ([`claim_review_dir`]), paints
//! every review frame into it ([`super::snap`], as `just rune-snap`), then
//! packages the reviewed families ([`package_review_dir`]). Both steps read
//! `RUNE_REVIEW_DIR` and do nothing without it.
//!
//! [`inventory`] is the maintained matrix: add a case there and to the
//! nearest exporter when a flow lacks one.

mod inventory;
mod matrix_tests;
mod motion;
mod navigation;
mod package;
mod page;
mod tests;

use std::path::PathBuf;

use super::snap;

const REVIEW_DIR: &str = "RUNE_REVIEW_DIR";

/// `RUNE_REVIEW_DIR`, refused unless absolute and outside the checkout.
fn review_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os(REVIEW_DIR)?);
    if let Err(refusal) = snap::outside_checkout(&dir) {
        panic!("{REVIEW_DIR}: {refusal}");
    }
    Some(dir)
}

/// Creates the review directory, which must not exist: before and after
/// bundles are separate, and a second claim of the same one fails.
#[test]
fn claim_review_dir() {
    let Some(dir) = review_dir() else { return };
    assert!(
        !dir.exists() && !dir.is_symlink(),
        "refusing existing output (use separate fresh before/after directories): {}",
        dir.display()
    );
    std::fs::create_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
}

/// Packages the painted review directory: `manifest.json`, `index.html` and
/// `judgments.md`, after checking every required case.
#[test]
fn package_review_dir() {
    let Some(dir) = review_dir() else { return };
    let source = package::source_metadata(&snap::checkout())
        .unwrap_or_else(|e| panic!("visual review: {e}"));
    if let Err(e) = package::produce(&dir, &inventory::required(), source) {
        panic!("visual review: {e}");
    }
}
