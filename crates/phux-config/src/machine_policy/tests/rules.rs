use super::read;

#[cfg(target_os = "macos")]
#[test]
fn profile_network_dictionary_applies_in_binary_and_xml() {
    let network = super::dict(&[
        ("deny-transports", plist::Value::Array(vec!["ssh".into()])),
        (
            "deny-ingress",
            plist::Value::Array(vec!["192.0.2.0/24".into()]),
        ),
    ]);
    let settings = super::dict(&[("network", network.into()), ("allow-share", false.into())]);
    for binary in [false, true] {
        let (_dir, profile) = super::profile(settings.clone(), binary);
        let mut policy = read("");
        policy.profile = Some(profile);
        assert!(!policy.untrusted());
        assert!(policy.transport("ssh", None).is_err());
        assert!(policy.address(true, Some([192, 0, 2, 1].into())).is_err());
        assert!(policy.share().is_err());
    }
}
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

#[test]
fn host_and_address_rules_intersect_across_stores() -> std::io::Result<()> {
    let mut policy = read(
        "managed-by='IT'\n[network]\nallow-hosts=['corp.example']\nallow-egress=['10.0.0.0/8']\ndeny-ingress=['::1/128']",
    );
    policy.profile = Some(
        read("[network]\ndeny-hosts=['blocked.corp.example']\ndeny-egress=['10.9.0.0/16']").file,
    );
    policy.hostname("Corp.Example.")?;
    policy.hostname("api.CORP.EXAMPLE")?;
    for name in [
        "notcorp.example",
        "blocked.corp.example",
        "x.blocked.corp.example",
        "corp.example.evil",
        "127.0.0.1",
    ] {
        assert!(
            policy
                .hostname(name)
                .is_err_and(|err| err.to_string().contains("IT"))
        );
    }
    policy.address(false, Some([10, 2, 3, 4].into()))?;
    let denied = Ipv4Addr::new(10, 9, 8, 7);
    assert!(policy.address(false, Some(denied.into())).is_err());
    assert!(
        policy
            .address(false, Some(denied.to_ipv6_mapped().into()))
            .is_err()
    );
    assert!(policy.address(false, None).is_err());
    assert!(
        policy
            .address(true, Some(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)))
            .is_err()
    );
    Ok(())
}

#[test]
fn require_plugin_cannot_be_satisfied_by_an_unapproved_route() {
    let mut policy = read(
        "[network]\nrequire-plugin=true\nplugin-paths=['/opt/provider']\n[ws-dial-plugin]\npath='/opt/provider'",
    );
    assert!(policy.ws_plugin(false).is_ok());
    assert!(policy.ws_plugin(true).is_err());
    for name in ["iroh", "quic", "ssh", "relay", "overlay", "forward", "push"] {
        assert!(
            policy
                .transport(name, None)
                .is_err_and(|e| e.to_string().contains("require-plugin"))
        );
    }
    assert!(policy.transport("unix", None).is_ok());
    policy.profile = Some(read("[network]\nplugin-sha256=[]").file);
    assert!(policy.ws_plugin(false).is_err());
    policy.profile = Some(read("[network]\nplugin-paths=['/opt/other']").file);
    assert!(policy.ws_plugin(false).is_err());
}

#[test]
fn share_relay_and_transport_denials_are_independent() {
    let no_quic = read("[network]\ndeny-transports=['quic']");
    assert!(no_quic.transport("relay", None).is_err());
    let policy = read(
        "allow-share=false\n[network]\nallow-relays=['127.0.0.1:4000']\ndeny-transports=['ws','overlay']\nfuture-control=true",
    );
    assert_eq!(policy.warnings().len(), 1);
    assert!(policy.share().is_err());
    assert!(policy.ws_plugin(true).is_err());
    assert!(policy.transport("overlay", None).is_err());
    assert!(policy.address(false, Some([100, 64, 1, 2].into())).is_err());
    assert!(
        policy
            .relay(SocketAddr::from(([127, 0, 0, 1], 4000)))
            .is_ok()
    );
    assert!(
        policy
            .relay(SocketAddr::from(([127, 0, 0, 1], 4001)))
            .is_err()
    );
    for invalid in [
        "deny-ingress=['bad']",
        "deny-hosts=['*.corp']",
        "deny-transports=['typo']",
    ] {
        let policy = read(&format!("[network]\n{invalid}"));
        assert!(policy.untrusted());
        assert!(policy.share().is_err());
        assert!(policy.ws_plugin(false).is_err());
    }
}

#[test]
fn allow_update_check_false_turns_the_check_off_and_a_broken_policy_does_too() {
    assert!(read("").allows_update_check());
    assert!(read("allow-remote = false\n").allows_update_check());
    assert!(!read("allow-update-check = false\n").allows_update_check());
    assert!(!read("min-version = \"9999.0.0\"\n").allows_update_check());
    assert!(!read("allow-update-check = \"no\"\n").allows_update_check());
    let mut policy = read("");
    policy.profile = Some(read("allow-update-check = false\n").file);
    assert!(!policy.allows_update_check(), "either source turns it off");
}
