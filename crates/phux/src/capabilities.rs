//! What this phux can do, for programs. It needs no server and starts none. One
//! that answers says what others declared to it.

use std::process::ExitCode;

use serde_json::{Value, json};

mod error_codes;
pub(crate) mod kinds;

/// 2: `kinds` is what creators declare, no longer the methods of 1.x.
const CAPABILITIES_SCHEMA_VERSION: u8 = 2;

fn collect_visible(prefix: &str, meta: &usage::spec::CommandMeta<'_>, paths: &mut Vec<String>) {
    for child in meta.subcommands {
        if child.hide || child.cmd.name == "help" {
            continue;
        }
        let path = format!("{prefix} {}", child.cmd.name);
        paths.push(path.clone());
        collect_visible(&path, child, paths);
    }
}

fn command_paths(meta: &usage::spec::CommandMeta<'_>) -> Vec<String> {
    let mut paths = Vec::new();
    collect_visible("phux", meta, &mut paths);
    paths.sort_unstable();
    paths
}

fn schema_contracts() -> Value {
    json!([
        { "invocation": "phux --capabilities --json", "schema_version": CAPABILITIES_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux runtime-info --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux ls --json", "schema_version": crate::commands::verbs::ls::SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux snapshot --json", "schema_version": phux_core::screen::SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux snapshot --rendered --json", "schema_version": phux_core::screen::RENDERED_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux status --json", "schema_version": crate::commands::status::STATUS_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux server --ensure --json", "schema_version": crate::commands::server::ENSURE_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux new --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux terminal create|describe|operation", "schema_version": 1, "kind": "document" },
        { "invocation": "phux spawn --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux launch --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux resize --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux send-keys|paste --json", "schema_version": crate::commands::send_keys::RECEIPT_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux ask --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux kill --json", "schema_version": crate::commands::kill::KILL_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux rename --json", "schema_version": crate::commands::rename::RENAME_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux signal|take|give --json", "schema_version": crate::commands::supervise::SUPERVISE_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux detach|approve|deny --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux agent list|show|explain --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux agent wait|prompt|send-keys|answer|start --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux agent session open|emit|log --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux agent log --follow --json", "schema_version": null, "kind": "ndjson", "note": "AgentEventsJsonlV1 records; the record shape is the compatibility contract" },
        { "invocation": "phux config agents --json", "schema_version": 2, "kind": "document" },
        { "invocation": "phux config check|plugins --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux config import-tmux --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux plugin --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux archive export|import", "schema_version": crate::commands::archive::model::ARCHIVE_SCHEMA_VERSION, "kind": "document", "note": "the archive file export writes and import reads" },
        { "invocation": "phux archive import --json", "schema_version": crate::commands::archive::model::RESTORE_SUMMARY_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux worktree --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux mission --json", "schema_version": 2, "kind": "document" },
        { "invocation": "phux host --json", "schema_version": phux_core::host_list::HOSTS_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux tag --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux pair --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux pair ls|prune|rotate|revoke --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux rec|play --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux logs --json", "schema_version": crate::commands::logs::DOCUMENT_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux doctor --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux update --json", "schema_version": crate::commands::update::DOCUMENT_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux channel --json", "schema_version": crate::commands::update::DOCUMENT_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux whoami --json", "schema_version": phux_protocol::wire::frame::WHOAMI_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux run --json", "schema_version": crate::commands::run::RESULT_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux mail|claim --json", "schema_version": crate::commands::coord::SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux approvals --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux agent usage --json", "schema_version": null, "kind": "document", "note": "the published phux.usage/v1 snapshot, verbatim; `schema` is its version" },
        { "invocation": "phux resource show --json", "schema_version": phux_client::resource::show::SHOW_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux resource methods --json", "schema_version": phux_client::resource::methods::METHODS_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux resource wait --json", "schema_version": phux_client::resource::wait::WAIT_SCHEMA_VERSION, "kind": "document" },
        { "invocation": "phux clients --json", "schema_version": 1, "kind": "document" },
        { "invocation": "phux watch --json", "schema_version": null, "kind": "ndjson", "note": "event vocabulary is the compatibility contract" },
        { "invocation": "phux --json failures", "schema_version": crate::commands::json_err::ERROR_SCHEMA_VERSION, "kind": "error" }
    ])
}

/// The `phux-mcp` beside this program, which runs `phux mcp`.
fn older_mcp_name() -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name("phux-mcp");
    phux_config::is_executable(&path).then_some(path)
}

fn document(meta: &usage::spec::CommandMeta<'_>, kinds: &Value) -> Value {
    let protocol = phux_protocol::PROTOCOL_VERSION;
    json!({
        "schema_version": CAPABILITIES_SCHEMA_VERSION,
        "binary": {
            "name": "phux",
            "version": env!("CARGO_PKG_VERSION"),
            "wire_protocol": format!("{}.{}.{}", protocol.major, protocol.minor, protocol.patch),
        },
        "commands": command_paths(meta),
        "skill": {
            "command": "phux --skill[=SCOPE]",
            "scopes": ["quick", "agent", "terminal", "full"],
            "default_scope": "full"
        },
        "json_contracts": schema_contracts(),
        "error_codes": error_codes::catalogue(),
        "kinds": kinds,
        "mcp": {
            "available": true,
            "command": older_mcp_name(),
            "launcher": ["phux", "mcp"],
            "skill_args": ["--skill"],
            "schema_args": ["--schema"],
            "schema_note": "phux mcp --schema is the authoritative tools/list input-schema catalog"
        }
    })
}

pub(crate) fn run() -> ExitCode {
    let kinds = kinds::catalogue(&phux_config::socket::default_socket_path());
    match serde_json::to_vec_pretty(&document(crate::Cli::spec().root, &kinds)) {
        Ok(mut rendered) => {
            rendered.push(b'\n');
            crate::output::bytes(&rendered);
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!("could not render capabilities: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_schema_advertisement_matches_the_updater() {
        let contracts = schema_contracts();
        let contracts = contracts.as_array().unwrap();
        for (invocation, schema, kind) in [
            (
                "phux update --json",
                crate::commands::update::DOCUMENT_SCHEMA_VERSION,
                "document",
            ),
            (
                "phux channel --json",
                crate::commands::update::DOCUMENT_SCHEMA_VERSION,
                "document",
            ),
            (
                "phux logs --json",
                crate::commands::logs::DOCUMENT_SCHEMA_VERSION,
                "document",
            ),
            ("phux doctor --json", 1, "document"),
            ("phux --json failures", 1, "error"),
        ] {
            let contract = contracts
                .iter()
                .find(|row| row["invocation"] == invocation)
                .unwrap_or_else(|| panic!("missing contract: {invocation}"));
            assert_eq!(contract["schema_version"], schema, "{invocation}");
            assert_eq!(contract["kind"], kind, "{invocation}");
        }
    }

    /// What each creator of phux's own declares is all here, and nothing else is.
    #[test]
    fn the_kinds_are_what_the_creators_declare() {
        let nowhere = tempfile::tempdir().unwrap();
        let said = kinds::catalogue(&nowhere.path().join("phux2.sock"));
        assert_eq!(said["server_answered"], false);
        let lines = said["creators"].as_array().unwrap();
        let names: Vec<_> = lines
            .iter()
            .map(|one| one["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "phux.agent",
                "phux.chat",
                "phux.mission",
                "phux.share",
                "phux.terminal",
                "sh.phux.document",
                "sh.phux.page",
                "sh.phux.window",
            ]
        );
        for (line, declared) in lines.iter().zip(kinds::built_in()) {
            assert_eq!(line["built_in"], true);
            assert_eq!(line["flavors"], json!(declared.flavors));
            assert_ne!(line["flavors"], json!([]), "{}", declared.name.as_str());
        }
    }

    #[test]
    fn document_is_versioned_sorted_and_hides_plumbing() {
        let doc = document(crate::Cli::spec().root, &Value::Null);
        assert_eq!(doc["schema_version"], 2);
        assert_eq!(doc["binary"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(doc["binary"]["wire_protocol"], "1.0.0");
        assert_eq!(doc["mcp"]["available"], true);
        assert_eq!(doc["mcp"]["launcher"], json!(["phux", "mcp"]));
        let commands = doc["commands"].as_array().unwrap();
        assert!(
            commands
                .windows(2)
                .all(|pair| { pair[0].as_str().unwrap() < pair[1].as_str().unwrap() })
        );
        assert!(commands.iter().any(|path| path == "phux agent prompt"));
        assert!(commands.iter().any(|path| path == "phux mcp"));
        assert!(!commands.iter().any(|path| path == "phux stdio-bridge"));
        assert!(
            !commands
                .iter()
                .any(|path| path == "phux gen-reference-docs")
        );
        assert!(doc["json_contracts"].as_array().unwrap().iter().any(|row| {
            row["invocation"] == "phux watch --json" && row["schema_version"].is_null()
        }));
    }
}
