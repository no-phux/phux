//! The share, plugin, organization, and project tools' output schemas:
//! their typed documents'.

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
