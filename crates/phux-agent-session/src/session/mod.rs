//! The records of an agent's conversation: checked, stamped and kept in a
//! bounded ring.

pub mod record;
pub mod ring;

pub use record::{RecordError, StreamAsk, StreamEvidence, ValidRecord};
pub use ring::RecordRing;
