//! Conversions between `phux-core`'s organization types and their
//! `phux-protocol` encodings (R02: core does not depend on the protocol).
//!
//! Keys are the same 16 bytes on both sides; a wire key is never all zero,
//! so a core key that is (no minted key is) converts to `None`.

mod event;

#[cfg(test)]
mod tests;
