//! Which release channel an install follows, and how it is remembered.

use std::fs;
use std::path::Path;

use phux_client_runtime::release::Channel;

use super::UpdateError;
use super::source::Install;

/// Persisted beside the binaries so the next `phux update` stays on the
/// channel the user opted into, even when `--channel` is omitted.
pub(crate) const CHANNEL_FILE: &str = ".phux-channel";

/// The `--channel` flag. Its own type only because the derive must live in
/// this crate; it converts straight to [`Channel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, usage::ValueEnum)]
pub(crate) enum ChannelArg {
    /// `vX.Y.Z` releases, named by `channels/stable.json`.
    #[usage(alias = "latest")]
    Stable,
    /// The moving prerelease of green `main`.
    Next,
    /// The promoted long-term-support release, named by `channels/lts.json`.
    Lts,
}

impl From<ChannelArg> for Channel {
    fn from(arg: ChannelArg) -> Self {
        match arg {
            ChannelArg::Stable => Self::Stable,
            ChannelArg::Next => Self::Next,
            ChannelArg::Lts => Self::Lts,
        }
    }
}

/// The channel this binary was compiled as.
pub(crate) fn of_build() -> Channel {
    match option_env!("PHUX_BUILD_CHANNEL") {
        Some("next") => Channel::Next,
        _ => Channel::Stable,
    }
}

/// Git SHA baked into a next build, if any.
pub(crate) const fn build_sha() -> Option<&'static str> {
    match option_env!("PHUX_BUILD_SHA") {
        Some(sha) if !sha.is_empty() => Some(sha),
        _ => None,
    }
}

/// `--channel` wins; then `<bindir>/.phux-channel`; then the baked-in
/// channel, so a next binary stays on next after its first install.
pub(crate) fn resolve(explicit: Option<Channel>, install: &Install) -> Channel {
    explicit
        .or_else(|| install.bin_dir().and_then(read_file))
        .unwrap_or_else(of_build)
}

pub(crate) fn read_file(bin_dir: &Path) -> Option<Channel> {
    let text = fs::read_to_string(bin_dir.join(CHANNEL_FILE)).ok()?;
    Channel::parse(text.trim())
}

pub(crate) fn persist(bin_dir: &Path, channel: Channel) -> Result<(), UpdateError> {
    let path = bin_dir.join(CHANNEL_FILE);
    let staging = super::apply::Staging::create(bin_dir)?;
    let temp = staging.path().join(CHANNEL_FILE);
    write_marker(&path, &temp, channel).map_err(|err| {
        UpdateError::Install(format!(
            "could not record the update channel in {}: {err}",
            path.display()
        ))
    })?;
    super::apply::sync_directory(bin_dir)
}

/// Shared installs need a readable marker. Preserve existing access bits;
/// for a new file let the administrator's umask apply.
fn write_marker(path: &Path, temp: &Path, channel: Channel) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;

    let mut file = fs::File::create_new(temp)?;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => file.set_permissions(fs::Permissions::from_mode(
            meta.permissions().mode() & 0o777,
        ))?,
        Ok(_) => return Err(std::io::Error::other("not a regular channel file")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    writeln!(file, "{}", channel.as_str())?;
    file.sync_all()?;
    fs::rename(temp, path)
}

/// Human identity: `0.32.0` on stable, `0.32.0+next.abc1234` on next.
pub(crate) fn display(version: &str, channel: Channel, sha: Option<&str>) -> String {
    match (channel, sha) {
        (Channel::Next, Some(sha)) => format!("{version}+next.{}", &sha[..sha.len().min(7)]),
        (Channel::Next, None) => format!("{version}+next"),
        (Channel::Stable | Channel::Lts, _) => version.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use phux_client_runtime::release::Channel;

    use super::{display, persist, read_file, resolve};
    use crate::commands::update::source::{Install, InstallSource};

    #[test]
    fn the_flag_beats_the_file_and_the_file_round_trips() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let install = Install {
            source: InstallSource::DirectRelease,
            executable: dir.path().join("phux"),
            nixos: false,
            unknown_reason: None,
        };
        persist(dir.path(), Channel::Next)?;
        assert_eq!(read_file(dir.path()), Some(Channel::Next));
        assert_eq!(resolve(None, &install), Channel::Next);
        assert_eq!(resolve(Some(Channel::Stable), &install), Channel::Stable);
        persist(dir.path(), Channel::Lts)?;
        assert_eq!(resolve(None, &install), Channel::Lts);
        Ok(())
    }

    #[test]
    fn switching_a_shared_install_preserves_marker_permissions()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join(super::CHANNEL_FILE);
        persist(dir.path(), Channel::Stable)?;
        std::fs::set_permissions(&marker, std::fs::Permissions::from_mode(0o644))?;
        persist(dir.path(), Channel::Lts)?;
        assert_eq!(marker.metadata()?.permissions().mode() & 0o777, 0o644);
        Ok(())
    }

    #[test]
    fn next_builds_display_their_short_sha() {
        assert_eq!(
            display("0.32.0", Channel::Stable, Some("deadbeef")),
            "0.32.0"
        );
        assert_eq!(
            display(
                "0.32.0",
                Channel::Next,
                Some("0123456789abcdef0123456789abcdef01234567")
            ),
            "0.32.0+next.0123456"
        );
    }
}
