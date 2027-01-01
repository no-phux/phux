//! Inspect policy without running a provider or resolving a name.
use std::io;

use phux_config::machine_policy::{MachinePolicy, NetworkPlugin, Store, TRANSPORTS};
use serde_json::{Value, json};

use crate::commands::PolicyArgs;

fn provider(plugin: &NetworkPlugin) -> Value {
    json!({"path":plugin.path, "sha256":plugin.sha256})
}

pub(super) fn valid(args: &PolicyArgs) -> bool {
    args.action.as_deref().is_none_or(|a| a == "show")
        && args
            .transport
            .as_deref()
            .is_none_or(|t| t == "share" || TRANSPORTS.contains(&t))
}

pub(super) const fn requested(args: &PolicyArgs) -> bool {
    args.explain
        || args.transport.is_some()
        || args.listen
        || args.host.is_some()
        || args.peer.is_some()
}

fn decision(policy: &MachinePolicy, args: &PolicyArgs, name: &str) -> io::Result<Value> {
    if name == "share" {
        policy.share()?;
        return Ok(Value::Null);
    }
    match name {
        "ssh" | "iroh" => policy.opaque(name, false)?,
        "relay" if args.listen => policy.opaque(name, true)?,
        "ws" => return ws(policy, args),
        _ => policy.transport(name, None)?,
    }
    if name != "unix" {
        peer(policy, args, name)?;
    }
    Ok(Value::Null)
}

fn ws(policy: &MachinePolicy, args: &PolicyArgs) -> io::Result<Value> {
    let plugin = policy.ws_plugin(args.listen)?;
    if plugin.is_some() && !args.listen {
        let host = args
            .host
            .clone()
            .or_else(|| args.peer.map(|p| p.ip().to_string()))
            .unwrap_or_default();
        policy.hostname(&host)?;
        policy.address(false, host.parse().ok())?;
    } else {
        peer(policy, args, "ws")?;
    }
    Ok(plugin.map_or(Value::Null, provider))
}

fn peer(policy: &MachinePolicy, args: &PolicyArgs, name: &str) -> io::Result<()> {
    if !args.listen {
        let host = args
            .host
            .clone()
            .or_else(|| args.peer.map(|p| p.ip().to_string()))
            .unwrap_or_default();
        policy.hostname(&host)?;
    }
    if name == "relay"
        && !args.listen
        && let Some(peer) = args.peer
    {
        policy.relay(peer)?;
    }
    policy.address(args.listen, args.peer.map(|addr| addr.ip()))
}

pub(super) fn lines(report: &Value) -> Vec<String> {
    let rows = report["decisions"].as_array().into_iter().flatten();
    let mut lines: Vec<String> = rows
        .map(|row| {
            let name = row["transport"].as_str().unwrap_or_default();
            let reason = row["reason"].as_str().unwrap_or("allowed");
            let path = row["plugin"]["path"].as_str().unwrap_or_default();
            format!("{name:<15}{reason} {path}").trim_end().to_owned()
        })
        .collect();
    lines.push(format!("sources: {:#}", report["sources"]));
    lines
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::commands::JsonOpt;

    #[test]
    fn report_explains_policy_without_running_an_executable() -> io::Result<()> {
        let policy = super::super::policy_from(
            "managed-by='IT'\n[network]\nrequire-plugin=true\ndeny-hosts=['blocked.example']\n[ws-dial-plugin]\npath='/nonexistent/test'\nargs=['private-argument']",
        )?;
        let mut args = PolicyArgs {
            action: Some("show".into()),
            transport: Some("ws".into()),
            listen: false,
            explain: true,
            host: Some("build.example".into()),
            peer: None,
            json: JsonOpt { json: true },
        };
        let detail = report(&policy, &args);
        assert_eq!(
            detail["decisions"][0]["plugin"]["path"],
            "/nonexistent/test"
        );
        assert!(!detail.to_string().contains("private-argument"));
        args.host = Some("blocked.example".into());
        let blocked = report(&policy, &args);
        assert_eq!(blocked["decisions"][0]["allowed"], false);
        assert!(
            blocked["decisions"][0]["reason"]
                .as_str()
                .is_some_and(|s| s.contains("deny-hosts") && s.contains("IT"))
        );
        Ok(())
    }
}

pub(super) fn report(policy: &MachinePolicy, args: &PolicyArgs) -> Value {
    let sources: Vec<_> = policy
        .sources()
        .filter_map(|source| {
            let Store::Valid(file) = &source.store else {
                return None;
            };
            Some(json!({
                "source":source.path, "managed-by":file.managed_by, "min-version":file.min_version,
                "allow-remote":file.allow_remote, "allow-forwarding":file.allow_forwarding,
                "allow-relay":file.allow_relay, "allow-pairing":file.allow_pairing,
                "allow-share":file.allow_share, "allow-update-check":file.allow_update_check, "allow-browser-guests-type":file.allow_browser_guests_type, "websocket-origins":file.websocket_origins,
                "ws-dial-plugin":file.ws_dial_plugin.as_deref().map(provider),
                "ws-listen-plugin":file.ws_listen_plugin.as_deref().map(provider),
                "network":file.network,
            }))
        })
        .collect();
    let decisions: Vec<_> = TRANSPORTS
        .iter()
        .copied()
        .chain(["share"])
        .filter(|name| args.transport.as_deref().is_none_or(|t| t == *name))
        .map(|name| match decision(policy, args, name) {
            Ok(plugin) => json!({"transport":name,"allowed":true,"plugin":plugin}),
            Err(error) => json!({"transport":name,"allowed":false,"reason":error.to_string()}),
        })
        .collect();
    json!({"sources":sources,"direction":if args.listen {"listen"} else {"dial"},
        "host":args.host,"peer":args.peer,"decisions":decisions})
}
