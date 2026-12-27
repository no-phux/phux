//! Unit tests for the glance and the one-session view.




/// Program-set text cannot smuggle control or bidi characters into the
/// listing, and the home directory reads `~`.
#[test]
fn titles_and_directories_print_safely() {
    assert_eq!(crate::human::printable("a\u{1b}[2Jb\u{202e}c"), "a[2Jbc");
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() {
        assert_eq!(
            super::session_view::home_relative(&format!("{home}/src")),
            "~/src"
        );
        assert_eq!(
            super::session_view::home_relative(&format!("{home}x")),
            format!("{home}x")
        );
    }
}
