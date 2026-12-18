//! A signed request selects a local profile. It cannot supply a command.
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ed25519_dalek::{Signature, Signer};
use phux_protocol::ids::{AuthorityId, SessionKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{check_name, emit, keys, ledger, now, origin, origin::Kind, reduce};

const SCHEMA: &str = "phux.assignment/v1";
const MAX_LIFETIME: u64 = 86_400;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    schema: String,
    issuer: String,
    target: String,
    profile: String,
    operation: String,
    issued: u64,
    expires: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    assignment: Assignment,
    signature: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    issuer: String,
    public_key: String,
    target: String,
    profile: String,
    session: String,
    cwd: String,
    argv: Vec<String>,
    max_age_seconds: u64,
    // Keep existing terminal reservations recoverable with the original digest.
    #[serde(default, skip_serializing_if = "is_default")]
    kind: Kind,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Apply,
    Recover,
}

fn operation_id(value: &str) -> Result<(), String> {
    let mut bytes = [0; 16];
    hex::decode_to_slice(value, &mut bytes).map_err(|_| "expected 32 hex digits")?;
    if bytes == [0; 16] || hex::encode(bytes) != value {
        return Err("use a fresh nonzero lowercase 32-hex operation ID".into());
    }
    Ok(())
}

impl Assignment {
    fn payload(&self) -> Result<Vec<u8>, String> {
        check_name(&self.issuer)?;
        check_name(&self.profile)?;
        operation_id(&self.operation)?;
        if self.schema != SCHEMA
            || AuthorityId::parse(&self.target).is_none_or(|id| id.to_string() != self.target)
        {
            return Err("invalid assignment schema or target authority".into());
        }
        if !(1..=MAX_LIFETIME).contains(&self.expires.saturating_sub(self.issued)) {
            return Err("expiry must be in the next 24 hours at issue".into());
        }
        let mut bytes = b"phux.assignment/v1\0".to_vec();
        serde_json::to_writer(&mut bytes, self).map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    fn check_time(&self, clock: u64, age: u64, mode: Mode) -> Result<(), String> {
        if self.issued > clock {
            return Err("assignment issued in the future".into());
        }
        if mode == Mode::Apply && (clock >= self.expires || clock - self.issued >= age) {
            return Err("assignment expired; use fleet recover for receipt lookup only".into());
        }
        Ok(())
    }
}

pub(super) fn issue(
    key: &Path,
    issuer: &str,
    target: &str,
    profile: &str,
    operation: &str,
    expires: u64,
) -> Result<ExitCode, String> {
    let assignment = Assignment {
        schema: SCHEMA.into(),
        issuer: issuer.into(),
        target: target.into(),
        profile: profile.into(),
        operation: operation.into(),
        issued: now()?,
        expires,
    };
    let payload = assignment.payload()?;
    let signature = hex::encode(keys::load(key)?.sign(&payload).to_bytes());
    emit(
        &Envelope {
            assignment,
            signature,
        },
        false,
    )
}

fn bounded<T: serde::de::DeserializeOwned>(reader: impl Read, limit: u64) -> Result<T, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("oversized assignment or policy".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "invalid assignment or policy".into())
}

fn load_policy(path: &Path) -> Result<Policy, String> {
    use rustix::fs::{Mode as Permissions, OFlags};
    let flags =
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
    let file = std::fs::File::from(
        rustix::fs::open(path, flags, Permissions::empty()).map_err(|e| e.to_string())?,
    );
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o022 != 0
    {
        return Err("use an owned regular policy file without group or other write access".into());
    }
    bounded(file, 65_536)
}

impl Policy {
    fn validate(&self, request: &Assignment) -> Result<(), String> {
        if self.issuer != request.issuer
            || self.target != request.target
            || self.profile != request.profile
        {
            return Err("assignment outside local policy".into());
        }
        if SessionKey::parse(&self.session).is_none_or(|id| id.to_string() != self.session)
            || self.max_age_seconds == 0
        {
            return Err("invalid session key or age".into());
        }
        if !Path::new(&self.cwd).is_absolute()
            || !self
                .argv
                .first()
                .is_some_and(|s| Path::new(s).is_absolute())
        {
            return Err("policy requires absolute cwd and executable".into());
        }
        let launch = phux_protocol::wire::frame::LaunchSpec::new(self.argv.clone())
            .with_cwd(Some(self.cwd.clone()));
        match self.kind {
            Kind::Terminal => launch.validate_terminal(),
            Kind::Process => launch.validate_process(),
        }
    }

    fn authenticate(&self, envelope: &Envelope) -> Result<[u8; 32], String> {
        let payload = envelope.assignment.payload()?;
        self.validate(&envelope.assignment)?;
        let key = reduce::decode_key(&self.public_key)?;
        let mut bytes = [0; 64];
        hex::decode_to_slice(&envelope.signature, &mut bytes)
            .map_err(|_| "invalid signature encoding")?;
        key.verify_strict(&payload, &Signature::from_bytes(&bytes))
            .map_err(|_| "invalid assignment signature")?;
        let policy = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        Ok(Sha256::new()
            .chain_update(payload)
            .chain_update([0])
            .chain_update(policy)
            .finalize()
            .into())
    }
}

fn admit(dir: &Path, id: &str, digest: &[u8; 32], mode: Mode) -> Result<bool, String> {
    match mode {
        Mode::Apply => ledger::reserve(dir, id, digest),
        Mode::Recover => {
            ledger::check(dir, id, digest)?;
            Ok(false)
        }
    }
}

fn authorize(
    path: &Path,
    dir: &Path,
    envelope: &Envelope,
    mode: Mode,
) -> Result<(Policy, String, bool), String> {
    let policy = load_policy(path)?;
    let digest = policy.authenticate(envelope)?;
    let request = &envelope.assignment;
    request.check_time(now()?, policy.max_age_seconds, mode)?;
    let fresh = admit(dir, &request.operation, &digest, mode)?;
    if load_policy(path)?.authenticate(envelope)? != digest {
        return Err("assignment policy changed during admission".into());
    }
    Ok((policy, hex::encode(&digest[..16]), fresh))
}

pub(super) fn receive(
    path: &Path,
    dir: &Path,
    socket: Option<PathBuf>,
    mode: Mode,
) -> Result<ExitCode, String> {
    let envelope: Envelope = bounded(io::stdin().lock(), 4096)?;
    let (policy, key, fresh) = authorize(path, dir, &envelope, mode)?;
    let request = envelope.assignment;
    let target = origin::Target {
        authority: &policy.target,
        session: &policy.session,
        operation: &key,
        kind: policy.kind,
    };
    let result = if fresh {
        origin::submit(
            socket,
            target,
            &policy.argv,
            &policy.cwd,
            request
                .expires
                .min(request.issued.saturating_add(policy.max_age_seconds)),
        )
    } else {
        origin::lookup(socket, target)
    };
    let receipt =
        result.map_err(|err| format!("operation reserved; reconcile with fleet recover: {err}"))?;
    emit(
        &serde_json::json!({
            "schema":"phux.assignment.receipt/v1", "operation":request.operation,
            "target":policy.target, "session":policy.session, "idempotency_key":key,
            "lookup":!fresh, "receipt":receipt,
        }),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    const TARGET: &str = "aebagbafaydqqcikbmga2dqpca";

    fn request() -> Assignment {
        Assignment {
            schema: SCHEMA.into(),
            issuer: "dispatch".into(),
            target: TARGET.into(),
            profile: "build-v1".into(),
            operation: "0123456789abcdef0123456789abcdef".into(),
            issued: 100,
            expires: 150,
        }
    }

    #[test]
    fn expiry_is_exclusive_and_only_recovery_can_outlive_it() {
        let mut work = request();
        assert!(work.check_time(99, 10, Mode::Recover).is_err());
        assert!(work.check_time(109, 10, Mode::Apply).is_ok());
        assert!(work.check_time(110, 10, Mode::Apply).is_err());
        assert!(work.check_time(150, 100, Mode::Apply).is_err());
        assert!(work.check_time(150, 10, Mode::Recover).is_ok());
        work.expires = 100 + MAX_LIFETIME + 1;
        assert!(work.payload().is_err());
    }

    #[test]
    fn terminal_kind_preserves_legacy_policy_bytes() -> Result<(), String> {
        let legacy = r#"{"issuer":"dispatch","public_key":"key","target":"target","profile":"build-v1","session":"session","cwd":"/","argv":["/bin/true"],"max_age_seconds":60}"#;
        let policy: Policy = bounded(legacy.as_bytes(), 4096)?;
        assert!(matches!(policy.kind, Kind::Terminal));
        let mut json = serde_json::json!(policy);
        json["kind"] = "terminal".into();
        let explicit: Policy = bounded(json.to_string().as_bytes(), 4096)?;
        assert_eq!(
            serde_json::to_string(&explicit).map_err(|e| e.to_string())?,
            legacy
        );
        for invalid in [
            "unknown".into(),
            serde_json::Value::Null,
            serde_json::json!({"terminal": null}),
        ] {
            json["kind"] = invalid;
            assert!(bounded::<Policy>(json.to_string().as_bytes(), 4096).is_err());
        }
        Ok(())
    }

    #[test]
    fn signature_and_reservation_bind_different_trust_boundaries() -> Result<(), String> {
        let signer = SigningKey::from_bytes(&[7; 32]);
        let assignment = request();
        let signature = hex::encode(signer.sign(&assignment.payload()?).to_bytes());
        let mut envelope = Envelope {
            assignment,
            signature,
        };
        let mut policy = Policy {
            issuer: "dispatch".into(),
            public_key: hex::encode(signer.verifying_key().as_bytes()),
            target: TARGET.into(),
            profile: "build-v1".into(),
            session: TARGET.into(),
            cwd: "/".into(),
            argv: vec!["/bin/true".into()],
            max_age_seconds: 60,
            kind: Kind::Terminal,
        };
        let digest = policy.authenticate(&envelope)?;
        // A pre-kind reservation must still match the full digest and its key prefix.
        assert_eq!(
            hex::encode(digest),
            "5613afc5b4cab29e5ac57f0432811a2cddd4d73445b3301e5cd920b37202bf48"
        );
        let mut json = serde_json::json!(policy);
        json["kind"] = "process".into();
        let process: Policy = bounded(json.to_string().as_bytes(), 4096)?;
        assert_ne!(digest, process.authenticate(&envelope)?);
        policy.argv.push("another recipe".into());
        assert_ne!(digest, policy.authenticate(&envelope)?);
        policy.profile = "other".into();
        assert!(policy.authenticate(&envelope).is_err());
        envelope.assignment.profile = "other".into();
        assert!(policy.authenticate(&envelope).is_err());
        Ok(())
    }
}
