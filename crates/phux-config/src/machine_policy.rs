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

mod network;
mod rules;
pub use network::NetworkPlugin;
pub use rules::{NetworkRules, TRANSPORTS};

/// Where macOS keeps the settings a configuration profile for the
/// `sh.phux.policy` domain forces on the whole machine. Only the
/// machine-wide file counts: per-user preferences are the user's to change.
pub const PROFILE_PATH: &str = "/Library/Managed Preferences/sh.phux.policy.plist";

/// The next step every refusal names.
pub const REMEDY: &str = "only an administrator of this machine can change its policy, so ask \
                          whoever manages it; `phux policy` shows it";

/// A policy file larger than this is refused rather than read.
#[cfg(unix)]
const MAX_BYTES: u64 = 64 * 1024;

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

/// The policy file's keys. Each `allow-*` defaults to `true`.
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
            allow_update_check: true,
            network: Box::default(),
            managed_by: None,
            min_version: None,
            websocket_origins: None,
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

#[cfg(unix)]
const fn untrusted(reason: String, fix: Option<String>) -> Store {
    Store::Untrusted { reason, fix }
}

/// The ownership and mode a policy file and its directory need: owned by
/// `owner`, writable by no one else.
#[cfg(unix)]
fn check_owner_and_mode(path: &Path, meta: &std::fs::Metadata, owner: u32) -> Option<Store> {
    use std::os::unix::fs::MetadataExt as _;
    let shown = path.display();
    if meta.uid() != owner {
        return Some(untrusted(
            format!(
                "{shown} is owned by uid {}, but must be owned by root",
                meta.uid()
            ),
            Some(format!("sudo chown root {shown}")),
        ));
    }
    let mode = meta.mode() & 0o7777;
    (mode & 0o022 != 0).then(|| {
        untrusted(
            format!("{shown} has mode {mode:04o}, which lets other users write it"),
            Some(format!("sudo chmod go-w {shown}")),
        )
    })
}

#[cfg(unix)]
fn load(path: &Path, owner: u32, parse: fn(&Path, &[u8]) -> Store) -> Store {
    use std::io::{ErrorKind, Read as _};
    use std::os::unix::fs::OpenOptionsExt as _;

    let shown = path.display();
    if let Some(dir) = path.parent() {
        match std::fs::metadata(dir) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Store::Absent,
            Err(err) => return untrusted(format!("{} cannot be read: {err}", dir.display()), None),
            Ok(meta) => {
                if let Some(bad) = check_owner_and_mode(dir, &meta, owner) {
                    return bad;
                }
            }
        }
    }
    let mut options = std::fs::OpenOptions::new();
    // A link could hand the check a file root does not control; a FIFO must
    // not block the read.
    options
        .read(true)
        .custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Store::Absent,
        Err(err) if err.raw_os_error() == Some(nix::libc::ELOOP) => {
            return untrusted(
                format!("{shown} is a symbolic link"),
                Some(format!(
                    "copy the file into place at {shown} instead of linking it"
                )),
            );
        }
        Err(err) => return untrusted(format!("{shown} cannot be read: {err}"), None),
    };
    let meta = match file.metadata() {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return untrusted(format!("{shown} is not a regular file"), None),
        Err(err) => return untrusted(format!("{shown} cannot be read: {err}"), None),
    };
    if let Some(bad) = check_owner_and_mode(path, &meta, owner) {
        return bad;
    }
    let mut bytes = Vec::new();
    if let Err(err) = file.take(MAX_BYTES + 1).read_to_end(&mut bytes) {
        return untrusted(format!("{shown} cannot be read: {err}"), None);
    }
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_BYTES {
        return untrusted(format!("{shown} is larger than {MAX_BYTES} bytes"), None);
    }
    parse(path, &bytes)
}

/// No machine policy outside Unix: phux serves remotely only from Unix.
#[cfg(not(unix))]
fn load(_path: &Path, _owner: u32, _parse: fn(&Path, &[u8]) -> Store) -> Store {
    Store::Absent
}

#[cfg(not(unix))]
fn parse_toml(_path: &Path, _bytes: &[u8]) -> Store {
    Store::Absent
}

#[cfg(unix)]
fn parse_toml(path: &Path, bytes: &[u8]) -> Store {
    let parsed = std::str::from_utf8(bytes)
        .map_err(|err| err.to_string())
        .and_then(|text| toml::from_str::<PolicyFile>(text).map_err(|err| err.to_string()));
    match parsed {
        Ok(file) => checked(path, file),
        Err(err) => untrusted(format!("{}: {}", path.display(), err.trim_end()), None),
    }
}

/// A profile's plist: the same keys as the TOML file, read through the same
/// TOML model (plist's deserializer can't fill the flattened unknown keys).
/// `Payload*` keys some MDM tools copy in from the profile are not policy
/// and are skipped.
#[cfg(target_os = "macos")]
fn parse_plist(path: &Path, bytes: &[u8]) -> Store {
    let parsed = plist::from_bytes::<plist::Value>(bytes)
        .map_err(|err| err.to_string())
        .and_then(|mut value| {
            let dict = value
                .as_dictionary_mut()
                .ok_or_else(|| "the top level is not a dictionary".to_owned())?;
            dict.retain(|key, _| !key.starts_with("Payload"));
            let value = toml::Value::try_from(&value).map_err(|err| err.to_string())?;
            value
                .try_into::<PolicyFile>()
                .map_err(|err| err.to_string())
        });
    match parsed {
        Ok(file) => checked(path, file),
        Err(err) => untrusted(format!("{}: {}", path.display(), err.trim_end()), None),
    }
}

#[cfg(unix)]
fn checked(path: &Path, file: PolicyFile) -> Store {
    if let Err(reason) = file.validate_routes() {
        return untrusted(format!("{}: {reason}", path.display()), None);
    }
    if let Some(min) = &file.min_version
        && parse_version(min).is_none()
    {
        return untrusted(
            format!(
                "{}: min-version must be a version like 1.2.3, not {}",
                path.display(),
                phux_protocol::text::quoted(min)
            ),
            None,
        );
    }
    Store::Valid(file)
}

#[cfg(test)]
mod tests;
