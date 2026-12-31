//! Fresh ids for the operations a client repeats after a lost connection.

use phux_protocol::ids::{InputOperationId, OperationId};

/// Mint a fresh non-zero 128-bit acknowledged-input operation id.
#[must_use]
pub fn mint_input_operation_id() -> InputOperationId {
    loop {
        if let Some(id) = InputOperationId::new(uuid::Uuid::new_v4().into_bytes()) {
            return id;
        }
    }
}

/// A fresh random operation id.
#[must_use]
pub fn mint_operation() -> OperationId {
    loop {
        if let Some(id) = OperationId::new(*uuid::Uuid::new_v4().as_bytes()) {
            return id;
        }
    }
}
