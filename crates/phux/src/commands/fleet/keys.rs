//! Fleet signing keys are raw Ed25519 seeds. Only the public key is printable.

use std::fs::{File, Metadata};
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use ed25519_dalek::{SECRET_KEY_LENGTH as SEED_LEN, SigningKey};
use rustix::fs::{Mode, OFlags};

const OPEN_FLAGS: OFlags = OFlags::CLOEXEC
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

pub(super) fn generate(path: &Path) -> Result<String, String> {
    let mut seed = [0; SEED_LEN];
    getrandom::fill(&mut seed).map_err(|_| "could not generate fleet key randomness")?;
    let mut file = rustix::fs::open(
        path,
        OPEN_FLAGS | OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
        Mode::RUSR | Mode::WUSR,
    )
    .map(File::from)
    .map_err(|err| format!("could not create new fleet key: {err}"))?;
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))
        .map_err(|err| format!("could not set fleet key permissions: {err}"))?;
    file.write_all(&seed)
        .and_then(|()| file.sync_all())
        .map_err(|err| format!("could not save fleet key: {err}"))?;
    Ok(hex::encode(
        SigningKey::from_bytes(&seed).verifying_key().as_bytes(),
    ))
}

pub(super) fn load(path: &Path) -> Result<SigningKey, String> {
    // Validate the opened descriptor so a path substitution cannot bypass checks.
    let mut file = rustix::fs::open(
        path,
        OPEN_FLAGS | OFlags::RDONLY | OFlags::NOCTTY,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|err| format!("could not open fleet key: {err}"))?;
    let metadata = file
        .metadata()
        .map_err(|err| format!("could not inspect fleet key: {err}"))?;
    validate(&metadata, rustix::process::geteuid().as_raw())?;

    let mut seed = [0; SEED_LEN];
    file.read_exact(&mut seed)
        .map_err(|_| "could not read fleet key")?;
    // Catch growth after stat without allocating based on the file size.
    if file
        .read(&mut [0])
        .map_err(|_| "could not read fleet key")?
        != 0
    {
        return Err("fleet key must contain exactly 32 bytes".into());
    }
    Ok(SigningKey::from_bytes(&seed))
}

fn validate(metadata: &Metadata, owner: u32) -> Result<(), String> {
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err("fleet key must be a regular file with a single link".into());
    }
    if metadata.uid() != owner {
        return Err("fleet key must belong to the current user".into());
    }
    if !matches!(metadata.mode() & 0o7777, 0o400 | 0o600) {
        return Err("fleet key permissions must be 0600 or 0400".into());
    }
    if metadata.len() != SEED_LEN as u64 {
        return Err("fleet key must contain exactly 32 bytes".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn generates_private_seed_once() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|err| err.to_string())?;
        let path = dir.path().join("key");
        let public = generate(&path)?;
        let metadata = path.metadata().map_err(|err| err.to_string())?;
        assert_eq!(metadata.mode() & 0o7777, 0o600);
        assert_eq!(metadata.len(), 32);
        assert!(validate(&metadata, metadata.uid() ^ 1).is_err());
        assert!(generate(&path).is_err());
        assert_eq!(public, hex::encode(load(&path)?.verifying_key().as_bytes()));
        assert_ne!(public, generate(&dir.path().join("other"))?);
        Ok(())
    }

    #[test]
    fn rejects_links_and_special_files() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let key = dir.path().join("key");
        let link = dir.path().join("link");
        symlink(&key, &link)?;
        assert!(generate(&link).is_err());
        generate(&key).map_err(std::io::Error::other)?;
        assert!(load(&link).is_err());
        fs::hard_link(&key, dir.path().join("alias"))?;
        assert!(load(&key).is_err());
        assert!(load(dir.path()).is_err());
        let fifo = dir.path().join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()?
                .success()
        );
        assert!(load(&fifo).is_err());
        Ok(())
    }

    #[test]
    fn requires_private_permissions() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("key");
        fs::write(&path, [42; SEED_LEN])?;
        for mode in [0o640, 0o602, 0o700] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
            assert!(load(&path).is_err());
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
        let key = load(&path).map_err(std::io::Error::other)?;
        assert_eq!(key.to_bytes(), [42; SEED_LEN]);
        Ok(())
    }

    #[test]
    fn requires_exact_raw_length() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("key");
        fs::write(&path, [])?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        for len in [0, 31, 33, 1 << 30] {
            File::options().write(true).open(&path)?.set_len(len)?;
            assert!(load(&path).is_err());
        }
        Ok(())
    }
}
