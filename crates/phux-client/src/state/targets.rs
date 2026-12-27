//! Resolving a selector to panes, with whatever reads its form needs.

use std::path::Path;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

use super::{fetch_tag_index, resolve_agent_on, resolve_agent_target};
use crate::attach::connection::Connection;
use crate::selector::{self, AgentResolveError, Arrangements, ResolveContext, Selector};

/// Resolve a selector to the Terminals it names, over a fresh connection
/// only when the form needs more than the snapshot.
///
/// `#tag` fetches L3 tags (a failed lookup is a miss). `%name` is singular
/// (ADR-0075 point 3): exactly the one named Terminal, or a typed refusal —
/// never the empty miss a set-valued verb would misreport as "no such
/// target". `name:N` and `name:N.M` read the session's arrangement from a
/// server that advertises `ORGANIZATION` (else the legacy windows), and
/// `^key` reads the organization records. Every other form is pure snapshot
/// resolution. Input verbs that need the point 5 write guard resolve
/// `%name` through [`resolve_agent_target`] with `for_input` instead.
///
/// # Errors
///
/// [`AgentResolveError`] if an agent name or pane label fails to resolve
/// uniquely, or a tab's layout cannot be read.
pub(crate) async fn resolve_targets(
    socket: &Path,
    selector: &Selector,
    snapshot: &SessionSnapshot,
) -> Result<Vec<ResourceId>, AgentResolveError> {
    let matches = match selector {
        Selector::Agent(name) => {
            let target = resolve_agent_target(socket, name, snapshot, false).await?;
            return Ok(vec![target.terminal]);
        }
        Selector::Tag(_) | Selector::Group(..) | Selector::Pane(..) | Selector::Key(_) => {
            match Connection::connect(socket).await {
                Ok(mut conn) => resolve_with_reads(&mut conn, selector, snapshot).await?,
                Err(err) if matches!(selector, Selector::Group(..) | Selector::Pane(..)) => {
                    return Err(layout_unread(selector, &err));
                }
                Err(_) => selector::resolve(selector, snapshot),
            }
        }
        _ => selector::resolve(selector, snapshot),
    };
    with_label_fallback(selector, snapshot, matches)
}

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
pub async fn fetch_arrangement(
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
pub async fn resolve_targets_on(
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

/// The panes a whole-tab verb (`kill`, `tag`) acts on.
#[derive(Debug)]
pub(crate) struct TabPanes {
    /// Every pane, those stacked behind a shown one included.
    pub(crate) panes: Vec<ResourceId>,
    /// How many of them are stacked behind another, so do not show.
    pub(crate) stacked: usize,
    /// Whether the tab is locked against close.
    pub(crate) locked: bool,
}

/// [`resolve_targets_on`] for a verb that acts on a tab as a whole: a tab
/// form also reaches the panes stacked behind the shown ones. Every other
/// form names what it always does.
///
/// # Errors
///
/// As [`resolve_targets_on`].
pub(crate) async fn tab_panes_on(
    conn: &mut Connection,
    selector: &Selector,
    snapshot: &SessionSnapshot,
) -> Result<TabPanes, AgentResolveError> {
    if let Selector::Group(name, group) = selector {
        let arrangements = fetch_arrangement(conn, snapshot, name)
            .await
            .map_err(|err| layout_unread(selector, &err))?;
        let tab = arrangements.values().next().and_then(|document| {
            let index = selector::group_index(document, group)?;
            Some((document, index))
        });
        if let Some((document, index)) = tab {
            let mut panes = document.panes_in(index);
            panes.retain(|id| {
                crate::resource::find(snapshot, id).is_some_and(crate::resource::is_terminal)
            });
            let group = &document.groups[index];
            let shows = |id: &&ResourceId| {
                (group.state.tree.as_ref()).is_some_and(|tree| tree.contains(*id))
            };
            let stacked = panes.iter().filter(|id| !shows(id)).count();
            if !panes.is_empty() {
                return Ok(TabPanes {
                    panes,
                    stacked,
                    locked: group.locked,
                });
            }
        }
    }
    let panes = resolve_targets_on(conn, selector, snapshot).await?;
    Ok(TabPanes {
        panes,
        stacked: 0,
        locked: false,
    })
}
