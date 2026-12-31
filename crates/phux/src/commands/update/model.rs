//! The update error, options, and plan.

use super::{
    Args, Build, Channel, ChannelArg, CliError, EXIT_FAILURE, EXIT_USAGE, Entry, ExitCode, Install,
    Version, codes, json_err,
};

/// Version of the `phux update --json` document. Version 2 removes the
/// retired native app's update report; additive fields do not bump it.
pub(crate) const DOCUMENT_SCHEMA_VERSION: u8 = 2;

/// Everything that can go wrong between "there is a newer release" and "it is
/// installed", with the failure kept separate from how it is reported.
#[derive(Debug)]
pub(crate) enum UpdateError {
    /// A release tag that is not `vMAJOR.MINOR.PATCH`.
    InvalidTag(String),
    /// This OS/architecture has no published release artifact.
    UnsupportedPlatform(String),
    /// The channel's builds are not for this version of the system.
    OldSystem(String),
    /// The release manifest was unreachable or invalid, or an artifact could
    /// not be downloaded.
    Fetch(String),
    /// The channel is in the middle of a publish: what it serves does not belong together yet.
    Publishing(String),
    /// The `.sha256` sidecar was unusable, or the download could not be
    /// hashed. Distinct from a mismatch: nothing disagreed, something was
    /// unreadable.
    Checksum(String),
    /// The checksum's signature was missing, malformed, made by a key this
    /// binary does not embed, or did not verify; or the signed digest and
    /// the channel manifest disagree.
    Signature(String),
    /// The channel manifest names a stable release older than the installed
    /// one and no `--version` pin asked for it. A rewritten manifest must not
    /// roll a user back to a genuinely signed, older release.
    Downgrade(String),
    /// The published digest and the downloaded bytes disagree. The one
    /// failure this whole module exists to produce.
    ChecksumMismatch {
        /// The digest the release published.
        expected: String,
        /// The digest of the bytes that arrived.
        actual: String,
        /// The artifact both refer to.
        archive: String,
    },
    /// The archive's contents are not what a phux release tarball contains.
    Archive(String),
    /// Staging or replacement failed.
    Install(String),
    /// A rollback was asked for with nothing saved to roll back to.
    NoBackup(String),
}

impl std::error::Error for UpdateError {}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidTag(message)
            | Self::UnsupportedPlatform(message)
            | Self::OldSystem(message)
            | Self::Fetch(message)
            | Self::Publishing(message)
            | Self::Checksum(message)
            | Self::Signature(message)
            | Self::Downgrade(message)
            | Self::Archive(message)
            | Self::Install(message)
            | Self::NoBackup(message) => f.write_str(message),
            Self::ChecksumMismatch {
                expected,
                actual,
                archive,
            } => write!(
                f,
                "checksum mismatch for {archive}: the release publishes \
                 {expected}, the download hashed to {actual}"
            ),
        }
    }
}

impl UpdateError {
    /// The stable `--json` error code.
    pub(super) const fn code(&self) -> &'static str {
        match self {
            Self::InvalidTag(_) => codes::UPDATE_INVALID_TAG,
            Self::UnsupportedPlatform(_) | Self::OldSystem(_) => codes::UPDATE_UNSUPPORTED_PLATFORM,
            Self::Fetch(_) | Self::Publishing(_) => codes::UPDATE_FETCH_FAILED,
            Self::Checksum(_) => codes::UPDATE_CHECKSUM_INVALID,
            Self::Signature(_) => codes::UPDATE_SIGNATURE_INVALID,
            Self::Downgrade(_) => codes::UPDATE_DOWNGRADE_REFUSED,
            Self::ChecksumMismatch { .. } => codes::UPDATE_CHECKSUM_MISMATCH,
            Self::Archive(_) => codes::UPDATE_ARCHIVE_REJECTED,
            Self::Install(_) => codes::UPDATE_INSTALL_FAILED,
            Self::NoBackup(_) => codes::UPDATE_NO_BACKUP,
        }
    }

    /// Usage-class failures exit 2; everything else exits 1.
    pub(super) const fn exit_code(&self) -> u8 {
        match self {
            Self::InvalidTag(_) | Self::UnsupportedPlatform(_) | Self::OldSystem(_) => EXIT_USAGE,
            _ => EXIT_FAILURE,
        }
    }

    /// With what is `here` told as well, when what is published can't be read.
    pub(super) fn beside(self, here: &str) -> Self {
        match self {
            Self::Fetch(why) => Self::Fetch(format!("{why}; {here}")),
            Self::Publishing(why) => Self::Publishing(format!("{why}; {here}")),
            Self::Signature(why) => Self::Signature(format!("{why}; {here}")),
            other => other,
        }
    }

    /// The way out, in the caller's own terms.
    pub(super) fn remedy(&self) -> String {
        match self {
            Self::InvalidTag(_) => {
                "pass a tag from https://github.com/no-phux/phux/releases, like `--version v1.2.3`"
                    .to_owned()
            }
            Self::UnsupportedPlatform(_) => {
                "build from source: see https://docs.phux.sh/installation#build-from-source"
                    .to_owned()
            }
            Self::OldSystem(_) => {
                "use `--channel stable` or `--channel next` on this Mac".to_owned()
            }
            Self::Fetch(_) => "check network access to github.com, then retry; \
                 `phux update --check` re-reads the release manifest, and \
                 `--version vX.Y.Z` installs a pinned release without it"
                .to_owned(),
            Self::Publishing(_) => "run `phux update` again in a minute".to_owned(),
            Self::Checksum(_) | Self::ChecksumMismatch { .. } => {
                "nothing was installed. Re-run to download again; if it \
                 mismatches a second time, do not install this artifact by \
                 hand — report it at https://github.com/no-phux/phux/issues"
                    .to_owned()
            }
            Self::Signature(_) => "nothing was installed. Re-run in a minute in case a \
                 release is still uploading; if it fails again, do not install this \
                 artifact by hand — report it at https://github.com/no-phux/phux/issues"
                .to_owned(),
            Self::Downgrade(_) => "nothing was installed. To go back on purpose, pin the \
                 release: `phux update --version <tag>`"
                .to_owned(),
            Self::Archive(_) => "nothing was installed. Re-run to download again; a repeat \
                 failure means the published artifact is malformed"
                .to_owned(),
            Self::Install(_) => "the previous binaries are saved; `phux update --rollback` \
                 restores them"
                .to_owned(),
            Self::NoBackup(_) => "a backup exists only after a successful `phux update`; \
                 reinstall with the curl installer in docs/install.md"
                .to_owned(),
        }
    }

    /// Report on the right channel and return the process status.
    pub(super) fn report(&self, json: bool) -> ExitCode {
        let err = CliError::new(self.code(), self.to_string(), self.remedy());
        json_err::emit(json, &err, self.exit_code())
    }
}

/// `phux update`'s flags.
#[derive(Debug, Default, Args)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "a usage flag struct; each bool is one independent CLI switch, and \
              collapsing them into an enum would change the frozen grammar"
)]
pub(crate) struct UpdateOpts {
    /// Report the current and latest release and the install source, then
    /// stop. Changes nothing and never downloads an archive.
    #[usage(long, conflicts("--dry-run", "--rollback"))]
    pub(crate) check: bool,

    /// Do everything except the replacement: resolve, download, and verify
    /// the checksum, then report what would have been installed.
    #[usage(long, conflicts("--rollback"))]
    pub(crate) dry_run: bool,

    /// Install this release tag instead of the latest one. Accepts any tag
    /// from the releases page, including an older one (a downgrade).
    /// Stable-only: omit this when following `--channel next` or `blood`.
    #[usage(long = "version", value_name = "TAG", conflicts("--rollback"))]
    pub(crate) tag: Option<String>,

    /// Follow the saved channel, or this build's channel if none is saved.
    /// `stable` (also `latest`) selects numbered releases
    /// (`vX.Y.Z`). `next` tracks green `main` via the moving prerelease,
    /// and `blood` the same for phux on the Blood terminal engine and UI.
    /// `lts` follows the promoted long-term-support release.
    #[usage(long, value_enum, value_name = "CHANNEL", conflicts("--rollback"))]
    pub(crate) channel: Option<ChannelArg>,

    /// Restore the binaries saved by the previous `phux update`.
    #[usage(long)]
    pub(crate) rollback: bool,

    /// Replace the binaries but do not ask a running server to re-exec.
    /// Live panes keep the old image until the server is upgraded or
    /// restarted.
    #[usage(long)]
    pub(crate) no_restart: bool,

    /// Nothing: closing them was for a 1.x server.
    #[usage(long, hide, conflicts("--check", "--dry-run", "--no-restart"))]
    pub(crate) close_agent_sessions: bool,

    /// Say what a person should know now that this build is installed. An
    /// update asks the build that it installed.
    #[usage(long, hide)]
    pub(crate) after: bool,

    /// Say in one line that a newer phux is out, if anybody may look and it
    /// was not said before. The terminal UI asks this.
    #[usage(long, hide)]
    pub(crate) notice: bool,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// What `phux update` decided before it did anything.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    /// Where this binary came from.
    pub(crate) install: Install,
    /// The version this binary was built as.
    pub(crate) current: Version,
    /// Channel this run will follow.
    pub(crate) channel: Channel,
    /// The build this binary is.
    pub(crate) installed: Build,
    /// What the channel's manifest names, when it was read.
    pub(crate) latest: Option<Entry>,
    /// What this run installs: the manifest's build, or a `--version` pin.
    pub(crate) target: Build,
    /// Keep explicit release pins in check output even when the feed agrees.
    pub(crate) pinned: bool,
    /// A restored commit build has no live manifest to supply its package version.
    pub(crate) restored_version: Option<Version>,
    /// How the target relates to what is installed.
    pub(crate) change: VersionChange,
    /// The newest desktop app of the channel, when it has one.
    pub(crate) app: Option<Build>,
    /// The release target triple for this host.
    pub(crate) host_target: &'static str,
}

/// How an update target relates to the installed build. An upgrade always
/// changes the version; the type keeps "upgrade, yet unchanged" unspellable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VersionChange {
    /// The target is what is installed.
    Same,
    /// The target is an update over what is installed.
    Upgrade,
    /// The target differs but is not an update: a downgrade, a rollback, or
    /// a pin to an older build.
    Other,
}

impl VersionChange {
    /// Classify `target` against `installed`, given whether it is newer.
    pub(crate) const fn between(differs: bool, newer: bool) -> Self {
        match (differs, newer) {
            (false, _) => Self::Same,
            (true, true) => Self::Upgrade,
            (true, false) => Self::Other,
        }
    }
}

impl Plan {
    /// Whether the target differs from what is installed.
    pub(crate) fn changes_version(&self) -> bool {
        self.change != VersionChange::Same
    }

    /// Whether the target is an update over what is installed.
    pub(crate) fn update_available(&self) -> bool {
        self.change == VersionChange::Upgrade
    }

    /// Whether the target is a numbered release of phux 1.x.
    pub(crate) fn goes_to_one(&self) -> bool {
        let two = Version::parse("2.0.0");
        matches!(&self.target, Build::Stable(version) if Some(*version) < two)
    }

    /// The manifest entry for the target, when the manifest names it. A pin
    /// to any other release is verified against its own sidecar.
    pub(super) fn vouched(&self) -> Option<&Entry> {
        self.latest
            .as_ref()
            .filter(|latest| latest.build == self.target)
    }

    /// The newest release on this channel, as a tag.
    pub(super) fn latest_tag(&self) -> String {
        self.latest
            .as_ref()
            .map_or(&self.target, |latest| &latest.build)
            .tag()
    }

    /// The target as people read it.
    pub(super) fn target_label(&self) -> String {
        let version = self
            .restored_version
            .or_else(|| self.vouched().map(|entry| entry.version));
        super::outcome::published_label(&self.target, version)
    }

    /// The commit at the head of next or blood, when following it.
    pub(super) fn latest_sha(&self) -> Option<&str> {
        self.latest
            .as_ref()
            .and_then(|latest| latest.build.commit())
    }
}

/// The protocol `major.minor` this build speaks.
pub(super) fn current_protocol() -> String {
    format!(
        "{}.{}",
        phux_protocol::PROTOCOL_VERSION.major,
        phux_protocol::PROTOCOL_VERSION.minor
    )
}
