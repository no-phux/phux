//! Pinning the replacement image: the snapshot validation probes, and the
//! installed path the re-exec uses while it still matches.

use super::super::validate::*;
use super::support::*;

/// A resumed image whose predecessor handed down `<path> (deleted)`
/// still pins the installed `<path>`.
#[test]
fn an_inherited_deleted_source_pins_the_installed_path() {
    let dir = tempfile::tempdir().unwrap();
    let installed = write_stub_phux(dir.path(), "#!/bin/sh\nexit 0\n");
    let inherited = dir.path().join("phux (deleted)");
    let pinned = pin_validated_executable(Some(&inherited)).unwrap();
    assert_eq!(pinned.source_path, installed);
}
