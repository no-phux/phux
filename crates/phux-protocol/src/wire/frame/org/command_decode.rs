//! Decoding organization commands from their field-tagged bodies.

use super::{Command, DecodeError, Decoder, Fields, TerminateMode, enum_byte, req};
use crate::wire::frame::command_codec::unknown_command;

/// A destructive request must name one exact activation. The general
/// accumulator accepts repeated scalars and integer prefixes.
fn decode_process_stop(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    use super::{
        ActivationId, ResourceKey, ServerInstance, field::org, key_bytes, read_key, read_operation,
    };

    let (mut operation, mut resource, mut activation, mut instance) = (None, None, None, None);
    while let Some((id, wire_type, value)) = dec.read_typed_field()? {
        if wire_type != crate::wire::encode::wire_type::BYTES {
            return Err(DecodeError::InvalidProcessStop);
        }
        let slot = match id {
            org::OPERATION => &mut operation,
            org::RESOURCE => &mut resource,
            org::ACTIVATION => &mut activation,
            org::INSTANCE => &mut instance,
            _ => return Err(DecodeError::InvalidProcessStop),
        };
        if slot.replace(value).is_some() {
            return Err(DecodeError::InvalidProcessStop);
        }
    }
    let bytes = req(activation)?
        .try_into()
        .map_err(|_| DecodeError::InvalidProcessStop)?;
    Ok(Command::ProcessStop {
        operation: read_operation(req(operation)?)?,
        resource: read_key(req(resource)?, ResourceKey::new)?,
        activation: ActivationId::new(u64::from_be_bytes(bytes)),
        instance: ServerInstance::new(key_bytes(req(instance)?)?),
    })
}

/// Decode the organization command with nested tag `tag` from its
/// field-tagged body; a tag in its range that names no command is
/// `UnknownEnumValue { field: "Command" }`.
#[allow(
    clippy::too_many_lines,
    reason = "one arm per organization command, kept as one flat decode table"
)]
pub(in crate::wire) fn decode_org_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    use crate::wire::frame::{
        COMMAND_TAG_ARRANGEMENT_GET, COMMAND_TAG_ARRANGEMENT_REPLACE, COMMAND_TAG_GET_ORGANIZATION,
        COMMAND_TAG_INBOX_RESOLVE, COMMAND_TAG_ORGANIZATION_UNDO, COMMAND_TAG_RESOURCE_CREATE,
        COMMAND_TAG_RESOURCE_MOVE, COMMAND_TAG_RESOURCE_MOVE_MANY, COMMAND_TAG_RESOURCE_RELAUNCH,
        COMMAND_TAG_RESOURCE_REMOVE, COMMAND_TAG_RESOURCE_RENAME, COMMAND_TAG_RESOURCE_TERMINATE,
        COMMAND_TAG_SESSION_CREATE, COMMAND_TAG_SESSION_DELETE, COMMAND_TAG_SESSION_RENAME,
        COMMAND_TAG_SESSION_SET_LIFETIME,
    };
    if tag == crate::wire::frame::COMMAND_TAG_PROCESS_STOP {
        return decode_process_stop(dec);
    }
    // The body is read before the tag is matched: `decode_command` routes
    // the whole organization range here, so a freed tag in it (`0x2a`) with
    // a malformed body fails as malformed rather than as unknown.
    let f = Fields::read_from(dec)?;
    let command = match tag {
        crate::wire::frame::COMMAND_TAG_GET_CREATION => Command::GetCreation {
            operation: f.operation()?,
            session: f.session()?,
        },
        COMMAND_TAG_GET_ORGANIZATION => Command::GetOrganization {
            filter: f.filter.unwrap_or_default(),
            page_size: f.page_size.unwrap_or(0),
            cursor: f.cursor,
        },
        COMMAND_TAG_SESSION_CREATE => Command::SessionCreate {
            operation: f.operation()?,
            lifetime: f.lifetime()?.unwrap_or_default(),
            name: req(f.name)?,
            attrs: f.attrs,
            launch: f.launch,
        },
        crate::wire::frame::COMMAND_TAG_SESSION_ENSURE => Command::SessionEnsure {
            operation: f.operation()?,
            lifetime: f.lifetime()?.unwrap_or_default(),
            name: req(f.name)?,
            attrs: f.attrs,
            launch: f.launch,
        },
        COMMAND_TAG_SESSION_RENAME => Command::SessionRename {
            operation: f.operation()?,
            session: f.session()?,
            name: req(f.name)?,
        },
        COMMAND_TAG_SESSION_SET_LIFETIME => Command::SessionSetLifetime {
            operation: f.operation()?,
            session: f.session()?,
            lifetime: req(f.lifetime()?)?,
        },
        COMMAND_TAG_SESSION_DELETE => Command::SessionDelete {
            operation: f.operation()?,
            session: f.session()?,
        },
        COMMAND_TAG_RESOURCE_CREATE => Command::ResourceCreate {
            operation: f.operation()?,
            session: f.session()?,
            on_exit: f.on_exit()?.unwrap_or_default(),
            kind: f.kind.unwrap_or_default(),
            launch_mode: f.launch_mode()?.unwrap_or_default(),
            placement: f.placement,
            launch: f.launch,
            name: f.name,
            retain_secs: f.retain_secs,
        },
        COMMAND_TAG_RESOURCE_MOVE => Command::ResourceMove {
            operation: f.operation()?,
            resource: f.resource()?,
            from: req(f.from)?,
            from_expected: req(f.from_revision)?,
            to: req(f.to)?,
            to_expected: req(f.to_revision)?,
        },
        COMMAND_TAG_RESOURCE_MOVE_MANY => Command::ResourceMoveMany {
            operation: f.operation()?,
            to: req(f.to)?,
            to_expected: req(f.to_revision)?,
            items: f.move_items,
        },
        COMMAND_TAG_RESOURCE_RENAME => Command::ResourceRename {
            operation: f.operation()?,
            resource: f.resource()?,
            name: f.name,
        },
        COMMAND_TAG_RESOURCE_TERMINATE => Command::ResourceTerminate {
            operation: f.operation()?,
            target: req(f.target)?,
            mode: enum_byte("TerminateMode", f.mode, TerminateMode::from_u8)?.unwrap_or_default(),
        },
        COMMAND_TAG_RESOURCE_REMOVE => Command::ResourceRemove {
            operation: f.operation()?,
            resource: f.resource()?,
        },
        COMMAND_TAG_RESOURCE_RELAUNCH => Command::ResourceRelaunch {
            operation: f.operation()?,
            resource: f.resource()?,
            expected: f.expected()?,
        },
        COMMAND_TAG_INBOX_RESOLVE => Command::InboxResolve {
            operation: f.operation()?,
            session: f.session()?,
            expected: f.expected()?,
        },
        COMMAND_TAG_ORGANIZATION_UNDO => Command::OrganizationUndo {
            operation: f.operation()?,
            undo: req(f.undo)?,
            expected: f.pins,
        },
        COMMAND_TAG_ARRANGEMENT_GET => Command::ArrangementGet {
            arrangement: req(f.arrangement)?,
        },
        COMMAND_TAG_ARRANGEMENT_REPLACE => Command::ArrangementReplace {
            operation: f.operation()?,
            arrangement: req(f.arrangement)?,
            expected: f.expected()?,
            document: req(f.document)?,
            slot_tabs: f.slot_tabs,
        },
        crate::wire::frame::COMMAND_TAG_ARRANGEMENT_LOCK => Command::ArrangementLock {
            operation: f.operation()?,
            arrangement: req(f.arrangement)?,
            group: req(f.group)?,
            locked: req(f.locked)?,
        },
        crate::wire::frame::COMMAND_TAG_DELEGATE_AGENT => Command::DelegateAgent {
            operation: f.operation()?,
            session: f.session()?,
            ttl_secs: f.ttl_secs.unwrap_or(0),
        },
        crate::wire::frame::COMMAND_TAG_REVOKE_DELEGATION => Command::RevokeDelegation {
            operation: f.operation()?,
            credential_id: req(f.credential)?,
        },
        crate::wire::frame::COMMAND_TAG_SESSION_KILL => Command::SessionKill {
            operation: f.operation()?,
            session: f.session()?,
        },
        crate::wire::frame::COMMAND_TAG_SESSION_SET_PROJECT => Command::SessionSetProject {
            operation: f.operation()?,
            session: f.session()?,
            project: f.project,
        },
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

#[test]
fn process_stop_requires_each_exact_field_once() -> Result<(), Box<dyn std::error::Error>> {
    use crate::ids::{ActivationId, OperationId, ResourceKey, ServerInstance};
    use crate::wire::frame::command_codec::decode_command;

    let operation = OperationId::new([1; 16]).ok_or("invalid operation")?;
    let command = Command::ProcessStop {
        operation,
        resource: ResourceKey::new([2; 16]).ok_or("invalid resource")?,
        activation: ActivationId::new(3),
        instance: ServerInstance::new([4; 16]),
    };
    assert!(command.is_organization());
    assert_eq!(command.idempotency_key(), Some(&operation));
    let mut encoded = bytes::BytesMut::new();
    assert!(super::encode_org_command(
        &command,
        &mut super::Encoder::new(&mut encoded)
    ));
    let decode = |bytes: &[u8]| decode_command(&mut Decoder::new(bytes));
    assert_eq!(decode(&encoded)?, command);
    assert_eq!(encoded[0], 0x60);
    let mut start = 1;
    for (id, len) in [(1, 16), (3, 16), (17, 8), (34, 16)] {
        assert_eq!(&encoded[start..start + 3], &[id, 4, len]);
        let end = start + 3 + usize::from(len);
        let mut wrong_type = encoded.to_vec();
        wrong_type[start + 1] = 0;
        assert!(decode(&wrong_type).is_err());
        let mut missing = encoded.to_vec();
        missing.drain(start..end);
        assert!(decode(&missing).is_err());
        let mut repeated = encoded.to_vec();
        repeated.extend_from_slice(&encoded[start..end]);
        assert!(decode(&repeated).is_err());
        let mut oversized = encoded.to_vec();
        oversized[start + 2] += 1;
        oversized.insert(end, 0);
        assert!(decode(&oversized).is_err());
        start = end;
    }
    assert_eq!(start, encoded.len());
    encoded.extend_from_slice(&[99, 4, 0]);
    assert!(decode(&encoded).is_err());
    Ok(())
}
