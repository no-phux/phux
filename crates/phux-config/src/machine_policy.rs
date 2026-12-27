//! The machine policy: what an administrator of this machine turned off, in
//! a root-owned file no user config can override
//! (`docs/security.md#machine-policy`).
//!
//! The file is trusted only when root owns it and its directory and no one
//! else can write either. A file that fails that, or does not parse, locks
//! every feature, so a broken deploy fails closed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::plugin::CURRENT_PHUX_VERSION;
use crate::plugin::version::parse_version;

/// Where the machine policy lives. Fixed: a user cannot point phux elsewhere.
pub const PATH: &str = "/etc/phux/policy.toml";

mod load;
mod network;
mod rules;
#[cfg(target_os = "macos")]
use load::parse_plist;
use load::{load, parse_toml};
pub use network::NetworkPlugin;
pub use rules::{NetworkRules, TRANSPORTS};

/// Where macOS keeps the settings a configuration profile for the
/// `sh.phux.policy` domain forces on the whole machine. Only the
/// machine-wide file counts: per-user preferences are the user's to change.
pub const PROFILE_PATH: &str = "/Library/Managed Preferences/sh.phux.policy.plist";

/// The next step every refusal names.
pub const REMEDY: &str = "only an administrator of this machine can change its policy, so ask \
                          whoever manages it; `phux policy` shows it";

/// A feature the machine policy can lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    /// Any way in from another machine: network listeners, the tailnet and
    /// iroh doors, relay tunnels, and hub uplinks.
    Remote,
    /// Minting credentials with `phux pair`.
    Pairing,
    /// Relay tunnels (`[[connector]]`, `phux relay`).
    Relay,
    /// `phux forward`: TCP ports and the ssh-agent.
    Forwarding,
}

impl Feature {
    /// Every feature, in the order `phux policy` lists them.
    pub const ALL: [Self; 4] = [Self::Remote, Self::Pairing, Self::Relay, Self::Forwarding];

    /// The key in the policy file that turns it off.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Remote => "allow-remote",
            Self::Pairing => "allow-pairing",
            Self::Relay => "allow-relay",
            Self::Forwarding => "allow-forwarding",
        }
    }

    /// Its stable name in `phux policy --json`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Pairing => "pairing",
            Self::Relay => "relay",
            Self::Forwarding => "forwarding",
        }
    }

    /// Its name in a sentence.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Remote => "remote access",
            Self::Pairing => "pairing",
            Self::Relay => "relaying",
            Self::Forwarding => "forwarding",
        }
    }
}

/// The policy file's keys. Each `allow-*` but `allow-browser-guests-type` defaults
/// to `true`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent switch per feature, as the file spells them"
)]
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct PolicyFile {
    /// `false` locks [`Feature::Remote`], and with it pairing and relays.
    pub allow_remote: bool,
    /// `false` locks [`Feature::Pairing`].
    pub allow_pairing: bool,
    /// `false` locks [`Feature::Relay`].
    pub allow_relay: bool,
    /// `false` locks [`Feature::Forwarding`].
    pub allow_forwarding: bool,
    /// File sharing, including the share-only ALPN.
    pub allow_share: bool,
    /// Guests who come in a browser may type, also where an organization manages
    /// the machine. The one `allow-*` that is `false` unless it is said.
    pub allow_browser_guests_type: bool,
    /// The terminal UI's background release check (`[update] check`).
    pub allow_update_check: bool,
    /// Network restrictions, intersected across policy sources.
    pub network: Box<NetworkRules>,
    /// Who manages this machine, named in every refusal.
    pub managed_by: Option<String>,
    /// Below this phux version every feature is locked.
    pub min_version: Option<String>,
    /// The only browser origins a WebSocket listener admits, replacing
    /// loopback pages and `PHUX_WS_ALLOWED_ORIGINS`; `[]` admits no web page.
    pub websocket_origins: Option<Vec<String>>,
    /// Audit read-logging mode forced on the server (`"full"` prevents user
    /// config from folding local owner reads).
    pub audit_reads: Option<crate::AuditReads>,
    /// Managed TCP routes for WebSocket clients and authenticated servers.
    pub ws_dial_plugin: Option<Box<NetworkPlugin>>,
    /// See `ws-dial-plugin`.
    pub ws_listen_plugin: Option<Box<NetworkPlugin>>,
    /// Keys this version does not know: warned about, never fatal, so a
    /// policy written for a newer phux still applies what it can.
    #[serde(flatten)]
    unknown: BTreeMap<String, toml::Value>,
}

impl Default for PolicyFile {
    fn default() -> Self {
        Self {
            allow_remote: true,
            allow_pairing: true,
            allow_relay: true,
            allow_forwarding: true,
            allow_share: true,
            allow_browser_guests_type: false,
            allow_update_check: true,
            network: Box::default(),
            managed_by: None,
            min_version: None,
            websocket_origins: None,
            audit_reads: None,
            ws_dial_plugin: None,
            ws_listen_plugin: None,
            unknown: BTreeMap::new(),
        }
    }
}

impl PolicyFile {
    const fn allows(&self, feature: Feature) -> bool {
        match feature {
            Feature::Remote => self.allow_remote,
            Feature::Pairing => self.allow_pairing,
            Feature::Relay => self.allow_relay,
            Feature::Forwarding => self.allow_forwarding,
        }
    }
}

/// What reading one policy source found.
#[derive(Debug, Clone, PartialEq)]
pub enum Store {
    /// No file: nothing is locked.
    Absent,
    /// A trusted file that parsed.
    Valid(PolicyFile),
    /// A file that cannot be trusted: every feature is locked.
    Untrusted {
        /// What is wrong with it.
        reason: String,
        /// The command that fixes it, when there is one.
        fix: Option<String>,
    },
}

/// One place the machine policy is read from.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// The file it was read from.
    pub path: PathBuf,
    /// What was there.
    pub store: Store,
}

impl Source {
    /// Read the TOML policy file at `path`, which the user `owner` must own
    /// (root, outside tests).
    #[must_use]
    pub fn read_file(path: &Path, owner: u32) -> Self {
        Self {
            path: path.to_path_buf(),
            store: load(path, owner, parse_toml),
        }
    }

    /// Read the settings a macOS configuration profile forces, at `path`
    /// (binary or XML plist), which the user `owner` must own.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn read_profile(path: &Path, owner: u32) -> Self {
        Self {
            path: path.to_path_buf(),
            store: load(path, owner, parse_plist),
        }
    }

    const fn valid(&self) -> Option<&PolicyFile> {
        match &self.store {
            Store::Valid(file) => Some(file),
            _ => None,
        }
    }

    /// The browser origins this source pins: its list, or none at all when
    /// it locks everything (untrusted, or a newer min-version).
    fn websocket_origins(&self) -> Option<Vec<String>> {
        match &self.store {
            Store::Absent => None,
            Store::Untrusted { .. } => Some(Vec::new()),
            Store::Valid(file) if too_old(file).is_some() => Some(Vec::new()),
            Store::Valid(file) => file.websocket_origins.clone(),
        }
    }

    /// Whether guests in a browser may type; `None` when nothing is there.
    fn allows_browser_guests_to_type(&self) -> Option<bool> {
        match &self.store {
            Store::Absent => None,
            Store::Untrusted { .. } => Some(false),
            Store::Valid(file) => Some(file.allow_browser_guests_type && too_old(file).is_none()),
        }
    }

    /// The audit read-logging mode this source requires: its setting, or
    /// `Full` when the source cannot be trusted or requires a newer phux.
    fn audit_reads(&self) -> Option<crate::AuditReads> {
        match &self.store {
            Store::Absent => None,
            Store::Untrusted { .. } => Some(crate::AuditReads::Full),
            Store::Valid(file) if too_old(file).is_some() => Some(crate::AuditReads::Full),
            Store::Valid(file) => file.audit_reads,
        }
    }

    fn lock(&self, feature: Feature) -> Option<String> {
        let file = match &self.store {
            Store::Absent => return None,
            Store::Untrusted { .. } => return Some("the policy file cannot be trusted".to_owned()),
            Store::Valid(file) => file,
        };
        if let Some(cause) = too_old(file) {
            return Some(cause);
        }
        let parent = matches!(feature, Feature::Pairing | Feature::Relay) && !file.allow_remote;
        if parent {
            return Some(format!("{} is false", Feature::Remote.key()));
        }
        (!file.allows(feature)).then(|| format!("{} is false", feature.key()))
    }
}

/// Why every feature is locked when `file` names a newer phux than this one.
fn too_old(file: &PolicyFile) -> Option<String> {
    let min = file.min_version.as_ref()?;
    (parse_version(min) > parse_version(CURRENT_PHUX_VERSION)).then(|| {
        format!(
            "min-version is {min}, newer than this phux ({CURRENT_PHUX_VERSION}); upgrade phux \
             to turn it on"
        )
    })
}

/// The machine policy: the file at [`PATH`] and, on macOS, the
/// configuration profile at [`PROFILE_PATH`]. A feature either one locks is
/// locked, so the stricter value wins.
#[derive(Debug, Clone, PartialEq)]
pub struct MachinePolicy {
    /// `/etc/phux/policy.toml`.
    pub file: Source,
    /// The configuration profile, read only on macOS.
    pub profile: Option<Source>,
}

impl MachinePolicy {
    /// Read [`PATH`] and, on macOS, [`PROFILE_PATH`], which root must own.
    #[must_use]
    pub fn read() -> Self {
        Self {
            file: Source::read_file(Path::new(PATH), 0),
            #[cfg(target_os = "macos")]
            profile: Some(Source::read_profile(Path::new(PROFILE_PATH), 0)),
            #[cfg(not(target_os = "macos"))]
            profile: None,
        }
    }

    /// Read only the policy file at `path`, which the user `owner` must own.
    #[must_use]
    pub fn read_from(path: &Path, owner: u32) -> Self {
        Self {
            file: Source::read_file(path, owner),
            profile: None,
        }
    }

    /// Each source, the file first.
    pub fn sources(&self) -> impl Iterator<Item = &Source> {
        std::iter::once(&self.file).chain(&self.profile)
    }

    /// Whether any source cannot be trusted (and so locks everything).
    #[must_use]
    pub fn untrusted(&self) -> bool {
        self.sources()
            .any(|source| matches!(source.store, Store::Untrusted { .. }))
    }

    /// Who manages this machine, from the first trusted source that says.
    #[must_use]
    pub fn managed_by(&self) -> Option<&str> {
        self.sources()
            .find_map(|source| source.valid()?.managed_by.as_deref())
    }

    /// The minimum phux version, from the first trusted source that sets one.
    #[must_use]
    pub fn min_version(&self) -> Option<&str> {
        self.sources()
            .find_map(|source| source.valid()?.min_version.as_deref())
    }

    /// The only browser origins a WebSocket listener may admit, or `None`
    /// when no source pins them. Two sources that both pin keep only the
    /// origins both name, so the stricter wins.
    #[must_use]
    pub fn websocket_origins(&self) -> Option<Vec<String>> {
        self.sources()
            .filter_map(Source::websocket_origins)
            .reduce(|kept, next| kept.into_iter().filter(|o| next.contains(o)).collect())
    }

    /// Whether guests who come in a browser may type: only when every source
    /// says so. `None` when this machine has no policy.
    #[must_use]
    pub fn allows_browser_guests_to_type(&self) -> Option<bool> {
        let mut said = self
            .sources()
            .filter_map(Source::allows_browser_guests_to_type);
        let first = said.next()?;
        Some(first && said.all(|allowed| allowed))
    }

    /// The audit read-logging mode required by the machine policy, or `None`
    /// when no source constrains it. `full` in any source (or an untrusted
    /// source) wins over `summary`.
    #[must_use]
    pub fn audit_reads(&self) -> Option<crate::AuditReads> {
        let mut found = None;
        for mode in self.sources().filter_map(Source::audit_reads) {
            if mode == crate::AuditReads::Full {
                return Some(crate::AuditReads::Full);
            }
            found = Some(mode);
        }
        found
    }

    /// Effective `[audit] reads` mode: `full` whenever the machine policy
    /// requires it, otherwise `configured`.
    #[must_use]
    pub fn effective_audit_reads(&self, configured: crate::AuditReads) -> crate::AuditReads {
        match self.audit_reads() {
            Some(crate::AuditReads::Full) => crate::AuditReads::Full,
            _ => configured,
        }
    }

    /// Keys a source set that this version ignores, one warning each.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        self.sources()
            .filter_map(|source| Some((source, source.valid()?)))
            .flat_map(|(source, file)| {
                file.unknown
                    .keys()
                    .cloned()
                    .chain(
                        file.network
                            .unknown
                            .keys()
                            .map(|key| format!("network.{key}")),
                    )
                    .map(move |key| {
                        format!(
                            "{}: this phux does not know `{key}` and ignores it (the policy may be \
                         written for a newer phux)",
                            source.path.display()
                        )
                    })
            })
            .collect()
    }

    /// The source that locks `feature` and why, or `None` when every source
    /// allows it.
    #[must_use]
    pub fn locking(&self, feature: Feature) -> Option<(&Source, String)> {
        self.sources()
            .find_map(|source| Some((source, source.lock(feature)?)))
    }

    /// Why `feature` is locked, or `None` when the policy allows it.
    #[must_use]
    pub fn lock(&self, feature: Feature) -> Option<String> {
        self.locking(feature).map(|(_, cause)| cause)
    }

    /// The sentence a command that would turn `feature` on refuses with:
    /// what is off, why, and who manages it. Pair it with [`REMEDY`].
    #[must_use]
    pub fn refusal(&self, feature: Feature) -> Option<String> {
        let (source, cause) = self.locking(feature)?;
        let by = self
            .managed_by()
            .map_or_else(String::new, |who| format!(" that {who} manages"));
        Some(format!(
            "{} is turned off by the machine policy{by} on this machine: {cause} in {}",
            feature.name(),
            source.path.display()
        ))
    }
}

#[cfg(test)]
mod tests;
