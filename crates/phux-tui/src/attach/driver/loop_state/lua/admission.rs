//! Compatibility Scope is data. Only this attach-owned worker lease admits a
//! client continuation; explicit foreign session/client/server claims refuse.
use phux_lua::{ApiError, Scope};
use phux_protocol::{ResourceId, wire::info::SessionInfo};

pub(super) fn validate(
    scope: &Scope,
    owner: &crate::lua::Owner,
    generation: u64,
    session: Option<&SessionInfo>,
    known_pane: impl Fn(&ResourceId) -> bool,
) -> Result<(), ApiError> {
    if !owner.current(generation) {
        return Err(stale("Lua attach or catalog owner retired"));
    }
    validate_route(scope)?;
    if let Some(wanted) = &scope.session_id {
        validate_session(wanted, session)?;
    }
    if let Some(block) = &scope.block_id {
        let id = phux_lua::parse_block(block)?;
        if !known_pane(&id) {
            return Err(stale(
                "Lua captured pane is no longer in this client session",
            ));
        }
    }
    Ok(())
}
fn validate_route(scope: &Scope) -> Result<(), ApiError> {
    if scope.server.is_some() {
        return Err(ApiError::unsupported("a different Lua client server route"));
    }
    let Some(client) = &scope.client_id else {
        return Ok(());
    };
    let own = format!("client:phux-lua-{}", std::process::id());
    if !["this", "client:this", &own].contains(&client.as_str()) {
        return Err(stale("Lua request names another client"));
    }
    Ok(())
}
fn validate_session(wanted: &str, session: Option<&SessionInfo>) -> Result<(), ApiError> {
    let session = session.ok_or_else(|| stale("no attached Lua caller session"))?;
    if wanted == phux_lua::session_id(session) {
        return Ok(());
    }
    let name = wanted.strip_prefix("session:").unwrap_or(wanted);
    if name != session.name {
        return Err(stale("Lua request belongs to another session"));
    }
    Ok(())
}
fn stale(reason: &str) -> ApiError {
    ApiError::new("stale", reason)
}
