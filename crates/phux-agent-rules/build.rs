//! Embed every `rules/*.toml` detection manifest.
//!
//! Adding an agent is a manifest file, not a code change: this script
//! generates the built-in table from the directory, in file-name order.
#![allow(
    clippy::expect_used,
    reason = "a build script reports an unreadable rules/ directory by failing the build"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let rules = manifest_dir.join("rules");
    println!("cargo::rerun-if-changed={}", rules.display());

    let mut stems: Vec<String> = std::fs::read_dir(&rules)
        .expect("rules/ is readable")
        .map(|entry| entry.expect("rules/ entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .expect("manifest file names are UTF-8")
                .to_owned()
        })
        .collect();
    stems.sort();

    let mut out = format!(
        "/// Built-in manifests (`rules/*.toml`, file-name order), each pinned by\n\
         /// captured-screen tests.\n\
         pub(crate) const BUILTIN_MANIFESTS: [(&str, &str); {}] = [\n",
        stems.len()
    );
    for stem in &stems {
        let path = rules.join(format!("{stem}.toml"));
        writeln!(
            out,
            "    ({stem:?}, include_str!({:?})),",
            path.display().to_string()
        )
        .expect("write to String");
    }
    out.push_str("];\n");

    let dest = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("builtin_manifests.rs");
    std::fs::write(dest, out).expect("write builtin_manifests.rs");
}
