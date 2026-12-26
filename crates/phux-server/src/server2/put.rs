//! `host.put`: a file for the machine, bound to who asked.
//!
//! The id the client names is not the one on disk. A retry comes on a new
//! connection, so the file is the caller's principal plus that id. Someone
//! else's same id is then a file of their own, and a refusal says what 1.x
//! says, with nothing about other people.

use std::path::PathBuf;

use phux_core::{Actor, PrincipalId};
use phux_protocol::ids::FileUploadId;
use phux_protocol::v2::host::{PUT, PUT_PIECE, Put, read_put};
use phux_protocol::wire::frame::{CommandResult, ErrorCode, FrameKind};
use phux_resource::creator::CallFailed;
use sha2::{Digest, Sha256};

use super::host::Host;
use super::machine::{self, Answered};
use crate::creators::Method;
use crate::runtime::ServerEnv;
use crate::runtime::apps::terminal::upload::{self, PutFileChunk, UploadLimits};

pub(super) async fn answer(host: &Host, client: u32, call: &Method) -> Answered {
    let put = asked(call)?;
    let actor = actor(host, client)?;
    let result = land(&actor.principal, &put).await;
    Ok(machine::reply(&FrameKind::CommandResult {
        request_id: 0,
        result,
    }))
}

fn asked(call: &Method) -> Result<Put, CallFailed> {
    if &*call.args.format != PUT_PIECE {
        return Err(refused(format!("{PUT} is asked in {PUT_PIECE}")));
    }
    read_put(&call.args.bytes).map_err(refused)
}

fn actor(host: &Host, client: u32) -> Result<Actor, CallFailed> {
    let actor = host.with(|server, _| {
        server
            .clients
            .get(&client)
            .map(|one| one.caller.actor.clone())
    });
    actor.ok_or_else(|| refused("its client left"))
}

fn refused(why: impl Into<String>) -> CallFailed {
    CallFailed::Refused { why: why.into() }
}

/// The process's own upload folder. A client does not name it.
async fn land(principal: &PrincipalId, put: &Put) -> CommandResult {
    let env = ServerEnv::from_process();
    let root = match upload::upload_dir(&env) {
        Ok(root) => root,
        Err(message) => return CommandResult::error(ErrorCode::InternalError, message),
    };
    land_in(principal, put, root, UploadLimits::from_env(&env)).await
}

async fn land_in(
    principal: &PrincipalId,
    put: &Put,
    root: PathBuf,
    limits: UploadLimits,
) -> CommandResult {
    let Some(upload_id) = bound_id(principal, put.upload_id) else {
        return CommandResult::error(ErrorCode::InternalError, "send it under another id");
    };
    upload::run_upload(root, limits, chunk_of(principal, upload_id, put)).await
}

fn chunk_of(principal: &PrincipalId, upload_id: FileUploadId, put: &Put) -> PutFileChunk {
    PutFileChunk {
        upload_id,
        extension: put.extension.clone(),
        offset: put.offset,
        data: put.data.to_vec(),
        final_chunk: put.sha256.is_some(),
        sha256: put.sha256,
        principal: principal_tag(principal),
    }
}

/// The id on disk: the first 16 bytes of a SHA-256 over the principal and the
/// id that was asked. A retry of the same person finds it; another person does
/// not. `None` for the one digest that names no file.
fn bound_id(principal: &PrincipalId, asked: [u8; 16]) -> Option<FileUploadId> {
    let tag = principal_tag(principal);
    let mut hasher = Sha256::new();
    hasher.update(tag.as_bytes());
    hasher.update(asked);
    let digest = hasher.finalize();
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    FileUploadId::new(id)
}

fn principal_tag(principal: &PrincipalId) -> String {
    match principal {
        PrincipalId::Owner => "owner".to_owned(),
        PrincipalId::System => "system".to_owned(),
        PrincipalId::Credential(name) => format!("credential:{name}"),
    }
}

#[cfg(test)]
mod tests {
    use phux_core::PrincipalId;
    use phux_protocol::v2::host::Put;
    use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
    use sha2::{Digest, Sha256};

    use super::{bound_id, land_in};
    use crate::runtime::apps::terminal::upload::UploadLimits;

    const LIMITS: UploadLimits = UploadLimits {
        max_bytes: 0,
        max_files: 0,
        partial_ttl: std::time::Duration::from_secs(60),
    };

    fn put(id: u8, offset: u64, data: &[u8], last: bool) -> Put {
        Put {
            upload_id: [id; 16],
            offset,
            extension: "bin".to_owned(),
            data: data.to_vec().into(),
            sha256: last.then(|| Sha256::digest(data).into()),
        }
    }

    fn ack(result: CommandResult) -> (u64, Option<String>) {
        let CommandResult::OkWith(CommandValue::FileUpload(ack)) = result else {
            panic!("{result:?}");
        };
        (ack.next_offset, ack.path)
    }

    #[tokio::test]
    async fn a_second_principal_starts_a_file_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let asked = [7u8; 16];
        let owner = PrincipalId::Owner;
        let other = PrincipalId::Credential("other".to_owned());
        assert_ne!(bound_id(&owner, asked), bound_id(&other, asked));

        let (_, path) = ack(land_in(
            &owner,
            &put(7, 0, b"mine", true),
            root.path().into(),
            LIMITS,
        )
        .await);
        let (_, other_path) = ack(land_in(
            &other,
            &put(7, 0, b"theirs", true),
            root.path().into(),
            LIMITS,
        )
        .await);
        let (path, other_path) = (path.unwrap(), other_path.unwrap());
        assert_ne!(path, other_path);
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
        assert_eq!(std::fs::read(&other_path).unwrap(), b"theirs");
    }

    #[tokio::test]
    async fn a_piece_sent_twice_is_the_same_file() {
        let root = tempfile::tempdir().unwrap();
        let owner = PrincipalId::Owner;
        let piece = put(3, 0, b"ab", false);
        let (next, path) = ack(land_in(&owner, &piece, root.path().into(), LIMITS).await);
        assert_eq!((next, path), (2, None));
        let (next, path) = ack(land_in(&owner, &piece, root.path().into(), LIMITS).await);
        assert_eq!((next, path), (2, None));
        let whole = Put {
            offset: 2,
            data: b"c".to_vec().into(),
            sha256: Some(Sha256::digest(b"abc").into()),
            ..piece
        };
        let (next, path) = ack(land_in(&owner, &whole, root.path().into(), LIMITS).await);
        assert_eq!(next, 3);
        assert_eq!(std::fs::read(path.unwrap()).unwrap(), b"abc");
    }

    #[tokio::test]
    async fn a_wrong_digest_leaves_no_file() {
        let root = tempfile::tempdir().unwrap();
        let mut put = put(4, 0, b"no", true);
        put.sha256 = Some([9; 32]);
        let result = land_in(&PrincipalId::Owner, &put, root.path().into(), LIMITS).await;
        let CommandResult::Error { code, message } = result else {
            panic!("{result:?}");
        };
        assert_eq!(code, ErrorCode::InvalidCommand);
        assert!(message.contains("SHA-256"), "{message}");
        assert!(!message.contains("principal"), "{message}");
        let left: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
}
