use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::{
    DEFAULT_SHARE_BULK_DELETE_LIMIT, DEFAULT_SHARE_BYTES, DEFAULT_SHARE_FILE_BYTES,
    DEFAULT_SHARE_TRASH_TTL_SECS, DEFAULT_SHARE_WRITE_RATE_BYTES, JoinedAccess, resolve_share_root,
    valid_share_name,
};

/// Counts warning events. Used to prove a reload does not repeat one.
struct WarningCount(Arc<AtomicUsize>);

impl Subscriber for WarningCount {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if *event.metadata().level() <= tracing::Level::WARN {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

#[test]
fn share_names_use_the_grant_grammar() {
    assert!(valid_share_name("my-notes"));
    assert!(valid_share_name("a"));
    assert!(valid_share_name(&"a".repeat(64)));
    assert!(!valid_share_name("My_Notes"));
    assert!(!valid_share_name("Notes"));
    assert!(!valid_share_name("my_notes"));
    assert!(!valid_share_name("notes/docs"));
    assert!(!valid_share_name("/notes"));
    assert!(!valid_share_name("notes/"));
    assert!(!valid_share_name(""));
    assert!(!valid_share_name(&"a".repeat(65)));
}

#[test]
fn a_v0_174_share_array_loads_with_an_empty_path() {
    let text = "[[share]]\nname = \"notes\"\njoined = \"ro\"\nexclude = [\"sandbox\"]\n";
    let share = crate::parse_str(text, std::path::Path::new("config.toml"))
        .expect("a v0.174.0 [[share]] still loads")
        .share;
    assert!(share.enabled);
    assert_eq!(share.entries.len(), 1);
    let entry = &share.entries[0];
    assert_eq!(entry.name, "notes");
    assert!(
        entry.path.is_empty(),
        "path is empty until the file is migrated"
    );
    assert_eq!(entry.joined, JoinedAccess::Ro);
    assert_eq!(entry.exclude, ["sandbox"]);
}

#[test]
fn an_empty_legacy_share_list_parses_to_no_entries() {
    let share = crate::parse_str("share = []\n", std::path::Path::new("config.toml"))
        .expect("an empty [[share]] list is not an error")
        .share;
    assert!(share.enabled);
    assert!(share.entries.is_empty());
}

#[test]
fn a_legacy_share_warning_is_emitted_once_across_reloads() {
    let warnings = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let subscriber = WarningCount(std::sync::Arc::clone(&warnings));
    let text = "[[share]]\nname = \"notes\"\njoined = \"ro\"\n";
    super::with_legacy_share_warning_lock(|| {
        super::reset_legacy_share_warning();
        tracing::subscriber::with_default(subscriber, || {
            for _ in 0..3 {
                let share = crate::parse_str(text, std::path::Path::new("config.toml"))
                    .expect("legacy share reloads")
                    .share;
                assert_eq!(share.entries.len(), 1);
            }
        });
    });
    assert_eq!(
        warnings.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "a config watch must not repeat the deprecation warning"
    );
}

#[test]
fn a_garbage_share_value_is_still_an_error() {
    for text in [
        "share = 1\n",
        "share = \"notes\"\n",
        "[[share]]\nname = \"notes\"\nroot = \"/tmp\"\n",
        "[[share]]\nname = \"notes\"\n\n[[share]]\njoined = \"ro\"\n",
    ] {
        assert!(
            crate::parse_str(text, std::path::Path::new("config.toml")).is_err(),
            "{text}"
        );
    }
}

#[test]
fn joined_and_exclude_round_trip_and_path_is_required() {
    let text = r#"
            [share]
            [[share.entries]]
            name = "notes"
            path = "~/phux-shares/notes"
            joined = "ro"
            exclude = ["sandbox"]
        "#;
    let config = crate::parse_str(text, std::path::Path::new("config.toml")).expect("parse");
    let entry = &config.share.entries[0];
    assert_eq!(entry.name, "notes");
    assert_eq!(entry.path, "~/phux-shares/notes");
    assert_eq!(entry.joined, JoinedAccess::Ro);
    assert_eq!(entry.exclude, ["sandbox"]);
    assert!(config.share.enabled);

    let missing = "[[share.entries]]\nname = \"notes\"\n";
    assert!(
        crate::parse_str(missing, std::path::Path::new("config.toml")).is_err(),
        "path is required"
    );

    let defaults = crate::parse_str(
        "[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\n",
        std::path::Path::new("config.toml"),
    )
    .expect("name and path are enough");
    assert_eq!(defaults.share.entries[0].joined, JoinedAccess::Rw);
    assert!(defaults.share.entries[0].exclude.is_empty());
    let closed = crate::parse_str(
        "[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"none\"\n",
        std::path::Path::new("config.toml"),
    )
    .expect("none parses");
    assert_eq!(closed.share.entries[0].joined, JoinedAccess::None);
}

#[test]
fn unknown_share_fields_are_refused() {
    let entry = "[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\nroot = \"/tmp\"\n";
    let err = crate::parse_str(entry, std::path::Path::new("config.toml"))
        .expect_err("unknown entry keys fail closed");
    assert!(err.to_string().contains("root"), "{err}");

    let table = "[share]\nnope = true\n";
    let err = crate::parse_str(table, std::path::Path::new("config.toml"))
        .expect_err("unknown table keys fail closed");
    assert!(err.to_string().contains("nope"), "{err}");
}

#[test]
fn a_slash_or_empty_exclude_survives_parse() {
    for raw in ["/", ""] {
        let text = format!("[share]\nexcludes = [{raw:?}]\n");
        let excludes = crate::parse_str(&text, std::path::Path::new("config.toml"))
            .expect("config still parses")
            .share
            .excludes;
        assert_eq!(excludes.len(), 1, "{raw:?} -> {excludes:?}");
        assert!(excludes[0].is_empty(), "{raw:?} parsed as {excludes:?}");
    }
}

#[test]
fn omitted_share_rails_take_the_shipped_defaults() {
    let text = r#"
            [share]
            enabled = true

            [[share.entries]]
            name = "notes"
            path = "/var/phux-shares/notes"
        "#;
    let share = crate::parse_str(text, std::path::Path::new("config.toml"))
        .expect("parse")
        .share;
    assert!(share.enabled);
    assert_eq!(share.max_file_bytes, DEFAULT_SHARE_FILE_BYTES);
    assert_eq!(share.max_share_bytes, DEFAULT_SHARE_BYTES);
    assert_eq!(share.write_rate_bytes, DEFAULT_SHARE_WRITE_RATE_BYTES);
    assert_eq!(share.trash_ttl_secs, DEFAULT_SHARE_TRASH_TTL_SECS);
    assert_eq!(share.bulk_delete_limit, DEFAULT_SHARE_BULK_DELETE_LIMIT);
    assert_eq!(
        share.excludes,
        vec![".git", ".env", "node_modules", ".venv", "target"]
    );
}

#[test]
fn share_is_on_unless_the_config_turns_it_off() {
    assert!(crate::ShareCfg::default().enabled);
    let on = crate::parse_with_defaults("", std::path::Path::new("config.toml")).expect("defaults");
    assert!(on.share.enabled);
    assert!(on.share.entries.is_empty());
    let off = crate::parse_with_defaults(
        "[share]\nenabled = false\n",
        std::path::Path::new("config.toml"),
    )
    .expect("explicit off");
    assert!(!off.share.enabled);
}

#[test]
fn a_missing_root_refuses_dotdot() {
    let error = resolve_share_root("/no/such/phux-share/../etc").unwrap_err();
    assert!(error.contains(".."), "{error}");
}
