//! The bytes another protocol major relies on, written out by hand.
//!
//! 2.0 carries a small client that can say only this much 1.x: greet, ask for
//! an upgrade, read the answer. It is written against these bytes and not
//! against this crate, so a failure here means a running server could no
//! longer be upgraded. Change the code, not the bytes.

use phux_protocol::Version;
use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapLimits, BootstrapProfileSet, ClientCapabilities, ColorSupport,
    EngineCodecSet, EngineFeatureSet, ImageProtocolSet, KeyboardProtocolSet, LayerSet, OutputMode,
};
use phux_protocol::wire::decode::offered_version;
use phux_protocol::wire::frame::{Command, CommandResult, DetachReason, ErrorCode, FrameKind};

use crate::common::{decode, encode};

/// A client that can do nothing special.
fn plain_hello(major: u16) -> FrameKind {
    FrameKind::Hello {
        client_name: "tui".to_owned(),
        protocol_major: major,
        protocol_minor: 0,
        protocol_patch: 0,
        client_caps: ClientCapabilities::new()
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
            }),
    }
}

/// Everything 2.0's upgrade client sends to and reads from a 1.x server, and
/// what any 1.x peer reads when it is turned away.
#[test]
fn the_bytes_another_major_sends_and_reads_never_change() {
    let refused = |code| FrameKind::CommandResult {
        request_id: 1,
        result: CommandResult::Error {
            code,
            message: "no".to_owned(),
        },
    };
    let frames: [(FrameKind, &[u8]); 5] = [
        (
            FrameKind::Command {
                request_id: 1,
                command: Command::Upgrade,
            },
            &[0, 0, 0, 12, 0x31, 1, 4, 4, 0, 0, 0, 1, 2, 4, 1, 14],
        ),
        (
            FrameKind::CommandResult {
                request_id: 1,
                result: CommandResult::Ok,
            },
            &[0, 0, 0, 12, 0xC2, 1, 4, 4, 0, 0, 0, 1, 2, 4, 1, 0],
        ),
        (
            refused(ErrorCode::InvalidCommand),
            &[
                0, 0, 0, 20, 0xC2, 1, 4, 4, 0, 0, 0, 1, 2, 4, 9, 2, 0, 200, 0, 0, 0, 2, b'n', b'o',
            ],
        ),
        (
            FrameKind::Error {
                request_id: None,
                code: ErrorCode::VersionIncompatible,
                message: "no".to_owned(),
            },
            &[0, 0, 0, 11, 0xC1, 2, 4, 2, 0, 1, 3, 4, 2, b'n', b'o'],
        ),
        (
            FrameKind::Detached {
                reason: Some(DetachReason::ProtocolError),
                message: String::new(),
            },
            &[0, 0, 0, 5, 0x82, 1, 4, 1, 4],
        ),
    ];
    for (frame, bytes) in frames {
        assert_eq!(encode(&frame), bytes, "{frame:?}");
        assert_eq!(decode(bytes).unwrap(), frame);
    }
}

/// The five fields of `HELLO` that every major keeps, for the major given.
/// 2.0's own test pins the same bytes from its side.
fn greeting(major: u8) -> Vec<u8> {
    [
        &[0, 0, 0, 0x35, 0x01][..],
        &[1, 4, 3, b't', b'u', b'i'],
        &[2, 4, 2, 0, major],
        &[3, 4, 2, 0, 0],
        &[4, 4, 2, 0, 0],
        &[5, 4, 28, 0, 1, 0, 0, 0, 0, 0, 0],
        &[0; 12],
        &[0, 4, 0, 0, 0, 16, 0, 0],
    ]
    .concat()
}

#[test]
fn the_part_of_hello_every_major_keeps_is_read_and_written_the_same() {
    for major in [1, 2] {
        let bytes = greeting(major);
        let hello = plain_hello(u16::from(major));
        assert_eq!(decode(&bytes).unwrap(), hello, "its other fields default");
        // What this build adds comes after all of it.
        assert_eq!(encode(&hello)[5..bytes.len()], bytes[5..]);
    }
}

#[test]
fn the_offered_version_is_read_whatever_else_the_greeting_holds() {
    let version = |major, minor| {
        Some(Version {
            major,
            minor,
            patch: 0,
        })
    };
    for (bytes, offered) in [
        (greeting(2), version(2, 0)),
        // Nothing else, or something unreadable before or after it.
        (vec![0, 0, 0, 6, 0x01, 2, 4, 2, 0, 9], version(9, 0)),
        (
            vec![
                0, 0, 0, 16, 0x01, 5, 4, 2, 0xFF, 0xFF, 2, 4, 2, 0, 9, 3, 4, 2, 0, 7,
            ],
            version(9, 7),
        ),
        (
            vec![0, 0, 0, 9, 0x01, 2, 4, 2, 0, 9, 1, 4, 9],
            version(9, 0),
        ),
        // No version, another frame, no frame.
        (vec![0, 0, 0, 5, 0x01, 1, 4, 1, b'x'], None),
        (encode(&FrameKind::Ping { nonce: 1 }), None),
        (Vec::new(), None),
    ] {
        assert_eq!(offered_version(&bytes), offered, "{bytes:?}");
    }
}
