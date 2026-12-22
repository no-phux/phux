//! The share, plugin, organization, project, and pane-shaping tools' output
//! schemas: their typed documents'.

use phux_client::archive::{RestoreSummary, WorkspaceArchive};
use schemars::JsonSchema;

use serde_json::{Map, Value};

use super::typed;
use crate::share_tools::document as share;

pub(super) fn workspace_schemas(schemas: &mut Map<String, Value>, resource_id: &Value) {
    use phux_client::organize::OrganizeDocument;
    use phux_client::project::ProjectInspectDocument;
    for (name, schema) in [
        ("phux_share_ls", typed::<share::LsDocument<'static>>()),
        ("phux_share_read", typed::<share::ReadDocument<'static>>()),
        ("phux_share_write", typed::<share::WriteDocument<'static>>()),
        ("phux_share_edit", typed::<share::EditDocument<'static>>()),
        ("phux_share_grep", typed::<share::GrepDocument<'static>>()),
        (
            "phux_share_changes",
            typed::<share::ChangesDocument<'static>>(),
        ),
        ("phux_share_rm", typed::<share::RmDocument<'static>>()),
        (
            "phux_plugin_action",
            typed::<phux_plugin::PluginActionOutput>(),
        ),
        (
            "phux_plugin_profile",
            typed::<crate::plugin_tools::ProfileDocument>(),
        ),
        ("phux_organize", typed::<OrganizeDocument<'static>>()),
        ("phux_project_inspect", typed::<ProjectInspectDocument>()),
    ] {
        schemas.insert(name.into(), schema);
    }
    for name in ["phux_rm", "phux_relaunch"] {
        let mut schema = typed::<phux_client::org::CommittedDocument<'static>>();
        // `result_document` adds it when the edit started a pane.
        schema["properties"]["resource_id"] = resource_id.clone();
        schemas.insert(name.into(), schema);
    }
}

pub(super) fn pane_schemas(schemas: &mut Map<String, Value>, resource_id: &Value) {
    use phux_client::{session, signal, spatial, tags};
    for (name, schema) in [
        ("phux_tag", typed::<tags::TagDocument>()),
        ("phux_rename", typed::<session::RenameDocument<'static>>()),
        ("phux_insert_pane", typed::<spatial::InsertPaneDocument>()),
        ("phux_move_pane", typed::<spatial::MovePaneDocument>()),
        ("phux_swap_pane", typed::<spatial::SwapPaneDocument>()),
        ("phux_archive", typed::<ArchiveOutput>()),
    ] {
        schemas.insert(name.into(), schema);
    }
    for (name, mut schema) in [
        (
            "phux_spawn",
            typed::<phux_client::spawn::SpawnedDocument<'static>>(),
        ),
        ("phux_signal", typed::<signal::SignalDocument<'static>>()),
    ] {
        // `result_document` adds it: each names its pane.
        schema["properties"]["resource_id"] = resource_id.clone();
        schemas.insert(name.into(), schema);
    }
}

/// `phux_archive`: the archive `export` writes, or the summary `import`
/// prints.
// Only its schema is used; the tool returns the CLI's output.
#[derive(JsonSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "a schema, never built")]
enum ArchiveOutput {
    Export(WorkspaceArchive),
    Import(RestoreSummary),
}

#[cfg(test)]
mod tests {
    use phux_client::archive::{
        FailedRestore, RestoreSummary, WorkspaceArchive, WorkspaceLayoutNode, WorkspacePane,
        WorkspaceSession, WorkspaceSplitDir, WorkspaceWindow,
    };
    use serde_json::json;

    /// Both documents `phux archive` prints match `phux_archive`'s schema.
    #[test]
    fn the_archive_documents_match_their_published_schema() {
        let leaf = |pane| Box::new(WorkspaceLayoutNode::Pane { pane });
        let pane = WorkspacePane {
            active: true,
            title: None,
            cwd: Some("/repo".to_owned()),
            command: None,
            agent_session: None,
            native_launch: None,
            env: std::collections::BTreeMap::new(),
            cols: 80,
            rows: 24,
        };
        let export = WorkspaceArchive {
            schema_version: 3,
            sessions: vec![WorkspaceSession {
                name: "work".to_owned(),
                active: true,
                cwd: None,
                host: None,
                project: Some("web".to_owned()),
                project_link: None,
                command: None,
                windows: vec![WorkspaceWindow {
                    name: "main".to_owned(),
                    active: true,
                    layout: Some(WorkspaceLayoutNode::Split {
                        dir: WorkspaceSplitDir::Vertical,
                        ratio: 0.5,
                        left: leaf(0),
                        right: leaf(1),
                    }),
                    panes: vec![pane.clone(), pane],
                }],
            }],
        };
        let import = RestoreSummary {
            schema_version: 2,
            restored: vec!["work".to_owned()],
            skipped_existing: Vec::new(),
            failed: vec![FailedRestore {
                name: "play".to_owned(),
                reason: "refused".to_owned(),
            }],
            warnings: Vec::new(),
        };
        crate::contract_tests::validate_output("phux_archive", &json!(export));
        crate::contract_tests::validate_output("phux_archive", &json!(import));
    }
}
