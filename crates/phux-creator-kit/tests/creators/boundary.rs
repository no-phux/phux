//! The stand-in knows phux only by its messages.

use std::fs;
use std::path::Path;

fn source(path: &str) -> String {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    fs::read_to_string(Path::new(&root).join(path)).unwrap()
}

/// The lines of `source` that reach for something of phux's own.
fn borrowed(source: &str) -> Vec<&str> {
    let code = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"));
    let ours = ["phux_", "crate::", "super::super"];
    code.filter(|line| ours.iter().any(|name| line.contains(name)))
        .collect()
}

#[test]
fn the_stand_in_uses_no_phux_type() {
    for file in [
        "mod.rs",
        "talk.rs",
        "declaration.rs",
        "mouth.rs",
        "timer.rs",
    ] {
        let source = source(&format!("src/stand_in/{file}"));
        assert_eq!(borrowed(&source), Vec::<&str>::new(), "{file}");
    }
    assert_eq!(
        borrowed(&source("src/bin/stand_in.rs")),
        ["use phux_creator_kit::stand_in::{StandIn, Timer};"]
    );
    assert_eq!(borrowed("use phux_core::block::Block;").len(), 1);
}

/// Nor does phux know it. Its name may be written only by the kit.
#[test]
fn no_shared_crate_names_the_stand_in() {
    for path in ["../phux-core/src", "../phux-resource/src"] {
        let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        let mut dirs = vec![Path::new(&root).join(path)];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let text = fs::read_to_string(&path).unwrap();
                assert!(
                    !text.contains("campfire") && !text.contains("acme.timer"),
                    "{}",
                    path.display()
                );
            }
        }
    }
}
