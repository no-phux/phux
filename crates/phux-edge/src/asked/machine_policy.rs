//! Apply the machine policy (`docs/security.md#machine-policy`) to what a
//! starting server would open. Each locked entry point is left closed with a
//! warning naming it, and the server still starts on its local socket.

use std::net::SocketAddr;

use phux_config::machine_policy::{Feature, MachinePolicy};

use crate::runtime::ServerEnv;

/// The `--listen` and `--quic` addresses.
pub(super) type Listeners = [Option<SocketAddr>; 2];

fn refused(policy: &MachinePolicy, feature: Feature, what: &str) {
    if let Some(refusal) = policy.refusal(feature) {
        tracing::warn!("server: not opening {what}: {refusal}; run `phux policy` to see it");
    }
}

/// Drop from `config`, the listener flags and `--connect` everything the
/// policy locks, and return what is left of the flags. With remote access
/// locked the server runs `[policy] mode = "local"`, which also keeps the
/// overlay listener and `phux pair`'s on-demand listener shut.
pub(super) fn apply(
    policy: &MachinePolicy,
    config: &mut phux_config::Config,
    mut listeners: Listeners,
    mut connect: Option<String>,
) -> (Listeners, Option<String>) {
    for warning in policy.warnings() {
        tracing::warn!("{warning}");
    }
    restrict_services(policy, config);
    if policy.lock(Feature::Relay).is_some() {
        if let Some(relay) = connect.take() {
            refused(policy, Feature::Relay, &format!("--connect {relay}"));
        }
        for entry in config.connector.drain(..) {
            refused(
                policy,
                Feature::Relay,
                &format!("[[connector]] {}", entry.relay),
            );
        }
    }
    if policy.lock(Feature::Remote).is_none() {
        return (listeners, connect);
    }
    for (flag, addr) in ["--listen", "--quic"].into_iter().zip(&mut listeners) {
        if let Some(addr) = addr.take() {
            refused(policy, Feature::Remote, &format!("{flag} {addr}"));
        }
    }
    if std::mem::take(&mut config.iroh.enabled) {
        refused(policy, Feature::Remote, "[iroh]");
    }
    config.uplink = uplinks(policy, std::mem::take(&mut config.uplink));
    config.policy.mode = Some(phux_config::PolicyMode::Local);
    config.policy.tailnet_owner = false;
    (listeners, connect)
}

fn restrict_services(policy: &MachinePolicy, config: &mut phux_config::Config) {
    if let Err(reason) = policy.share() {
        if config.share.enabled {
            tracing::warn!("{reason}");
        }
        config.share.enabled = false;
    }
    if let Err(reason) = policy.transport("forward", None) {
        if config.forward.tcp || config.forward.agent {
            tracing::warn!("[forward]: {reason}");
        }
        config.forward.tcp = false;
        config.forward.agent = false;
    }
}

/// Pin the browser origins the policy names, and clear the listener
/// addresses the server would read from `PHUX_*_ADDR` when remote access is
/// locked.
pub(super) fn apply_env(policy: &MachinePolicy, env: &mut ServerEnv) {
    env.ws_origins_pinned = policy.websocket_origins();
    if env.ws_origins_pinned.is_some()
        && let Some(extra) = env.ws_allowed_origins.take()
    {
        tracing::warn!(
            "server: ignoring PHUX_WS_ALLOWED_ORIGINS={extra}: the machine policy pins \
             websocket-origins; run `phux policy` to see it"
        );
    }
    if policy.lock(Feature::Remote).is_none() {
        return;
    }
    for (name, addr) in [
        ("PHUX_WS_ADDR", &mut env.ws_addr),
        ("PHUX_QUIC_ADDR", &mut env.quic_addr),
    ] {
        if let Some(addr) = addr.take() {
            refused(policy, Feature::Remote, &format!("{name}={addr}"));
        }
    }
}

/// Reads `[[uplink]]` anew each time, as far as the policy leaves it.
#[must_use]
pub fn uplink_source() -> crate::uplink::UplinkSource {
    crate::uplink::UplinkSource::new(|| {
        let config = phux_config::loader::load().map_err(|err| err.to_string())?;
        Ok(uplinks(&MachinePolicy::read(), config.uplink))
    })
}

/// The hub uplinks the policy leaves: none with remote access locked. Also
/// applied to each config reload, which is how `phux host join` adds one.
fn uplinks(
    policy: &MachinePolicy,
    uplinks: Vec<phux_config::UplinkConfigEntry>,
) -> Vec<phux_config::UplinkConfigEntry> {
    if policy.lock(Feature::Remote).is_none() {
        return uplinks;
    }
    for entry in &uplinks {
        refused(
            policy,
            Feature::Remote,
            &format!("[[uplink]] {}", entry.hub),
        );
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    use super::{Listeners, MachinePolicy, apply, apply_env};
    use crate::runtime::ServerEnv;

    /// The policy `text` would give, read through the real trust check
    /// with this test's user standing in for root.
    fn policy(text: &str) -> MachinePolicy {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        let path = dir.path().join("policy.toml");
        std::fs::write(&path, text).expect("write");
        let owner = std::fs::metadata(&path).expect("stat").uid();
        MachinePolicy::read_from(&path, owner)
    }

    fn paired_config() -> phux_config::Config {
        phux_config::parse_with_defaults(
            r#"
[policy]
mode = "paired"
tailnet-owner = true

[iroh]
enabled = true

[forward]
agent = true

[[connector]]
relay = "relay.example:4433"

[[uplink]]
name = "laptop"
hub = "hub.example:7444"
ca-fingerprint = "sha256:00"
client-cert = "/c.pem"
client-key = "/k.pem"
"#,
            std::path::Path::new("config.toml"),
        )
        .expect("config")
    }

    /// Every listener flag and `--connect`, through `apply`.
    fn run(
        policy: &MachinePolicy,
        config: &mut phux_config::Config,
    ) -> (Listeners, Option<String>) {
        let listeners = [
            Some("127.0.0.1:8787".parse().unwrap()),
            Some("0.0.0.0:8788".parse().unwrap()),
        ];
        apply(
            policy,
            config,
            listeners,
            Some("relay.example:4433".to_owned()),
        )
    }

    #[test]
    fn remote_locked_closes_every_entry_point_and_runs_local() {
        let policy = policy("allow-remote = false\n");
        let mut config = paired_config();
        assert_eq!(run(&policy, &mut config), ([None, None], None));
        assert!(config.connector.is_empty() && config.uplink.is_empty());
        assert!(!config.iroh.enabled);
        assert_eq!(config.policy.mode, Some(phux_config::PolicyMode::Local));
        assert!(!config.policy.tailnet_owner);
        // Forwarding has its own key.
        assert!(config.forward.tcp && config.forward.agent);

        let mut env = ServerEnv {
            ws_addr: Some("127.0.0.1:1".parse().unwrap()),
            quic_addr: Some("127.0.0.1:2".parse().unwrap()),
            ..ServerEnv::default()
        };
        apply_env(&policy, &mut env);
        assert_eq!((env.ws_addr, env.quic_addr), (None, None));
    }

    /// The server gives the address of its unit as an option, and the
    /// environment of then is still there beside it.
    #[test]
    fn remote_locked_refuses_the_address_of_a_unit() {
        let policy = policy("allow-remote = false\n");
        let unit = [None, Some(std::net::SocketAddr::from(([0, 0, 0, 0], 8788)))];
        let mut config = paired_config();
        let (listeners, _) = apply(&policy, &mut config, unit, None);
        assert_eq!(listeners, [None, None]);
        let mut env = ServerEnv {
            quic_addr: Some(std::net::SocketAddr::from(([127, 0, 0, 1], 2))),
            ..ServerEnv::default()
        };
        apply_env(&policy, &mut env);
        assert_eq!(env.quic_addr, None);
    }

    #[test]
    fn relay_locked_drops_only_the_relay() {
        let mut config = paired_config();
        let (listeners, connect) = run(&policy("allow-relay = false\n"), &mut config);
        assert_eq!(connect, None);
        assert!(config.connector.is_empty());
        assert!(listeners.iter().all(Option::is_some));
        assert!(config.iroh.enabled && !config.uplink.is_empty());
        assert_eq!(config.policy.mode, Some(phux_config::PolicyMode::Paired));
    }

    #[test]
    fn forwarding_locked_turns_off_tcp_and_agent() {
        let mut config = paired_config();
        let (listeners, connect) = run(&policy("allow-forwarding = false\n"), &mut config);
        assert!(!config.forward.tcp && !config.forward.agent);
        assert!(listeners.iter().all(Option::is_some) && connect.is_some());
        assert!(!config.connector.is_empty());
    }

    #[test]
    fn an_untrusted_policy_locks_everything() {
        let mut config = paired_config();
        let flags = run(&policy("allow-remote = \"maybe\"\n"), &mut config);
        assert_eq!(flags, ([None, None], None));
        assert!(config.connector.is_empty() && !config.forward.tcp);
        assert_eq!(config.policy.mode, Some(phux_config::PolicyMode::Local));
    }

    #[test]
    fn no_policy_changes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let none = MachinePolicy::read_from(&dir.path().join("missing/policy.toml"), 0);
        let mut config = paired_config();
        let (listeners, connect) = run(&none, &mut config);
        assert_eq!(config, paired_config());
        assert!(listeners.iter().all(Option::is_some) && connect.is_some());
    }

    #[test]
    fn pinned_origins_replace_the_environment_list() {
        let mut env = ServerEnv {
            ws_allowed_origins: Some("*".to_owned()),
            ..ServerEnv::default()
        };
        apply_env(&policy("websocket-origins = []\n"), &mut env);
        assert_eq!(env.ws_origins_pinned, Some(Vec::new()));
        assert_eq!(env.ws_allowed_origins, None, "the policy can't be widened");

        let mut env = ServerEnv {
            ws_allowed_origins: Some("https://a.example".to_owned()),
            ..ServerEnv::default()
        };
        apply_env(&policy(""), &mut env);
        assert_eq!(env.ws_origins_pinned, None);
        assert_eq!(env.ws_allowed_origins.as_deref(), Some("https://a.example"));
    }
}
