//! One exact-origin native cleanup implementation, usable while the window is
//! alive and by its shutdown handoff. No UI state, replacement engine or registry.
use super::{OwnedPane, Retirement};
use phux_client_runtime::Client;
use phux_protocol::ids::OperationId;

pub(super) fn queue(r: &mut Retirement) -> Result<Option<OperationId>, String> {
    let client = r.scope.owner.clone();
    let organization = client.organization();
    let Some((key, revision, mut doc, _)) = organization.arrangement_document(&r.scope.session)
    else {
        request_arrangement(r, &client);
        return Ok(None);
    };
    if key != r.scope.arrangement {
        // Never withdraw entries from an arrangement that replaced our owner.
        r.panes.clear();
        return Ok(None);
    }
    if !observe(r) || r.panes.is_empty() {
        return Ok(None);
    }
    for pane in &r.panes {
        if pane.uncertain {
            return Err("Owned presentation has unknown delivery; no cleanup retry.".into());
        }
        if !super::retirement::remove_owned_placement(&mut doc, pane) {
            return Err(
                "Exact owned entry could not be removed; no substitute target used.".into(),
            );
        }
    }
    client.with_control(|control| {
        if !super::ownership::cleanup_control_current(&r.scope, control) {
            return Err("Original cleanup epoch/authority changed before handoff.".into());
        }
        if !r
            .panes
            .iter()
            .all(|pane| super::ownership::cleanup_entry_matches(&r.scope, pane, control))
        {
            return Err("Owned entry identity changed before cleanup; no mutation sent.".into());
        }
        control
            .replace_arrangement(r.scope.session, revision, &doc)
            .map(Some)
            .map_err(|why| format!("Owned cleanup was not queued: {why}"))
    })
}

fn observe(r: &mut Retirement) -> bool {
    let client = r.scope.owner.clone();
    for pane in &mut r.panes {
        if pane.identity.is_none() {
            let Some(identity) = client.with_control(|control| {
                super::ownership::cleanup_identity(&r.scope, pane, control)
            }) else {
                return false;
            };
            if !birth_matches(r.creations.iter(), pane, &identity) {
                return false;
            }
            pane.identity = Some(identity);
        }
        if let Some(create) = r.creations.iter_mut().find(|c| {
            c.birth
                .as_ref()
                .is_some_and(|birth| birth.target.resource == pane.resource)
        }) {
            create.placement.clone_from(&pane.identity);
        }
    }
    r.panes.retain(|pane| {
        client
            .with_control(|control| super::ownership::cleanup_identity(&r.scope, pane, control))
            .as_ref()
            .zip(pane.identity.as_ref())
            .is_some_and(|(current, expected)| super::ownership::same_placement(current, expected))
    });
    true
}

fn birth_matches<'a>(
    creations: impl Iterator<Item = &'a super::Creation>,
    pane: &OwnedPane,
    identity: &phux_plugin::ActionTarget,
) -> bool {
    let birth = creations
        .filter_map(|create| create.birth.as_ref())
        .find(|birth| birth.target.resource == pane.resource);
    birth.is_none_or(|birth| {
        identity.resource.as_ref() == Some(&birth.resource.to_string())
            && identity.activation == Some(birth.target.activation.get())
            && identity.instance.as_ref() == Some(&super::hex_id(birth.target.instance.as_bytes()))
    })
}

fn request_arrangement(r: &mut Retirement, client: &Client) {
    if r.requested_arrangement {
        return;
    }
    r.requested_arrangement = true;
    client.with_control(|control| {
        if super::ownership::cleanup_control_current(&r.scope, control) {
            let _ = control.fetch_arrangement(r.scope.arrangement);
        }
    });
}
