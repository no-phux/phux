// -----------------------------------------------------------------------------
// Filtered results: what an admitted row returns.
// -----------------------------------------------------------------------------

fn resource_ids(snapshot: &SessionSnapshot) -> Vec<WireResourceId> {
    snapshot
        .resources
        .iter()
        .map(|resource| resource.id.clone())
        .collect()
}
