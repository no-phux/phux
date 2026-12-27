//! `DETACH_CLIENTS` wire primitive for `phux detach` — force-detaching
//! clients from *outside* the attach UI (distinct from `FrameKind::Detach`,
//! which only detaches the sending connection).

/// The `phux detach --json` document and `phux_detach`'s output.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct DetachDocument {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The session detached from; `null` for every client on the server.
    pub session: Option<String>,
    /// How many clients the server disconnected; `0` is success.
    pub detached: u64,
}

#[cfg(test)]
mod tests {}
