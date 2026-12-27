/// Version of the session `rename --json` document.
pub(crate) const RENAME_SCHEMA_VERSION: u8 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_refusal_gives_naming_remedy_for_invalid_name() {
        let target = ServerTarget::local(std::path::Path::new("/tmp/phux-unused.sock"));
        let invalid = rename_refusal(
            &target,
            "work",
            RenameError::InvalidName(phux_client::rename::SessionNameError::Empty),
        );
        assert_eq!(invalid.err.code, codes::INVALID_SESSION_NAME);
        assert_eq!(invalid.exit, EXIT_USAGE);
        assert!(
            invalid.err.remedy.contains("pick a non-empty name"),
            "{}",
            invalid.err.remedy
        );

        let collision = rename_refusal(
            &target,
            "work",
            RenameError::AlreadyExists {
                new_name: "seed".to_owned(),
            },
        );
        assert_eq!(collision.err.code, "server_error");
        assert!(
            collision.err.remedy.contains("phux ls"),
            "{}",
            collision.err.remedy
        );
    }
}
