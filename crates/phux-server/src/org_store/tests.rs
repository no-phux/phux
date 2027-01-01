use std::path::Path;

use super::escape_socket;

#[test]
fn socket_names_escape_to_distinct_file_names() {
    assert_eq!(
        escape_socket(Path::new("/tmp/phux-ci-42.sock")),
        "%2Ftmp%2Fphux-ci-42%2Esock"
    );
    assert_ne!(
        escape_socket(Path::new("/tmp/a_b.sock")),
        escape_socket(Path::new("/tmp/a/b.sock"))
    );
    assert_ne!(
        escape_socket(Path::new("/tmp/a%2Fb.sock")),
        escape_socket(Path::new("/tmp/a/b.sock"))
    );
}
