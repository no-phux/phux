// `Command::Share` on the terminal ALPN. Owner and local clients may use it.
// A remote principal uses SHARE_ALPN only. The wire variant is not in this
// tree yet; the share channel is the remote path.

#[cfg(test)]
mod share_command_gate {
    use super::share_command_on_quic;

    #[test]
    fn quic_share_is_owner_and_local_only() {
        assert!(share_command_on_quic(true));
        assert!(!share_command_on_quic(false));
    }
}
