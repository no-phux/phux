//! What a 1.x peer makes of protocol 2, read by the 1.x codec itself.

use std::net::SocketAddr;

use bytes::{Bytes, BytesMut};
use phux_protocol::Version;
use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapLimits, BootstrapProfileSet, ClientCapabilities, ColorSupport,
    EngineCodecSet, EngineFeatureSet, ImageProtocolSet, KeyboardProtocolSet, LayerSet, OutputMode,
};
use phux_protocol::v2::client::{Detach, Ping};
use phux_protocol::v2::server::{Detached, Failed, Pong};
use phux_protocol::v2::{
    Fault, FromClient, FromServer, Hello, ToClient, ToServer, TypedToken, VERSION, offered_version,
    refuse_version,
};
use phux_protocol::wire::frame::{DetachReason, ErrorCode, FrameKind, MAX_PRE_HELLO_FRAME_LEN};
use phux_protocol::wire::framing::split_frame;
use phux_protocol::wire::ssh_origin::{SshOrigin, restamp_hello};

fn bytes_of(message: impl Into<FromClient>) -> Bytes {
    let mut out = BytesMut::new();
    message.into().encode(&mut out).unwrap();
    out.freeze()
}

fn sent(message: impl Into<ToClient>) -> Bytes {
    let mut out = BytesMut::new();
    message.into().encode(&mut out).unwrap();
    out.freeze()
}

fn old(frame: &FrameKind) -> Bytes {
    let mut out = BytesMut::new();
    frame.encode(&mut out);
    out.freeze()
}

/// A 1.x client that can do nothing special.
fn plain_caps() -> ClientCapabilities {
    ClientCapabilities::new()
        .with_color_support(ColorSupport::TrueColor)
        .with_layers(LayerSet::new())
        .with_image_protocols(ImageProtocolSet::from_wire(0))
        .with_kbd_protocols(KeyboardProtocolSet::from_wire(0))
        .with_hyperlinks(false)
        .with_output_mode(OutputMode::Raw)
        .with_bootstrap(BootstrapCapabilities {
            profiles: BootstrapProfileSet::from_wire(0),
            native_codecs: EngineCodecSet::from_wire(0),
            native_features: EngineFeatureSet::from_wire(0),
            limits: BootstrapLimits::default(),
        })
}

fn old_hello(major: u16) -> Bytes {
    old(&FrameKind::Hello {
        client_name: "tui".to_owned(),
        protocol_major: major,
        protocol_minor: 0,
        protocol_patch: 0,
        client_caps: plain_caps(),
    })
}

fn full_hello() -> Hello {
    Hello {
        quic_streams: Some(true),
        platform: Some("macos".to_owned()),
        typed_resume: Some(TypedToken([7; 16])),
        shared: Some(true),
        features: Some(vec!["show".to_owned(), "clipboard".to_owned()]),
        max_chunk_bytes: Some(65536),
        ..Hello::new("tui")
    }
}

/// The whole greeting with nothing optional, byte for byte. A 1.x server
/// that is already installed somewhere reads this, so it never changes.
#[test]
fn the_part_of_hello_that_1x_reads_never_changes() {
    let expected = [
        &[0, 0, 0, 0x35, 0x01][..],
        &[1, 4, 3, b't', b'u', b'i'],
        &[2, 4, 2, 0, 2],
        &[3, 4, 2, 0, 0],
        &[4, 4, 2, 0, 0],
        &[5, 4, 28, 0, 1, 0, 0, 0, 0, 0, 0],
        &[0; 12],
        &[0, 4, 0, 0, 0, 16, 0, 0],
    ]
    .concat();
    let hello = bytes_of(Hello::new("tui"));
    assert_eq!(hello[..], expected[..]);
    // It is what 1.x itself would send, up to the version and to the fields
    // it adds after them.
    let old = old_hello(2);
    assert_eq!(hello[5..], old[5..hello.len()]);
    // What 2.0 adds comes after all of it.
    assert_eq!(bytes_of(full_hello())[5..hello.len()], hello[5..]);
}

/// A 1.x server decodes a whole `HELLO` before it looks at the version, and
/// a 1.x client decodes the two frames that turn it away.
#[test]
fn a_1x_peer_gets_a_readable_refusal() {
    for hello in [Hello::new("tui"), full_hello()] {
        let hello = bytes_of(hello);
        assert!(hello.len() - 4 <= MAX_PRE_HELLO_FRAME_LEN as usize);
        let (read, rest) = FrameKind::decode(&hello).expect("1.x reads as far as the version");
        assert!(rest.is_empty());
        let FrameKind::Hello {
            client_name,
            protocol_major,
            ..
        } = read
        else {
            panic!("{read:?}")
        };
        assert_eq!((client_name.as_str(), protocol_major), ("tui", 2));
    }

    let offered = offered_version(&old_hello(1)).unwrap().unwrap();
    assert_eq!(offered.major, 1);
    let mut out = BytesMut::new();
    refuse_version(offered, &mut out).unwrap();
    let mut heard = Vec::new();
    while let Some(frame) = split_frame(&mut out).unwrap() {
        heard.push(FrameKind::decode(&frame).unwrap().0);
    }
    let [
        FrameKind::Error {
            request_id: None,
            code: ErrorCode::VersionIncompatible,
            message,
        },
        FrameKind::Detached {
            reason: Some(DetachReason::ProtocolError),
            message: _,
        },
    ] = &heard[..]
    else {
        panic!("{heard:?}")
    };
    for part in ["client offered 1.0.0", "requires 2.x", "update phux"] {
        assert!(message.contains(part), "{message}");
    }
}

/// What a 1.x server answers is read by a 2.0 client.
#[test]
fn a_2x_client_reads_a_1x_refusal() {
    let refusal = old(&FrameKind::Error {
        request_id: None,
        code: ErrorCode::VersionIncompatible,
        message: "server requires 1.x".to_owned(),
    });
    let read = FromServer::decode(&refusal).unwrap();
    let FromServer::Client(ToClient::Failed(failed)) = read else {
        panic!("{read:?}")
    };
    assert_eq!(failed.code, ErrorCode::VersionIncompatible);
    assert_eq!(failed.message, "server requires 1.x");
    assert_eq!(failed.refusal, None);
}

#[test]
fn the_messages_both_share_have_the_same_bytes() {
    assert_eq!(
        bytes_of(Ping { nonce: 42 }),
        old(&FrameKind::Ping { nonce: 42 })
    );
    assert_eq!(
        sent(Pong { nonce: 42 }),
        old(&FrameKind::Pong { nonce: 42 })
    );
    assert_eq!(bytes_of(Detach {}), old(&FrameKind::Detach));
    for (reason, message) in [(None, ""), (Some(DetachReason::ServerShutdown), "bye")] {
        let new = Detached {
            reason: reason.map(DetachReason::as_wire),
            message: (!message.is_empty()).then(|| message.to_owned()),
        };
        let message = message.to_owned();
        assert_eq!(sent(new), old(&FrameKind::Detached { reason, message }));
    }
    for request_id in [None, Some(7)] {
        let new = Failed {
            request_id,
            code: ErrorCode::PermissionDenied,
            message: "no".to_owned(),
            refusal: None,
            outcome: None,
            operation: None,
        };
        let old_error = FrameKind::Error {
            request_id,
            code: ErrorCode::PermissionDenied,
            message: "no".to_owned(),
        };
        assert_eq!(sent(new), old(&old_error));
    }
}

/// Only the version is certain in another major version's greeting.
#[test]
fn another_major_version_is_refused_even_when_nothing_else_can_be_read() {
    let odd = Bytes::from_static(&[0, 0, 0, 13, 0x01, 5, 4, 2, 0xFF, 0xFF, 2, 4, 2, 0, 9, 1, 4]);
    // The rest of field 1 is missing, so this one is not even a greeting.
    assert!(matches!(offered_version(&odd), Err(Fault::Short(_))));
    let odd = Bytes::from_static(&[0, 0, 0, 11, 0x01, 5, 4, 2, 0xFF, 0xFF, 2, 4, 2, 0, 9]);
    let nine = Version {
        major: 9,
        minor: 0,
        patch: 0,
    };
    assert_eq!(offered_version(&odd), Ok(Some(nine)));
    assert!(ToServer::decode(&odd).is_err());
    let nameless = Bytes::from_static(&[0, 0, 0, 6, 0x01, 1, 4, 2, b'h', b'i']);
    assert!(matches!(
        offered_version(&nameless),
        Err(Fault::Missing { .. })
    ));
    assert_eq!(offered_version(&bytes_of(Ping { nonce: 1 })), Ok(None));
    assert_eq!(
        offered_version(&bytes_of(Hello::new("x"))),
        Ok(Some(VERSION))
    );
}

/// A 1.x `phux stdio-bridge` stamps the greeting it carries.
#[test]
fn a_1x_bridge_keeps_what_2x_added() {
    let client: SocketAddr = "10.0.0.10:8080".parse().unwrap();
    let origin = SshOrigin {
        client,
        server: None,
    };
    let stamped = restamp_hello(&bytes_of(full_hello()), Some(origin)).unwrap();
    let read = ToServer::decode(&stamped.into()).unwrap();
    let ToServer::Client(FromClient::Hello(mut hello)) = read else {
        panic!("{read:?}")
    };
    assert_eq!(hello.ssh_origin(), Some(origin));
    hello.ssh_origin = None;
    assert_eq!(hello, full_hello());
}
