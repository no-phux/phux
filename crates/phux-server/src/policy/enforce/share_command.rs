// `Command::Share` on the terminal ALPN. Owner and local clients may use it.
// A remote principal uses SHARE_ALPN only. The wire variant is not in this
// tree yet; the share channel is the remote path.

/// Whether a caller may send `Command::Share` on `phux-quic/1`.
#[must_use]
const fn share_command_on_quic(owner_or_local: bool) -> bool {
    owner_or_local
}

/// Whether `request` is `Command::Share` on the terminal ALPN.
///
/// The wire variant is not in this tree. Until it is, no request matches,
/// and a remote principal still cannot send one.
const fn quic_share_command(_request: Request<'_>) -> bool {
    false
}

#[cfg(test)]
mod share_command_gate {
    use super::share_command_on_quic;

    #[test]
    fn quic_share_is_owner_and_local_only() {
        assert!(share_command_on_quic(true));
        assert!(!share_command_on_quic(false));
    }
}
