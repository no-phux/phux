//! Native projections of exact create/ensure and keyed post-commit attachment.
use phux_protocol::ids::SessionKey;
use phux_protocol::wire::frame::{Committed, OrgFilter};

use super::{OrgError, OrgInventory, fetch};
use crate::attach::connection::Connection;

/// Read the exact session cut named by a receipt, retaining its authority fence.
/// Both attach and seed presentation use this without a second existence policy.
///
/// # Errors
/// Missing receipt identity is unknown; a changed authority is unavailable.
pub(crate) async fn session_inventory_for_receipt(
    conn: &mut Connection,
    receipt: &Committed,
) -> Result<(SessionKey, OrgInventory), OrgError> {
    let key = receipt.session.ok_or(OrgError::OutcomeUnknown {
        operation: Some(receipt.operation),
    })?;
    let inventory = fetch(conn, OrgFilter::Session(key), super::edit::FIRST_REQUEST_ID).await?;
    if receipt
        .authority
        .is_some_and(|authority| authority != inventory.authority)
    {
        return Err(OrgError::NotFound(format!(
            "session {key} belongs to another authority"
        )));
    }
    Ok((key, inventory))
}

#[cfg(test)]
mod tests;
