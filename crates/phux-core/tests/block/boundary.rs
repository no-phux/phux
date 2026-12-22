//! What the model's source may not say. Core knows blocks, not what a
//! creator makes of them.

use std::fs;
use std::path::{Path, PathBuf};

/// Things only a creator knows, and things core never does.
const FORBIDDEN: &[&str] = &[
    "terminal",
    "pty",
    "osc",
    "scrollback",
    "pane",
    "shell",
    "document",
    "libghostty",
    "ghostty",
    "from_slice",
    "fs",
    "env",
    "net",
    "thread",
    "SystemTime",
    "Instant",
];

/// Positions are exact, so no source file but the serde shim names a float.
const FLOATS: &[&str] = &["f32", "f64"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn the_model_names_no_creator_and_does_no_io() {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let mut files = Vec::new();
    sources(&Path::new(&root).join("src/block"), &mut files);
    assert!(files.len() > 10, "found {files:?}");
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let code = text.lines().map(|line| line.split("//").next().unwrap());
        let shim = file.ends_with("open.rs");
        for line in code {
            for word in line.split(|c: char| !c.is_alphanumeric() && c != '_') {
                let float = !shim && FLOATS.contains(&word);
                assert!(
                    !float && !FORBIDDEN.contains(&word),
                    "{}: {line}",
                    file.display()
                );
            }
        }
    }
}
