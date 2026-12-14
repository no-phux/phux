//! Failure-only observations of the qualifier's own native launch.
//! A late native id is diagnostic, never a repaired deadline or a receipt.

use std::fs::{self, File};
use std::io::{Read as _, Seek as _};
use std::path::Path;

use anyhow::{Result, ensure};
use serde_json::{Value, json};

use crate::ios::qualify::lane::{Env, Lane, text};

const SECONDS: u64 = 2;
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_AGENTS: usize = 2;

impl Lane {
    /// After the failure screenshot and before owned-server teardown. Never
    /// query a missing/dead server, discover another socket, or replay input.
    pub(crate) fn retain_opencode_launch_failure(&mut self) {
        if !self.failure_evidence_requested || self.opencode_bin.is_none() {
            return;
        }
        let Some(server) = self.server.as_mut() else {
            return;
        };
        if !matches!(server.try_wait(), Ok(None)) {
            return;
        }
        let Ok(fixture) = self.fixture() else {
            return;
        };
        let env = fixture.env.clone();
        let original = fixture.agent.clone();
        let out = self.out.clone();
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        capture(&out, &original, |args| {
            let mut argv = vec![phux.clone(), "--socket".into(), socket.clone()];
            argv.extend_from_slice(args);
            self.launch_failure_query(&argv, &env)
        });
    }

    fn launch_failure_query(&mut self, argv: &[String], env: &Env) -> Result<Value> {
        let mut stdout = tempfile::tempfile_in(&self.scratch)?;
        let stderr = tempfile::tempfile_in(&self.scratch)?;
        let ok = (self.host.exec)(argv, env, SECONDS, stdout.try_clone()?, stderr)?;
        ensure!(ok, "failure observation command did not succeed");
        stdout.rewind()?;
        read_json(stdout)
    }
}

fn read_json(file: File) -> Result<Value> {
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "failure observation exceeds byte cap"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

fn retain(out: &Path, name: &str, result: Result<Value>) -> Option<Value> {
    let data = result.ok();
    let receipt = json!({
        "schema": 1, "status": "UNVALIDATED", "failure_only": true,
        "observation_succeeded": data.is_some(), "data": data,
        "observed_unix_ms": super::now_unix_ms(),
        "deadline_seconds": SECONDS, "max_bytes": MAX_BYTES,
        "note": "Late read-only observation; cannot repair the original qualification failure",
    });
    if let Ok(bytes) = serde_json::to_vec_pretty(&receipt) {
        let _ = fs::write(out.join(name), bytes);
    }
    data
}

/// Only plain local resource selectors; no satellite, option, or set selector.
fn local_id(value: &Value) -> Option<&str> {
    let id = value.as_str()?;
    let number = id.strip_prefix('@')?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(id)
}

fn launched_pair<'a>(resource: &'a Value, original: &str) -> Option<(&'a str, &'a str)> {
    if resource["kind"] != "agent_session" {
        return None;
    }
    let id = local_id(&resource["id"])?;
    if id == original {
        return None;
    }
    Some((id, local_id(&resource["parent"])?))
}

fn capture(out: &Path, original: &str, mut query: impl FnMut(&[String]) -> Result<Value>) {
    let listed = query(&["ls".into(), "--json".into()]);
    let Some(listed) = retain(out, "opencode-failed-topology.json", listed) else {
        return;
    };
    let Some(resources) = listed["resources"].as_array() else {
        return;
    };
    let agents = resources
        .iter()
        .filter_map(|resource| launched_pair(resource, original));
    for (id, parent) in agents.take(MAX_AGENTS) {
        let args = ["agent", "log", "--tail", "16", "--json", id].map(str::to_owned);
        retain(
            out,
            &format!("opencode-failed-agent-{}.json", &id[1..]),
            query(&args),
        );
        let args = ["snapshot", "--scrollback=500", "--json", parent].map(str::to_owned);
        retain(
            out,
            &format!("opencode-failed-guardian-{}.json", &parent[1..]),
            query(&args),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bounded_local_new_agents_are_observed_with_read_only_commands() {
        let out = tempfile::tempdir().unwrap();
        let listed = json!({"resources": [
            {"id":"@3","kind":"agent_session","parent":"@2"},
            {"id":"peer/@5","kind":"agent_session","parent":"@4"},
            {"id":"@5","kind":"agent_session","parent":"peer/@4"},
            {"id":"@7","kind":"agent_session","parent":"@6"},
            {"id":"@9","kind":"agent_session","parent":"@8"},
            {"id":"@11","kind":"agent_session","parent":"@10"},
            {"id":"@13","kind":"terminal","parent":"@12"}
        ]});
        let mut calls = Vec::new();
        capture(out.path(), "@3", |args| {
            calls.push(args.to_vec());
            Ok(if args[0] == "ls" {
                listed.clone()
            } else {
                json!({"native_id":"late-id"})
            })
        });
        assert_eq!(
            calls,
            vec![
                vec!["ls", "--json"],
                vec!["agent", "log", "--tail", "16", "--json", "@7"],
                vec!["snapshot", "--scrollback=500", "--json", "@6"],
                vec!["agent", "log", "--tail", "16", "--json", "@9"],
                vec!["snapshot", "--scrollback=500", "--json", "@8"],
            ]
        );
        let receipt: Value = serde_json::from_slice(
            &fs::read(out.path().join("opencode-failed-agent-7.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(receipt["status"], "UNVALIDATED");
        assert_eq!(receipt["failure_only"], true);
        assert_eq!(receipt["data"]["native_id"], "late-id");
        assert_eq!(receipt["deadline_seconds"], 2);
        assert!(receipt["observed_unix_ms"].as_u64().unwrap() > 0);
        assert!(!out.path().join("opencode-evidence.json").exists());
    }

    #[test]
    fn failed_listing_stops_observation_without_repairing_it() {
        let out = tempfile::tempdir().unwrap();
        let mut calls = 0;
        capture(out.path(), "@3", |_| {
            calls += 1;
            anyhow::bail!("owned server unavailable");
        });
        assert_eq!(calls, 1);
        let receipt: Value = serde_json::from_slice(
            &fs::read(out.path().join("opencode-failed-topology.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(receipt["observation_succeeded"], false);
        assert!(receipt["data"].is_null());
    }

    #[test]
    fn malformed_set_remote_and_option_selectors_are_not_queried() {
        for id in ["@", "@-1", "@*", "@1/../../x", "--help", "peer/@1", "@1 @2"] {
            assert_eq!(local_id(&json!(id)), None, "{id}");
        }
        assert_eq!(local_id(&json!("@12")), Some("@12"));
    }

    #[test]
    fn oversized_stdout_is_rejected_before_json_parsing() {
        use std::io::Write as _;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&vec![b' '; usize::try_from(MAX_BYTES).unwrap() + 2])
            .unwrap();
        file.rewind().unwrap();
        assert!(
            read_json(file)
                .unwrap_err()
                .to_string()
                .contains("byte cap")
        );
    }

    #[test]
    fn absent_or_non_failure_lanes_never_query_a_server() {
        let mut lane = Lane::default();
        lane.host.exec = Box::new(|_, _, _, _, _| panic!("must not execute"));
        lane.retain_opencode_launch_failure();
        lane.failure_evidence_requested = true;
        lane.retain_opencode_launch_failure();
        lane.opencode_bin = Some("/fixture/opencode".into());
        lane.retain_opencode_launch_failure();
    }

    #[test]
    fn malformed_inventory_and_unwritable_receipts_never_trigger_fallbacks() {
        let out = tempfile::tempdir().unwrap();
        let missing = out.path().join("not-created");
        let mut calls = 0;
        capture(&missing, "@3", |_| {
            calls += 1;
            Ok(json!({"resources": "not an inventory"}))
        });
        assert_eq!(calls, 1);
        assert!(!missing.exists());
    }

    #[test]
    fn a_failed_agent_observation_does_not_skip_its_guardian_or_next_agent() {
        let out = tempfile::tempdir().unwrap();
        let mut calls = 0;
        capture(out.path(), "@3", |args| {
            calls += 1;
            if args[0] == "ls" {
                return Ok(json!({"resources": [
                    {"id":"@5","kind":"agent_session","parent":"@4"},
                    {"id":"@7","kind":"agent_session","parent":"@6"}
                ]}));
            }
            anyhow::bail!("bounded observation failed")
        });
        assert_eq!(calls, 5);
        for name in ["agent-5", "guardian-4", "agent-7", "guardian-6"] {
            let receipt: Value = serde_json::from_slice(
                &fs::read(out.path().join(format!("opencode-failed-{name}.json"))).unwrap(),
            )
            .unwrap();
            assert_eq!(receipt["observation_succeeded"], false);
            assert!(receipt["data"].is_null());
        }
    }
}
