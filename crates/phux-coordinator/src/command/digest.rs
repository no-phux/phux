use super::*;

/// Protocol major version the digest domain separates.
const PROTOCOL_MAJOR: u16 = 0;
/// Protocol minor version the digest domain separates.
const PROTOCOL_MINOR: u16 = 1;
const DIGEST_DOMAIN: &[u8] = b"phux-coordinator-operation/v1\0";
const TLV_WIRE_BYTES: u8 = 4;

/// The canonical operation digest: `SHA-256` over the domain-separated
/// command identity, excluding request correlation, guard, and operation id.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperationDigest([u8; 32]);

impl OperationDigest {
    pub(crate) const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Rebuild a digest from stored bytes.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] when the bytes are not 32 wide.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
        let Ok(raw) = <[u8; 32]>::try_from(bytes) else {
            return Err(Error::Corrupt(
                "operation digest is not 32 bytes".to_owned(),
            ));
        };
        Ok(Self(raw))
    }

    /// The 32 digest bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for OperationDigest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("OperationDigest(")?;
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        formatter.write_str(")")
    }
}

/// Compute the canonical operation digest of `command` under `preconditions`.
///
/// Preconditions are sorted by `(ObjectKind.code, id bytes)` first, so any
/// input order yields the same digest. Duplicate object refs, more than
/// [`MAX_PRECONDITIONS`], and invalid command fields are refused.
///
/// # Errors
///
/// [`Error::Malformed`], [`Error::DuplicatePrecondition`], or
/// [`Error::LimitExceeded`].
pub fn operation_digest(
    command: &Command,
    preconditions: &[Precondition],
) -> Result<OperationDigest, Error> {
    validated_digest(command, preconditions).map(|(digest, _)| digest)
}

impl CommandEnvelope {
    /// Check revisions in the same canonical order used for the digest.
    pub(crate) fn prepare(mut self) -> Result<(Self, OperationDigest), Error> {
        let (digest, sorted) = validated_digest(&self.command, &self.preconditions)?;
        self.preconditions = sorted;
        Ok((self, digest))
    }
}

fn validated_digest(
    command: &Command,
    preconditions: &[Precondition],
) -> Result<(OperationDigest, Vec<Precondition>), Error> {
    command.validate()?;
    let sorted = canonical_preconditions(preconditions)?;
    let payload = command.canonical_payload();
    let count = u16::try_from(sorted.len()).map_err(|_| Error::LimitExceeded {
        requested: u64::try_from(sorted.len()).unwrap_or(u64::MAX),
        max: u64::try_from(MAX_PRECONDITIONS).unwrap_or(u64::MAX),
    })?;
    let mut input = Vec::with_capacity(
        DIGEST_DOMAIN.len() + 2 + 2 + 2 + 4 + payload.len() + usize::from(count) * 26 + 4,
    );
    input.extend_from_slice(DIGEST_DOMAIN);
    input.extend_from_slice(&PROTOCOL_MAJOR.to_be_bytes());
    input.extend_from_slice(&PROTOCOL_MINOR.to_be_bytes());
    input.extend_from_slice(&command.kind().code().to_be_bytes());
    input.extend_from_slice(&length_u32(payload.len()).to_be_bytes());
    input.extend_from_slice(&payload);
    input.extend_from_slice(&count.to_be_bytes());
    for precondition in &sorted {
        input.extend_from_slice(&precondition.object.kind().code().to_be_bytes());
        input.extend_from_slice(precondition.object.id_bytes());
        input.extend_from_slice(&precondition.expected_revision.get().to_be_bytes());
    }
    // No unknown COORD_COMMAND envelope fields are emitted by v0.1 encoders.
    input.extend_from_slice(&0_u32.to_be_bytes());
    Ok((OperationDigest::from_bytes(sha256(&input)), sorted))
}

/// Sort preconditions canonically and refuse duplicates or excess count.
fn canonical_preconditions(preconditions: &[Precondition]) -> Result<Vec<Precondition>, Error> {
    if preconditions.len() > MAX_PRECONDITIONS {
        return Err(Error::LimitExceeded {
            requested: u64::try_from(preconditions.len()).unwrap_or(u64::MAX),
            max: u64::try_from(MAX_PRECONDITIONS).unwrap_or(u64::MAX),
        });
    }
    let mut sorted = preconditions.to_vec();
    sorted.sort_by_key(|precondition| {
        (
            precondition.object.kind().code(),
            *precondition.object.id_bytes(),
        )
    });
    for pair in sorted.windows(2) {
        if pair[0].object == pair[1].object {
            return Err(Error::DuplicatePrecondition {
                object: pair[0].object.kind().as_str(),
                id: pair[0].object.id_hex(),
            });
        }
    }
    Ok(sorted)
}

pub(crate) fn reference_bytes(reference: &BindingRef) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + 16 + 4 + reference.resource_id.len());
    out.extend_from_slice(&reference.owner_authority_fingerprint);
    out.extend_from_slice(reference.owner_incarnation.as_bytes());
    out.extend_from_slice(&length_u32(reference.resource_id.len()).to_be_bytes());
    out.extend_from_slice(reference.resource_id.as_bytes());
    out
}

pub(crate) fn check_text(
    field: &'static str,
    text: &str,
    min: usize,
    max: usize,
) -> Result<(), Error> {
    if text.bytes().any(|byte| byte == 0) {
        return Err(Error::Malformed {
            field,
            reason: "contains a NUL byte".to_owned(),
        });
    }
    if text.len() < min {
        return Err(Error::Malformed {
            field,
            reason: "is empty".to_owned(),
        });
    }
    if text.len() > max {
        return Err(Error::Malformed {
            field,
            reason: format!("exceeds {max} bytes"),
        });
    }
    Ok(())
}

pub(crate) fn length_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Canonical field-tagged TLV writer: one `BYTES` field per logical field,
/// field ids ascending from one, minimal LEB128 varints.
pub(crate) struct CanonicalTlv {
    bytes: Vec<u8>,
    next_id: u16,
}

impl CanonicalTlv {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: Vec::new(),
            next_id: 1,
        }
    }

    pub(crate) fn field(&mut self, value: &[u8]) {
        write_varint(&mut self.bytes, u64::from(self.next_id));
        self.bytes.push(TLV_WIRE_BYTES);
        write_varint(
            &mut self.bytes,
            u64::try_from(value.len()).unwrap_or(u64::MAX),
        );
        self.bytes.extend_from_slice(value);
        self.next_id = self.next_id.wrapping_add(1);
    }

    pub(crate) fn bytes16(&mut self, value: &[u8; 16]) {
        self.field(value);
    }

    pub(crate) fn u8(&mut self, value: u8) {
        self.field(&[value]);
    }

    pub(crate) fn u16(&mut self, value: u16) {
        self.field(&value.to_be_bytes());
    }

    pub(crate) fn u32(&mut self, value: u32) {
        self.field(&value.to_be_bytes());
    }

    pub(crate) fn u64(&mut self, value: u64) {
        self.field(&value.to_be_bytes());
    }

    pub(crate) fn text(&mut self, value: &str) {
        self.octets(value.as_bytes());
    }

    pub(crate) fn octets(&mut self, value: &[u8]) {
        let mut framed = Vec::with_capacity(4 + value.len());
        framed.extend_from_slice(&length_u32(value.len()).to_be_bytes());
        framed.extend_from_slice(value);
        self.field(&framed);
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let low = value & 0x7f;
        let mut byte = u8::try_from(low).unwrap_or(0);
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        byte |= 0x80;
        out.push(byte);
    }
}
