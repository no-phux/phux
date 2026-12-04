//! No Rust `Debug` formatting in user-facing errors. `{value:?}` quotes a
//! string one way (`"x"`) where the parser and phux quote another (`'x'`,
//! [`crate::output::quoted`]), and on anything else it prints Rust syntax
//! (`Refused { code: 3 }`) at a person. Every format string inside an error
//! sink in `src/` is checked; test code is not.

use std::path::{Path, PathBuf};

/// The calls whose format strings reach a person as an error or its hint.
const SINKS: &[&str] = &[
    "error!(",
    "warn!(",
    "info!(",
    "ok!(",
    "hint!(",
    "eprintln!(",
    "eprint!(",
    "Refusal::new(",
    "CliError::new(",
    "Err(format!(",
    "map_err(|",
    "ok_or_else(||",
    "error_block(",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && !name.starts_with("tests")
            && !name.ends_with("_tests.rs")
            && name != "help_inventory.rs"
        {
            out.push(path);
        }
    }
}

/// The string literals inside the call whose arguments start at `open`,
/// and the index just past its closing parenthesis.
fn call_literals(src: &str, open: usize) -> (String, usize) {
    let bytes = src.as_bytes();
    let (mut depth, mut at, mut in_str) = (1usize, open, false);
    let mut literals = String::new();
    while at < bytes.len() && depth > 0 {
        let byte = bytes[at];
        if in_str {
            match byte {
                b'\\' => {
                    literals.push_str(src.get(at..at + 2).unwrap_or_default());
                    at += 2;
                    continue;
                }
                b'"' => in_str = false,
                _ => literals.push(char::from(byte)),
            }
        } else {
            match byte {
                b'"' => {
                    in_str = true;
                    literals.push('\0');
                }
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
        }
        at += 1;
    }
    (literals, at)
}

/// Whether `literals` holds a `{…:?}` or `{…:#?}` placeholder.
fn has_debug_placeholder(literals: &str) -> bool {
    let mut rest = literals;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        if rest.starts_with('{') {
            rest = &rest[1..];
            continue;
        }
        let Some(close) = rest.find('}') else { break };
        let inside = &rest[..close];
        if inside.ends_with(":?") || inside.ends_with(":#?") {
            return true;
        }
        rest = &rest[close..];
    }
    false
}

/// Every `file:line` whose error sink formats a value with `Debug`.
fn debug_in_error_sinks(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    rust_files(root, &mut files);
    let mut found = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let src = text
            .find("#[cfg(test)]\nmod")
            .map_or(text.as_str(), |cut| &text[..cut]);
        for sink in SINKS {
            for (at, _) in src.match_indices(sink) {
                let (literals, _) = call_literals(src, at + sink.len());
                if has_debug_placeholder(&literals) {
                    let line = src[..at].lines().count() + 1;
                    let rel = file.strip_prefix(root).unwrap_or(&file);
                    found.push(format!("{}:{line}: {sink}", rel.display()));
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "the scanner's input is format strings"
)]
fn the_scanner_sees_debug_placeholders_only() {
    assert!(has_debug_placeholder("\0no tab {target:?}"));
    assert!(has_debug_placeholder("\0got {:#?}"));
    assert!(!has_debug_placeholder("\0no tab {target}, {{:?}}"));
    let (literals, _) = call_literals("(code, format!(\"x {a:?}\"), 1) tail", 1);
    assert!(has_debug_placeholder(&literals));
}

#[test]
fn user_facing_errors_never_format_with_debug() {
    let root =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it")).join("src");
    let found = debug_in_error_sinks(&root);
    assert!(
        found.is_empty(),
        "user-facing errors format with Debug; quote values with \
         `crate::output::quoted` and give other values a Display:\n{}",
        found.join("\n")
    );
}
