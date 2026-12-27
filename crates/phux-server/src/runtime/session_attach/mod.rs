//! Kind-neutral SESSION ATTACH transaction. Apps capture unpublished runs;
//! the host alone publishes the aggregate barrier and releases live output.

pub(crate) mod prepare;
mod publication;
pub(crate) mod staging;
mod target;
#[cfg(test)]
mod tests;

/// [`prepare_panes`] for a first attach with no palette, driven to
/// completion: the geometry tests' path to the production viewport steps.
#[cfg(test)]
pub(crate) fn prepare_panes_now(
    state: &SharedState,
    client_id: ClientId,
    panes: &[AttachSnapshotPane],
    viewport: ViewportInfo,
) {
    let attach = SessionAttach {
        state,
        client_id,
        client_caps: ClientCapabilities::default(),
        same_session: false,
    };
    // Nothing in this path awaits an actor: no pump to fence, no prior
    // consumer, no palette to apply.
    futures_util::FutureExt::now_or_never(prepare_panes(attach, panes, viewport, &[]))
        .expect("a first attach with no palette prepares without waiting");
}
