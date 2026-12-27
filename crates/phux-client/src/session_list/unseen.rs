//! Unseen marks (`phux.unseen/v1`): read for a listing, and cleared by
//! `phux seen`.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, PaneUnseen, RESOURCE_UNSEEN_KEY, Scope};

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::Degradation;

/// Mark `pane` seen, then read it back with `request_id + 1`:
/// `DELETE_METADATA` has no reply. True when the server holds no mark, as an
/// older server never does.
pub async fn clear(
    conn: &mut Connection,
    request_id: u32,
    pane: &ResourceId,
) -> Result<(bool, Degradation), AttachError> {
    let scope = Scope::Resource(pane.clone());
    conn.send(&FrameKind::DeleteMetadata {
        request_id,
        scope: scope.clone(),
        key: RESOURCE_UNSEEN_KEY.to_owned(),
    })
    .await?;
    let (answer, interleaved) = conn
        .request_metadata(
            request_id.wrapping_add(1),
            scope,
            RESOURCE_UNSEEN_KEY.to_owned(),
        )
        .await?
        .into_parts();
    let seen = answer.is_ok_and(|held| {
        held.and_then(|value| PaneUnseen::decode(&value))
            .is_none_or(|mark| mark == PaneUnseen::Seen)
    });
    Ok((seen, Degradation::from_interleaved(&interleaved)))
}
