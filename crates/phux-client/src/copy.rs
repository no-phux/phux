//! Copy one host file onto another host's upload sandbox.
//!
//! The client reads `GET_FILE` chunks and writes each with `PUT_FILE`. One
//! chunk is held at a time. A dropped connection resumes from the last offset
//! the destination acknowledged, reusing the upload id, so the destination
//! publishes nothing until the source SHA-256 matches the digest it verifies.


/// A copy the destination published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyReceipt {
    /// Bytes the destination retained.
    pub bytes: u64,
    /// Whole-file SHA-256 the source reported and the destination verified.
    pub sha256: [u8; 32],
    /// Path the destination server published.
    pub path: String,
}

/// Lowercase hex of a SHA-256 digest.
#[must_use]
pub fn sha256_hex(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    digest
        .iter()
        .flat_map(|byte| {
            [
                char::from(HEX[usize::from(byte >> 4)]),
                char::from(HEX[usize::from(byte & 15)]),
            ]
        })
        .collect()
}

#[cfg(test)]
#[path = "copy_tests.rs"]
mod tests;
