//! Placement in a named local session.

use std::path::Path;

use phux_protocol::wire::frame::{CreatePlacement, FrameKind, OrgFilter, SpawnResult};

use crate::attach::connection::Connection;
use crate::org::{self, OrgError};

use super::{PlacedSpawn, PlacedSpawnError, SpawnIntent, read_error};

impl PlacedSpawn {
    /// Create a new tab in a named local session, including an empty session.
    ///
    /// # Errors
    /// Refuses invalid options, missing sessions and unsupported servers.
    /// An unknown commit outcome carries the original receipt identity.
    pub async fn run_in_session(
        frame: FrameKind,
        socket: &Path,
        name: &str,
        request_id: u32,
    ) -> Result<SpawnResult, PlacedSpawnError> {
        let intent = SpawnIntent::from_frame(frame, None)?;
        let mut conn = Connection::connect(socket).await?;
        let inventory = org::fetch(&mut conn, OrgFilter::All, 0x5300)
            .await
            .map_err(read_error)?;
        let session = inventory
            .session_named(name)
            .ok_or_else(|| OrgError::NotFound(format!("session {name}")))?;
        intent
            .commit(
                &mut conn,
                request_id,
                inventory.authority,
                session.key,
                CreatePlacement::NewGroup,
            )
            .await
    }
}
