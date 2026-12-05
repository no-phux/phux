use super::*;
use crate::activation;
use crate::catalog::{CatalogEntry, CatalogRow, Contribution};

pub(super) fn summary(
    configured: &CatalogSnapshot,
    frontend: Option<&FrontendObservation<'_>>,
) -> HealthFact<FrontendHealth> {
    let Some(client) = usable(frontend) else {
        return HealthFact::unknown(
            unavailable("frontend"),
            None,
            "no live in-process frontend observer supplied; another client's activity is unknown",
        );
    };
    HealthFact::known(
        FrontendHealth {
            generation: client.catalog.generation,
            matches_configured_source: activation::same_source(configured, client.catalog),
            rejected: client.rejected.map(bounded),
        },
        source(client),
        Some(client.catalog.generation),
        "actual catalog installed in this calling frontend; retained registrations are reported separately",
    )
}

pub(super) fn populate(
    plugin: &mut PluginHealth,
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    frontend: Option<&FrontendObservation<'_>>,
) {
    let client = usable(frontend);
    if plugin.configured {
        for entry in configured
            .entries
            .iter()
            .filter(|entry| Some(&entry.id.plugin) == row.plugin_id.as_ref())
        {
            plugin.contributions.push(entry_health(entry, client));
        }
        for id in &row.unavailable_contributions {
            plugin
                .contributions
                .push(unavailable_entry(id, row, configured));
        }
        plugin.ui = current_ui(row, configured, client);
    }
    append_retained(plugin, row, configured, client);
}

fn usable<'a, 'b>(
    frontend: Option<&'a FrontendObservation<'b>>,
) -> Option<&'a FrontendObservation<'b>> {
    frontend
        .filter(|client| !client.adapter.trim().is_empty() && !client.incarnation.trim().is_empty())
}

fn source(client: &FrontendObservation<'_>) -> HealthSource {
    HealthSource::Frontend {
        adapter: client.adapter.into(),
        incarnation: client.incarnation.into(),
    }
}

fn entry_health(
    entry: &CatalogEntry,
    client: Option<&FrontendObservation<'_>>,
) -> ContributionHealth {
    let Some(client) = client else {
        return ContributionHealth {
            id: entry.id.clone(),
            plugin_root: entry.plugin_root.clone(),
            unsupported_capabilities: Vec::new(),
            supported: HealthFact::unknown(
                unavailable("frontend"),
                None,
                "native support unknown without this client's observer",
            ),
            activation: HealthFact::unknown(
                unavailable("frontend"),
                None,
                "native registration unknown; manifest validity is not activation",
            ),
        };
    };
    let overrides: Vec<_> = client
        .overrides
        .iter()
        .filter(|fact| fact.id == entry.id)
        .take(2)
        .collect();
    let missing = missing_capabilities(entry, client);
    let (support, reason) = entry_support(entry, client, &overrides, &missing);
    ContributionHealth {
        id: entry.id.clone(),
        plugin_root: entry.plugin_root.clone(),
        activation: entry_activation(
            entry,
            client,
            support,
            overrides.first().copied(),
            overrides.len() > 1,
        ),
        supported: support.map_or_else(
            || HealthFact::unknown(source(client), Some(client.catalog.generation), &reason),
            |support| {
                HealthFact::known(
                    support,
                    source(client),
                    Some(client.catalog.generation),
                    &reason,
                )
            },
        ),
        unsupported_capabilities: missing,
    }
}

fn missing_capabilities(entry: &CatalogEntry, client: &FrontendObservation<'_>) -> Vec<Capability> {
    let Contribution::Action(action) = &entry.contribution else {
        return Vec::new();
    };
    action
        .capabilities
        .iter()
        .filter(|capability| !client.capabilities.contains(capability))
        .copied()
        .collect()
}

fn entry_support(
    entry: &CatalogEntry,
    client: &FrontendObservation<'_>,
    overrides: &[&ContributionOverride],
    missing: &[Capability],
) -> (Option<ContributionSupport>, String) {
    if overrides.len() > 1 {
        return (
            None,
            "ambiguous frontend support observations for this typed identity".into(),
        );
    }
    let (mut support, mut reason) = if let Some(fact) = overrides.first() {
        (fact.support, fact.reason.clone())
    } else if client.supported_kinds.contains(&entry.id.kind) {
        (
            ContributionSupport::Supported,
            format!(
                "{} implements {:?} contributions",
                client.adapter, entry.id.kind
            ),
        )
    } else {
        (
            ContributionSupport::Unsupported,
            format!(
                "{} does not implement {:?} contributions",
                client.adapter, entry.id.kind
            ),
        )
    };
    if support == ContributionSupport::Supported && !missing.is_empty() {
        support = ContributionSupport::Partial;
        reason = format!("{reason}; unsupported declared effect capabilities: {missing:?}");
    }
    (Some(support), reason)
}

fn entry_activation(
    entry: &CatalogEntry,
    client: &FrontendObservation<'_>,
    support: Option<ContributionSupport>,
    fact: Option<&ContributionOverride>,
    ambiguous: bool,
) -> HealthFact<ContributionState> {
    let evidence = source(client);
    let generation = Some(client.catalog.generation);
    if ambiguous {
        return HealthFact::unknown(evidence, generation, "ambiguous native observations");
    }
    if !client.catalog.entries.contains(entry) {
        return HealthFact::known(
            ContributionState::Inactive,
            evidence,
            generation,
            "this exact declaration/root is not in the calling frontend's installed catalog; retained declarations are separate",
        );
    }
    let registered = client.active.contains(&entry.id);
    if support == Some(ContributionSupport::Unsupported) && registered {
        return HealthFact::unknown(
            evidence,
            generation,
            "frontend supplied contradictory unsupported and registered facts",
        );
    }
    if let Some(state) = fact.and_then(|fact| fact.state) {
        return exception_activation(state, registered, fact, evidence, generation);
    }
    let state = if registered {
        ContributionState::Active
    } else {
        ContributionState::Inactive
    };
    HealthFact::known(
        state,
        evidence,
        generation,
        if registered {
            "actually registered in this calling frontend; not proof of a running child"
        } else {
            "not present in this calling frontend's complete native registration set"
        },
    )
}

fn exception_activation(
    state: ContributionState,
    registered: bool,
    fact: Option<&ContributionOverride>,
    evidence: HealthSource,
    generation: Option<u64>,
) -> HealthFact<ContributionState> {
    if state == ContributionState::Active && !registered
        || state == ContributionState::Inactive && registered
    {
        return HealthFact::unknown(
            evidence,
            generation,
            "frontend registration and per-entry exception contradict one another",
        );
    }
    HealthFact::known(
        state,
        evidence,
        generation,
        fact.map_or("native owner exception", |fact| &fact.reason),
    )
}

fn unavailable_entry(
    id: &ContributionId,
    row: &CatalogRow,
    configured: &CatalogSnapshot,
) -> ContributionHealth {
    let reason = exclusion_reason(id, row);
    let root = configured
        .manifests
        .iter()
        .find(|manifest| manifest.id == id.plugin)
        .map_or_else(PathBuf::new, |manifest| manifest.plugin_root.clone());
    ContributionHealth {
        id: id.clone(),
        plugin_root: root,
        unsupported_capabilities: Vec::new(),
        supported: HealthFact::known(
            ContributionSupport::Unsupported,
            HealthSource::Catalog,
            Some(configured.generation),
            &reason,
        ),
        activation: HealthFact::known(
            ContributionState::Inactive,
            HealthSource::Catalog,
            Some(configured.generation),
            &reason,
        ),
    }
}

fn exclusion_reason(id: &ContributionId, row: &CatalogRow) -> String {
    let prefix = if id.kind == ContributionKind::Profile {
        "profile".into()
    } else {
        format!("{:?}", id.kind)
    };
    let label = format!("{prefix} {:?}", id.local);
    row.diagnostics
        .iter()
        .find(|reason| reason.starts_with(&label))
        .map_or_else(
            || format!("{label} excluded by shared platform/dependency projection"),
            Clone::clone,
        )
}

fn append_retained(
    plugin: &mut PluginHealth,
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    client: Option<&FrontendObservation<'_>>,
) {
    let Some(client) = client else {
        return;
    };
    let Some(installed_row) = client
        .catalog
        .rows
        .iter()
        .find(|installed| installed.manifest_path == row.manifest_path)
    else {
        return;
    };
    if let Some(manifest) = client
        .catalog
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == installed_row.plugin_id.as_ref())
    {
        plugin.frontend_version = HealthFact::known(
            manifest.version.clone(),
            source(client),
            Some(client.catalog.generation),
            "manifest version in this calling frontend's actual installed catalog",
        );
    }
    for entry in client
        .catalog
        .entries
        .iter()
        .filter(|entry| Some(&entry.id.plugin) == installed_row.plugin_id.as_ref())
    {
        if plugin.configured && configured.entries.contains(entry) {
            continue;
        }
        plugin
            .retained_contributions
            .push(entry_health(entry, Some(client)));
    }
    let old_ui = current_ui(installed_row, client.catalog, Some(client));
    for ui in old_ui {
        if plugin.ui.iter().any(|current| {
            current.plugin_id == ui.plugin_id
                && current.plugin_root == ui.plugin_root
                && current.contract == ui.contract
        }) && ui_declaration_equal(installed_row, configured, client.catalog)
        {
            continue;
        }
        plugin.retained_ui.push(ui);
    }
}

fn ui_declaration_equal(
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    installed: &CatalogSnapshot,
) -> bool {
    let current = configured
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
        .and_then(|manifest| manifest.ui.as_ref());
    let actual = installed
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
        .and_then(|manifest| manifest.ui.as_ref());
    current == actual
}

fn current_ui(
    row: &CatalogRow,
    catalog: &CatalogSnapshot,
    client: Option<&FrontendObservation<'_>>,
) -> Vec<UiHealth> {
    let Some(manifest) = catalog
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
    else {
        return Vec::new();
    };
    let Some(ui) = &manifest.ui else {
        return Vec::new();
    };
    let (supported, activation) = ui_facts(manifest, client);
    vec![UiHealth {
        plugin_id: manifest.id.clone(),
        plugin_root: manifest.plugin_root.clone(),
        contract: ui.contract.clone(),
        supported,
        activation,
    }]
}

fn ui_facts(
    manifest: &phux_config::plugin::PluginManifest,
    client: Option<&FrontendObservation<'_>>,
) -> (
    HealthFact<ContributionSupport>,
    HealthFact<ContributionState>,
) {
    let Some(client) = client else {
        return (
            HealthFact::unknown(
                unavailable("frontend"),
                None,
                "confined script-tier support unknown without a frontend observer",
            ),
            HealthFact::unknown(
                unavailable("frontend"),
                None,
                "script instance registration unknown",
            ),
        );
    };
    let support = if client.ui.supported {
        ContributionSupport::Supported
    } else {
        ContributionSupport::Unsupported
    };
    let registered = client.active_ui.contains(&manifest.id);
    let installed = client.catalog.manifests.iter().any(|actual| {
        actual.id == manifest.id
            && actual.plugin_root == manifest.plugin_root
            && actual.ui == manifest.ui
    });
    let supported = HealthFact::known(
        support,
        source(client),
        Some(client.catalog.generation),
        &client.ui.reason,
    );
    let active = if registered && !client.ui.supported {
        HealthFact::unknown(
            source(client),
            Some(client.catalog.generation),
            "frontend supplied contradictory script support and registration facts",
        )
    } else {
        let state = if installed && registered {
            ContributionState::Active
        } else {
            ContributionState::Inactive
        };
        HealthFact::known(
            state,
            source(client),
            Some(client.catalog.generation),
            if installed && registered {
                "confined script tier actually instantiated in this calling frontend"
            } else {
                "this exact script declaration is not instantiated in the calling frontend"
            },
        )
    };
    (supported, active)
}
