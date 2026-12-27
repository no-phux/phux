/// Whether `snapshot` holds no session named `name`.
pub(super) fn session_is_missing(
    snapshot: &phux_protocol::wire::info::SessionSnapshot,
    name: &str,
) -> bool {
    snapshot.sessions.iter().all(|session| session.name != name)
}
