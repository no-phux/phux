//! The release model every client shares.
//!
//! Channels, builds, the one asset name derivation, and the channel manifest.
//! Names and URLs are derived, never read from the network, so a manifest
//! vouches for an asset only through its digest, and a digest is trusted only
//! once [`signature`] verifies it. The golden manifests in
//! `packaging/release-manifest/` keep every deriver in step.

pub mod signature;

use std::fmt;

use serde_json::Value;

/// Where every release asset and channel manifest is published.
pub const RELEASES: &str = "https://github.com/no-phux/phux/releases/download";

/// `curl` arguments for fetching a manifest, before its URL: HTTPS only,
/// bounded in time, retried through a transient 5xx, and capped far above a
/// manifest's few kilobytes.
pub const MANIFEST_CURL_ARGS: [&str; 11] = [
    "-fsSL",
    "--proto",
    "=https",
    "--connect-timeout",
    "10",
    "--max-time",
    "30",
    "--max-filesize",
    "1048576",
    "--retry",
    "2",
];

/// GitHub's API for the same releases.
///
/// `releases/download` sometimes answers one asset with a 5xx for hours while the API still serves its bytes, so a
/// client that fails there asks the API for the same asset
/// ([`api_release_lookup`], then [`api_asset_url`] with [`API_ASSET_ACCEPT`]).
/// The digest and signature checks are unchanged, so the second source adds
/// no trust.
pub const API_RELEASES: &str = "https://api.github.com/repos/no-phux/phux/releases";

/// The `Accept` header that makes an API asset URL return the file itself.
pub const API_ASSET_ACCEPT: &str = "Accept: application/octet-stream";

/// The `Accept` header for an API release lookup.
pub const API_JSON_ACCEPT: &str = "Accept: application/vnd.github+json";

/// For an asset URL under [`RELEASES`], the API URL describing its release
/// and the asset's name; `None` for anything else.
#[must_use]
pub fn api_release_lookup(url: &str) -> Option<(String, String)> {
    let (tag, name) = url
        .strip_prefix(RELEASES)?
        .strip_prefix('/')?
        .split_once('/')?;
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+')
            })
    };
    (plain(tag) && plain(name)).then(|| (format!("{API_RELEASES}/tags/{tag}"), name.to_owned()))
}

/// In an API release lookup's body, the API URL that downloads asset `name`.
/// Only a numeric asset of this repository's releases qualifies.
#[must_use]
pub fn api_asset_url(release: &str, name: &str) -> Option<String> {
    let release: Value = serde_json::from_str(release).ok()?;
    let url = release["assets"]
        .as_array()?
        .iter()
        .find(|asset| asset["name"] == name)?["url"]
        .as_str()?;
    let id = url.strip_prefix(API_RELEASES)?.strip_prefix("/assets/")?;
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| url.to_owned())
}

/// A release channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Numbered releases.
    #[default]
    Stable,
    /// The moving prerelease of green `main`.
    Next,
    /// What next was called while phux 2.0 was made. It names builds that
    /// are out; whoever has one [follows](Channel::follows) next.
    Blood,
    /// A numbered release a maintainer promoted for long-term support. Its
    /// manifest must carry a valid signature (docs/releasing.md#lts).
    Lts,
}

impl Channel {
    const ALL: [Self; 4] = [Self::Stable, Self::Next, Self::Blood, Self::Lts];

    /// The channel's name in manifests, flags, and the `.phux-channel` file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Next => "next",
            Self::Blood => "blood",
            Self::Lts => "lts",
        }
    }

    /// The channel somebody chose by that name; `latest` is an alias for
    /// stable, and `blood` for next.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text == "latest" {
            return Some(Self::Stable);
        }
        Self::named(text).map(Self::follows)
    }

    /// The channel of exactly that name, as a build or a saved file has it.
    #[must_use]
    pub fn named(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.as_str() == text)
    }

    /// The channel that has the updates for this one.
    #[must_use]
    pub const fn follows(self) -> Self {
        match self {
            Self::Blood => Self::Next,
            channel => channel,
        }
    }

    /// Whether the channel publishes commits of a branch rather than numbered
    /// releases.
    #[must_use]
    pub const fn tracks_commits(self) -> bool {
        matches!(self, Self::Next | Self::Blood)
    }

    /// The build this channel publishes as `version`, from commit `sha`.
    #[must_use]
    pub fn build(self, version: Version, sha: &str) -> Build {
        if self.tracks_commits() {
            Build::Commit(self, sha.to_owned())
        } else {
            Build::Stable(version)
        }
    }
}

/// A released product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Product {
    /// `phux` and `phux-mcp`, one tarball per target.
    Phux,
}

impl Product {
    /// The product's key under the manifest's `products`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Phux => "phux",
        }
    }
}

/// A strict `MAJOR.MINOR.PATCH`: decimal, no leading zeroes, no suffix, so
/// two different releases never compare equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Version {
    /// Parse `X.Y.Z`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut fields = text.split('.').map(canonical_number);
        let version = Self {
            major: fields.next()??,
            minor: fields.next()??,
            patch: fields.next()??,
        };
        fields.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One build on a channel: a numbered release (stable or lts), or a commit on
/// next or blood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Build {
    /// A stable release.
    Stable(Version),
    /// A build of one 40-hex commit, on a channel that
    /// [tracks commits](Channel::tracks_commits).
    Commit(Channel, String),
}

impl Build {
    /// The channel whose assets this build is published as: an lts build is a
    /// stable release.
    #[must_use]
    pub const fn channel(&self) -> Channel {
        match self {
            Self::Stable(_) => Channel::Stable,
            Self::Commit(channel, _) => *channel,
        }
    }

    /// The commit that names this build, unless a version does.
    #[must_use]
    pub fn commit(&self) -> Option<&str> {
        match self {
            Self::Stable(_) => None,
            Self::Commit(_, sha) => Some(sha),
        }
    }

    /// The build's tag-like name: `vX.Y.Z`, or `<channel>.<sha>`.
    #[must_use]
    pub fn tag(&self) -> String {
        match self {
            Self::Stable(version) => format!("v{version}"),
            Self::Commit(channel, sha) => format!("{}.{sha}", channel.as_str()),
        }
    }

    /// How people read this build of `version`: `0.32.0`, or
    /// `0.32.0+next.abc1234`. `phux --version` prints the same
    /// (`crates/phux-server/build/identity.rs`).
    #[must_use]
    pub fn label(&self, version: Version) -> String {
        match self {
            Self::Stable(version) => version.to_string(),
            Self::Commit(channel, sha) => {
                let short = sha.get(..7).unwrap_or(sha);
                format!("{version}+{}.{short}", channel.as_str())
            }
        }
    }
}

/// Whether moving from `installed` to `target` is an update: a channel
/// switch, another commit on the same channel, or a higher version on stable.
#[must_use]
pub fn is_newer(installed: &Build, target: &Build) -> bool {
    match (installed, target) {
        (Build::Stable(installed), Build::Stable(target)) => target > installed,
        _ => target != installed,
    }
}

/// One downloadable release asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// The file name without its extension; a phux tarball's members all
    /// sit under a directory of this name.
    pub stem: String,
    /// The file name.
    pub name: String,
    /// Where it is downloaded from.
    pub url: String,
}

impl Asset {
    /// The `sha256sum`-format sidecar published beside every asset.
    #[must_use]
    pub fn sidecar_url(&self) -> String {
        format!("{}.sha256", self.url)
    }

    /// The minisign signature over the sidecar.
    #[must_use]
    pub fn signature_url(&self) -> String {
        format!("{}.sha256.minisig", self.url)
    }
}

/// The asset `product` publishes for `build` on `target`: the one name
/// derivation.
#[must_use]
pub fn asset(product: Product, build: &Build, target: &str) -> Asset {
    let tag = build.tag();
    let stem = format!("{}-{tag}-{target}", product.as_str());
    let release = match build {
        Build::Stable(_) => tag,
        Build::Commit(channel, _) => channel.as_str().to_owned(),
    };
    let name = format!("{stem}.tar.gz");
    let url = format!("{RELEASES}/{release}/{name}");
    Asset { stem, name, url }
}

/// The URL of `channel`'s manifest.
#[must_use]
pub fn manifest_url(channel: Channel) -> String {
    format!("{RELEASES}/channels/{}.json", channel.as_str())
}

/// The URL of the minisign signature over `channel`'s manifest.
#[must_use]
pub fn manifest_signature_url(channel: Channel) -> String {
    format!("{}.minisig", manifest_url(channel))
}

/// What a manifest publishes for one product on one target, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The build: the version on stable, the commit on next and blood.
    pub build: Build,
    /// The release version.
    pub version: Version,
    /// The commit it was built from.
    pub sha: String,
    /// The protocol `major.minor` it speaks.
    pub protocol: String,
    /// The target asset's SHA-256, lowercase hex.
    pub sha256: String,
}

/// A manifest a client must not trust.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the {} release manifest is invalid: {detail}", channel.as_str())]
pub struct ManifestError {
    channel: Channel,
    detail: String,
}

/// Parse `channel`'s manifest for `product` on `target`. `Ok(None)` means the
/// product is not published on that channel. Unknown members are ignored.
///
/// # Errors
///
/// A body that is not a schema 1 manifest for `channel`, or whose entry for
/// `product` has a malformed field or no digest for `target`.
pub fn parse(
    body: &str,
    channel: Channel,
    product: Product,
    target: &str,
) -> Result<Option<Entry>, ManifestError> {
    let invalid = |detail: String| ManifestError { channel, detail };
    let document: Value =
        serde_json::from_str(body).map_err(|err| invalid(format!("not JSON: {err}")))?;
    if document["schema_version"] != 1 {
        return Err(invalid("unsupported `schema_version`".to_owned()));
    }
    if document["channel"] != channel.as_str() {
        return Err(invalid(format!("`channel` is not `{}`", channel.as_str())));
    }
    let entry = &document["products"][product.as_str()];
    if entry.is_null() {
        return Ok(None);
    }
    let field = |key: &str| {
        entry[key]
            .as_str()
            .ok_or_else(|| invalid(format!("{} `{key}` is missing", product.as_str())))
    };
    let malformed = |key: &str| invalid(format!("{} `{key}` is malformed", product.as_str()));
    let version = Version::parse(field("version")?).ok_or_else(|| malformed("version"))?;
    let sha = field("sha")?;
    if !is_lower_hex(sha, 40) {
        return Err(malformed("sha"));
    }
    let protocol = field("protocol")?;
    if !is_protocol(protocol) {
        return Err(malformed("protocol"));
    }
    let sha256 = entry["artifacts"][target]["sha256"]
        .as_str()
        .filter(|digest| is_lower_hex(digest, 64))
        .ok_or_else(|| {
            invalid(format!(
                "{} has no valid digest for {target}",
                product.as_str()
            ))
        })?;
    Ok(Some(Entry {
        build: channel.build(version, sha),
        version,
        sha: sha.to_owned(),
        protocol: protocol.to_owned(),
        sha256: sha256.to_owned(),
    }))
}

/// Exactly `len` lowercase hex digits.
#[must_use]
pub fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// `major.minor`, decimal, no leading zeroes.
fn is_protocol(text: &str) -> bool {
    text.split_once('.').is_some_and(|(major, minor)| {
        canonical_number(major).is_some() && canonical_number(minor).is_some()
    })
}

/// A decimal field with no sign and no leading zeroes.
fn canonical_number(field: &str) -> Option<u64> {
    let number = field.parse::<u64>().ok()?;
    (number.to_string() == field).then_some(number)
}

#[cfg(test)]
mod tests;
