//! Restore exact locked content, never latest. Retained snapshots work offline.
use super::source::source_from_lock;
use super::*;

pub(super) fn restore(
    runtime: &tokio::runtime::Runtime,
    name: Option<&str>,
    yes: bool,
    json: bool,
) -> Result<ExitCode, String> {
    let plugins = plugins_data_dir()?;
    let mut lock = read_lockfile(&plugins)?;
    let mut reports = Vec::new();
    for index in targets(&lock, name)? {
        let before_lock = lock.clone();
        let mut entry = lock.plugins[index].clone();
        let (doc, before, version, directory) =
            prepare_restore(runtime, &plugins, &mut entry, yes)?;
        lock.plugins[index] = entry.clone();
        publication::publish(&plugins, doc, &lock, before, before_lock)?;
        reports.push(serde_json::json!({"id": entry.id, "version": version, "rev": entry.rev, "dir": directory}));
    }
    Ok(update::report("restored", &reports, json))
}

fn prepare_restore(
    runtime: &tokio::runtime::Runtime,
    plugins: &Path,
    entry: &mut PluginLockEntry,
    yes: bool,
) -> Result<
    (
        phux_config::document::ConfigDocument,
        String,
        String,
        PathBuf,
    ),
    String,
> {
    let previous = previous_manifest(plugins, entry)?;
    let directory = restore_one(runtime, plugins, entry, yes)?;
    let manifest = load_fetched_manifest(&directory, &entry.source_ref)?;
    if manifest.id != entry.id {
        return Err(format!(
            "locked content provides wrong plugin id for {}",
            entry.id
        ));
    }
    state::migrate(&directory, &entry.id)?;
    let version = manifest.version.clone();
    let (doc, _, before) = registry::prepare_managed_entry(manifest, None, Some(&previous), true)?;
    Ok((doc, before, version, directory))
}

fn restore_one(
    runtime: &tokio::runtime::Runtime,
    plugins: &Path,
    entry: &mut PluginLockEntry,
    yes: bool,
) -> Result<PathBuf, String> {
    if let Some(directory) = locked_directory(plugins, entry)? {
        if directory.exists() {
            store::verify(
                &directory,
                entry
                    .content_digest
                    .as_deref()
                    .ok_or("missing content digest")?,
            )?;
            return Ok(directory);
        }
        return reconstruct(runtime, plugins, entry, yes);
    }
    upgrade_v1(plugins, entry)
}

/// V1 has no content evidence: explicitly adopt the retained installed snapshot,
/// not current source. A missing legacy install cannot be restored truthfully.
fn upgrade_v1(plugins: &Path, entry: &mut PluginLockEntry) -> Result<PathBuf, String> {
    let previous = previous_manifest(plugins, entry)?;
    if !previous.is_file() {
        return Err(format!(
            "exact content unavailable for v1 plugin {}: no retained install at {}; update explicitly to advance source",
            entry.id,
            previous.display()
        ));
    }
    let root = previous.parent().ok_or("legacy manifest has no parent")?;
    let mut staged = fetch_tree(
        &InstallSource::Dir(root.to_path_buf()),
        plugins,
        &entry.source_ref,
        None,
    )?;
    if staged.manifest.id != entry.id {
        return Err(format!("legacy install id does not match {}", entry.id));
    }
    state::migrate(root, &entry.id)?;
    let (directory, digest) =
        store::publish(plugins, &entry.id, &staged.root, &mut staged.staging)?;
    entry.content_digest = Some(digest);
    entry.directory = Some(
        directory
            .strip_prefix(plugins)
            .map_err(|err| err.to_string())?
            .to_string_lossy()
            .into_owned(),
    );
    // No source_digest: legacy built output is not evidence of original source.
    Ok(directory)
}

fn exact_source(entry: &PluginLockEntry) -> Result<InstallSource, String> {
    let mut source = source_from_lock(entry)?;
    if let InstallSource::Git { branch, .. } = &mut source {
        let rev = entry
            .rev
            .as_ref()
            .filter(|rev| git::is_full_commit(rev))
            .ok_or("exact git commit unavailable in lock")?;
        *branch = Some(rev.clone());
    }
    Ok(source)
}

fn verify_source(
    staged: &StagedPlugin,
    entry: &PluginLockEntry,
    expected: &str,
) -> Result<(), String> {
    if staged.source_digest != expected {
        return Err(format!(
            "exact source unavailable for {}: source digest mismatch; refusing latest content",
            entry.id
        ));
    }
    if staged.manifest.id != entry.id {
        return Err("restored source id mismatch".to_owned());
    }
    Ok(())
}

fn reconstruct(
    runtime: &tokio::runtime::Runtime,
    plugins: &Path,
    entry: &PluginLockEntry,
    yes: bool,
) -> Result<PathBuf, String> {
    let expected_source = entry.source_digest.as_deref().ok_or_else(|| {
        format!(
            "exact source unavailable for {}; lock has no source digest",
            entry.id
        )
    })?;
    let source = exact_source(entry)?;
    let mut staged = fetch_tree(&source, plugins, &entry.source_ref, None)?;
    verify_source(&staged, entry, expected_source)?;
    build_staged(
        runtime,
        &source,
        &mut staged,
        entry.build_steps.as_deref(),
        yes,
    )?;
    store::verify(
        &staged.root,
        entry
            .content_digest
            .as_deref()
            .ok_or("missing content digest")?,
    )?;
    let (directory, _) = store::publish(plugins, &entry.id, &staged.root, &mut staged.staging)?;
    Ok(directory)
}
