//! Connection-scoped stream ids and the 16-byte operation identifiers.

/// Declare a non-zero `u64` wire id whose `Display` names its type.
macro_rules! nonzero_u64_id {
    ($(#[$meta:meta])* $name:ident, $what:literal) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize,
            serde::Deserialize,
        )]
        pub struct $name(core::num::NonZeroU64);

        impl $name {
            #[doc = concat!("Construct a ", $what, " identifier, returning `None` for the reserved zero value.")]
            #[must_use]
            pub const fn new(raw: u64) -> Option<Self> {
                match core::num::NonZeroU64::new(raw) {
                    Some(value) => Some(Self(value)),
                    None => None,
                }
            }

            /// Return the non-zero wire value.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0.get()
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                write!(f, "{}({})", stringify!($name), self.get())
            }
        }
    };
}

nonzero_u64_id!(
    /// Non-zero, connection-scoped identifier for one logical terminal
    /// subscription, allocated by the originating endpoint. Relays map it rather
    /// than reuse it.
    StreamId,
    "stream"
);

nonzero_u64_id!(
    /// Non-zero identifier for one terminal replica generation. Every bootstrap
    /// gets a new one; no frame may carry a tombstoned generation's id.
    BootstrapId,
    "bootstrap"
);

/// Whether a 16-byte id is not the reserved all-zero value.
pub(super) const fn is_nonzero(bytes: &[u8; 16]) -> bool {
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != 0 {
            return true;
        }
        index += 1;
    }
    false
}

/// Declare a non-zero 16-byte wire id. The `redacted` form prints no bytes
/// in `Debug`: these ids correlate with sensitive input.
macro_rules! nonzero_id16 {
    (redacted $(#[$meta:meta])* $name:ident, $what:literal) => {
        nonzero_id16!($(#[$meta])* $name, $what);

        impl core::fmt::Debug for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(concat!(stringify!($name), "(<redacted>)"))
            }
        }
    };
    ($(#[$meta:meta])* $name:ident, $what:literal) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            #[doc = concat!("Construct a non-zero ", $what, ".")]
            #[must_use]
            pub const fn new(bytes: [u8; 16]) -> Option<Self> {
                if is_nonzero(&bytes) {
                    Some(Self(bytes))
                } else {
                    None
                }
            }

            /// Borrow the 16-byte wire representation.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }
    };
}

nonzero_id16!(
    redacted
    /// Opaque, non-zero, client-generated id for one acknowledged input
    /// operation. Debug is redacted: ids correlate with sensitive input.
    InputOperationId,
    "operation identifier"
);

nonzero_id16!(
    redacted
    /// Opaque, non-zero, CSPRNG-drawn key that makes one create idempotent
    /// (`SPAWN_RESOURCE` field 17, ADR-0126; `EVENT.operation_id`). Debug is
    /// redacted.
    IdempotencyKey,
    "key"
);

impl IdempotencyKey {
    /// Canonical lowercase text for explicit receipts and recovery documents.
    /// Ordinary debug formatting remains redacted.
    #[must_use]
    pub fn to_hex(self) -> String {
        super::hex16(&self.0)
    }
}

nonzero_id16!(
    redacted
    /// Opaque, non-zero, client-generated id for one chunked upload. It names
    /// the partial file across reconnects, so a retried chunk is idempotent.
    /// Debug is redacted.
    FileUploadId,
    "upload identifier"
);

nonzero_id16!(
    /// Server-minted, non-zero id of one held action awaiting approval;
    /// text form is 32 lowercase hex digits. It names a request, not
    /// an authority: a decision is authorized by the decider's grant.
    #[derive(Debug)]
    ApprovalId,
    "approval id"
);

impl ApprovalId {
    /// The approval a canonical `phux.approval.decide/v1/<id>` key names.
    #[must_use]
    pub fn from_decide_key(key: &str) -> Option<Self> {
        key.strip_prefix(crate::wire::frame::APPROVAL_DECIDE_KEY_PREFIX)
            .and_then(Self::parse)
    }

    /// The server-owned record key, `phux.approval/v1/<id>`.
    #[must_use]
    pub fn record_key(&self) -> String {
        format!("{}{self}", crate::wire::frame::APPROVAL_KEY_PREFIX)
    }

    /// The decision key, `phux.approval.decide/v1/<id>`.
    #[must_use]
    pub fn decide_key(&self) -> String {
        format!("{}{self}", crate::wire::frame::APPROVAL_DECIDE_KEY_PREFIX)
    }

    /// Parse the text form: exactly 32 lowercase hex digits, not all zero.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.as_bytes();
        if digits.len() != 32 {
            return None;
        }
        let mut bytes = [0_u8; 16];
        for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
            *byte = (lower_hex_value(pair[0])? << 4) | lower_hex_value(pair[1])?;
        }
        Self::new(bytes)
    }
}

/// The value of one lowercase hex digit.
const fn lower_hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

impl core::fmt::Display for ApprovalId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
