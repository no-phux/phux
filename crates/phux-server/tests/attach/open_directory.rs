//! Whatever umask the tests run with, a test server starts.

use std::os::unix::fs::PermissionsExt as _;

use phux_server_testkit::{SpawnedServer, run_local};

#[test]
fn a_test_server_starts_in_a_directory_others_could_write_to() {
    run_local(async {
        let Ok(tmp) = tempfile::tempdir() else {
            panic!("a directory");
        };
        let open = std::fs::Permissions::from_mode(0o775);
        assert!(std::fs::set_permissions(tmp.path(), open).is_ok());
        let server = SpawnedServer::start_in(tmp, None, |_| {});
        drop(server.connect().await);
        server.stop().await;
    });
}
