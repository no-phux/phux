use super::*;
use crate::commands::doctor::Status;

type Tested = Result<(), Box<dyn std::error::Error>>;

/// A bound-but-silent listener fails with a firewall remedy; benign states
/// warn; a server-reported disable points at restart, not pairing.
#[test]
fn a_bound_but_silent_listener_fails_with_an_actionable_remedy() -> Tested {
    let url = "wss://100.64.0.2:8787";

    let check = remote_reachable_check(url, Reachability::Silent, None);
    assert_eq!(
        check.status,
        Status::Fail,
        "a listener that answers nothing is a failure, not a warning: \
         remote access is entirely broken"
    );
    assert!(
        check.detail.contains("UDS"),
        "the detail must contrast UDS-healthy with the silent remote: {}",
        check.detail
    );
    assert!(
        check.detail.contains("firewall") || check.detail.contains("stealth"),
        "the detail must name the failure mode, not a dead server: {}",
        check.detail
    );
    let hint = check.hint.ok_or("a failure must carry a remedy")?;
    assert!(
        hint.contains("firewall") || hint.contains("packet filter"),
        "the remedy must name the blocker: {hint}"
    );
    #[cfg(target_os = "macos")]
    {
        assert!(
            hint.contains("adhoc") && hint.contains("Cellar"),
            "macOS remedy must name the adhoc signature and the versioned Cellar path: {hint}"
        );
    }

    assert_eq!(
        remote_reachable_check(url, Reachability::Answered, None).status,
        Status::Pass
    );

    for benign in [Reachability::NoListener, Reachability::Unreachable] {
        assert_eq!(
            remote_reachable_check(url, benign, None).status,
            Status::Warn,
            "{benign:?} is a normal local-only state, not a broken install"
        );
    }

    let check = remote_reachable_check(
        url,
        Reachability::NoListener,
        Some(phux_protocol::wire::ListenerDisabledReason::TokenStoreLoadFailed),
    );
    let hint = check.hint.ok_or("hint")?;
    assert!(
        hint.contains("restart") || hint.contains("upgrade"),
        "server-disabled wss must name restart, not pair: {hint}"
    );
    assert!(
        !hint.contains("phux pair"),
        "must not blame pairing when the server already explained the disable: {hint}"
    );
    Ok(())
}

/// Bound-address classification, without dialing.
#[test]
fn off_loopback_target_classifies_bound_addresses_without_dialing() -> Tested {
    let overlay = [IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 0, 2))];

    assert_eq!(
        off_loopback_target(Some("192.0.2.10:9443"), &[]),
        OffLoopbackTarget::Dial("192.0.2.10:9443".parse()?),
        "a concrete non-loopback bind is probeable without overlay detect"
    );
    assert_eq!(
        off_loopback_target(Some("127.0.0.1:8787"), &overlay),
        OffLoopbackTarget::LoopbackOnly
    );
    assert_eq!(
        off_loopback_target(Some("[::1]:8787"), &overlay),
        OffLoopbackTarget::LoopbackOnly
    );
    assert_eq!(
        off_loopback_target(Some("0.0.0.0:9443"), &overlay),
        OffLoopbackTarget::Dial(SocketAddr::from(([100, 64, 0, 2], 9443))),
        "unspecified bind keeps the bound port, not the default 8787"
    );
    assert!(matches!(
        off_loopback_target(Some("0.0.0.0:8787"), &[]),
        OffLoopbackTarget::NoOffLoopback { .. }
    ));
    assert!(matches!(
        off_loopback_target(None, &overlay),
        OffLoopbackTarget::NoOffLoopback { .. }
    ));
    Ok(())
}

#[test]
fn wildcard_probe_selects_only_the_listener_address_family() -> Tested {
    let v4: IpAddr = "10.77.0.2".parse()?;
    let v6: IpAddr = "fd77::2".parse()?;
    assert_eq!(
        off_loopback_target(Some("[::]:9443"), &[v4, v6]),
        OffLoopbackTarget::Dial(SocketAddr::new(v6, 9443)),
    );
    assert_eq!(
        off_loopback_target(Some("0.0.0.0:9443"), &[v6, v4]),
        OffLoopbackTarget::Dial(SocketAddr::new(v4, 9443)),
    );
    for (bound, other_family) in [("[::]:9443", v4), ("0.0.0.0:9443", v6)] {
        let target = off_loopback_target(Some(bound), &[other_family]);
        assert!(matches!(target, OffLoopbackTarget::NoOffLoopback { .. }));
        let verdict = remote_reachable_verdict(target, |_| {
            unreachable!("family mismatch must warn, not dial another listener")
        });
        assert_eq!(verdict.status, Status::Warn);
    }
    Ok(())
}

#[test]
fn loopback_bind_passes_and_unspecified_without_overlay_warns_instead_of_passing() -> Tested {
    let loopback = remote_reachable_verdict(OffLoopbackTarget::LoopbackOnly, |_| {
        unreachable!("loopback-only must not dial")
    });
    assert_eq!(loopback.status, Status::Pass);

    let unspecified = remote_reachable_verdict(
        OffLoopbackTarget::NoOffLoopback {
            bound: "0.0.0.0:8787".into(),
        },
        |_| unreachable!("no off-loopback target must not dial"),
    );
    assert_eq!(
        unspecified.status,
        Status::Warn,
        "passing hid the firewall stealth-drop when overlay detect was empty"
    );
    assert!(
        unspecified.detail.contains("0.0.0.0:8787"),
        "{}",
        unspecified.detail
    );

    let silent =
        remote_reachable_verdict(OffLoopbackTarget::Dial("192.0.2.10:8787".parse()?), |_| {
            Reachability::Silent
        });
    assert_eq!(silent.status, Status::Fail);
    assert!(silent.detail.contains("wss://192.0.2.10:8787"));
    assert!(silent.detail.contains("UDS"));
    Ok(())
}
