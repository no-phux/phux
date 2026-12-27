//! `phux tag` — read and write a Terminal's L3 tags (ADR-0027).
//!
//! Tags are a JSON array of strings under [`RESOURCE_TAGS_KEY`], scoped to
//! a `ResourceId` (`docs/protocol.md#commands-events-resources`). [`apply`] is the list/add/rm
//! orchestration both `phux tag` and MCP `phux_tag` call.

use phux_protocol::ids::ResourceId;

use crate::selector::{self};

/// One tag as `phux tag` takes it: the leading `#` off, trimmed, or nothing
/// when that leaves it empty. The same rule add and rm use.
#[must_use]
pub fn one(raw: &str) -> Option<&str> {
    let text = raw.strip_prefix('#').unwrap_or(raw).trim();
    (!text.is_empty()).then_some(text)
}

/// The `phux tag --json` document, which MCP `phux_tag` also returns: each
/// matched pane's tags, read back after an edit.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct TagDocument {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The action performed.
    pub action: crate::pane_requests::TagAction,
    /// One row per pane.
    pub terminals: Vec<TagRow>,
}

/// One pane's tags.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct TagRow {
    /// The pane's canonical selector.
    pub terminal: String,
    /// Its full tag list; empty when untagged.
    pub tags: Vec<String>,
}

/// The [`TagDocument`] for `rows`, as [`apply`] returned them. One builder
/// for the CLI and the MCP `phux_tag` tool.
#[must_use]
pub fn tag_document(
    action: crate::pane_requests::TagAction,
    rows: &[(ResourceId, Vec<String>)],
) -> serde_json::Value {
    let terminals = rows
        .iter()
        .map(|(id, tags)| TagRow {
            terminal: selector::format_terminal_id(id),
            tags: tags.clone(),
        })
        .collect();
    serde_json::json!(TagDocument {
        schema_version: crate::agent::document::V1,
        action,
        terminals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::two_pane_state;
    use phux_protocol::wire::frame::FrameKind;

    #[test]
    fn normalize_strips_hash_drops_empties_and_dedupes() {
        assert_eq!(
            normalize(&[
                "#build".to_owned(),
                "build".to_owned(),
                "  ".to_owned(),
                "ci".to_owned()
            ]),
            vec!["build".to_owned(), "ci".to_owned()]
        );
    }

    #[test]
    fn merge_sorts_dedups_and_removes() {
        let mut tags = vec!["b".to_owned(), "a".to_owned()];
        merge(&mut tags, true, &["c".to_owned(), "a".to_owned()]);
        assert_eq!(tags, ["a", "b", "c"]);
        merge(&mut tags, false, &["b".to_owned()]);
        assert_eq!(tags, ["a", "c"]);
    }

    #[tokio::test]
    async fn write_tags_sets_then_confirms_from_the_servers_own_store() {
        let (_dir, mut conn, server) =
            crate::testkit::connect_one(crate::testkit::ScriptSpec::new()).await;
        let id = ResourceId::local(7);
        let tags = vec!["build".to_owned(), "ci".to_owned()];
        let (outcome, degradation) = write_tags(&mut conn, 101, &id, &tags)
            .await
            .expect("scripted server answers");
        drop(conn);
        let seen = server.await.expect("scripted server task");

        assert!(degradation.is_complete());
        assert_eq!(outcome, TagWriteOutcome::Confirmed(tags));
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                FrameKind::SetMetadata { request_id: 101, scope: Scope::Resource(scoped), key, .. }
                    if *scoped == id && key == RESOURCE_TAGS_KEY
            )),
            "expected the SET at request_id 101; sent {seen:?}"
        );
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                FrameKind::GetMetadata { request_id: 102, scope: Scope::Resource(scoped), key }
                    if *scoped == id && key == RESOURCE_TAGS_KEY
            )),
            "expected the confirming GET at request_id 102; sent {seen:?}"
        );
    }

    async fn apply_on(
        spec: crate::testkit::ScriptSpec,
        target: &str,
        op: TagOp<'_>,
    ) -> Result<TagOutcome, TagError> {
        let dir = tempfile::tempdir().expect("temp dir");
        let (socket, server) = crate::testkit::serve_one(dir.path(), spec);
        let selector = crate::selector::parse(target).expect("selector");
        let result = apply(&socket, &selector, op).await;
        drop(server);
        result
    }

    /// `%name` (ADR-0075) tags exactly the named pane; a miss is a typed
    /// refusal.
    #[tokio::test]
    async fn apply_resolves_percent_name_through_the_agent_resolver() {
        use crate::agent_meta::{AgentRecord, RESOURCE_AGENT_KEY};
        use crate::testkit::ScriptSpec;
        let named = |id: u32, name: &str| {
            let record = AgentRecord {
                name: name.to_owned(),
                ..AgentRecord::default()
            };
            ScriptSpec::new().state(two_pane_state()).stored_metadata(
                Scope::Resource(ResourceId::local(id)),
                RESOURCE_AGENT_KEY,
                record.encode(),
            )
        };

        let tags = ["ci".to_owned()];
        let added = apply_on(named(2, "build"), "%build", TagOp::Add(&tags))
            .await
            .expect("tag %build");
        assert_eq!(
            added.rows,
            vec![(ResourceId::local(2), vec!["ci".to_owned()])]
        );

        let unknown = apply_on(named(2, "build"), "%ghost", TagOp::List).await;
        assert!(
            matches!(&unknown, Err(TagError::Agent(err)) if err.exit_code() == 1),
            "{unknown:?}"
        );
    }

    #[tokio::test]
    async fn apply_lists_a_hit_and_splits_a_partial_miss() {
        use crate::testkit::ScriptSpec;
        const NOTICE: &str = "satellite build-box is unreachable: link is down";

        let listed = apply_on(ScriptSpec::new().state(two_pane_state()), "@1", TagOp::List)
            .await
            .expect("list");
        assert_eq!(listed.rows.len(), 1);
        assert!(listed.view.is_complete());

        let miss = apply_on(ScriptSpec::new().state(two_pane_state()), "@9", TagOp::List).await;
        assert!(
            matches!(miss, Err(TagError::Miss(ref miss)) if miss.degradation.is_complete()),
            "{miss:?}"
        );

        let unresolved = apply_on(
            ScriptSpec::new()
                .state(two_pane_state())
                .degradation_notice(NOTICE),
            "@9",
            TagOp::List,
        )
        .await;
        assert!(
            matches!(
                unresolved,
                Err(TagError::Miss(ref miss)) if miss.degradation.notices() == [NOTICE]
            ),
            "{unresolved:?}"
        );

        let hit = apply_on(
            ScriptSpec::new()
                .state(two_pane_state())
                .degradation_notice(NOTICE),
            "@1",
            TagOp::List,
        )
        .await
        .expect("partial hit");
        assert_eq!(hit.view.notices(), [NOTICE]);
        assert_eq!(hit.rows.len(), 1);
    }
}
