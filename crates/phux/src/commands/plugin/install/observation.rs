//! Read-only package-owner evidence. No recovery, publication, config reload or
//! cached-health decoding occurs here. Adapters consume this one collector.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use phux_config::plugin::{self, PluginConfigEntry, PluginManifest, PluginManifestError};
use phux_plugin::catalog::{CatalogRow, CatalogSnapshot};
use phux_plugin::health::{PackageFact, PackageObservation, PackageState};

use super::super::lock::{self, PluginLockFile};
use super::{locked_directory, previous_manifest, store};

/// Owned package facts scoped to exactly the supplied catalog intent.
pub(in crate::commands) struct PackageEvidence {
    pub(in crate::commands) facts: Vec<PackageFact>,
    pub(in crate::commands) diagnostics: Vec<String>,
    manifests: BTreeMap<PathBuf, PluginManifest>,
}
impl PackageEvidence {
    pub(in crate::commands) fn as_observation(&self) -> PackageObservation<'_> {
        PackageObservation {
            observer: "local-package-store/lock-v2",
            generation: None,
            facts: &self.facts,
        }
    }
    pub(in crate::commands::plugin) fn manifest(&self, path: &Path) -> Option<&PluginManifest> {
        self.manifests.get(path)
    }
}

/// Observe actual lock/content/linked facts without mutating the store. An error
/// means the owner is unavailable (including busy, future/duplicate locks or a
/// pending journal); callers must project None, never guess installed/linked.
/// Successful legacy-v1 rows without sealed identity remain omitted/Unknown,
/// with a precise diagnostic. No later source generation replaces `source`.
pub(in crate::commands) fn observe_packages(
    source: &CatalogSnapshot,
) -> Result<PackageEvidence, String> {
    if source.rows.len() > phux_plugin::health::MAX_HEALTH_ROWS {
        return Err("package observation exceeds the shared row bound".to_owned());
    }
    let view = StoreView::open()?;
    let mut evidence = PackageEvidence {
        facts: Vec::new(),
        diagnostics: Vec::new(),
        manifests: BTreeMap::new(),
    };
    for row in &source.rows {
        observe_row(&view, row, &mut evidence);
    }
    view.recheck()?;
    recheck_source(source)?;
    Ok(evidence)
}

struct StoreView {
    owner: PathBuf,
    owner_stat: Option<std::fs::Metadata>,
    root: PathBuf,
    lock: PluginLockFile,
    text: Option<String>,
    fence: Option<std::fs::File>,
}
impl StoreView {
    fn open() -> Result<Self, String> {
        Self::open_in(managed_owner()?)
    }
    fn open_in(owner: PathBuf) -> Result<Self, String> {
        let owner_stat = directory_stat(&owner)?;
        let root = canonical_or_missing(&owner.join("plugins"))?;
        let fence = read_fence(&root)?;
        no_pending_publication(&root)?;
        let text = lock_text(&root)?;
        let lock = text.as_ref().map_or_else(
            || Ok(PluginLockFile::default()),
            |text| lock::parse_lockfile(&root, text),
        )?;
        Ok(Self {
            owner,
            owner_stat,
            root,
            lock,
            text,
            fence,
        })
    }
    fn has_same_owner(&self) -> Result<bool, String> {
        Ok(managed_owner()? == self.owner
            && canonical_or_missing(&self.owner.join("plugins"))? == self.root
            && same_directory(
                self.owner_stat.as_ref(),
                directory_stat(&self.owner)?.as_ref(),
            ))
    }
    fn recheck(&self) -> Result<(), String> {
        no_pending_publication(&self.root)?;
        if lock_text(&self.root)? != self.text || !self.has_same_owner()? {
            return Err("package store changed during observation; retry".to_owned());
        }
        match &self.fence {
            Some(file) => verify_fence(file, &self.root.join(".writer.lock")),
            None if self.root.join(".writer.lock").exists() => {
                Err("package writer appeared during observation; retry".to_owned())
            }
            None => Ok(()),
        }
    }
}
fn managed_owner() -> Result<PathBuf, String> {
    let root = plugin::installed_dir().ok_or("package owner data directory is unavailable")?;
    if !root.is_absolute() {
        return Err("package data directory is not absolute".to_owned());
    }
    root.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "package store has no owner".to_owned())
}
fn canonical_or_missing(root: &Path) -> Result<PathBuf, String> {
    match root.canonicalize() {
        Ok(root) => Ok(root),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(root.to_path_buf()),
        Err(err) => Err(format!(
            "could not resolve package store {}: {err}",
            root.display()
        )),
    }
}
fn directory_stat(path: &Path) -> Result<Option<std::fs::Metadata>, String> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(Some(meta)),
        Ok(_) => Err("package owner is not a directory".to_owned()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("package owner unavailable: {err}")),
    }
}
fn same_directory(before: Option<&std::fs::Metadata>, after: Option<&std::fs::Metadata>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt as _;
                before.dev() == after.dev() && before.ino() == after.ino()
            }
            #[cfg(not(unix))]
            {
                before.is_dir() && after.is_dir()
            }
        }
        _ => false,
    }
}
fn read_fence(root: &Path) -> Result<Option<std::fs::File>, String> {
    let path = root.join(".writer.lock");
    let Some(file) = open_record(&path)? else {
        return Ok(None);
    };
    file.try_lock_shared()
        .map_err(|err| format!("package writer busy or unavailable: {err}"))?;
    verify_fence(&file, &path)?;
    Ok(Some(file))
}
fn verify_fence(file: &std::fs::File, path: &Path) -> Result<(), String> {
    let held = file.metadata().map_err(|err| err.to_string())?;
    let current = std::fs::symlink_metadata(path).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if held.dev() != current.dev() || held.ino() != current.ino() {
            return Err("package writer fence was replaced; retry".to_owned());
        }
    }
    if !held.is_file() || !current.is_file() {
        return Err("package writer fence is not a regular file".to_owned());
    }
    Ok(())
}
fn no_pending_publication(root: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(root.join(".publication.json")) {
        Ok(_) => Err("package publication pending recovery; observation is unknown (no files were rewritten)".to_owned()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("package publication status unavailable: {err}")),
    }
}
fn open_record(path: &Path) -> Result<Option<std::fs::File>, String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(format!(
                "package record unavailable at {}: {err}",
                path.display()
            ));
        }
    };
    if !file.metadata().map_err(|err| err.to_string())?.is_file() {
        return Err(format!(
            "package record is not a regular file: {}",
            path.display()
        ));
    }
    Ok(Some(file))
}
fn lock_text(root: &Path) -> Result<Option<String>, String> {
    use std::io::Read as _;
    const MAX_LOCK_BYTES: u64 = 16 * 1024 * 1024;
    let path = lock::lockfile_path(root);
    let Some(mut file) = open_record(&path)? else {
        return Ok(None);
    };
    let mut text = String::new();
    (&mut file)
        .take(MAX_LOCK_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|err| format!("package lock unavailable: {err}"))?;
    if text.len() as u64 > MAX_LOCK_BYTES {
        return Err("package lock exceeds observation capacity".to_owned());
    }
    verify_fence(&file, &path)?;
    Ok(Some(text))
}

fn observe_row(view: &StoreView, row: &CatalogRow, evidence: &mut PackageEvidence) {
    let manifest = match plugin::load_plugin_manifest(&row.manifest_path) {
        Ok(manifest) => manifest,
        Err(err) => {
            evidence.facts.push(load_failure(row, &err));
            return;
        }
    };
    let result = classify(view, &manifest);
    match result {
        Ok(Some((state, reason))) => evidence.facts.push(PackageFact {
            manifest_path: row.manifest_path.clone(),
            plugin_id: Some(manifest.id.clone()),
            state,
            version: Some(manifest.version.clone()),
            reason,
        }),
        Ok(None) => evidence.diagnostics.push(format!(
            "{}: legacy v1 content is not sealed; restore to adopt its exact snapshot",
            row.manifest_path.display()
        )),
        Err(reason) => evidence.facts.push(PackageFact {
            manifest_path: row.manifest_path.clone(),
            plugin_id: Some(manifest.id.clone()),
            state: PackageState::Failed,
            version: None,
            reason,
        }),
    }
    evidence
        .manifests
        .insert(row.manifest_path.clone(), manifest);
}
fn load_failure(row: &CatalogRow, error: &PluginManifestError) -> PackageFact {
    let missing =
        matches!(error, PluginManifestError::Io(err) if err.kind() == std::io::ErrorKind::NotFound);
    PackageFact {
        manifest_path: row.manifest_path.clone(),
        plugin_id: row.plugin_id.clone(),
        state: if missing {
            PackageState::Missing
        } else {
            PackageState::Failed
        },
        version: None,
        reason: format!("package manifest {}: {error}", row.manifest_path.display()),
    }
}

fn classify(
    view: &StoreView,
    manifest: &PluginManifest,
) -> Result<Option<(PackageState, String)>, String> {
    if let Some(entry) = view
        .lock
        .plugins
        .iter()
        .find(|entry| entry.id == manifest.id)
    {
        let expected = previous_manifest(&view.root, entry)?;
        if same_path(&expected, &manifest.manifest_path) {
            let Some(root) = locked_directory(&view.root, entry)? else {
                return Ok(None);
            };
            let digest = entry
                .content_digest
                .as_deref()
                .ok_or("locked content digest missing")?;
            verify_revision(&view.root, &root, digest)?;
            return Ok(Some((
                PackageState::Installed {
                    root: manifest.plugin_root.clone(),
                    revision: digest.to_owned(),
                },
                "plugins.lock exact revision and content digest verified".to_owned(),
            )));
        }
    }
    if manifest.plugin_root.starts_with(&view.root) {
        return classify_bundle(view, manifest).map(Some);
    }
    Ok(Some((
        PackageState::Linked {
            root: manifest.plugin_root.clone(),
        },
        "explicit configured external mutable source; not an installed revision".to_owned(),
    )))
}
fn classify_bundle(
    view: &StoreView,
    manifest: &PluginManifest,
) -> Result<(PackageState, String), String> {
    // Both current and retained built-in snapshots are immutable and verifiable.
    let (root, digest) = bundle_address(&view.root, &manifest.plugin_root)?;
    let selected = verify_bundle_owner(view)?;
    if root != selected {
        verify_revision(&view.root, &root, &digest)?;
    }
    verify_bundle_stamp(&root)?;
    Ok((
        PackageState::Installed {
            root: manifest.plugin_root.clone(),
            revision: digest,
        },
        "immutable built-in snapshot and content digest verified (current or retained)".to_owned(),
    ))
}
fn verify_bundle_owner(view: &StoreView) -> Result<PathBuf, String> {
    let selected = phux_config::distro::bundled_snapshot(&view.owner)
        .map_err(|err| err.to_string())?
        .ok_or("bundled owner selector is unavailable")?;
    let selected = selected.canonicalize().map_err(|err| err.to_string())?;
    let (root, digest) = bundle_address(&view.root, &selected)?;
    if root != selected {
        return Err("bundled owner selector is not an exact snapshot root".to_owned());
    }
    verify_revision(&view.root, &root, &digest)?;
    verify_bundle_stamp(&root)?;
    Ok(root)
}
fn verify_bundle_stamp(root: &Path) -> Result<(), String> {
    use std::io::Read as _;
    let file =
        open_record(&root.join(".phux-bundled"))?.ok_or("bundled revision lacks owner stamp")?;
    let mut stamp = String::new();
    file.take(513)
        .read_to_string(&mut stamp)
        .map_err(|err| err.to_string())?;
    if stamp.len() > 512
        || !stamp.starts_with("Immutable built-in phux bundle ")
        || !stamp.ends_with('\n')
    {
        return Err("bundled revision has an invalid owner stamp".to_owned());
    }
    Ok(())
}

fn bundle_address(plugins: &Path, plugin_root: &Path) -> Result<(PathBuf, String), String> {
    let relative = plugin_root
        .strip_prefix(plugins)
        .map_err(|err| err.to_string())?;
    let parts = relative.components().collect::<Vec<_>>();
    if parts.len() < 3 {
        return Err("unrecorded managed package root".to_owned());
    }
    let expected = phux_plugin::paths::identity_component(super::bundled::BUNDLE_ID);
    if parts[0].as_os_str() != "revisions" || parts[1].as_os_str() != expected.as_str() {
        return Err(
            "configured managed root does not match an installed lock or bundled revision"
                .to_owned(),
        );
    }
    let digest = parts[2]
        .as_os_str()
        .to_str()
        .ok_or("invalid bundled content identity")?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid bundled content identity".to_owned());
    }
    Ok((
        store::revision_path(plugins, super::bundled::BUNDLE_ID, digest),
        digest.to_owned(),
    ))
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.canonicalize().is_ok_and(|left| left == right)
}
fn verify_revision(plugins: &Path, root: &Path, digest: &str) -> Result<(), String> {
    let mut current = plugins.to_path_buf();
    for component in root
        .strip_prefix(plugins)
        .map_err(|err| err.to_string())?
        .components()
    {
        current.push(component);
        if std::fs::symlink_metadata(&current)
            .map_err(|err| err.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err(format!(
                "managed revision contains a symlink at {}",
                current.display()
            ));
        }
    }
    store::verify(root, digest)
}
fn recheck_source(source: &CatalogSnapshot) -> Result<(), String> {
    let entries = source
        .rows
        .iter()
        .map(|row| PluginConfigEntry {
            manifest: row.manifest_path.clone(),
            enabled: row.enabled,
        })
        .collect::<Vec<_>>();
    let checked = CatalogSnapshot::from_entries(Path::new("/"), &entries, source.generation);
    if !phux_plugin::activation::same_source(source, &checked) {
        return Err("configured source changed during package observation; no later generation was adopted; retry".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(root: &Path, command: &str) {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join("phux-plugin.toml"), format!("id = 'same-id'\nname = 'Same'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n[[actions]]\nid = 'run'\ntitle = 'Run'\ncommand = ['{command}']\n")).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn replaced_logical_owner_is_not_the_same_directory_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let owner = tmp.path().join("owner");
        std::fs::create_dir(&owner).unwrap();
        let before = directory_stat(&owner).unwrap();
        std::fs::rename(&owner, tmp.path().join("old-owner")).unwrap();
        std::fs::create_dir(&owner).unwrap();
        let after = directory_stat(&owner).unwrap();
        assert!(!same_directory(before.as_ref(), after.as_ref()));
    }

    #[test]
    fn retained_builtin_content_is_verified_against_a_valid_current_owner() {
        let tmp = tempfile::tempdir().unwrap();
        let files = [
            ("distros/starter/starter.toml", "# built-in\n"),
            (
                "plugins/demo/phux-plugin.toml",
                "id='example.retained'\nname='Retained'\nversion='0.1.0'\nmin_phux_version='0.0.1'\n",
            ),
        ];
        let old = super::super::bundled::materialize(tmp.path(), &files, "one").unwrap();
        let new = super::super::bundled::materialize(tmp.path(), &files, "two").unwrap();
        let manifest = plugin::load_plugin_manifest(&old.join("plugins/demo")).unwrap();
        let view = StoreView::open_in(tmp.path().to_path_buf()).unwrap();
        let (state, _) = classify(&view, &manifest).unwrap().unwrap();
        assert_ne!(old, new);
        assert!(
            matches!(state, PackageState::Installed { root, .. } if root == manifest.plugin_root)
        );
        std::fs::write(new.join(".phux-bundled"), "tampered current owner").unwrap();
        assert!(
            classify(&view, &manifest)
                .unwrap_err()
                .contains("digest mismatch")
        );
    }

    #[test]
    fn changed_declarations_at_the_same_id_version_and_path_are_not_a_new_adopted_generation() {
        let tmp = tempfile::tempdir().unwrap();
        fixture(tmp.path(), "true");
        let entries = [PluginConfigEntry {
            manifest: tmp.path().join("phux-plugin.toml"),
            enabled: true,
        }];
        let captured = CatalogSnapshot::from_entries(Path::new("/"), &entries, 7);
        fixture(tmp.path(), "false");
        assert!(
            recheck_source(&captured)
                .unwrap_err()
                .contains("no later generation was adopted")
        );
        assert_eq!(captured.generation, 7);
    }
    #[cfg(unix)]
    #[test]
    fn retargeted_manifest_alias_cannot_lend_another_root_package_facts() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        let new = tmp.path().join("new");
        let alias = tmp.path().join("alias.toml");
        fixture(&old, "true");
        fixture(&new, "true");
        std::os::unix::fs::symlink(old.join("phux-plugin.toml"), &alias).unwrap();
        let source = CatalogSnapshot::from_entries(
            Path::new("/"),
            &[PluginConfigEntry {
                manifest: alias.clone(),
                enabled: true,
            }],
            11,
        );
        std::fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(new.join("phux-plugin.toml"), &alias).unwrap();
        assert!(recheck_source(&source).is_err());
    }
}
