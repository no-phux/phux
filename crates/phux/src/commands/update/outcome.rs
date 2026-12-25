//! Refusals, effects, handoff, and how an update reports what it did.

use super::desktop::Desktop;
use super::{
    Asset, Build, Channel, DOCUMENT_SCHEMA_VERSION, Entry, Install, InstallSource, PathBuf, Plan,
    ReleaseSource, UnknownReason, UpdateError, Version, VersionChange, codes, current_protocol,
    shared,
};

/// Why `phux update` will not perform an update itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// A Nix store path. Read-only by construction.
    ImmutableStore,
    /// Homebrew, Cargo, mise, pacman, apt or dnf owns these files.
    PackageManaged,
    /// No recognized layout. Refused rather than overwritten.
    UnknownSource,
}

impl Refusal {
    /// The refusal, if any, implied by an install's source.
    pub(super) const fn of(source: InstallSource) -> Option<Self> {
        match source {
            InstallSource::DirectRelease => None,
            InstallSource::Nix => Some(Self::ImmutableStore),
            InstallSource::Homebrew
            | InstallSource::Cargo
            | InstallSource::Mise
            | InstallSource::Pacman
            | InstallSource::Apt
            | InstallSource::Dnf => Some(Self::PackageManaged),
            InstallSource::Unknown => Some(Self::UnknownSource),
        }
    }

    /// The stable `--json` error code.
    pub(super) const fn code(self) -> &'static str {
        match self {
            Self::ImmutableStore => codes::UPDATE_IMMUTABLE_STORE,
            Self::PackageManaged => codes::UPDATE_PACKAGE_MANAGED,
            Self::UnknownSource => codes::UPDATE_SOURCE_UNSUPPORTED,
        }
    }

    /// The refusal message for `install`.
    pub(super) fn message(self, install: &Install) -> String {
        let path = install.executable.display();
        match self {
            Self::ImmutableStore => {
                format!("{path} is a read-only Nix store path; phux will not modify it")
            }
            Self::PackageManaged => format!(
                "{path} is managed by {}; phux will not modify files another \
                 package manager owns",
                install.source.as_str()
            ),
            Self::UnknownSource => format!(
                "{path} is not a recognized phux install location, so phux \
                 will not overwrite it"
            ),
        }
    }

    /// The remedy: the exact native command, or the way to get to a layout
    /// `phux update` can maintain.
    pub(super) fn remedy(install: &Install) -> String {
        install.native_command().unwrap_or_else(|| {
            let mut remedy = String::from(
                "phux updates installs under $PHUX_INSTALL_DIR, ~/.local/bin, ~/bin, \
                 /usr/local/bin, or /opt/phux/bin.",
            );
            if install.unknown_reason == Some(UnknownReason::BuildDirectory) {
                remedy.push_str(
                    "\nThis looks like a build directory; rebuild the checkout instead \
                     (`just install-dev`).",
                );
            } else {
                remedy.push_str(
                    "\nReinstall into one of those with the curl installer in \
                     docs/install.md, or set PHUX_INSTALL_DIR to this directory.",
                );
            }
            remedy
        })
    }
}

/// The side effects `phux update` performs, gathered behind one value so tests
/// substitute every one of them (no test performs a real download).
pub(crate) struct UpdateEnv<'a> {
    /// Where release metadata and artifacts come from.
    pub(crate) releases: &'a dyn ReleaseSource,
    /// The live-server handoff — `phux upgrade`'s primitive, injected so the
    /// install path can be exercised without a server.
    pub(crate) handoff: &'a dyn Fn() -> Handoff,
    /// Told each [`Phase`](super::progress::Phase) as it starts.
    pub(crate) progress: &'a dyn Fn(super::progress::Phase),
    /// The install this run operates on.
    pub(crate) install: Install,
    /// The minisign public keys a release checksum must be signed by:
    /// [`signature::RELEASE_KEYS`] outside tests.
    pub(crate) release_keys: &'a [&'a str],
    /// Where a macOS release's `phux Server.app` is installed
    /// (`phux_config::server_bundle::root`); `None` skips it.
    pub(crate) server_bundle: Option<std::path::PathBuf>,
    /// The installed Phux Blood, which follows the CLI; `None` without one.
    pub(crate) desktop: Option<std::path::PathBuf>,
}

/// How the live-server handoff went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Handoff {
    /// The server acked and is re-execing; panes survive.
    Upgrading,
    /// No server was running, so there was nothing to hand off.
    NoServer,
    /// The server refused.
    Refused(String),
    /// The handoff was not attempted (`--no-restart`).
    Skipped,
    /// The handoff failed for a transport reason.
    Failed(String),
}

impl Handoff {
    /// The stable `--json` token.
    pub(super) const fn as_str(&self) -> &'static str {
        match self {
            Self::Upgrading => "upgrading",
            Self::NoServer => "no_server",
            Self::Refused(_) => "refused",
            Self::Skipped => "skipped",
            Self::Failed(_) => "failed",
        }
    }

    /// The human detail, when there is one.
    pub(super) fn detail(&self) -> Option<&str> {
        match self {
            Self::Refused(message) | Self::Failed(message) => Some(message),
            _ => None,
        }
    }
}

/// What actually happened, as reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// `--check`: nothing was touched.
    Checked,
    /// Already on the target release; nothing to do.
    UpToDate,
    /// `--dry-run`: downloaded and verified, installed nothing.
    Planned,
    /// Binaries replaced.
    Installed,
    /// Previous binaries restored.
    RolledBack,
}

impl Action {
    /// The stable `--json` token.
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::UpToDate => "up-to-date",
            Self::Planned => "planned",
            Self::Installed => "installed",
            Self::RolledBack => "rolled-back",
        }
    }
}

/// One completed run, ready to render as prose or JSON.
#[derive(Debug, Clone)]
pub(crate) struct Outcome {
    /// What happened.
    pub(crate) action: Action,
    /// The decision this run was made from.
    pub(crate) plan: Plan,
    /// The tarball, once one was resolved.
    pub(crate) artifact: Option<Asset>,
    /// The verified SHA-256, once the download was checked.
    pub(crate) digest: Option<String>,
    /// The binaries that changed.
    pub(crate) binaries: Vec<String>,
    /// Where the previous binaries were saved.
    pub(crate) backup: Option<PathBuf>,
    /// How the live-server handoff went.
    pub(crate) handoff: Option<Handoff>,
    /// What became of the desktop app, when one is installed.
    pub(crate) desktop: Option<Desktop>,
}

impl Outcome {
    /// The stable machine document.
    pub(crate) fn document(&self) -> serde_json::Value {
        let install = &self.plan.install;
        serde_json::json!({
            "schema_version": DOCUMENT_SCHEMA_VERSION,
            "action": self.action.as_str(),
            "channel": self.plan.channel.as_str(),
            "current_version": self.plan.current.to_string(),
            "current_sha": self.plan.installed.commit(),
            "current_label": self.current_label(),
            "target_label": self.target_label(),
            "from": self.current_label(),
            "to": self.installed_label(),
            "latest_version": self.plan.latest_tag(),
            "latest_sha": self.plan.latest_sha(),
            "target_version": self.plan.target.tag(),
            "update_available": self.plan.update_available(),
            "install": {
                "source": install.source.as_str(),
                "executable": install.executable.display().to_string(),
                "mutable": install.source.is_mutable(),
                "native_command": install.native_command(),
            },
            "platform": {
                "target": self.plan.host_target,
            },
            "protocol": {
                "current": current_protocol(),
                "target": self.plan.vouched().map(|entry| &entry.protocol),
            },
            "artifact": self.artifact.as_ref().map(|artifact| serde_json::json!({
                "archive": artifact.name,
                "archive_url": artifact.url,
                "checksum_url": artifact.sidecar_url(),
                "signature_url": artifact.signature_url(),
                "sha256": self.digest,
            })),
            "binaries": self.binaries,
            "backup": self.backup.as_ref().map(|path| path.display().to_string()),
            "server_handoff": self.handoff.as_ref().map(|handoff| serde_json::json!({
                "result": handoff.as_str(),
                "detail": handoff.detail(),
            })),
            "desktop": self.desktop.as_ref().map(Desktop::document),
        })
    }

    /// The human view, one line per fact.
    pub(crate) fn lines(&self) -> Vec<String> {
        let install = &self.plan.install;
        let mut lines = vec![
            format!("current:  {}", self.current_label()),
            format!("latest:   {}", self.latest_label()),
            format!("channel:  {}", self.plan.channel.as_str()),
            format!(
                "source:   {} ({})",
                install.source.as_str(),
                install.executable.display()
            ),
        ];
        lines.extend(self.action_lines());
        if let Some(handoff) = self.handoff.as_ref() {
            lines.push(handoff_line(handoff));
        }
        lines.extend(self.desktop.as_ref().and_then(Desktop::line));
        lines
    }

    fn current_label(&self) -> String {
        self.plan.installed.label(self.plan.current)
    }

    fn latest_label(&self) -> String {
        self.plan.latest.as_ref().map_or_else(
            || "not checked".to_owned(),
            |entry| published_label(&entry.build, Some(entry.version)),
        )
    }

    /// What is installed once this run is done: the target when binaries
    /// changed, the current build otherwise.
    fn installed_label(&self) -> String {
        match self.action {
            Action::Installed | Action::RolledBack => self.target_label(),
            Action::Checked | Action::UpToDate | Action::Planned => self.current_label(),
        }
    }

    fn target_label(&self) -> String {
        let plan = &self.plan;
        let version = plan
            .restored_version
            .or_else(|| plan.vouched().map(|entry| entry.version));
        published_label(&plan.target, version)
    }

    pub(super) fn action_lines(&self) -> Vec<String> {
        let target = self.target_label();
        match self.action {
            Action::Checked => checked_lines(self),
            Action::UpToDate => vec![format!("already on {target}")],
            Action::Planned => {
                let mut lines = Vec::new();
                if let Some(artifact) = self.artifact.as_ref() {
                    lines.push(format!("verified: {}", artifact.name));
                }
                if let Some(digest) = self.digest.as_ref() {
                    lines.push(format!("sha256:   {digest}"));
                }
                lines.push(format!(
                    "dry run: would install {target} and replace {}",
                    self.binaries.join(", ")
                ));
                lines
            }
            Action::Installed => installed_lines(self),
            Action::RolledBack => vec![format!(
                "rolled back {} -> {target}: {}",
                self.current_label(),
                self.binaries.join(", ")
            )],
        }
    }
}

/// A release by its tag; a commit with the version it is a build of, when
/// that is known.
fn published_label(build: &Build, version: Option<Version>) -> String {
    version
        .filter(|_| build.commit().is_some())
        .map_or_else(|| build.tag(), |version| build.label(version))
}

fn check_summary(outcome: &Outcome) -> String {
    let plan = &outcome.plan;
    let current = outcome.current_label();
    let target = outcome.target_label();
    match plan.change {
        VersionChange::Same if plan.pinned => format!("already on the requested release {target}"),
        VersionChange::Same => "already on the latest release".to_owned(),
        VersionChange::Other if plan.pinned => {
            format!("requested downgrade: {current} -> {target}")
        }
        VersionChange::Other => format!("{target} is older than {current}; not downgrading"),
        VersionChange::Upgrade if plan.installed.channel() != plan.target.channel() => {
            format!("channel switch: {current} -> {target}")
        }
        VersionChange::Upgrade => format!("an update is available: {current} -> {target}"),
    }
}

fn checked_lines(outcome: &Outcome) -> Vec<String> {
    let plan = &outcome.plan;
    let install = &plan.install;
    let mut lines = vec![check_summary(outcome)];
    if let Some(refusal) = Refusal::of(install.source) {
        lines.push(refusal.message(install));
        lines.extend(
            Refusal::remedy(install)
                .lines()
                .map(|line| format!("  {line}")),
        );
        return lines;
    }
    if plan.update_available() || (plan.pinned && plan.changes_version()) {
        let channel = plan.channel.as_str();
        let pin = if plan.pinned {
            format!(" --version {}", plan.target.tag())
        } else {
            String::new()
        };
        lines.push(format!(
            "run `phux update --channel {channel}{pin}` to install it"
        ));
    }
    lines.push(switch_line());
    lines
}

/// The check report names both rail switches (a legend, not a per-rail hint,
/// because `--check --channel next` can run on a stable install).
pub(super) fn switch_line() -> String {
    "switch:   `phux channel next` follows green main; \
     `phux channel latest` returns to numbered releases"
        .to_owned()
}

pub(super) fn installed_lines(outcome: &Outcome) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(digest) = outcome.digest.as_ref() {
        lines.push(format!("sha256:   {digest} (verified)"));
    }
    lines.push(format!(
        "updated {} -> {}: {}",
        outcome.current_label(),
        outcome.target_label(),
        outcome.binaries.join(", ")
    ));
    if let Some(backup) = outcome.backup.as_ref() {
        lines.push(format!(
            "previous binaries saved in {} (`phux update --rollback` restores them)",
            backup.display()
        ));
    }
    lines
}

pub(super) fn handoff_line(handoff: &Handoff) -> String {
    match handoff {
        Handoff::Upgrading => "server upgrading in place; sessions preserved".to_owned(),
        Handoff::NoServer => {
            "no server was running; the next `phux` starts the new binary".to_owned()
        }
        Handoff::Skipped => {
            "server left alone (--no-restart); run `phux upgrade` when ready".to_owned()
        }
        Handoff::Refused(message) => {
            let next = match super::super::upgrade::classify(message) {
                super::super::upgrade::RefusalClass::Transient => "run `phux upgrade` to retry",
                super::super::upgrade::RefusalClass::LegacyAgentSessions => {
                    "`phux upgrade --close-agent-sessions` closes its agent sessions and retries"
                }
                super::super::upgrade::RefusalClass::Fatal => {
                    "fix the cause, then run `phux upgrade`"
                }
            };
            format!(
                "the running server refused the handoff: {message}\n  \
                 it keeps serving the old image; {next}"
            )
        }
        Handoff::Failed(message) => format!(
            "the handoff could not be delivered: {message}\n  \
             the new binary is installed; run `phux upgrade` to retry"
        ),
    }
}

/// Only a `--version` pin moves a stable install to an older release. A
/// signed manifest is still replayable, so a host that serves an old one
/// could otherwise name an older, genuinely signed release with a known flaw
/// and roll every `phux update` back to it.
pub(super) fn refuse_unpinned_downgrade(plan: &Plan) -> Result<(), UpdateError> {
    if plan.pinned || plan.update_available() {
        return Ok(());
    }
    if let Some(sha) = plan.target.commit() {
        return Err(UpdateError::Downgrade(format!(
            "the {} manifest names an older commit ({sha}); keeping the installed build",
            plan.channel.as_str()
        )));
    }
    Err(UpdateError::Downgrade(format!(
        "the {} release manifest names {}, which is older than the installed {}; \
         refusing to downgrade without a `--version` pin",
        plan.channel.as_str(),
        plan.target.tag(),
        plan.current
    )))
}

/// A different SHA on the same branch cannot tell us which commit came first.
/// Keep accepting unfamiliar builds, but never promote a known ancestor.
pub(super) fn classify_change(installed: &Build, target: &Build, ancestors: &str) -> VersionChange {
    if installed.channel() == target.channel()
        && let (Some(own), Some(sha)) = (installed.commit(), target.commit())
        && known_older(own, ancestors, own, sha)
    {
        return VersionChange::Other;
    }
    VersionChange::between(installed != target, shared::is_newer(installed, target))
}

/// Whether the commit `target` comes before `present` on the branch, by what the build `own` knows of it:
/// its `ancestors`, newest first ([`ANCESTORS`]). The CLI and the desktop app are held to it alike.
pub(super) fn known_older(own: &str, ancestors: &str, present: &str, target: &str) -> bool {
    let place = |sha| {
        std::iter::once(own)
            .chain(ancestors.lines())
            .position(|known| known == sha)
    };
    matches!((place(present), place(target)), (Some(present), Some(target)) if target > present)
}

/// The commits before this build's, newest first. Packaging puts in the last 512.
pub(super) const ANCESTORS: &str = match option_env!("PHUX_BUILD_ANCESTORS") {
    Some(ancestors) => ancestors,
    None => "",
};

/// Decide what to install: the manifest's build, or a `--version` pin, set
/// against what `installed` holds. Pure given the resolved inputs. A pin does
/// not depend on discovery: it is the way back to a known release when the
/// manifest is unreachable or wrong.
pub(super) fn plan(
    install: Install,
    current: Version,
    installed: &Build,
    channel: Channel,
    published: Result<Entry, UpdateError>,
    pin: Option<Version>,
    host_target: &'static str,
) -> Result<Plan, UpdateError> {
    let (latest, target) = if let Some(version) = pin {
        (published.ok(), Build::Stable(version))
    } else {
        let latest = published?;
        let target = latest.build.clone();
        (Some(latest), target)
    };
    Ok(Plan {
        install,
        current,
        channel,
        installed: installed.clone(),
        pinned: pin.is_some(),
        restored_version: None,
        latest,
        change: classify_change(installed, &target, ANCESTORS),
        app: None,
        target,
        host_target,
    })
}
