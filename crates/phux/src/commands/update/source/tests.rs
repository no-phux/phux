//! Which installer owns an executable, by where it lies.

use std::path::PathBuf;

use super::{InstallSource, Probe, UnknownReason, detect, resolved};

/// A probe for a plausible Linux/macOS user with nothing unusual set.
fn probe(exe: &str) -> Probe {
    Probe {
        executable: PathBuf::from(exe),
        home: Some(PathBuf::from("/home/ada")),
        ..Probe::default()
    }
}

#[test]
fn direct_release_is_recognized_in_every_documented_bin_dir() {
    for path in [
        "/home/ada/.local/bin/phux",
        "/home/ada/bin/phux",
        "/usr/local/bin/phux",
        "/opt/phux/bin/phux",
    ] {
        let install = detect(&probe(path));
        assert_eq!(
            install.source,
            InstallSource::DirectRelease,
            "{path} should be a direct-release install"
        );
        assert!(install.source.is_mutable());
        assert!(install.native_command().is_none());
    }
}

#[test]
fn an_install_dir_behind_a_symlink_is_recognized_and_its_neighbor_is_not() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let real = root.path().join("real");
    std::fs::create_dir_all(real.join("bin"))?;
    std::fs::create_dir_all(real.join("other"))?;
    let link = root.path().join("link");
    std::os::unix::fs::symlink(&real, &link)?;
    let source = |folder: &str| {
        detect(&Probe {
            executable: resolved(real.join(folder)).join("phux"),
            install_dir: Some(resolved(link.join("bin"))),
            ..Probe::default()
        })
        .source
    };
    assert_eq!(source("bin"), InstallSource::DirectRelease);
    assert_eq!(source("other"), InstallSource::Unknown);
    Ok(())
}

#[test]
fn phux_install_dir_extends_the_direct_release_allowlist() {
    let mut probe = probe("/srv/tools/phux");
    assert_eq!(detect(&probe).source, InstallSource::Unknown);
    probe.install_dir = Some(PathBuf::from("/srv/tools"));
    assert_eq!(detect(&probe).source, InstallSource::DirectRelease);
}

#[test]
fn homebrew_is_recognized_by_its_cellar_on_every_prefix() {
    for path in [
        "/opt/homebrew/Cellar/phux/0.12.1/bin/phux",
        "/usr/local/Cellar/phux/0.12.1/bin/phux",
        "/home/linuxbrew/.linuxbrew/Cellar/phux/0.12.1/bin/phux",
    ] {
        let install = detect(&probe(path));
        assert_eq!(install.source, InstallSource::Homebrew, "{path}");
        assert!(!install.source.is_mutable());
        assert_eq!(
            install.native_command().as_deref(),
            Some("brew upgrade no-phux/tap/phux")
        );
    }
}

#[test]
fn a_relocated_homebrew_prefix_is_still_homebrew() {
    let mut probe = probe("/data/brew/bin/phux");
    probe.homebrew_prefix = Some(PathBuf::from("/data/brew"));
    assert_eq!(detect(&probe).source, InstallSource::Homebrew);
}

#[test]
fn cargo_bin_is_recognized_through_home_and_cargo_home() {
    let install = detect(&probe("/home/ada/.cargo/bin/phux"));
    assert_eq!(install.source, InstallSource::Cargo);
    assert!(!install.source.is_mutable());
    let native = install.native_command().unwrap_or_default();
    assert!(native.contains("and what runs goes on:\n"), "{native}");
    assert!(native.ends_with("| sh -s -- --install-dir /home/ada/.cargo/bin"));

    let mut relocated = probe("/opt/cargo/bin/phux");
    relocated.cargo_home = Some(PathBuf::from("/opt/cargo"));
    let install = detect(&relocated);
    assert_eq!(install.source, InstallSource::Cargo);
    let native = install.native_command().unwrap_or_default();
    assert!(native.ends_with("--install-dir /opt/cargo/bin"), "{native}");
}

#[test]
fn mise_installs_are_recognized_by_data_dir_and_path_shape() {
    let install = detect(&probe(
        "/home/ada/.local/share/mise/installs/github-no-phux-phux/0.86.0/phux",
    ));
    assert_eq!(install.source, InstallSource::Mise);
    assert!(!install.source.is_mutable());
    assert_eq!(
        install.native_command().as_deref(),
        Some("mise upgrade github:no-phux/phux")
    );

    let mut relocated = probe("/srv/mise/installs/github-no-phux-phux/1.2.3/phux");
    relocated.mise_data_dir = Some(PathBuf::from("/srv/mise"));
    let install = detect(&relocated);
    assert_eq!(install.source, InstallSource::Mise);
    assert_eq!(
        install.native_command().as_deref(),
        Some("mise upgrade github:no-phux/phux")
    );

    let shaped = detect(&probe("/data/tools/mise/installs/phux/2.0.0/phux"));
    assert_eq!(shaped.source, InstallSource::Mise);
    assert_eq!(
        shaped.native_command().as_deref(),
        Some("mise upgrade phux")
    );

    let direct = detect(&probe("/home/ada/.local/bin/phux"));
    assert_eq!(direct.source, InstallSource::DirectRelease);
    let unknown = detect(&probe("/srv/strange/phux"));
    assert_eq!(unknown.source, InstallSource::Unknown);
}

#[test]
fn nix_store_paths_are_never_mutable_and_name_the_right_rebuild() {
    let mut probe = probe("/nix/store/abc123-phux-0.12.1/bin/phux");
    let install = detect(&probe);
    assert_eq!(install.source, InstallSource::Nix);
    assert!(!install.source.is_mutable());
    let profile = install.native_command().unwrap_or_default();
    assert!(profile.contains("nix profile upgrade phux"), "{profile}");

    probe.nixos = true;
    let system = detect(&probe).native_command().unwrap_or_default();
    assert!(system.contains("nixos-rebuild switch"), "{system}");
    assert!(system.contains("nix flake update"), "{system}");
}

#[test]
fn a_relocated_nix_store_is_still_nix() {
    let mut probe = probe("/data/nix/store/abc-phux/bin/phux");
    probe.nix_store = Some(PathBuf::from("/data/nix/store"));
    assert_eq!(detect(&probe).source, InstallSource::Nix);
}

#[test]
fn unknown_locations_fail_safe_rather_than_defaulting_to_direct_release() {
    let install = detect(&probe("/usr/bin/phux"));
    assert_eq!(install.source, InstallSource::Unknown);
    assert!(!install.source.is_mutable());
    assert_eq!(install.unknown_reason, Some(UnknownReason::Unrecognized));
    assert!(install.native_command().is_none());
}

#[test]
fn an_apt_or_dnf_package_names_its_package_manager() {
    for (source, command) in [
        (InstallSource::Apt, "sudo apt install --only-upgrade phux"),
        (InstallSource::Dnf, "sudo dnf upgrade phux"),
    ] {
        let mut probe = probe("/usr/bin/phux");
        probe.system_package = Some(source);
        let install = detect(&probe);
        assert_eq!(install.source, source);
        assert!(!install.source.is_mutable());
        let native = install.native_command().unwrap_or_default();
        assert!(native.contains(command), "{native}");
    }
}

#[test]
fn usr_bin_on_an_arch_host_is_pacman_managed() {
    let mut probe = probe("/usr/bin/phux");
    probe.pacman = true;
    let install = detect(&probe);
    assert_eq!(install.source, InstallSource::Pacman);
    assert!(!install.source.is_mutable());
    assert_eq!(
        install.native_command().as_deref(),
        Some("sudo pacman -Syu")
    );

    // pacman being present does not claim the user's own directories.
    let mut local = probe;
    local.executable = PathBuf::from("/home/ada/.local/bin/phux");
    assert_eq!(detect(&local).source, InstallSource::DirectRelease);
}

#[test]
fn a_checkout_build_directory_says_so() {
    for path in [
        "/home/ada/src/phux/target/debug/phux",
        "/home/ada/src/phux/target/aarch64-apple-darwin/release/phux",
    ] {
        let install = detect(&probe(path));
        assert_eq!(install.source, InstallSource::Unknown, "{path}");
        assert_eq!(
            install.unknown_reason,
            Some(UnknownReason::BuildDirectory),
            "{path}"
        );
    }
}

/// A Nix store path under a Homebrew-looking prefix must still classify
/// as Nix: the ladder checks the read-only store first.
#[test]
fn nix_wins_over_the_other_arms() {
    let mut probe = probe("/nix/store/abc-phux/Cellar/phux/bin/phux");
    probe.homebrew_prefix = Some(PathBuf::from("/nix"));
    assert_eq!(detect(&probe).source, InstallSource::Nix);
}

#[test]
fn source_tokens_are_the_frozen_vocabulary() {
    assert_eq!(InstallSource::DirectRelease.as_str(), "direct-release");
    assert_eq!(InstallSource::Homebrew.as_str(), "homebrew");
    assert_eq!(InstallSource::Cargo.as_str(), "cargo");
    assert_eq!(InstallSource::Mise.as_str(), "mise");
    assert_eq!(InstallSource::Nix.as_str(), "nix");
    assert_eq!(InstallSource::Pacman.as_str(), "pacman");
    assert_eq!(InstallSource::Apt.as_str(), "apt");
    assert_eq!(InstallSource::Dnf.as_str(), "dnf");
    assert_eq!(InstallSource::Unknown.as_str(), "unknown");
}
