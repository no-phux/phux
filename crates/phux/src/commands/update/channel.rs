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
    #[usage(alias = "blood")]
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

/// The channel that this binary was published on.
pub(super) fn built_for() -> Channel {
    phux_config::build_name::channel()
        .and_then(Channel::named)
        .unwrap_or_default()
}

/// The channel that this binary follows when nobody chose one.
pub(crate) fn of_build() -> Channel {
    built_for().follows()
}

/// `--channel` wins; then `<bindir>/.phux-channel`; then the baked-in
/// channel, so a next or blood binary stays there after its first install.
pub(crate) fn resolve(explicit: Option<Channel>, install: &Install) -> Channel {
    explicit
        .or_else(|| install.bin_dir().and_then(read_file))
        .unwrap_or_else(of_build)
}

/// The first macOS that phux is built for (`tools/src/dev/blood.ts`).
const FIRST_MACOS: (u32, u32) = (14, 4);

/// Refuses a system that phux is not built for, before anything is downloaded
/// or replaced. `macos` is this Mac's version; none elsewhere.
pub(super) fn require_system(macos: Option<&str>) -> Result<(), UpdateError> {
    let Some(have) = macos else {
        return Ok(());
    };
    let mut parts = have.split('.').map(|part| part.parse().unwrap_or(0));
    if (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= FIRST_MACOS {
        return Ok(());
    }
    let (major, minor) = FIRST_MACOS;
    Err(UpdateError::OldSystem(format!(
        "phux needs macOS {major}.{minor} or newer; this Mac has {have}. \
         Nothing was installed."
    )))
}

/// This Mac's version, if it says one.
pub(super) fn macos() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let said = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    let version = String::from_utf8(said.stdout).ok()?.trim().to_owned();
    version
        .starts_with(|first: char| first.is_ascii_digit())
        .then_some(version)
}

pub(crate) fn read_file(bin_dir: &Path) -> Option<Channel> {
    written(bin_dir).map(Channel::follows)
}

/// The channel by the name that the file has for it.
fn written(bin_dir: &Path) -> Option<Channel> {
    let text = fs::read_to_string(bin_dir.join(CHANNEL_FILE)).ok()?;
    let text = text.trim();
    Channel::named(text).or_else(|| Channel::parse(text))
}

/// The name that this install still has for its channel, when that has
/// another one now.
pub(super) fn old_name(install: &Install) -> Option<Channel> {
    let bin_dir = install.bin_dir().filter(|_| install.source.is_mutable())?;
    let name = written(bin_dir).unwrap_or_else(built_for);
    (name != name.follows()).then_some(name)
}

/// Write the new name of the channel in the place of an old one, which is
/// returned.
pub(super) fn rename(install: &Install) -> Option<Channel> {
    let old = old_name(install)?;
    super::apply::remember(install.bin_dir()?, old.follows()).ok()?;
    Some(old)
}

pub(super) fn new_name(old: Channel) -> String {
    format!(
        "the {} channel is called {} now, and this phux follows it",
        old.as_str(),
        old.follows().as_str()
    )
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

#[cfg(test)]
mod tests {
    use phux_client_runtime::release::Channel;

    use super::{old_name, persist, read_file, rename, require_system, resolve};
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

    /// Whoever chose blood follows next, and hears of it once.
    #[test]
    fn blood_is_next_from_now_on() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join(super::CHANNEL_FILE);
        let mut install = Install {
            source: InstallSource::Nix,
            executable: dir.path().join("phux"),
            nixos: false,
            unknown_reason: None,
        };
        std::fs::write(&marker, "blood\n")?;
        assert_eq!(resolve(None, &install), Channel::Next);
        assert_eq!(rename(&install), None, "these files are not ours");
        install.source = InstallSource::DirectRelease;
        assert_eq!(old_name(&install), Some(Channel::Blood));
        assert_eq!(std::fs::read_to_string(&marker)?, "blood\n");
        assert_eq!(rename(&install), Some(Channel::Blood));
        assert_eq!(std::fs::read_to_string(&marker)?, "next\n");
        assert_eq!(rename(&install), None);
        Ok(())
    }

    #[test]
    fn an_older_mac_is_refused() {
        for (macos, starts) in [
            (Some("14.4"), true),
            (Some("15"), true),
            (Some("26.1.2"), true),
            (None, true),
            (Some("14.3.1"), false),
            (Some("14"), false),
            (Some("11.7.10"), false),
        ] {
            let said = require_system(macos);
            assert_eq!(said.is_ok(), starts, "{macos:?}: {said:?}");
        }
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
}
