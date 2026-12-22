//! The link's HELLO exchange with a satellite, and validating its `HELLO_OK`.

use super::{
    BootstrapCapabilities, BootstrapLimits, BootstrapProfile, BootstrapProfileKind,
    ClientCapabilities, FrameKind, LINK_SEND_TIMEOUT, LinkConn, LinkReader, LinkWriter,
    NegotiatedBootstrap, PROTOCOL_VERSION, send_bounded,
};

/// Complete the mandatory network-transport version handshake before the
/// relay session can send commands.
pub(super) async fn negotiate_link<C: LinkConn + LinkReader + LinkWriter>(
    conn: &mut C,
    bootstrap: BootstrapCapabilities,
) -> Result<NegotiatedBootstrap, String> {
    let offered = hub_link_capabilities(bootstrap);
    let mut encoded = bytes::BytesMut::new();
    FrameKind::Hello {
        client_name: "phux-hub".to_owned(),
        protocol_major: PROTOCOL_VERSION.major,
        protocol_minor: PROTOCOL_VERSION.minor,
        protocol_patch: PROTOCOL_VERSION.patch,
        client_caps: offered,
    }
    .encode(&mut encoded);
    send_bounded(conn, &encoded).await?;

    let response = tokio::time::timeout(LINK_SEND_TIMEOUT, conn.recv_frame())
        .await
        .map_err(|_elapsed| {
            format!(
                "satellite did not answer HELLO within {}s",
                LINK_SEND_TIMEOUT.as_secs()
            )
        })??
        .ok_or_else(|| "satellite closed before HELLO_OK".to_owned())?;
    let (frame, rest) = FrameKind::decode(&response)
        .map_err(|error| format!("decode satellite HELLO response: {error:?}"))?;
    if !rest.is_empty() {
        return Err("satellite HELLO response contained trailing bytes".to_owned());
    }
    match frame {
        FrameKind::HelloOk {
            protocol_major,
            protocol_minor,
            protocol_patch,
            server_caps,
            selected_profile,
            bootstrap_limits,
            server_id,
            ..
        } => {
            let Some(selected_profile) = selected_profile else {
                return Err("satellite HELLO_OK selected no bootstrap profile".to_owned());
            };
            validate_link_hello_ok(
                &offered,
                protocol_major,
                protocol_minor,
                protocol_patch,
                selected_profile,
                bootstrap_limits,
            )?;
            Ok(NegotiatedBootstrap {
                profile: selected_profile,
                limits: bootstrap_limits,
                server_features: server_caps.features,
                server_features_ext: server_caps.features_ext,
                server_features_ext2: server_caps.features_ext2,
                server_id: <[u8; 16]>::try_from(server_id.as_slice()).ok(),
            })
        }
        FrameKind::Error { message, .. } => Err(format!("satellite rejected HELLO: {message}")),
        other => Err(format!("expected HELLO_OK from satellite, got {other:?}")),
    }
}

/// What the hub offers a satellite: defaults plus L3 (for the relayed
/// `LIST_DIRECTORY`) and the two mirrored agent-metadata keys (ADR-0136).
/// `bootstrap` is the hub's own Terminal offer, so the link selects the
/// profile the hub selects for its downstream clients: the relay forwards
/// Terminal bytes without transcoding, and a mismatch is `CODEC_UNAVAILABLE`.
pub(super) fn hub_link_capabilities(bootstrap: BootstrapCapabilities) -> ClientCapabilities {
    ClientCapabilities::default()
        .with_bootstrap(bootstrap)
        // The hub's own host: the link is the hub typing, not the person.
        .with_platform(phux_protocol::caps::ClientPlatform::host())
        // The relay re-encodes every frame this build's codec reads.
        .with_resource_kinds(phux_protocol::caps::ResourceKindSet::all())
        .with_layers(phux_protocol::caps::LayerSet::with(&[
            phux_protocol::caps::Layer::L3,
        ]))
}

pub(super) fn validate_link_hello_ok(
    offered: &ClientCapabilities,
    protocol_major: u16,
    protocol_minor: u16,
    protocol_patch: u16,
    selected_profile: BootstrapProfile,
    selected_limits: BootstrapLimits,
) -> Result<(), String> {
    // The major is the compatibility line: a satellite on any 1.x minor or
    // patch interoperates, and anything it adds is negotiated or ignorable.
    if protocol_major != PROTOCOL_VERSION.major {
        return Err(format!(
            "satellite HELLO_OK selected unsupported protocol: server requires {protocol_major}.x \
             ({protocol_major}.{protocol_minor}.{protocol_patch})",
        ));
    }
    let profile_is_offered = match selected_profile {
        BootstrapProfile::NativeState { codec, features } => {
            offered
                .bootstrap
                .profiles
                .contains(BootstrapProfileKind::NativeState)
                && offered.bootstrap.native_codecs.contains(codec)
                && features.supports_native()
                && offered.bootstrap.native_features.intersect(features) == features
        }
        BootstrapProfile::SynthesizedVtRaw => offered
            .bootstrap
            .profiles
            .contains(BootstrapProfileKind::SynthesizedVtRaw),
        BootstrapProfile::SynthesizedVtStateSync => offered
            .bootstrap
            .profiles
            .contains(BootstrapProfileKind::SynthesizedVtStateSync),
        _ => false,
    };
    if !profile_is_offered {
        return Err(format!(
            "satellite HELLO_OK selected bootstrap profile outside the hub offer: {selected_profile:?}",
        ));
    }
    if offered.bootstrap.limits.intersect(selected_limits) != selected_limits {
        return Err(format!(
            "satellite HELLO_OK selected bootstrap limits outside the hub offer: chunk={} history_page={}",
            selected_limits.max_chunk_bytes(),
            selected_limits.max_history_page_bytes(),
        ));
    }
    Ok(())
}
