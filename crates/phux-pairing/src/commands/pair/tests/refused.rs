use std::path::Path;

use phux_protocol::wire::{
    ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport,
};

use super::super::addresses::link_refusal;
use super::super::paired_mode::{mode_unset_refusal, other_unbound_refusal};
use super::super::{ListenerQueryError, NO_BOUND_LISTENER, live_listeners};
use super::live;
#[test]
fn a_mint_needs_a_bound_remote_listener() {
    let socket = Path::new("/run/phux.sock");

    let absent = live_listeners(None).expect_err("no report, nothing bound");
    assert!(
        matches!(absent, ListenerQueryError::Unbound { ref disabled } if disabled.is_empty()),
        "{absent:?}"
    );

    let unset = mode_unset_refusal(socket);
    assert!(!unset.contains('\n'), "{unset}");
    assert!(
        unset.contains("/run/phux.sock") && unset.contains(NO_BOUND_LISTENER),
        "{unset}"
    );
    assert!(unset.contains("none was minted"), "{unset}");
    assert!(
        unset.contains("phux pair --enable") && unset.contains("[policy] mode = \"paired\""),
        "{unset}"
    );
    assert!(unset.contains("phux doctor"), "{unset}");
    assert!(
        !unset.contains("PHUX_WS_ADDR") && !unset.contains("overlay network"),
        "{unset}"
    );

    let empty = RemoteListenersReport::new();
    assert!(live_listeners(Some(&empty)).is_err());

    let wss_down = RemoteListenerSlot::disabled(
        RemoteListenerTransport::Wss,
        Some("100.64.0.2:8787".to_owned()),
        ListenerDisabledReason::BindFailed,
    );
    let disabled = RemoteListenersReport::new().with_listeners(vec![wss_down.clone()]);
    let ListenerQueryError::Unbound { disabled: rows } =
        live_listeners(Some(&disabled)).expect_err("disabled is not bound")
    else {
        panic!("expected an unbound report");
    };
    let refusal = other_unbound_refusal(socket, &rows);
    assert!(!refusal.contains('\n'), "{refusal}");
    assert!(
        refusal.contains("wss at 100.64.0.2:8787 disabled (bind_failed)"),
        "{refusal}"
    );
    assert!(
        refusal.contains("service install --adopt --quic"),
        "{refusal}"
    );
    assert!(!refusal.contains("phux pair --enable"), "{refusal}");

    let quic_only = RemoteListenersReport::new().with_listeners(vec![
        wss_down,
        RemoteListenerSlot::bound(RemoteListenerTransport::Quic, "0.0.0.0:8788"),
    ]);
    assert_eq!(
        live_listeners(Some(&quic_only)).expect("QUIC accepts credentials"),
        live(None, Some("0.0.0.0:8788"))
    );

    let both = RemoteListenersReport::new().with_listeners(vec![
        RemoteListenerSlot::bound(RemoteListenerTransport::Wss, "100.64.0.2:8787"),
        RemoteListenerSlot::bound(RemoteListenerTransport::Quic, "100.64.0.2:8788"),
    ]);
    assert_eq!(
        live_listeners(Some(&both)).expect("bound"),
        live(Some("100.64.0.2:8787"), Some("100.64.0.2:8788"))
    );
}

/// `--host` needs a wss listener behind it and `--qr` needs a link; both
/// are refused before anything is minted.
#[test]
fn link_requests_that_cannot_connect_are_refused() -> Result<(), &'static str> {
    let host = "mini:8787".parse()?;
    let quic_only = live(None, Some("0.0.0.0:8788"));
    let wss = live(Some("100.64.0.2:8787"), None);
    let loopback = live(Some("127.0.0.1:8787"), None);

    // No link asked for: minting for QUIC alone is fine.
    assert_eq!(link_refusal(None, false, &quic_only, None), None);
    // --host with no wss listener cannot connect.
    let refusal = link_refusal(Some(&host), false, &quic_only, Some(&host.0)).expect("refused");
    assert!(refusal.contains("no wss listener bound"), "{refusal}");
    // --host over a bound wss listener is the operator's claim to keep.
    assert_eq!(
        link_refusal(Some(&host), true, &loopback, Some(&host.0)),
        None
    );
    // --qr with nothing to encode names the bind that is unreachable.
    let refusal = link_refusal(None, true, &loopback, None).expect("refused");
    assert!(refusal.contains("bound to 127.0.0.1:8787"), "{refusal}");
    let refusal = link_refusal(None, true, &quic_only, None).expect("refused");
    assert!(refusal.contains("not bound"), "{refusal}");
    // --qr with a derived link goes ahead.
    assert_eq!(
        link_refusal(None, true, &wss, Some("wss://100.64.0.2:8787")),
        None
    );
    Ok(())
}
