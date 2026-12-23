//! HELLO negotiation, fatal handshake violations, and server lifecycle over UDS.

use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapLimits, BootstrapProfile, BootstrapProfileKind,
    BootstrapProfileSet, ClientCapabilities, ColorSupport, EngineCodecSet, EngineFeatureSet,
    LayerSet, ServerFeature,
};
use phux_protocol::ids::{BootstrapId, FileUploadId, ResourceId, StreamId};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, ErrorCode, FileUploadAck, FrameKind,
    TYPE_ATTACHED, TYPE_BOOTSTRAP_BEGIN, ViewportInfo,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixStream;

use phux_server_testkit::{
    SpawnedServer, WIRE_RECV_TIMEOUT, attach_by_name, command, expect_protocol_error_close,
    recv_typed, recv_until, run_local, send_frame,
};

fn hello_with(minor: u16, client_caps: ClientCapabilities) -> FrameKind {
    hello_at(PROTOCOL_VERSION.major, minor, 0, client_caps)
}

/// A HELLO offering exactly `major.minor.patch`.
fn hello_at(major: u16, minor: u16, patch: u16, client_caps: ClientCapabilities) -> FrameKind {
    FrameKind::Hello {
        client_name: "phux-end-to-end-test".to_owned(),
        protocol_major: major,
        protocol_minor: minor,
        protocol_patch: patch,
        client_caps,
    }
}

fn hello() -> FrameKind {
    let caps = ClientCapabilities::new()
        .with_color_support(ColorSupport::TrueColor)
        .with_layers(LayerSet::all());
    let v = PROTOCOL_VERSION;
    hello_at(v.major, v.minor, v.patch, caps)
}

const fn synth_only(limits: BootstrapLimits) -> ClientCapabilities {
    ClientCapabilities::new().with_bootstrap(
        BootstrapCapabilities::new()
            .with_profiles(BootstrapProfileSet::with(&[
                BootstrapProfileKind::SynthesizedVtRaw,
            ]))
            .with_native_codecs(EngineCodecSet::new())
            .with_native_features(EngineFeatureSet::new())
            .with_limits(limits),
    )
}

/// A server pre-seeding session `default`, with `configure` applied.
fn server_with<'a>(configure: impl FnOnce(&mut phux_server::ServerConfig) + 'a) -> SpawnedServer {
    SpawnedServer::start(Some("default"), configure)
}

async fn attach_default(stream: &mut UnixStream) {
    send_frame(stream, &attach_by_name("default")).await;
    assert_eq!(recv_typed(stream).await.0, TYPE_ATTACHED);
    assert_eq!(recv_typed(stream).await.0, TYPE_BOOTSTRAP_BEGIN);
}

#[test]
fn hello_ok_advertises_the_reference_server_and_one_incarnation() {
    run_local(async {
        let server = server_with(|_| {});
        let mut stream = server.connect_raw().await;
        send_frame(&mut stream, &hello()).await;
        let FrameKind::HelloOk {
            protocol_major,
            protocol_minor,
            server_caps,
            server_id,
            selected_profile,
            bootstrap_limits,
            ..
        } = recv_typed(&mut stream).await.1
        else {
            panic!("HELLO must be answered with HELLO_OK");
        };
        assert_eq!(
            (protocol_major, protocol_minor),
            (PROTOCOL_VERSION.major, PROTOCOL_VERSION.minor)
        );
        assert_eq!(server_caps.layers, LayerSet::all());
        assert!(
            server_caps
                .features
                .contains(ServerFeature::AcknowledgedInput)
        );
        assert!(server_caps.features.contains(ServerFeature::FileUpload));
        assert_eq!(selected_profile, Some(BootstrapProfile::SynthesizedVtRaw));
        assert_eq!(bootstrap_limits, BootstrapLimits::default());
        assert_eq!(server_id.len(), 16);

        let mut second = server.connect_raw().await;
        send_frame(&mut second, &hello()).await;
        assert!(matches!(
            recv_typed(&mut second).await.1,
            FrameKind::HelloOk { server_id: id, .. } if id == server_id
        ));

        // An explicit synth-only offer selects it and intersects the limits.
        let limits = BootstrapLimits::new(64 * 1024, 128 * 1024).unwrap();
        let mut synth = server.connect_raw().await;
        send_frame(
            &mut synth,
            &hello_with(PROTOCOL_VERSION.minor, synth_only(limits)),
        )
        .await;
        assert!(matches!(
            recv_typed(&mut synth).await.1,
            FrameKind::HelloOk {
                selected_profile: Some(BootstrapProfile::SynthesizedVtRaw),
                bootstrap_limits,
                ..
            } if bootstrap_limits == limits
        ));

        attach_default(&mut stream).await;
        drop((stream, second, synth));
        server.stop().await;
    });
}

/// The major is the compatibility line: a client on a newer minor or patch
/// of the server's major is admitted at the server's own version, and the
/// connection works.
#[test]
fn a_newer_minor_or_patch_of_the_same_major_is_admitted() {
    run_local(async {
        let server = server_with(|_| {});
        let major = PROTOCOL_VERSION.major;
        for (minor, patch) in [
            (PROTOCOL_VERSION.minor + 1, 0),
            (PROTOCOL_VERSION.minor + 40, 7),
            (PROTOCOL_VERSION.minor, PROTOCOL_VERSION.patch + 3),
        ] {
            let mut stream = server.connect_raw().await;
            send_frame(
                &mut stream,
                &hello_at(major, minor, patch, ClientCapabilities::new()),
            )
            .await;
            let FrameKind::HelloOk {
                protocol_major,
                protocol_minor,
                protocol_patch,
                ..
            } = recv_typed(&mut stream).await.1
            else {
                panic!("{major}.{minor}.{patch} must be admitted");
            };
            assert_eq!(
                (protocol_major, protocol_minor, protocol_patch),
                (
                    PROTOCOL_VERSION.major,
                    PROTOCOL_VERSION.minor,
                    PROTOCOL_VERSION.patch
                ),
                "HELLO_OK states the server's own version"
            );
            let get_state = phux_server_testkit::get_state();
            let result = command(&mut stream, 5, get_state).await;
            assert!(
                matches!(result, CommandResult::OkWith(CommandValue::State(_))),
                "{result:?}"
            );
        }
        server.stop().await;
    });
}

/// Each case is a fresh connection whose frames end in a fatal protocol
/// error: an `ERROR` with the expected code and message, then the
/// `DETACHED { PROTOCOL_ERROR }` and close.
#[test]
#[allow(clippy::too_many_lines, reason = "one table of handshake cases")]
fn handshake_violations_are_fatal_with_actionable_errors() {
    run_local(async {
        let server = server_with(|_| {});
        let native_only = ClientCapabilities::new().with_bootstrap(
            BootstrapCapabilities::new()
                .with_profiles(BootstrapProfileSet::with(&[
                    BootstrapProfileKind::NativeState,
                ]))
                .with_native_codecs(EngineCodecSet::new()),
        );
        let hello_ok = FrameKind::HelloOk {
            protocol_major: PROTOCOL_VERSION.major,
            protocol_minor: PROTOCOL_VERSION.minor,
            protocol_patch: PROTOCOL_VERSION.patch,
            server_caps: phux_protocol::caps::ServerCapabilities::new(),
            server_id: Vec::new(),
            selected_profile: Some(BootstrapProfile::SynthesizedVtRaw),
            bootstrap_limits: BootstrapLimits::default(),
        };
        let oversized_chunk = FrameKind::BootstrapChunk {
            terminal_id: ResourceId::local(1),
            stream_id: StreamId::new(1).unwrap(),
            bootstrap_id: BootstrapId::new(1).unwrap(),
            chunk_seq: 0,
            payload: bytes::Bytes::from(vec![0; 1025]),
        };
        let zero_attach_id = FrameKind::Attach {
            attach_id: 0,
            target: AttachTarget::ByName("default".to_owned()),
            viewport: ViewportInfo::new(80, 24),
            request_scrollback: false,
            scrollback_limit_lines: 0,
            role_policy: None,
        };
        // Only a different major is refused; the remediation names the
        // stale side.
        let newer = format!("client offered {}.0.0", PROTOCOL_VERSION.major + 1);
        let older = format!("client offered {}.9.0", PROTOCOL_VERSION.major - 1);
        let requires = format!("server requires {}.x", PROTOCOL_VERSION.major);
        let cases: Vec<(Vec<FrameKind>, ErrorCode, Vec<&str>)> = vec![
            (
                vec![hello_at(
                    PROTOCOL_VERSION.major + 1,
                    0,
                    0,
                    ClientCapabilities::new(),
                )],
                ErrorCode::VersionIncompatible,
                vec![&newer, &requires, "update the phux server"],
            ),
            (
                vec![hello_at(
                    PROTOCOL_VERSION.major - 1,
                    9,
                    0,
                    ClientCapabilities::new(),
                )],
                ErrorCode::VersionIncompatible,
                vec![&older, &requires, "update the phux app/client"],
            ),
            (
                vec![hello_with(PROTOCOL_VERSION.minor, native_only)],
                ErrorCode::CodecUnavailable,
                vec!["exact common codec", "SynthesizedVtRaw"],
            ),
            (
                vec![attach_by_name("default")],
                ErrorCode::MalformedMessage,
                vec![],
            ),
            (
                vec![hello(), zero_attach_id],
                ErrorCode::MalformedMessage,
                vec!["attach_id must be nonzero"],
            ),
            (vec![hello(), hello_ok], ErrorCode::InvalidCommand, vec![]),
            (
                vec![
                    hello(),
                    attach_by_name("default"),
                    hello_with(PROTOCOL_VERSION.minor, ClientCapabilities::new()),
                ],
                ErrorCode::InvalidCommand,
                vec!["HELLO already completed"],
            ),
            (
                vec![
                    hello_with(
                        PROTOCOL_VERSION.minor,
                        synth_only(BootstrapLimits::new(1024, 2048).unwrap()),
                    ),
                    oversized_chunk,
                ],
                ErrorCode::MalformedMessage,
                vec![],
            ),
        ];
        for (frames, expected, fragments) in cases {
            let mut stream = server.connect_raw().await;
            for frame in &frames {
                send_frame(&mut stream, frame).await;
            }
            let (code, message) = recv_until(&mut stream, |_, frame| match frame {
                FrameKind::Error { code, message, .. } => Some((code, message)),
                _ => None,
            })
            .await;
            assert_eq!(code, expected, "{frames:?}: {message}");
            for fragment in fragments {
                assert!(message.contains(fragment), "{message:?} lacks {fragment:?}");
            }
            expect_protocol_error_close(&mut stream, WIRE_RECV_TIMEOUT).await;
        }

        // PING is stateless before HELLO; a COMMAND is not.
        let mut stream = server.connect_raw().await;
        send_frame(&mut stream, &FrameKind::Ping { nonce: 0x5eed }).await;
        assert!(matches!(
            recv_typed(&mut stream).await.1,
            FrameKind::Pong { nonce: 0x5eed }
        ));
        let get_state = FrameKind::Command {
            request_id: 7,
            command: phux_server_testkit::get_state(),
        };
        send_frame(&mut stream, &get_state).await;
        assert!(matches!(
            recv_typed(&mut stream).await.1,
            FrameKind::Error {
                code: ErrorCode::MalformedMessage,
                ..
            }
        ));
        expect_protocol_error_close(&mut stream, WIRE_RECV_TIMEOUT).await;

        server.stop().await;
    });
}

/// Another major may have changed everything in `HELLO` but its version, and
/// must still hear which side to update rather than that it is broken. The
/// first is what a 2.0 client sends, byte for byte.
#[test]
fn another_major_is_refused_by_version_even_when_its_other_fields_are_unreadable() {
    const TWO: &[u8] = &[
        0, 0, 0, 0x35, 0x01, 1, 4, 3, b't', b'u', b'i', 2, 4, 2, 0, 2, 3, 4, 2, 0, 0, 4, 4, 2, 0,
        0, 5, 4, 28, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 16,
        0, 0,
    ];
    // No name and no capabilities, one that is not what 1.x expects, and one
    // that ends inside a field after the version.
    const BARE: &[u8] = &[0, 0, 0, 6, 0x01, 2, 4, 2, 0, 2];
    const CHANGED: &[u8] = &[0, 0, 0, 11, 0x01, 5, 4, 2, 0xFF, 0xFF, 2, 4, 2, 0, 2];
    const CUT: &[u8] = &[0, 0, 0, 9, 0x01, 2, 4, 2, 0, 2, 1, 4, 9];
    run_local(async {
        let server = server_with(|_| {});
        for hello in [TWO, BARE, CHANGED, CUT] {
            let mut stream = server.connect_raw().await;
            stream.write_all(hello).await.unwrap();
            let FrameKind::Error { code, message, .. } = recv_typed(&mut stream).await.1 else {
                panic!("{hello:?}: no refusal");
            };
            assert_eq!(code, ErrorCode::VersionIncompatible, "{hello:?}: {message}");
            assert!(
                message.contains("client offered 2.0.0, server requires 1.x"),
                "{message}"
            );
            expect_protocol_error_close(&mut stream, WIRE_RECV_TIMEOUT).await;
        }
        // This major's own damage is still damage, and so is no version at all.
        for hello in [
            &[0, 0, 0, 6, 0x01, 2, 4, 2, 0, 1][..],
            &[0, 0, 0, 5, 0x01, 1, 4, 1, b'x'],
        ] {
            let mut stream = server.connect_raw().await;
            stream.write_all(hello).await.unwrap();
            let refused = recv_typed(&mut stream).await.1;
            let malformed = matches!(
                &refused,
                FrameKind::Error {
                    code: ErrorCode::MalformedMessage,
                    ..
                }
            );
            assert!(malformed, "{hello:?}: {refused:?}");
            expect_protocol_error_close(&mut stream, WIRE_RECV_TIMEOUT).await;
        }
        server.stop().await;
    });
}

/// The small 1.x client that 2.0 carries greets with nothing but the fields
/// every major keeps, and its `UPGRADE` is answered. This server has nothing to
/// hand over to, so the answer is a refusal.
#[test]
fn the_barest_1x_greeting_may_ask_for_an_upgrade() {
    const HELLO: &[u8] = &[
        0, 0, 0, 0x35, 0x01, 1, 4, 3, b't', b'u', b'i', 2, 4, 2, 0, 1, 3, 4, 2, 0, 0, 4, 4, 2, 0,
        0, 5, 4, 28, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 16,
        0, 0,
    ];
    const UPGRADE: &[u8] = &[0, 0, 0, 12, 0x31, 1, 4, 4, 0, 0, 0, 1, 2, 4, 1, 14];
    run_local(async {
        let server = server_with(|_| {});
        let mut stream = server.connect_raw().await;
        stream.write_all(HELLO).await.unwrap();
        let hello = recv_typed(&mut stream).await.1;
        assert!(matches!(hello, FrameKind::HelloOk { .. }), "{hello:?}");
        stream.write_all(UPGRADE).await.unwrap();
        let answer = recv_typed(&mut stream).await.1;
        assert!(
            matches!(
                &answer,
                FrameKind::CommandResult {
                    request_id: 1,
                    result: CommandResult::Error { .. }
                }
            ),
            "{answer:?}"
        );
        server.stop().await;
    });
}

#[test]
fn put_file_round_trip_publishes_only_the_verified_file() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let upload_dir = tmp.path().join("uploads");
        let server = server_with(|cfg| cfg.env.upload_dir = Some(upload_dir.clone()));
        let mut stream = server.connect_raw().await;
        send_frame(&mut stream, &hello()).await;
        recv_typed(&mut stream).await;
        send_frame(&mut stream, &attach_by_name("default")).await;
        let FrameKind::Attached { snapshot, .. } = recv_typed(&mut stream).await.1 else {
            panic!("expected ATTACHED");
        };
        let terminal_id = snapshot.resources[0].id.clone();

        let bytes = b"wire-native image bytes";
        let split = 7;
        let upload_id = FileUploadId::new([0x5a; 16]).unwrap();
        let chunk =
            |offset: usize, end: usize, final_chunk: bool, extension: &str| Command::PutFile {
                upload_id,
                terminal_id: terminal_id.clone(),
                extension: extension.to_owned(),
                offset: offset as u64,
                data: bytes::Bytes::copy_from_slice(&bytes[offset..end]),
                final_chunk,
                sha256: final_chunk.then(|| Sha256::digest(bytes).into()),
            };
        assert_eq!(
            command(&mut stream, 41, chunk(0, split, false, "PNG")).await,
            CommandResult::OkWith(CommandValue::FileUpload(FileUploadAck {
                next_offset: split as u64,
                path: None,
            }))
        );
        assert!(
            std::fs::read_dir(&upload_dir).unwrap().all(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with('.')),
            "a non-final chunk must expose no public file"
        );
        let CommandResult::OkWith(CommandValue::FileUpload(ack)) =
            command(&mut stream, 42, chunk(split, bytes.len(), true, "png")).await
        else {
            panic!("expected a file-upload ack");
        };
        assert_eq!(ack.next_offset, bytes.len() as u64);
        let path = ack.path.expect("verified final path");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(
            std::path::Path::new(&path).starts_with(&upload_dir),
            "inside the sandbox"
        );

        drop(stream);
        server.stop().await;
    });
}

/// Shutdown must drop live client futures (which own input-lane handles)
/// before joining the input lane.
#[test]
fn server_shuts_down_with_live_attached_clients() {
    run_local(async {
        let server = server_with(|_| {});

        let mut live = Vec::new();
        for _ in 0..2 {
            let mut client = server.connect_raw().await;
            send_frame(&mut client, &hello()).await;
            recv_typed(&mut client).await;
            attach_default(&mut client).await;
            live.push(client);
        }
        server.stop().await;
        drop(live);
    });
}
