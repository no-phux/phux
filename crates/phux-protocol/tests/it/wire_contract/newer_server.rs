//! What a 1.0 decoder makes of a newer 1.x server's additions.
//!
//! A state-bearing enum in a server frame decodes an `Unknown` variant, a
//! correlated reply it cannot read settles its request, and anything else a
//! newer peer may send fails with an error [`DecodeError::is_unsupported`]
//! classifies, so a client skips that one frame instead of dropping the
//! connection. Malformed bytes stay malformed.

use phux_protocol::ids::{
    ArrangementKey, BootstrapId, ResourceId, Revision, SatelliteHost, SessionKey, StreamId,
};
use phux_protocol::wire::DecodeError;
use phux_protocol::wire::UnreadableResult;
use phux_protocol::wire::frame::{
    ArrangementDoc, ArrangementGroup, ArrangementNode, ArrangementOwner, ArrangementValue,
    CommandResult, CommandValue, EntryRef, EntryTarget, ErrorCode, FrameKind, SpawnError,
    SpawnResult, SplitDirection, TYPE_BOOTSTRAP_TOMBSTONE, TYPE_COMMAND_RESULT,
    TYPE_DIRECTORY_LISTING, TYPE_RESOURCE_SPAWNED, TombstoneReason,
};

use crate::common::{assert_round_trip, decode, encode, framed_tlv, local_id_bytes, tlv_field};

/// A `request_id` (field 1) and `result` (field 2) reply body.
fn reply(type_byte: u8, result: &[u8]) -> Vec<u8> {
    let mut fields = Vec::new();
    tlv_field(&mut fields, 1, &7_u32.to_be_bytes());
    tlv_field(&mut fields, 2, result);
    framed_tlv(type_byte, &fields)
}

/// Results a 1.0 build cannot read: an unknown error tag with a payload, an
/// unknown result tag, and a known `Ok` tag around an unknown id tag.
fn unreadable_results() -> [Vec<u8>; 3] {
    [
        vec![0x01, 0xFE, 1, 2],
        vec![0xFD, 9, 9],
        vec![0x00, 0x7E, 0, 0, 0, 1],
    ]
}

#[test]
fn an_unreadable_spawn_result_settles_the_spawn_and_never_relays_its_bytes() {
    for result in unreadable_results() {
        let framed = reply(TYPE_RESOURCE_SPAWNED, &result);
        let decoded = decode(&framed).unwrap();
        assert_eq!(
            decoded,
            FrameKind::ResourceSpawned {
                request_id: 7,
                result: SpawnResult::Err(SpawnError::Unknown(UnreadableResult::from_wire(
                    result.clone()
                ))),
            }
        );
        // A hub relaying it sends the reserved unknown tag, never the
        // satellite's bytes (which may name satellite-local ids).
        let relayed = reply(TYPE_RESOURCE_SPAWNED, &[0xFF]);
        assert_eq!(encode(&decoded), relayed, "{result:02x?}");
        assert!(matches!(
            decode(&relayed).unwrap(),
            FrameKind::ResourceSpawned {
                result: SpawnResult::Err(SpawnError::Unknown(_)),
                ..
            }
        ));
    }
}

/// A `COMMAND_RESULT` always decodes as one: a newer value inside a
/// `REFUSED` or `OK_WITH` body settles the request as an unreadable reply.
#[test]
fn a_newer_value_inside_a_command_result_body_still_settles_the_request() {
    for result in [
        // REFUSED, STALE, a record whose `Option` tag is a newer value.
        vec![0x03, 0x03, 0, 0, 0, 1, 2],
        // OK_WITH, FILE_UPLOAD, `next_offset`, then a newer path presence.
        vec![0x01, 0x05, 0, 0, 0, 0, 0, 0, 0, 9, 2],
    ] {
        let decoded = decode(&reply(TYPE_COMMAND_RESULT, &result)).unwrap();
        assert!(
            matches!(
                decoded,
                FrameKind::CommandResult {
                    request_id: 7,
                    result: CommandResult::Error { code, .. },
                } if code == ErrorCode::UNREADABLE_REPLY
            ),
            "{result:02x?}: {decoded:?}"
        );
    }
}

#[test]
fn an_unreadable_result_names_its_unknown_tag_and_malformed_bytes_still_fail() {
    assert_eq!(UnreadableResult::from_wire(vec![0x01, 0xFE, 1]).tag(), 0xFE);
    assert_eq!(UnreadableResult::from_wire(vec![0xFD]).tag(), 0xFD);
    // A known error whose string is truncated is malformed, not newer.
    assert!(decode(&reply(TYPE_RESOURCE_SPAWNED, &[0x01, 0x01, 0, 0, 0, 9])).is_err());
}

#[test]
fn an_unknown_tombstone_reason_still_retires_the_generation() {
    let mut fields = Vec::new();
    tlv_field(&mut fields, 1, &local_id_bytes(1));
    tlv_field(&mut fields, 2, &2_u64.to_be_bytes());
    tlv_field(&mut fields, 3, &3_u64.to_be_bytes());
    tlv_field(&mut fields, 4, &[0x7E]);
    tlv_field(&mut fields, 5, &9_u64.to_be_bytes());
    let tombstone = FrameKind::BootstrapTombstone {
        terminal_id: ResourceId::local(1),
        stream_id: StreamId::new(2).unwrap(),
        bootstrap_id: BootstrapId::new(3).unwrap(),
        reason: TombstoneReason::Unknown,
        last_valid_seq: 9,
    };
    assert_eq!(
        decode(&framed_tlv(TYPE_BOOTSTRAP_TOMBSTONE, &fields)).unwrap(),
        tombstone
    );
    assert_round_trip(&tombstone);
}

fn satellite_leaf(entry: u8) -> ArrangementNode {
    ArrangementNode::Leaf(EntryRef::new(
        [entry; 16],
        EntryTarget::Satellite {
            host: SatelliteHost::new("zzzz"),
            id: 1,
        },
    ))
}

/// An unknown entry-target tag deep inside an arrangement reply settles the
/// request as unreadable, never `Unsupported`: the server did answer.
#[test]
fn an_unknown_enum_inside_an_arrangement_reply_settles_the_request() {
    let value = ArrangementValue::new(
        ArrangementKey::new([0xA7; 16]).unwrap(),
        ArrangementOwner::Session(SessionKey::new([0x5E; 16]).unwrap()),
        Revision::new(1),
        ArrangementDoc {
            groups: vec![ArrangementGroup {
                locked: false,
                id: [0x61; 16],
                name: None,
                tree: ArrangementNode::Split {
                    dir: SplitDirection::Horizontal,
                    ratio: 0.5,
                    first: Box::new(satellite_leaf(0xE1)),
                    second: Box::new(satellite_leaf(0xE2)),
                },
            }],
        },
    );
    let mut bytes = encode(&FrameKind::CommandResult {
        request_id: 7,
        result: CommandResult::OkWith(CommandValue::Arrangement(Box::new(value))),
    });
    // The satellite target tag precedes its host: `0x01 || u32 len || host`.
    let host = b"\x00\x00\x00\x04zzzz";
    let at = bytes
        .windows(host.len())
        .position(|window| window == host)
        .unwrap();
    assert_eq!(bytes[at - 1], 0x01, "satellite target tag");
    bytes[at - 1] = 0xEE;
    let FrameKind::CommandResult {
        request_id: 7,
        result: CommandResult::Error { code, message },
    } = decode(&bytes).unwrap()
    else {
        panic!("an unreadable reply still settles its request");
    };
    assert_eq!(code, ErrorCode::UNREADABLE_REPLY);
    assert!(message.contains("EntryTarget"), "{message}");
}

/// `VIEWPORT_COLORS`, `MOVE_RESOURCE` and `RESOURCE_MOVED`: only a released
/// 1.x still knows them. No other frame may ever take their types.
const RETIRED_FRAMES: [u8; 3] = [0x2B, 0x2A, 0xA8];

/// The tags of the commands only a released 1.x still knows. No other
/// command may ever take one.
const RETIRED_COMMANDS: [u8; 21] = [
    0x0d, 0x13, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x21, 0x25, 0x2b, 0x35, 0x36, 0x39, 0x3a,
    0x3b, 0x40, 0x41, 0x4b, 0x4c,
];

#[test]
fn a_retired_command_tag_is_an_unknown_command() {
    for tag in RETIRED_COMMANDS {
        let mut fields = Vec::new();
        tlv_field(&mut fields, 1, &7_u32.to_be_bytes());
        tlv_field(&mut fields, 2, &[tag]);
        let error = FrameKind::decode(&framed_tlv(0x31, &fields)).unwrap_err();
        assert_eq!(
            error,
            DecodeError::UnsupportedCommand {
                request_id: 7,
                field: "Command",
                value: u32::from(tag),
            }
        );
    }
}

#[test]
fn newer_values_are_classified_and_malformed_bytes_are_not() {
    // An unknown frame type, and an unknown enum in an uncorrelated frame.
    let unknown_kind = framed_tlv(0x6E, &[]);
    let mut scope = Vec::new();
    tlv_field(&mut scope, 1, &[0xFE]);
    tlv_field(&mut scope, 2, b"key");
    let unknown_scope = framed_tlv(phux_protocol::wire::frame::TYPE_METADATA_CHANGED, &scope);
    for bytes in [unknown_kind, unknown_scope] {
        let error = FrameKind::decode(&bytes).unwrap_err();
        assert!(error.is_unsupported(), "{error:?}");
    }
    // A truncated body and an oversized length are malformed.
    let mut truncated = Vec::new();
    tlv_field(&mut truncated, 1, &[0x00, 0x00]);
    for bytes in [
        framed_tlv(TYPE_RESOURCE_SPAWNED, &truncated),
        vec![0xFF, 0xFF, 0xFF, 0xFF, 0x01],
    ] {
        let error = FrameKind::decode(&bytes).unwrap_err();
        assert!(!error.is_unsupported(), "{error:?}");
    }
}

/// A correlated reply whose body carries a value no `Unknown` variant covers
/// (here a directory listing's `truncated` flag with a newer value) settles
/// its request as an unreadable `ERROR`; an uncorrelated one is skipped;
/// malformed bytes stay an error.
#[test]
fn the_newer_server_fallback_settles_replies_and_skips_the_rest() {
    use phux_protocol::wire::decode::newer_server_fallback;

    let mut listing = Vec::new();
    tlv_field(&mut listing, 1, &7_u32.to_be_bytes());
    tlv_field(&mut listing, 2, b"/srv");
    tlv_field(&mut listing, 5, &[2]);
    let unknown_id = framed_tlv(TYPE_DIRECTORY_LISTING, &listing);
    let error = FrameKind::decode(&unknown_id).unwrap_err();
    let Ok(Some(FrameKind::Error {
        request_id: Some(7),
        code,
        ..
    })) = newer_server_fallback(&unknown_id, error)
    else {
        panic!("a correlated reply settles its request");
    };
    assert_eq!(code, ErrorCode::UNREADABLE_REPLY);

    for tag in std::iter::once(0x6E).chain(RETIRED_FRAMES) {
        let unknown_kind = framed_tlv(tag, &[]);
        let error = FrameKind::decode(&unknown_kind).unwrap_err();
        assert_eq!(newer_server_fallback(&unknown_kind, error), Ok(None));
    }

    let mut truncated = Vec::new();
    tlv_field(&mut truncated, 1, &[0x00, 0x00]);
    let malformed = framed_tlv(TYPE_RESOURCE_SPAWNED, &truncated);
    let error = FrameKind::decode(&malformed).unwrap_err();
    assert_eq!(
        newer_server_fallback(&malformed, error),
        Err(DecodeError::UnexpectedEof)
    );
}

/// A newer server's execution state, outcome, lifetime, or exit policy in an
/// organization page reads as `Unknown` in that record; the page and its
/// other records still decode. A request naming one is refused.
#[test]
fn a_newer_value_in_an_organization_record_reads_as_unknown_in_that_record() {
    use phux_protocol::ids::{
        ActivationId, AuthorityId, IdempotencyKey, ResourceKey, ServerInstance,
    };
    use phux_protocol::wire::frame::{
        ActivationInfo, Command, ExecState, ExitPolicy, OrganizationPage, Outcome, ResourceRecord,
        SessionLifetime, SessionRecord,
    };

    let session = SessionKey::new([2; 16]).unwrap();
    let activation = ActivationInfo::new(
        ActivationId::new(1),
        ServerInstance::new([4; 16]),
        ExecState::Unknown(9),
    )
    .with_outcome(Some(Outcome::Unknown(10)));
    let newer = ResourceRecord::new(
        ResourceKey::new([3; 16]).unwrap(),
        session,
        Revision::new(2),
    )
    .with_on_exit(ExitPolicy::Unknown(8))
    .with_activation(Some(activation));
    let known = ResourceRecord::new(
        ResourceKey::new([5; 16]).unwrap(),
        session,
        Revision::new(2),
    );
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(2), 2)
        .with_sessions(vec![
            SessionRecord::new(session, "s", Revision::new(1))
                .with_lifetime(SessionLifetime::Unknown(7)),
        ])
        .with_resources(vec![newer, known]);
    assert_round_trip(&FrameKind::CommandResult {
        request_id: 7,
        result: CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(page))),
    });

    let request = encode(&FrameKind::Command {
        request_id: 8,
        command: Command::SessionCreate {
            operation: IdempotencyKey::new([6; 16]).unwrap(),
            name: "s".to_owned(),
            lifetime: SessionLifetime::Unknown(7),
            attrs: Vec::new(),
            launch: None,
        },
    });
    assert!(decode(&request).unwrap_err().is_unsupported());
}

/// A reply a server compressed in spite of the rule is read as the frame
/// inside the envelope, so it still settles its request.
#[test]
fn an_unreadable_reply_inside_frame_compressed_still_settles() {
    use phux_protocol::wire::decode::newer_server_fallback;

    let mut listing = Vec::new();
    tlv_field(&mut listing, 1, &7_u32.to_be_bytes());
    tlv_field(&mut listing, 2, b"/srv");
    tlv_field(&mut listing, 5, &[2]);
    tlv_field(&mut listing, 99, &[0; 8192]);
    let inner = framed_tlv(TYPE_DIRECTORY_LISTING, &listing);
    let deflated = phux_protocol::wire::compress::deflate(&inner[4..]).unwrap();
    let mut envelope = Vec::new();
    tlv_field(&mut envelope, 1, &[1]);
    tlv_field(&mut envelope, 2, &inner[..4]);
    tlv_field(&mut envelope, 3, &deflated);
    let compressed = framed_tlv(0x9A, &envelope);

    let error = FrameKind::decode(&compressed).unwrap_err();
    let Ok(Some(FrameKind::Error {
        request_id: Some(7),
        code,
        ..
    })) = newer_server_fallback(&compressed, error)
    else {
        panic!("a compressed correlated reply settles its request");
    };
    assert_eq!(code, ErrorCode::UNREADABLE_REPLY);
}

/// `frame` with `extra` appended to the value of its top-level field `id`.
fn grow_field(frame: &[u8], id: u32, extra: &[u8]) -> Vec<u8> {
    let mut dec = phux_protocol::wire::decode::Decoder::new(&frame[5..]);
    let mut fields = Vec::new();
    while let Some((field_id, value)) = dec.read_field().unwrap() {
        let mut value = value.to_vec();
        if field_id == id {
            value.extend_from_slice(extra);
        }
        tlv_field(&mut fields, field_id, &value);
    }
    framed_tlv(frame[4], &fields)
}

/// Server-to-client values that end their field grow at their end: a 1.0
/// client skips what a newer server appends after an actor's principal pair
/// or after a snapshot's extension block.
#[test]
fn a_newer_servers_tail_after_an_actor_or_a_snapshot_is_skipped() {
    use phux_protocol::ids::{ClientId, PrincipalId, SessionId, WindowId};
    use phux_protocol::wire::field;
    use phux_protocol::wire::frame::{ActorRef, AgentEvent, EventStamp};
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

    let event = FrameKind::Event {
        terminal: None,
        event: AgentEvent::Bell,
        stamp: Some(Box::new(EventStamp::new(4, 9).with_actor(Some(
            ActorRef::new(ClientId::new(3)).with_principal(PrincipalId::new([0x91; 16])),
        )))),
    };
    let grown = grow_field(&encode(&event), field::event::ACTOR, &[0xEE, 0xEE]);
    assert_eq!(decode(&grown).unwrap(), event);

    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "main")])
        .with_windows(vec![WindowInfo::new(
            WindowId::new(1),
            SessionId::new(1),
            "w",
        )])
        .with_resources(vec![ResourceInfo::new(
            ResourceId::local(1),
            WindowId::new(1),
            80,
            24,
        )])
        .with_journal_head(Some(12));
    let attached = FrameKind::Attached {
        attach_id: 1,
        snapshot,
        initial_client_id: ClientId::new(2),
    };
    let grown = grow_field(&encode(&attached), field::attached::SNAPSHOT, &[0xEE; 6]);
    assert_eq!(decode(&grown).unwrap(), attached);
}

/// A `CHECKOUT` answer body: `OK_WITH`, the checkout value tag, then the
/// length-prefixed JSON.
fn checkout_reply(json: &[u8]) -> Vec<u8> {
    let mut result = vec![0x01, 0x0b];
    result.extend_from_slice(&u32::try_from(json.len()).unwrap().to_be_bytes());
    result.extend_from_slice(json);
    reply(phux_protocol::wire::frame::TYPE_COMMAND_RESULT, &result)
}

/// A newer server's checkout answer kind settles the request as unreadable
/// instead of closing the connection as malformed; a newer field in a known
/// answer is skipped.
#[test]
fn a_newer_checkout_answer_settles_and_new_fields_are_skipped() {
    use phux_protocol::checkout::{CheckoutAnswer, CheckoutStatus};
    use phux_protocol::wire::frame::{CommandResult, CommandValue};

    // A `COMMAND_RESULT` always decodes as one: the newer answer kind is an
    // unreadable reply settling request 7.
    let future = checkout_reply(br#"{"kind":"worktrees","items":[]}"#);
    let FrameKind::CommandResult {
        request_id: 7,
        result: CommandResult::Error { code, .. },
    } = decode(&future).unwrap()
    else {
        panic!("the checkout request settles");
    };
    assert_eq!(code, ErrorCode::UNREADABLE_REPLY);

    let mut status =
        serde_json::to_value(CheckoutAnswer::Status(CheckoutStatus::default())).unwrap();
    status["stash_count"] = serde_json::json!(3);
    let grown = checkout_reply(&serde_json::to_vec(&status).unwrap());
    let FrameKind::CommandResult {
        result: CommandResult::OkWith(CommandValue::Checkout(answer)),
        ..
    } = decode(&grown).unwrap()
    else {
        panic!("a known answer with a newer field decodes");
    };
    assert_eq!(*answer, CheckoutAnswer::Status(CheckoutStatus::default()));

    let malformed = checkout_reply(br#"{"kind":"status","branch":7}"#);
    let error = FrameKind::decode(&malformed).unwrap_err();
    assert!(!error.is_unsupported(), "{error:?}");
}

/// An `AGENT_SESSION_ENDPOINT` answer body: `OK_WITH`, value tag `0x13`,
/// then the length-prefixed JSON.
fn endpoint_reply(json: &[u8]) -> Vec<u8> {
    let mut result = vec![0x01, 0x13];
    result.extend_from_slice(&u32::try_from(json.len()).unwrap().to_be_bytes());
    result.extend_from_slice(json);
    reply(phux_protocol::wire::frame::TYPE_COMMAND_RESULT, &result)
}

/// A newer server's endpoint answer kind settles the request as unreadable;
/// a newer refusal code folds to `unknown` and a newer field is skipped.
#[test]
fn a_newer_agent_endpoint_answer_settles_and_folds() {
    use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointRefusalCode};
    use phux_protocol::wire::frame::{CommandResult, CommandValue};

    let FrameKind::CommandResult {
        request_id: 7,
        result: CommandResult::Error { code, .. },
    } = decode(&endpoint_reply(br#"{"kind":"redirect","to":"x"}"#)).unwrap()
    else {
        panic!("the endpoint request settles");
    };
    assert_eq!(code, ErrorCode::UNREADABLE_REPLY);

    let grown = endpoint_reply(br#"{"kind":"refused","code":"quota","message":"m","later":1}"#);
    let FrameKind::CommandResult {
        result: CommandResult::OkWith(CommandValue::AgentEndpoint(answer)),
        ..
    } = decode(&grown).unwrap()
    else {
        panic!("a known answer with a newer code decodes");
    };
    assert_eq!(
        *answer,
        EndpointAnswer::refused(EndpointRefusalCode::Unknown, "m")
    );

    let malformed = endpoint_reply(br#"{"kind":"endpoint","port":"x"}"#);
    let error = FrameKind::decode(&malformed).unwrap_err();
    assert!(!error.is_unsupported(), "{error:?}");
}
