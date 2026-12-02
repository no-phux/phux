//! Explicit native composition used only by host unit fixtures.
/// A peer on `transport` running as the serving user.
pub(crate) fn peer(
    transport: phux_protocol::policy::TransportType,
) -> phux_protocol::policy::PeerIdentity {
    phux_protocol::policy::PeerIdentity {
        uid: nix::unistd::geteuid().as_raw(),
        pid: None,
        exe_path: None,
        mcp_host_key: None,
        transport,
        source_addr: None,
    }
}

/// A generation-1 credential `id`, its own principal, holding `scopes`.
pub(crate) fn credential(id: &str, scopes: &[&str]) -> crate::auth::AuthenticatedCredential {
    crate::auth::AuthenticatedCredential {
        id: id.to_owned(),
        principal: id.to_owned(),
        scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        issued_at: jiff::Timestamp::now(),
        expires_at: None,
        generation: 1,
        registry_instance: None,
        subject: None,
        managed: None,
    }
}

/// The one bearer secret transport fixtures know.
pub(crate) const TEST_TOKEN: [u8; crate::auth::TOKEN_LEN] = [0x11; crate::auth::TOKEN_LEN];

/// A token store file holding only [`TEST_TOKEN`].
pub(crate) fn token_store() -> (
    tempfile::NamedTempFile,
    std::sync::Arc<crate::auth::ReloadingTokenStore>,
) {
    let file = tempfile::NamedTempFile::new().unwrap();
    crate::auth::write_test_credential(file.path(), &TEST_TOKEN);
    let store = crate::auth::ReloadingTokenStore::load(file.path().to_path_buf()).unwrap();
    (file, std::sync::Arc::new(store))
}

/// `case` on a fresh current-thread runtime's `LocalSet`, as the server runs.
pub(crate) fn block_on_local<T>(case: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    tokio::task::LocalSet::new().block_on(&runtime, case)
}
