//! `server --resume <fd>` support (ADR-0032): read the handoff state blob from
//! an inherited descriptor and adopt the inherited `UnixListener`, so the
//! re-exec'd image continues serving on the already-bound socket without a
//! rebind race.

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::IntoRawFd;

    #[test]
    fn reads_blob_from_a_seekable_fd_at_eof() {
        let blob =
            crate::state::upgrade_blob::tests::validation::blob(Vec::new(), Vec::new(), Vec::new());
        let mut file = tempfile::tempfile().expect("tempfile");
        file.write_all(&blob.to_bytes().expect("serialize"))
            .expect("write");
        // Leave the offset at EOF deliberately — `read_blob_from_fd` must seek.
        let fd = file.into_raw_fd();

        let read = read_blob_from_fd(fd).expect("read blob");
        assert_eq!(read, blob);
    }
}
