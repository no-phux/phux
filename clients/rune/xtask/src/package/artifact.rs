//! Use the executable from this invocation, including when Cargo uses a
//! configured target directory or adds a target triple to the output path.

use std::path::PathBuf;

use anyhow::{Result, anyhow};

use crate::process::{Cmd, Runner as _, System};

pub(super) fn command(manifest: &str) -> Cmd {
    Cmd::new(&[
        "cargo",
        "rustc",
        "--locked",
        "--release",
        "--message-format=json-render-diagnostics",
        "--manifest-path",
        manifest,
        "--bin",
        "phux-rune",
    ])
    .check()
}

pub(super) fn build(command: Cmd) -> Result<PathBuf> {
    let output = System.must(&command.capture())?;
    eprint!("{}", output.stderr);
    executable(&output.stdout)
}

fn executable(messages: &str) -> Result<PathBuf> {
    let mut binary = None;
    for line in messages.lines() {
        let message: serde_json::Value = serde_json::from_str(line)?;
        if message["reason"] != "compiler-artifact" || message["target"]["name"] != "phux-rune" {
            continue;
        }
        if let Some(path) = message["executable"].as_str() {
            anyhow::ensure!(
                binary.is_none(),
                "Cargo reported multiple phux-rune executables"
            );
            binary = Some(PathBuf::from(path));
        }
    }
    binary.ok_or_else(|| anyhow!("Cargo did not report a phux-rune executable"))
}

#[test]
fn custom_target_wins_over_a_stale_default_binary() -> Result<()> {
    use std::fs;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let stale = root.join("target/release/phux-rune");
    fs::create_dir_all(root.join("target/release"))?;
    fs::write(&stale, "stale")?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/main.rs"), "fn main() {}")?;
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\n[package]\nname = 'phux-rune'\nversion = '0.0.0'\nedition = '2024'\n",
    )?;
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n[[package]]\nname = 'phux-rune'\nversion = '0.0.0'\n",
    )?;
    let command = command("Cargo.toml")
        .cwd(root)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", "custom target");
    let binary = build(command)?;
    assert!(binary.starts_with(root.canonicalize()?.join("custom target")));
    assert_ne!(fs::read(binary)?, b"stale");
    assert_eq!(fs::read(stale)?, b"stale");
    Ok(())
}

#[test]
fn missing_or_ambiguous_executables_fail_closed() {
    let other = r#"{"reason":"compiler-artifact","target":{"name":"other"},"executable":"/other"}"#;
    let app = r#"{"reason":"compiler-artifact","target":{"name":"phux-rune"},"executable":"/app"}"#;
    assert!(executable(other).is_err());
    assert!(executable(&format!("{app}\n{app}")).is_err());
}
