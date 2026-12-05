//! Deliberate source advancement and immutable pointer replacement.
use super::git::is_commit_id;
use super::source::source_from_lock;
use super::*;

pub(super) fn update(
    runtime: &tokio::runtime::Runtime,
    name: Option<&str>,
    latest: bool,
    yes: bool,
    json: bool,
) -> Result<ExitCode, String> {
    let plugins = plugins_data_dir()?;
    let mut lock = read_lockfile(&plugins)?;
    let mut reports = Vec::new();
    for index in targets(&lock, name)? {
        let before_lock = lock.clone();
        let entry = lock.plugins[index].clone();
        let previous = previous_manifest(&plugins, &entry)?;
        let (source, mut staged) = prepare_update(runtime, &plugins, &entry, latest, yes)?;
        let (manifest, updated) = publish_staged(&plugins, &source, &mut staged)?;
        let directory = manifest.plugin_root.clone();
        lock.plugins[index] = updated;
        let (doc, _, before) =
            registry::prepare_managed_entry(manifest, None, Some(&previous), false)?;
        publication::publish(&plugins, doc, &lock, before, before_lock)?;
        reports.push(serde_json::json!({"id": entry.id, "version": staged.manifest.version, "rev": staged.resolved_rev, "dir": directory}));
    }
    Ok(report("updated", &reports, json))
}

fn prepare_update(
    runtime: &tokio::runtime::Runtime,
    plugins: &Path,
    entry: &PluginLockEntry,
    latest: bool,
    yes: bool,
) -> Result<(InstallSource, StagedPlugin), String> {
    let previous = previous_manifest(plugins, entry)?;
    if let Some(root) = previous.parent() {
        state::migrate(root, &entry.id)?;
    }
    let source = update_source(entry, latest)?;
    let mut staged = fetch_tree(
        &source,
        plugins,
        &entry.source_ref,
        pin_check(entry, latest),
    )?;
    if staged.manifest.id != entry.id {
        return Err(format!(
            "source {} now provides plugin id {} (expected {}); refusing to update",
            entry.source_ref, staged.manifest.id, entry.id
        ));
    }
    build_staged(
        runtime,
        &source,
        &mut staged,
        entry.build_steps.as_deref(),
        yes,
    )?;
    Ok((source, staged))
}

fn update_source(entry: &PluginLockEntry, latest: bool) -> Result<InstallSource, String> {
    let mut source = source_from_lock(entry)?;
    if !entry.branch.as_deref().is_some_and(is_commit_id) {
        return Ok(source);
    }
    if let InstallSource::Git { branch, .. } = &mut source {
        *branch = if latest {
            None
        } else {
            entry.rev.clone().or_else(|| entry.branch.clone())
        };
    }
    Ok(source)
}

fn pin_check(entry: &PluginLockEntry, latest: bool) -> Option<PinCheck<'_>> {
    entry.rev.as_deref().map(|previous| PinCheck {
        previous,
        branch: entry
            .branch
            .as_deref()
            .filter(|branch| !is_commit_id(branch)),
        pinned_sha: entry.branch.as_deref().is_some_and(is_commit_id),
        latest,
    })
}

pub(super) fn report(kind: &str, reports: &[serde_json::Value], json: bool) -> ExitCode {
    if json {
        let mut doc = serde_json::json!({"schema_version": 1});
        doc[kind] = serde_json::Value::Array(reports.to_vec());
        return crate::output::json(&doc);
    }
    if reports.is_empty() {
        outln!("no managed plugins installed");
    }
    for report in reports {
        outln!(
            "{kind} {} {}",
            report["id"].as_str().unwrap_or(""),
            report["version"].as_str().unwrap_or("")
        );
    }
    ExitCode::SUCCESS
}
