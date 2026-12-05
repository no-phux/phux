//! Exercise only the inert renderer CLI, with no Apple tools or host credentials.

use std::process::{Command, Output};

fn run(args: &[&str]) -> anyhow::Result<Output> {
    let directory = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .env_clear()
        .env("PATH", "")
        .current_dir(directory.path())
        .output()?;
    assert_eq!(std::fs::read_dir(directory.path())?.count(), 0);
    Ok(output)
}

#[test]
fn cli_renders_schema_one_without_files_or_apple_configuration() {
    let output = run(&[
        "ios",
        "ota-documents",
        "--base-url",
        "HTTPS://[2001:DB8::1]:0443/private/",
        "--version",
        "<&\"'✓",
    ])
    .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert!(output.stdout.ends_with(b"\n"));
    let rendered: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rendered["schema"], 1);
    let html = rendered["html"].as_str().unwrap();
    assert!(html.contains("&lt;&amp;&quot;&#x27;✓"));
    let xml = rendered["manifest_xml"].as_str().unwrap();
    let manifest: serde_json::Value = plist::from_bytes(xml.as_bytes()).unwrap();
    assert_eq!(
        manifest["items"][0]["assets"][0]["url"],
        "HTTPS://[2001:DB8::1]:0443/private/PhuxRune.ipa"
    );
    assert_eq!(manifest["items"][0]["metadata"]["bundle-version"], "<&\"'✓");
}

#[test]
fn cli_refuses_bad_urls_and_arguments_without_partial_stdout() {
    for base in [
        "https://[::1/private/",
        "https://[bad]/private/",
        "https://user:password@host/",
        "https://host/?secret=x",
        "https://host/#fragment",
    ] {
        let output = run(&["ios", "ota-documents", "--base-url", base, "--version", "1"]).unwrap();
        assert_eq!(output.status.code(), Some(1), "{base}");
        assert!(output.stdout.is_empty(), "{base}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("base URL"));
    }
    for args in [
        vec!["ios", "ota-documents", "--base-url", "https://host/"],
        vec![
            "ios",
            "ota-documents",
            "--base-url",
            "https://host/",
            "--version",
            "1",
            "--app",
            "app",
        ],
    ] {
        let output = run(&args).unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn cli_help_describes_the_pure_build_version_boundary() {
    let output = run(&["ios", "ota-documents", "--help"]).unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("schema-1 JSON"));
    assert!(help.contains("no files or tools"));
    assert!(help.contains("bundle build version, not the marketing version"));
    let help = run(&["--help"]).unwrap();
    assert!(String::from_utf8_lossy(&help.stdout).contains("ota-documents"));
}
