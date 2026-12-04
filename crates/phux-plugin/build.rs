//! Embed every `builtin/*.toml` integration template.
//!
//! A built-in profile is a template file, not a code change: this script
//! generates the table from the directory, in file-name order, which is the
//! order `phux launch --list` shows the built-ins in.
#![allow(
    clippy::expect_used,
    reason = "a build script reports an unreadable builtin/ directory by failing the build"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let builtin = manifest_dir.join("builtin");
    println!("cargo::rerun-if-changed={}", builtin.display());

    let mut paths: Vec<PathBuf> = std::fs::read_dir(&builtin)
        .expect("builtin/ is readable")
        .map(|entry| entry.expect("builtin/ entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();

    let mut out = String::from(
        "/// Built-in integration templates (`builtin/*.toml`, file-name order).\n\
         const BUILTIN_TEMPLATES: &[&str] = &[\n",
    );
    for path in &paths {
        writeln!(out, "    include_str!({:?}),", path.display().to_string())
            .expect("write to String");
    }
    out.push_str("];\n");

    let dest = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("builtin_templates.rs");
    std::fs::write(dest, out).expect("write builtin_templates.rs");
}
