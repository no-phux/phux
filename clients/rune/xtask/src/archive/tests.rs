//! The Ubuntu archive rewrite (was `scripts/test_linux_provisioning.py`).

use std::os::unix::fs::PermissionsExt as _;

use super::*;

#[test]
fn regional_archives_normalize_in_every_source_format() {
    for region in ["us-east-2", "us-west-2", "eu-west-1", "ap-southeast-2"] {
        for scheme in ["http", "https"] {
            let uri = format!("{scheme}://{region}.ec2.archive.ubuntu.com/ubuntu");
            for source in [
                format!("{uri}/\tpriority:1\r\n"),
                format!("deb [arch=amd64 signed-by=/keys/ubuntu.gpg] {uri} noble main\n"),
                format!("deb-src {uri}/ noble universe\n"),
                format!("URIs: {uri}/ https://security.ubuntu.com/ubuntu/\n"),
            ] {
                assert_eq!(
                    canonical_archive(&source),
                    source.replace(&uri, CANONICAL),
                    "{source}"
                );
            }
        }
    }
}

#[test]
fn deb822_preserves_suites_components_architectures_and_signing_key() {
    let source = "Types: deb deb-src\n\
        URIs: http://us-east-2.ec2.archive.ubuntu.com/ubuntu/\n\
        Suites: noble noble-updates noble-backports noble-security\n\
        Components: main restricted universe multiverse\n\
        Architectures: amd64\n\
        Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n";
    assert_eq!(
        canonical_archive(source),
        source.replace(
            "http://us-east-2.ec2.archive.ubuntu.com/ubuntu/",
            "https://archive.ubuntu.com/ubuntu/"
        )
    );
}

#[test]
fn legacy_and_multiple_uri_fields_keep_their_options() {
    let source = "deb [arch=amd64 signed-by=/keys/ubuntu.gpg] https://us-east-2.ec2.archive.ubuntu.com/ubuntu noble main\n\
        deb-src http://us-east-2.ec2.archive.ubuntu.com/ubuntu/ noble universe\n\
        URIs: http://us-east-2.ec2.archive.ubuntu.com/ubuntu https://archive.ubuntu.com/ubuntu\n";
    let result = canonical_archive(source);
    assert!(!result.contains(".ec2.archive.ubuntu.com"));
    assert_eq!(
        result.matches("https://archive.ubuntu.com/ubuntu").count(),
        4
    );
    assert!(result.contains("[arch=amd64 signed-by=/keys/ubuntu.gpg]"));
    assert!(result.contains("deb-src https://archive.ubuntu.com/ubuntu/ noble universe"));
}

#[test]
fn arm_ports_other_sources_comments_and_lookalikes_are_unchanged() {
    let source = "URIs: http://ports.ubuntu.com/ubuntu-ports\n\
        URIs: https://security.ubuntu.com/ubuntu\n\
        URIs: http://azure.archive.ubuntu.com/ubuntu\n\
        deb https://packages.microsoft.com/repos/code stable main\n\
        # deb http://us-east-2.ec2.archive.ubuntu.com/ubuntu noble main\n\
        deb https://us-east-2.ec2.archive.ubuntu.com.evil/ubuntu noble main\n\
        deb https://us-east-2.ec2.archive.ubuntu.com/ubuntu-other noble main\n\
        deb https://user@us-east-2.ec2.archive.ubuntu.com/ubuntu noble main\n\
        deb https://us-east-2.ec2.archive.ubuntu.com:443/ubuntu noble main\n\
        deb https://example.com/http://us-east-2.ec2.archive.ubuntu.com/ubuntu noble main\n";
    assert_eq!(canonical_archive(source), source);
}

#[test]
fn regional_lookalikes_and_comments_are_not_rewritten() {
    let source = "# http://us-west-2.ec2.archive.ubuntu.com/ubuntu/\n  \
        # https://eu-west-1.ec2.archive.ubuntu.com/ubuntu/\n\
        https://us-west-2.ec2.archive.ubuntu.com.evil/ubuntu/\n\
        https://us-west-2.ec2.archive.ubuntu.com/ubuntu-other\n\
        https://user@us-west-2.ec2.archive.ubuntu.com/ubuntu/\n\
        https://us-west-2.ec2.archive.ubuntu.com:443/ubuntu/\n\
        https://example.com/http://us-west-2.ec2.archive.ubuntu.com/ubuntu/\n\
        https://not-a-region.ec2.archive.ubuntu.com/ubuntu/\n";
    assert_eq!(canonical_archive(source), source);
}

#[test]
fn configuration_handles_both_source_formats_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let includes = root.join("sources.list.d");
    std::fs::create_dir(&includes).unwrap();
    let paths = [
        root.join("apt-mirrors.txt"),
        root.join("sources.list"),
        includes.join("ubuntu.list"),
        includes.join("ubuntu.sources"),
    ];
    for source in &paths {
        std::fs::write(
            source,
            "URIs: http://us-west-2.ec2.archive.ubuntu.com/ubuntu\n",
        )
        .unwrap();
    }
    let ignored = includes.join("ubuntu.sources.save");
    std::fs::write(&ignored, "http://us-east-2.ec2.archive.ubuntu.com/ubuntu\n").unwrap();
    assert_eq!(configure_sources(root).unwrap().len(), 4);
    for source in &paths {
        assert_eq!(
            std::fs::read_to_string(source).unwrap(),
            "URIs: https://archive.ubuntu.com/ubuntu\n"
        );
    }
    assert!(
        std::fs::read_to_string(&ignored)
            .unwrap()
            .contains(".ec2.archive.ubuntu.com")
    );
    // Nothing to change: nothing written.
    for source in &paths {
        std::fs::set_permissions(source, std::fs::Permissions::from_mode(0o444)).unwrap();
    }
    assert!(configure_sources(root).unwrap().is_empty());
}

#[test]
fn mirror_file_keeps_priorities_fallbacks_and_source_indirection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = "# Preferred archives\r\n\
        http://us-west-2.ec2.archive.ubuntu.com/ubuntu/\tpriority:1\r\n\
        https://archive.ubuntu.com/ubuntu/\tpriority:2\r\n\
        https://security.ubuntu.com/ubuntu/\tpriority:3\r\n";
    std::fs::write(root.join("apt-mirrors.txt"), original).unwrap();
    std::fs::create_dir(root.join("sources.list.d")).unwrap();
    let source = root.join("sources.list.d/ubuntu.sources");
    let source_text = "URIs: mirror+file:/etc/apt/apt-mirrors.txt\n\
        Suites: noble noble-updates noble-security\n\
        Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n";
    std::fs::write(&source, source_text).unwrap();
    configure_sources(root).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("apt-mirrors.txt")).unwrap(),
        original.replace(
            "http://us-west-2.ec2.archive.ubuntu.com",
            "https://archive.ubuntu.com"
        )
    );
    assert_eq!(std::fs::read_to_string(&source).unwrap(), source_text);
}

#[test]
fn missing_legacy_file_is_normal_but_source_io_failures_are_not_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    configure_sources(root).unwrap();
    let legacy = root.join("sources.list");
    std::fs::write(
        &legacy,
        "deb http://us-east-2.ec2.archive.ubuntu.com/ubuntu noble main\n",
    )
    .unwrap();
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(configure_sources(root).is_err(), "unreadable");
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(configure_sources(root).is_err(), "unwritable");
}

/// Run the dependency step with stub tools and grep a fixture in place of
/// the runner's Ubuntu sources. Return its exit status and command log.
fn run_dependency_step(
    configure_status: i32,
    sources: &str,
    qualify: bool,
) -> (std::process::Output, Vec<String>) {
    let action =
        std::fs::read_to_string(crate::paths::repo().join(".github/actions/rune-host/action.yml"))
            .unwrap();
    let step = action
        .split_once("    - name: Linux build and qualification dependencies\n")
        .unwrap()
        .1;
    let step = step
        .split_once("\n    - ")
        .unwrap()
        .0
        .split_once("      run: |\n")
        .unwrap()
        .1;
    let command: Vec<&str> = step
        .lines()
        .map(|l| l.strip_prefix("        ").unwrap_or(l))
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fake = |name: &str, body: &str| {
        std::fs::write(root.join(name), format!("#!/bin/bash\n{body}")).unwrap();
        std::fs::set_permissions(root.join(name), std::fs::Permissions::from_mode(0o700)).unwrap();
    };
    fake(
        "sudo",
        "printf '%s\\n' \"$*\" >> \"$CALLS\"\nif [[ \"$1\" == */xtask ]]; then exit \"$CONFIGURE_STATUS\"; fi\n[[ \"$1\" == apt-get ]]\n",
    );
    fake("cargo", "printf 'cargo %s\\n' \"$*\" >> \"$CALLS\"\n");
    fake(
        "grep",
        "printf 'grep %s\\n' \"$*\" >> \"$CALLS\"\n/usr/bin/grep \"$1\" \"$2\" <<< \"$SOURCES\"\n",
    );
    fake("find", "echo /fixture/lvp_icd.json\n");
    let path = format!("{}:{}", root.display(), std::env::var("PATH").unwrap());
    let output = std::process::Command::new("bash")
        .args(["-euo", "pipefail", "-c", &command.join("\n")])
        .env("PATH", path)
        .env("CALLS", root.join("calls"))
        .env("GITHUB_ENV", root.join("env"))
        .env("CONFIGURE_STATUS", configure_status.to_string())
        .env("SOURCES", sources)
        .env("QUALIFY", if qualify { "true" } else { "false" })
        .output()
        .unwrap();
    let calls = std::fs::read_to_string(root.join("calls")).unwrap_or_default();
    (output, calls.lines().map(ToOwned::to_owned).collect())
}

const BUILD: &str =
    "cargo build --locked --quiet --manifest-path clients/rune/Cargo.toml --package xtask";
const CONFIGURE: &str = "clients/rune/target/debug/xtask configure-ubuntu-archive";
const SOURCE: &str =
    "grep -qi ^URIs:[[:space:]]*[^[:space:]] /etc/apt/sources.list.d/ubuntu.sources";
const APT: &str =
    "apt-get -o Dir::Etc::sourcelist=sources.list.d/ubuntu.sources -o Dir::Etc::sourceparts=-";
const BASE: &str = "build-essential pkg-config mold libxkbcommon-dev libwayland-dev libxkbcommon-x11-0 mesa-vulkan-drivers";

#[test]
fn action_normalizes_before_update_and_keeps_every_install_argument() {
    let (result, calls) =
        run_dependency_step(0, "URIs: mirror+file:/etc/apt/apt-mirrors.txt", true);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let install = format!(
        "{APT} install -y {BASE} xvfb xauth weston sway wtype wl-clipboard grim jq fcitx5 fcitx5-chinese-addons dbus"
    );
    let update = format!("{APT} update --error-on=any");
    assert_eq!(calls, [BUILD, CONFIGURE, SOURCE, &update, &install]);
}

#[test]
fn action_stops_before_apt_if_normalization_fails() {
    let (result, calls) = run_dependency_step(1, "", true);
    assert!(!result.status.success());
    assert_eq!(calls, [BUILD, CONFIGURE]);

    let (result, calls) = run_dependency_step(0, "# URIs: disabled\nURIs:   ", true);
    assert!(!result.status.success());
    assert_eq!(calls, [BUILD, CONFIGURE, SOURCE]);
}

#[test]
fn fast_path_installs_no_compositor_or_ime() {
    let (result, calls) =
        run_dependency_step(0, "URIs: http://ports.ubuntu.com/ubuntu-ports", false);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let update = format!("{APT} update --error-on=any");
    let install = format!("{APT} install -y {BASE}");
    assert_eq!(calls, [BUILD, CONFIGURE, SOURCE, &update, &install]);
}
