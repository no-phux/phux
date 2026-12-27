//! Where the running `phux` came from, decided from the symlink-resolved path
//! of the running executable. `phux update` overwrites only a layout it
//! positively recognizes; anything else is refused. Detection is a pure
//! function of a [`Probe`], checked most-specific first (`/usr/local/bin` is
//! both a direct-release location and a Homebrew symlink location; resolving
//! the link into the Cellar separates them).

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// The default Nix store prefix, overridable through `NIX_STORE`.
const DEFAULT_NIX_STORE: &str = "/nix/store";

/// The marker file every `NixOS` system carries; its absence means a Nix
/// install on a non-NixOS host (a profile or home-manager install), which has
/// a different update command.
const NIXOS_MARKER: &str = "/etc/NIXOS";

/// Linuxbrew's default prefix. macOS Homebrew is recognized by its `Cellar`
/// component, which also covers a relocated `HOMEBREW_PREFIX`.
const LINUXBREW_PREFIX: &str = "/home/linuxbrew/.linuxbrew";

/// pacman's local package database; its presence marks an Arch-family host,
/// where `/usr/bin/phux` came from a package (`phux-bin`).
const PACMAN_DB: &str = "/var/lib/pacman/local";

/// How `phux` was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallSource {
    /// A GitHub release tarball, unpacked into a recognized bin directory by
    /// the curl installer or by hand. The one layout `phux update` writes to.
    DirectRelease,
    /// Homebrew (or Linuxbrew): the resolved path lives inside a Cellar.
    Homebrew,
    /// `cargo install` into `$CARGO_HOME/bin`.
    Cargo,
    /// A mise install under `<mise-data>/installs/<tool-id>/<version>/`.
    Mise,
    /// A `/nix/store` path — read-only by construction.
    Nix,
    /// `/usr/bin` on an Arch-family host: pacman owns the files.
    Pacman,
    /// A `.deb` from phux's apt repository (docs/install.md).
    Apt,
    /// An `.rpm` from phux's dnf repository.
    Dnf,
    /// Anything else. Refused rather than overwritten.
    Unknown,
}

impl InstallSource {
    /// The stable `--json` token (frozen by ADR-0071).
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::DirectRelease => "direct-release",
            Self::Homebrew => "homebrew",
            Self::Cargo => "cargo",
            Self::Mise => "mise",
            Self::Nix => "nix",
            Self::Pacman => "pacman",
            Self::Apt => "apt",
            Self::Dnf => "dnf",
            Self::Unknown => "unknown",
        }
    }

    /// Whether `phux update` may replace files at this install's path.
    pub(crate) const fn is_mutable(self) -> bool {
        matches!(self, Self::DirectRelease)
    }
}

/// Why an install was classified [`InstallSource::Unknown`], so the refusal
/// can say something more useful than "unrecognized".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnknownReason {
    /// The path looks like a cargo build directory (`…/target/{debug,release}`),
    /// i.e. a checkout the user builds themselves.
    BuildDirectory,
    /// No positive evidence for any recognized layout.
    Unrecognized,
}

/// One resolved install: the source, the executable it was decided from, and
/// the reason when that source is [`InstallSource::Unknown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Install {
    /// The classification.
    pub(crate) source: InstallSource,
    /// The symlink-resolved path of the running executable.
    pub(crate) executable: PathBuf,
    /// Set when `source` is [`InstallSource::Nix`] and the host is `NixOS`,
    /// which changes the update command from `nix profile upgrade` to a
    /// system rebuild.
    pub(crate) nixos: bool,
    /// Set when `source` is [`InstallSource::Unknown`].
    pub(crate) unknown_reason: Option<UnknownReason>,
}

impl Install {
    /// The directory the binaries live in, when there is one.
    pub(crate) fn bin_dir(&self) -> Option<&Path> {
        self.executable.parent()
    }

    /// The exact native command that updates this install, or `None` when
    /// `phux update` handles it itself.
    pub(crate) fn native_command(&self) -> Option<String> {
        match self.source {
            InstallSource::DirectRelease | InstallSource::Unknown => None,
            InstallSource::Homebrew => Some("brew upgrade no-phux/tap/phux".to_owned()),
            InstallSource::Pacman => Some("sudo pacman -Syu".to_owned()),
            InstallSource::Apt => {
                Some("sudo apt update && sudo apt install --only-upgrade phux".to_owned())
            }
            InstallSource::Dnf => Some("sudo dnf upgrade phux".to_owned()),
            InstallSource::Cargo => Some(
                "from a phux checkout, with its terminal UI and its page for a browser:\n  \
                 export PHUX_BLOOD_CLIENT=\"$PWD/target/blood/release/bphux\" PHUX_WEB_PAGE=\"$PWD/target/blood/web\"\n  \
                 nix develop -c bun tools/main.ts blood-client ~/.cache/phux/blood \"$PHUX_BLOOD_CLIENT\"\n  \
                 nix develop -c bun tools/main.ts web-app build \"$PHUX_WEB_PAGE\"\n  \
                 nix develop -c cargo install --locked --path crates/phux"
                    .to_owned(),
            ),
            InstallSource::Mise => Some(
                if mise_tool_id(&self.executable) == Some("github-no-phux-phux") {
                    "mise upgrade github:no-phux/phux".to_owned()
                } else {
                    "mise upgrade phux".to_owned()
                },
            ),
            InstallSource::Nix => Some(if self.nixos {
                "update the flake input that provides phux, then rebuild:\n  \
                 nix flake update phux\n  \
                 sudo nixos-rebuild switch"
                    .to_owned()
            } else {
                "nix profile upgrade phux\n\
                 (home-manager installs: update the input, then `home-manager switch`)"
                    .to_owned()
            }),
        }
    }
}

/// Everything [`detect`] reads, gathered up front so the decision itself is
/// pure and every arm is reachable from a test.
#[derive(Debug, Clone, Default)]
pub(crate) struct Probe {
    /// The running executable, symlinks already resolved.
    pub(crate) executable: PathBuf,
    /// `$HOME`.
    pub(crate) home: Option<PathBuf>,
    /// `$CARGO_HOME`, if set; otherwise `$HOME/.cargo` is assumed.
    pub(crate) cargo_home: Option<PathBuf>,
    /// `$PHUX_INSTALL_DIR` — the curl installer's override, which is the only
    /// way a direct-release install lands somewhere unusual on purpose.
    pub(crate) install_dir: Option<PathBuf>,
    /// `$NIX_STORE`, if set; otherwise `/nix/store`.
    pub(crate) nix_store: Option<PathBuf>,
    /// `$HOMEBREW_PREFIX`, if set.
    pub(crate) homebrew_prefix: Option<PathBuf>,
    /// `$MISE_DATA_DIR`, or `$XDG_DATA_HOME/mise`, if set; otherwise
    /// `$HOME/.local/share/mise` is assumed.
    pub(crate) mise_data_dir: Option<PathBuf>,
    /// Whether `/etc/NIXOS` exists.
    pub(crate) nixos: bool,
    /// Whether pacman's local package database exists.
    pub(crate) pacman: bool,
    /// Apt or Dnf when dpkg or rpm owns the executable.
    pub(crate) system_package: Option<InstallSource>,
}

impl Probe {
    /// Read a [`Probe`] from the live process. Classifying the resolved target,
    /// not the symlink, is what keeps `phux update` from overwriting a link and
    /// orphaning the real binary.
    pub(crate) fn from_process() -> std::io::Result<Self> {
        let raw = std::env::current_exe()?;
        // An unresolvable path stays as is and falls through to `Unknown`.
        let executable = resolved(raw);
        let directory = |name| std::env::var_os(name).map(|dir| resolved(PathBuf::from(dir)));
        Ok(Self {
            home: directory("HOME"),
            cargo_home: std::env::var_os("CARGO_HOME").map(PathBuf::from),
            install_dir: directory("PHUX_INSTALL_DIR"),
            nix_store: std::env::var_os("NIX_STORE").map(PathBuf::from),
            homebrew_prefix: std::env::var_os("HOMEBREW_PREFIX").map(PathBuf::from),
            mise_data_dir: std::env::var_os("MISE_DATA_DIR")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("XDG_DATA_HOME").map(|dir| PathBuf::from(dir).join("mise"))
                }),
            nixos: Path::new(NIXOS_MARKER).exists(),
            pacman: Path::new(PACMAN_DB).exists(),
            system_package: system_owner(&executable),
            executable,
        })
    }
}

/// Compared with a resolved executable, so a folder reached through a symlink
/// (`/tmp` on macOS, a linked home) has to be resolved too.
fn resolved(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// Apt or Dnf when dpkg or rpm owns `executable`. Only `/usr/bin` is asked
/// about: nothing but a package puts phux there.
fn system_owner(executable: &Path) -> Option<InstallSource> {
    if !is_child_of(executable, Some(Path::new("/usr/bin"))) {
        return None;
    }
    [
        ("dpkg-query", "-S", InstallSource::Apt),
        ("rpm", "-qf", InstallSource::Dnf),
    ]
    .into_iter()
    .find(|(tool, flag, _)| {
        Command::new(tool)
            .arg(flag)
            .arg(executable)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
    .map(|(_, _, source)| source)
}

/// Classify `probe`'s executable. Pure; see the module docs for the ordering
/// rationale.
pub(crate) fn detect(probe: &Probe) -> Install {
    let exe = probe.executable.clone();
    let source = classify(probe);
    let unknown_reason = if source == InstallSource::Unknown {
        Some(if looks_like_build_directory(&exe) {
            UnknownReason::BuildDirectory
        } else {
            UnknownReason::Unrecognized
        })
    } else {
        None
    };
    Install {
        source,
        executable: exe,
        nixos: probe.nixos,
        unknown_reason,
    }
}

/// The classification ladder, most specific first.
fn classify(probe: &Probe) -> InstallSource {
    let exe = probe.executable.as_path();

    // 1. Nix store, before any prefix a store path could also sit under.
    let store = probe
        .nix_store
        .clone()
        .unwrap_or_else(|| PathBuf::from(DEFAULT_NIX_STORE));
    if exe.starts_with(&store) {
        return InstallSource::Nix;
    }

    // 2. Homebrew: the Cellar component, or a known prefix.
    if has_component(exe, "Cellar")
        || probe
            .homebrew_prefix
            .as_ref()
            .is_some_and(|prefix| exe.starts_with(prefix))
        || exe.starts_with(LINUXBREW_PREFIX)
    {
        return InstallSource::Homebrew;
    }

    // 3. Cargo's bin directory.
    let cargo_bin = probe
        .cargo_home
        .clone()
        .or_else(|| probe.home.as_ref().map(|home| home.join(".cargo")))
        .map(|root| root.join("bin"));
    if is_child_of(exe, cargo_bin.as_deref()) {
        return InstallSource::Cargo;
    }

    // 4. Mise: under the mise data dir's installs, or any mise installs shape.
    if is_mise_install(probe) {
        return InstallSource::Mise;
    }

    // 5. Direct release: `$PHUX_INSTALL_DIR` plus the documented locations.
    if direct_release_dirs(probe)
        .iter()
        .any(|dir| is_child_of(exe, Some(dir)))
    {
        return InstallSource::DirectRelease;
    }

    // 6. A distro package on an Arch-family host. Other distros' `/usr/bin`
    // stays `Unknown` until one ships a phux package.
    if probe.pacman && is_child_of(exe, Some(Path::new("/usr/bin"))) {
        return InstallSource::Pacman;
    }
    // 7. A package from phux's apt or dnf repository.
    if let Some(source) = probe.system_package {
        return source;
    }

    InstallSource::Unknown
}

/// The recognized direct-release bin directories, in precedence order.
fn direct_release_dirs(probe: &Probe) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = probe.install_dir.clone() {
        dirs.push(dir);
    }
    if let Some(home) = probe.home.as_ref() {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join("bin"));
    }
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.push(PathBuf::from("/opt/phux/bin"));
    dirs
}

/// Whether `probe`'s executable lives in a mise installs store: under the
/// configured data dir, or at any `…/mise/installs/<tool-id>/<version>/<file>`
/// path. A mise shim canonicalizes to the installs path, so only the resolved
/// target is checked.
fn is_mise_install(probe: &Probe) -> bool {
    let data_dir = probe.mise_data_dir.clone().or_else(|| {
        probe
            .home
            .as_ref()
            .map(|home| home.join(".local").join("share").join("mise"))
    });
    if let Some(data_dir) = data_dir {
        let installs = data_dir.join("installs");
        if let Ok(relative) = probe.executable.strip_prefix(&installs)
            && is_tool_version_file(relative)
        {
            return true;
        }
    }
    let parts: Vec<_> = probe
        .executable
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    parts
        .windows(5)
        .any(|window| window[0] == OsStr::new("mise") && window[1] == OsStr::new("installs"))
}

/// Whether `relative` has exactly `<tool-id>/<version>/<file>` normal
/// components.
fn is_tool_version_file(relative: &Path) -> bool {
    let components: Vec<_> = relative.components().collect();
    components.len() == 3
        && components
            .iter()
            .all(|component| matches!(component, Component::Normal(_)))
}

/// The mise tool id in a `…/installs/<tool-id>/<version>/<file>` path.
fn mise_tool_id(path: &Path) -> Option<&str> {
    let mut components = path.components().filter_map(|component| match component {
        Component::Normal(part) => part.to_str(),
        _ => None,
    });
    while let Some(component) = components.next() {
        if component == "installs" {
            return components.next();
        }
    }
    None
}

/// Whether `path`'s immediate parent is `dir`.
fn is_child_of(path: &Path, dir: Option<&Path>) -> bool {
    match (path.parent(), dir) {
        (Some(parent), Some(dir)) => parent == dir,
        _ => false,
    }
}

/// Whether any normal component of `path` is exactly `name`.
fn has_component(path: &Path, name: &str) -> bool {
    path.components().any(|component| match component {
        Component::Normal(part) => part == name,
        _ => false,
    })
}

/// Whether `path` looks like it came out of `cargo build` in a checkout —
/// `…/target/debug/phux` or `…/target/release/phux`, including the
/// `--target <triple>` layout.
fn looks_like_build_directory(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let profile = parent.file_name().and_then(|name| name.to_str());
    if !matches!(profile, Some("debug" | "release")) {
        return false;
    }
    has_component(path, "target")
}

#[cfg(test)]
mod tests;
