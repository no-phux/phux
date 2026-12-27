//! Resolving a selector to panes, with whatever reads its form needs.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

use super::{fetch_tag_index, resolve_agent_on};
use crate::attach::connection::Connection;
use crate::selector::{self, AgentResolveError, Arrangements, ResolveContext, Selector};

/// Resolve a form that needs reads beyond the snapshot, doing those reads
/// on `conn`. A failed tag or key read resolves as a miss; a failed layout
/// read is an error, since without it a tab would mean its whole session.
async fn resolve_with_reads(
    conn: &mut Connection,
    selector: &Selector,
    snapshot: &SessionSnapshot,
) -> Result<Vec<ResourceId>, AgentResolveError> {
    let matches = match selector {
        Selector::Tag(_) => {
            let tags = fetch_tag_index(conn, snapshot).await;
            selector::resolve_with_tags(selector, snapshot, &tags)
        }
        Selector::Group(name, _) | Selector::Pane(name, _, _) => {
            let arrangements = fetch_arrangement(conn, snapshot, name)
                .await
                .map_err(|err| layout_unread(selector, &err))?;
            selector::resolve_in(
                selector,
                snapshot,
                &ResolveContext {
                    arrangements: Some(&arrangements),
                    ..ResolveContext::default()
                },
            )
        }
        Selector::Key(_) => {
            let organization =
                crate::org::fetch(conn, phux_protocol::wire::frame::OrgFilter::All, 0x5200)
                    .await
                    .ok();
            selector::resolve_in(
                selector,
                snapshot,
                &ResolveContext {
                    organization: organization.as_ref(),
                    ..ResolveContext::default()
                },
            )
        }
        _ => selector::resolve(selector, snapshot),
    };
    Ok(matches)
}

fn layout_unread(selector: &Selector, reason: &impl std::fmt::Display) -> AgentResolveError {
    AgentResolveError::LayoutUnread {
        name: selector.to_string(),
        message: reason.to_string(),
    }
}

/// The arrangement of the session named `name`; none when the server says it
/// has none, or keeps no organization records.
///
/// # Errors
///
/// [`LayoutOpsError`](crate::layout_ops::LayoutOpsError) when the read fails.
pub(crate) async fn fetch_arrangement(
    conn: &mut Connection,
    snapshot: &SessionSnapshot,
    name: &str,
) -> Result<Arrangements, crate::layout_ops::LayoutOpsError> {
    use crate::layout_ops::{LayoutOps, LayoutOpsError};
    let mut arrangements = Arrangements::new();
    let Some(session) = snapshot.sessions.iter().find(|s| s.name == name) else {
        return Ok(arrangements);
    };
    let read = LayoutOps::new(conn, session.id, 0x5100).read().await;
    match read {
        Ok(document) => {
            arrangements.insert(session.id, document);
        }
        Err(
            LayoutOpsError::MissingLayout | LayoutOpsError::Org(crate::org::OrgError::Unsupported),
        ) => {}
        Err(err) => return Err(err),
    }
    Ok(arrangements)
}

/// [`resolve_targets`] on an open connection, for verbs that act on the same
/// connection they resolved on (`kill`, `tag`, `signal`).
///
/// # Errors
///
/// [`AgentResolveError`] if an agent name or pane label fails to resolve
/// uniquely, or a tab's layout cannot be read.
pub(crate) async fn resolve_targets_on(
    conn: &mut Connection,
    selector: &Selector,
    snapshot: &SessionSnapshot,
) -> Result<Vec<ResourceId>, AgentResolveError> {
    let matches = match selector {
        Selector::Agent(name) => {
            let target = resolve_agent_on(conn, name, snapshot, false).await?;
            return Ok(vec![target.terminal]);
        }
        Selector::Tag(_) | Selector::Group(..) | Selector::Pane(..) | Selector::Key(_) => {
            resolve_with_reads(conn, selector, snapshot).await?
        }
        _ => selector::resolve(selector, snapshot),
    };
    with_label_fallback(selector, snapshot, matches)
}

fn with_label_fallback(
    selector: &Selector,
    snapshot: &SessionSnapshot,
    matches: Vec<ResourceId>,
) -> Result<Vec<ResourceId>, AgentResolveError> {
    if matches.is_empty() {
        selector::resolve_label(selector, snapshot)
    } else {
        Ok(matches)
    }
}
