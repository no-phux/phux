//! Admit package-owner evidence without filesystem probes or inferred installs.
use super::*;
use crate::catalog::CatalogRow;

pub(super) fn facts(
    row: &CatalogRow,
    catalog: &CatalogSnapshot,
    owner: Option<&PackageObservation<'_>>,
) -> (HealthFact<PackageState>, HealthFact<String>) {
    let Some(owner) = owner else {
        return unknown("package owner observation unavailable");
    };
    let source = HealthSource::Package {
        observer: owner.observer.into(),
    };
    let matches: Vec<_> = owner
        .facts
        .iter()
        .filter(|fact| fact.manifest_path == row.manifest_path)
        .take(2)
        .collect();
    if matches.len() != 1 {
        return unknown("package owner supplied no unique observation for this configured path");
    }
    let fact = matches[0];
    if !identity_matches(row, fact)
        || !shape_valid(fact)
        || fact.reason.trim().is_empty()
        || owner.observer.trim().is_empty()
    {
        return unknown(
            "package owner identity, provenance shape or verification reason is invalid for this row",
        );
    }
    if !root_matches(row, catalog, fact) {
        return unknown(
            "package owner record targets a different code root than this configured declaration",
        );
    }
    let package = HealthFact::known(
        fact.state.clone(),
        source.clone(),
        owner.generation,
        &fact.reason,
    );
    let version = fact.version.as_ref().map_or_else(
        || {
            HealthFact::unknown(
                source.clone(),
                owner.generation,
                "package owner did not verify a version",
            )
        },
        |version| {
            HealthFact::known(
                version.clone(),
                source.clone(),
                owner.generation,
                &fact.reason,
            )
        },
    );
    (package, version)
}

fn root_matches(row: &CatalogRow, catalog: &CatalogSnapshot, fact: &PackageFact) -> bool {
    let Some(manifest) = catalog
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
    else {
        return true;
    };
    match &fact.state {
        PackageState::Installed { root, .. } | PackageState::Linked { root } => {
            *root == manifest.plugin_root
        }
        PackageState::Missing | PackageState::Failed => true,
    }
}

fn shape_valid(fact: &PackageFact) -> bool {
    match &fact.state {
        PackageState::Installed { root, revision } => {
            root.is_absolute() && !revision.trim().is_empty()
        }
        PackageState::Linked { root } => root.is_absolute(),
        PackageState::Missing | PackageState::Failed => true,
    }
}

fn identity_matches(row: &CatalogRow, fact: &PackageFact) -> bool {
    match (&row.plugin_id, &fact.plugin_id) {
        (Some(expected), Some(observed)) => expected == observed,
        (Some(_), None) => false,
        _ => true,
    }
}

fn unknown(reason: &str) -> (HealthFact<PackageState>, HealthFact<String>) {
    (
        HealthFact::unknown(unavailable("package"), None, reason),
        HealthFact::unknown(unavailable("package"), None, reason),
    )
}
