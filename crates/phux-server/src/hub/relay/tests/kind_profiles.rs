//! Content admission asks for the link's Terminal profile only of a stream
//! that needs one: a Terminal, or a resource whose kind is not yet known.

use super::*;
use phux_protocol::ids::ResourceKind;

fn content(
    kind: Option<ResourceKind>,
    profile: Option<BootstrapProfile>,
    limits: BootstrapLimits,
) -> ProxySubscription {
    let (out_tx, _out_rx) = mpsc::channel(1);
    ProxySubscription {
        resource_kind: kind,
        awaits_snapshot: true,
        bootstrap_profile: profile,
        bootstrap_limits: Some(limits),
        ..proxy(7, ClientId(1), out_tx)
    }
}

#[test]
fn only_a_terminal_stream_needs_the_links_terminal_profile() {
    let limits = BootstrapLimits::default();
    let session = RelaySession::new_negotiated(
        host(),
        limits,
        native_profile(),
        ServerFeatureSet::with(&[ServerFeature::ResourceKinds]),
    );
    let other_profiles = [None, Some(BootstrapProfile::SynthesizedVtStateSync)];
    for kind in [
        ResourceKind::AgentSession,
        ResourceKind::AccessibilityTree,
        ResourceKind::PixelSurface,
        ResourceKind::Document,
    ] {
        for profile in other_profiles {
            assert_eq!(
                session.subscription_rejection(&content(Some(kind), profile, limits)),
                None,
                "{kind:?} with downstream profile {profile:?}"
            );
        }
        // The bounds still cross the link verbatim.
        let smaller = BootstrapLimits::new(64 * 1024, 128 * 1024).expect("valid bounds");
        assert!(
            session
                .subscription_rejection(&content(Some(kind), None, smaller))
                .is_some_and(|(code, _)| code == ErrorCode::CodecUnavailable),
            "{kind:?} with smaller bounds"
        );
    }
    for kind in [
        Some(ResourceKind::Terminal),
        Some(ResourceKind::Unknown { tag: 99 }),
        None,
    ] {
        for profile in other_profiles {
            assert!(
                session
                    .subscription_rejection(&content(kind, profile, limits))
                    .is_some_and(|(code, _)| code == ErrorCode::CodecUnavailable),
                "{kind:?} with downstream profile {profile:?}"
            );
        }
        assert_eq!(
            session.subscription_rejection(&content(kind, Some(native_profile()), limits)),
            None
        );
    }
}

#[test]
fn relay_admits_larger_downstream_limits_and_refuses_smaller_ones() {
    let link = BootstrapLimits::default();
    let session = RelaySession::new_negotiated(
        host(),
        link,
        native_profile(),
        ServerFeatureSet::with(&[ServerFeature::ResourceKinds]),
    );
    let larger = BootstrapLimits::clamped(
        phux_protocol::DEFAULT_BOOTSTRAP_CHUNK_BYTES,
        phux_protocol::MAX_HISTORY_PAGE_BYTES,
    );
    assert_eq!(
        session.subscription_rejection(&content(
            Some(ResourceKind::Terminal),
            Some(native_profile()),
            larger,
        )),
        None,
        "a downstream client opting into larger history pages accepts 1 MiB satellite frames"
    );
    let smaller_page = BootstrapLimits::new(
        phux_protocol::DEFAULT_BOOTSTRAP_CHUNK_BYTES,
        phux_protocol::DEFAULT_HISTORY_PAGE_BYTES / 2,
    )
    .expect("valid bounds");
    assert!(
        session
            .subscription_rejection(&content(
                Some(ResourceKind::Terminal),
                Some(native_profile()),
                smaller_page,
            ))
            .is_some_and(|(code, _)| code == ErrorCode::CodecUnavailable)
    );
    let smaller_chunk = BootstrapLimits::new(
        phux_protocol::DEFAULT_BOOTSTRAP_CHUNK_BYTES / 2,
        phux_protocol::MAX_HISTORY_PAGE_BYTES,
    )
    .expect("valid bounds");
    assert!(
        session
            .subscription_rejection(&content(
                Some(ResourceKind::Terminal),
                Some(native_profile()),
                smaller_chunk,
            ))
            .is_some_and(|(code, _)| code == ErrorCode::CodecUnavailable)
    );
}
