//! `phux policy`: what the machine policy allows and locks, and why
//! (`docs/security.md#machine-policy`), plus the refusal the commands that
//! would turn a locked feature on share.

use std::process::ExitCode;

use phux_config::machine_policy::{Feature, MachinePolicy, Source, Store};
use serde_json::{Value, json};

use crate::commands::PolicyArgs;

mod explain;

/// Who manages this machine and what its policy turns off, for `phux
/// status` and `phux doctor`; `None` when no policy is set.
#[must_use]
pub fn summary(policy: &MachinePolicy) -> Option<String> {
    if policy
        .sources()
        .all(|source| matches!(source.store, Store::Absent))
    {
        return None;
    }
    let head = if policy.untrusted() {
        "cannot be trusted".to_owned()
    } else {
        policy.managed_by().map_or_else(
            || "set on this machine".to_owned(),
            |who| format!("managed by {who}"),
        )
    };
    let off: Vec<&str> = Feature::ALL
        .into_iter()
        .filter(|feature| policy.lock(*feature).is_some())
        .map(Feature::name)
        .collect();
    let off = match off.split_last() {
        None => "turns nothing off".to_owned(),
        Some((last, [])) => format!("turns off {last}"),
        Some((last, rest)) => format!("turns off {} and {last}", rest.join(", ")),
    };
    Some(format!("{head}; {off} (`phux policy`)"))
}

/// The refusal for the command `fix` suggests, when the machine policy
/// locks the feature it needs, so no hint offers a command that refuses.
#[must_use]
pub fn refuses(policy: &MachinePolicy, fix: &str) -> Option<String> {
    [
        (Feature::Pairing, "phux pair"),
        (Feature::Relay, "phux relay"),
        (Feature::Forwarding, "phux forward"),
    ]
    .into_iter()
    .filter(|(_, command)| fix.contains(command))
    .find_map(|(feature, _)| policy.refusal(feature))
}

/// What there is to say of a policy.
pub(crate) struct Said {
    /// For `--json`.
    pub(crate) document: Value,
    pub(crate) lines: Vec<String>,
    /// Of what was asked about, and none where nothing was.
    pub(crate) explained: Vec<String>,
}

impl Said {
    /// `None` for a transport that is not known.
    pub(crate) fn of(policy: &MachinePolicy, args: &PolicyArgs) -> Option<Self> {
        if !explain::valid(args) {
            return None;
        }
        let mut document = document(policy);
        let mut explained = Vec::new();
        if explain::requested(args) {
            let detail = explain::report(policy, args);
            explained = explain::lines(&detail);
            document["explain"] = detail;
        }
        Some(Self {
            document,
            lines: lines(policy),
            explained,
        })
    }
}

pub fn run(args: &PolicyArgs) -> ExitCode {
    let policy = MachinePolicy::read();
    let Some(said) = Said::of(&policy, args) else {
        error!("expected policy show and a known transport or share");
        return ExitCode::from(2);
    };
    for warning in policy.warnings() {
        warn!("{warning}");
    }
    if args.json.json {
        outln!("{:#}", said.document);
    } else {
        for line in said.lines.iter().chain(&said.explained) {
            outln!("{line}");
        }
    }
    // An install script can check its work: only a source that cannot be
    // trusted fails.
    if policy.untrusted() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn lines(policy: &MachinePolicy) -> Vec<String> {
    let mut lines = source_lines("machine policy", &policy.file);
    if let Some(profile) = &policy.profile {
        lines.extend(source_lines("configuration profile", profile));
    }
    for feature in Feature::ALL {
        let state = policy.locking(feature).map_or_else(
            || "allowed".to_owned(),
            |(source, cause)| {
                let from = if source.path == policy.file.path {
                    ""
                } else {
                    " (configuration profile)"
                };
                format!("locked: {cause}{from}")
            },
        );
        lines.push(format!("{:<15}{state}", feature.name()));
    }
    lines.push(match policy.websocket_origins() {
        None => "web pages      loopback pages and PHUX_WS_ALLOWED_ORIGINS".to_owned(),
        Some(origins) if origins.is_empty() => "web pages      locked: none may connect".to_owned(),
        Some(origins) => format!("web pages      only {}", origins.join(", ")),
    });
    if let Some(reads) = policy.audit_reads() {
        let mode = match reads {
            phux_config::AuditReads::Full => "full (required by machine policy)",
            phux_config::AuditReads::Summary => "summary",
        };
        lines.push(format!("audit reads    {mode}"));
    }
    lines
}

fn source_lines(label: &str, source: &Source) -> Vec<String> {
    let path = source.path.display();
    match &source.store {
        Store::Absent => vec![format!("{label}: none ({path} does not exist)")],
        Store::Valid(file) => vec![file.managed_by.as_deref().map_or_else(
            || format!("{label}: {path}"),
            |who| format!("{label}: {path}, managed by {who}"),
        )],
        Store::Untrusted { reason, fix } => {
            let mut lines = vec![
                format!("{label}: {path} cannot be trusted, so every feature is locked"),
                format!("  {reason}"),
            ];
            lines.extend(fix.iter().map(|fix| format!("  to fix, run: {fix}")));
            lines
        }
    }
}

/// One source's state in `phux policy --json`.
fn source_document(source: &Source) -> Value {
    let (store, reason, fix) = match &source.store {
        Store::Absent => ("absent", None, None),
        Store::Valid(_) => ("valid", None, None),
        Store::Untrusted { reason, fix } => ("untrusted", Some(reason), fix.as_ref()),
    };
    let managed_by = match &source.store {
        Store::Valid(file) => file.managed_by.as_deref(),
        _ => None,
    };
    json!({
        "path": source.path,
        "store": store,
        "reason": reason,
        "fix": fix,
        "managed_by": managed_by,
    })
}

/// `phux policy --json`. The top-level `path`/`store`/`reason`/`fix` are
/// the file's; `profile` is the macOS configuration profile (null
/// elsewhere).
#[must_use]
pub fn document(policy: &MachinePolicy) -> Value {
    let features: serde_json::Map<String, Value> = Feature::ALL
        .into_iter()
        .map(|feature| {
            let locking = policy.locking(feature);
            let source = locking.as_ref().map(|(source, _)| {
                if source.path == policy.file.path {
                    "file"
                } else {
                    "profile"
                }
            });
            let row = json!({
                "allowed": locking.is_none(),
                "key": feature.key(),
                "cause": locking.as_ref().map(|(_, cause)| cause),
                "source": source,
            });
            (feature.id().to_owned(), row)
        })
        .collect();
    let file = source_document(&policy.file);
    json!({
        "schema_version": 1,
        "path": file["path"],
        "store": file["store"],
        "reason": file["reason"],
        "fix": file["fix"],
        "profile": policy.profile.as_ref().map(source_document),
        "managed_by": policy.managed_by(),
        "min_version": policy.min_version(),
        "websocket_origins": policy.websocket_origins(),
        "audit_reads": policy.audit_reads(),
        "version": env!("CARGO_PKG_VERSION"),
        "features": features,
        "warnings": policy.warnings(),
    })
}

/// A policy read from `text` in a trusted temporary file, for tests.
#[cfg(any(test, feature = "testing"))]
pub fn policy_from(text: &str) -> std::io::Result<MachinePolicy> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let dir = tempfile::tempdir()?;
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))?;
    let path = dir.path().join("policy.toml");
    std::fs::write(&path, text)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    let owner = std::fs::metadata(&path)?.uid();
    Ok(MachinePolicy::read_from(&path, owner))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    use super::{Feature, MachinePolicy, document, lines, refuses, summary};
    use crate::commands::locked::refusal;

    fn read(text: &str, mode: u32) -> MachinePolicy {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        let path = dir.path().join("policy.toml");
        std::fs::write(&path, text).expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        let owner = std::fs::metadata(&path).expect("stat").uid();
        let mut policy = MachinePolicy::read_from(&path, owner);
        // A stable path for the assertions below.
        policy.file.path = "/etc/phux/policy.toml".into();
        policy
    }

    #[test]
    fn json_names_each_feature_with_its_key_and_cause() {
        let policy = read("allow-relay = false\nmanaged-by = \"Example IT\"\n", 0o644);
        let doc = document(&policy);
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["store"], "valid");
        assert_eq!(doc["managed_by"], "Example IT");
        assert_eq!(doc["path"], "/etc/phux/policy.toml");
        assert_eq!(
            doc["features"]["relay"],
            serde_json::json!({"allowed": false, "key": "allow-relay", "cause": "allow-relay is false", "source": "file"})
        );
        for allowed in ["remote", "pairing", "forwarding"] {
            assert_eq!(doc["features"][allowed]["allowed"], true, "{allowed}");
            assert!(doc["features"][allowed]["cause"].is_null(), "{allowed}");
        }
        assert_eq!(doc["warnings"], serde_json::json!([]));
    }

    #[test]
    fn an_untrusted_file_locks_everything_and_prints_the_fix() {
        let policy = read("", 0o666);
        let doc = document(&policy);
        assert_eq!(doc["store"], "untrusted");
        assert!(
            doc["fix"]
                .as_str()
                .expect("fix")
                .starts_with("sudo chmod go-w ")
        );
        let features = doc["features"].as_object().expect("features");
        assert_eq!(features.len(), 4);
        assert!(features.values().all(|row| row["allowed"] == false));

        let text = lines(&policy);
        assert!(
            text[0].ends_with("cannot be trusted, so every feature is locked"),
            "{text:?}"
        );
        assert!(
            text[2].starts_with("  to fix, run: sudo chmod go-w "),
            "{text:?}"
        );
    }

    #[test]
    fn a_locked_feature_refuses_with_who_manages_it_and_how_to_look() {
        let policy = read(
            "allow-forwarding = false\nmanaged-by = \"Example IT\"\n",
            0o644,
        );
        let err = refusal(&policy, Feature::Forwarding).expect("locked");
        let doc = crate::commands::json_err::error_document(&err, 2);
        assert_eq!(doc["error"]["code"], "permission_denied");
        assert_eq!(
            doc["error"]["message"],
            "forwarding is turned off by the machine policy that Example IT manages on this \
             machine: allow-forwarding is false in /etc/phux/policy.toml"
        );
        assert!(
            doc["remedy"]
                .as_str()
                .expect("remedy")
                .contains("`phux policy`")
        );
        assert_eq!(doc["exit_code"], 2);
        assert!(refusal(&policy, Feature::Pairing).is_none());
    }

    #[test]
    fn text_lists_one_line_per_feature() {
        let policy = read("allow-remote = false\n", 0o644);
        assert_eq!(
            lines(&policy),
            [
                "machine policy: /etc/phux/policy.toml",
                "remote access  locked: allow-remote is false",
                "pairing        locked: allow-remote is false",
                "relaying       locked: allow-remote is false",
                "forwarding     allowed",
                "web pages      loopback pages and PHUX_WS_ALLOWED_ORIGINS",
            ]
        );
    }

    #[test]
    fn a_feature_the_profile_locks_names_the_profile() {
        let mut policy = read("managed-by = \"Example IT\"\n", 0o644);
        let mut file = phux_config::machine_policy::PolicyFile::default();
        file.allow_relay = false;
        policy.profile = Some(phux_config::machine_policy::Source {
            path: "/Library/Managed Preferences/sh.phux.policy.plist".into(),
            store: phux_config::machine_policy::Store::Valid(file),
        });
        let doc = document(&policy);
        assert_eq!(doc["features"]["relay"]["source"], "profile");
        assert_eq!(doc["features"]["remote"]["source"], serde_json::Value::Null);
        assert_eq!(doc["profile"]["store"], "valid");
        assert_eq!(doc["managed_by"], "Example IT");
        assert_eq!(
            lines(&policy),
            [
                "machine policy: /etc/phux/policy.toml, managed by Example IT",
                "configuration profile: /Library/Managed Preferences/sh.phux.policy.plist",
                "remote access  allowed",
                "pairing        allowed",
                "relaying       locked: allow-relay is false (configuration profile)",
                "forwarding     allowed",
                "web pages      loopback pages and PHUX_WS_ALLOWED_ORIGINS",
            ]
        );
        let err = refusal(&policy, Feature::Relay).expect("locked");
        let doc = crate::commands::json_err::error_document(&err, 2);
        assert_eq!(
            doc["error"]["message"],
            "relaying is turned off by the machine policy that Example IT manages on this \
             machine: allow-relay is false in /Library/Managed Preferences/sh.phux.policy.plist"
        );
    }

    #[test]
    fn pinned_web_page_origins_show_in_text_and_json() {
        let none = read("websocket-origins = []\n", 0o644);
        assert_eq!(
            lines(&none).last().map(String::as_str),
            Some("web pages      locked: none may connect")
        );
        assert_eq!(document(&none)["websocket_origins"], serde_json::json!([]));
        let some = read("websocket-origins = [\"https://a.example\"]\n", 0o644);
        assert_eq!(
            lines(&some).last().map(String::as_str),
            Some("web pages      only https://a.example")
        );
        assert!(document(&read("", 0o644))["websocket_origins"].is_null());
    }

    #[test]
    fn required_audit_reads_shows_in_text_and_json() {
        let full = read("audit-reads = \"full\"\n", 0o644);
        assert_eq!(document(&full)["audit_reads"], "full");
        assert_eq!(
            lines(&full).last().map(String::as_str),
            Some("audit reads    full (required by machine policy)")
        );
        assert!(document(&read("", 0o644))["audit_reads"].is_null());
    }

    #[test]
    fn summary_names_who_and_what_is_off() {
        assert_eq!(
            summary(&read("", 0o644)).as_deref(),
            Some("set on this machine; turns nothing off (`phux policy`)")
        );
        assert_eq!(
            summary(&read(
                "allow-remote = false\nmanaged-by = \"Example IT\"\n",
                0o644
            ))
            .as_deref(),
            Some(
                "managed by Example IT; turns off remote access, pairing and relaying (`phux policy`)"
            )
        );
        assert_eq!(
            summary(&read("allow-forwarding = false\n", 0o644)).as_deref(),
            Some("set on this machine; turns off forwarding (`phux policy`)")
        );
        assert_eq!(
            summary(&read("", 0o666)).as_deref(),
            Some(
                "cannot be trusted; turns off remote access, pairing, relaying and forwarding (`phux policy`)"
            )
        );
        let none =
            MachinePolicy::read_from(std::path::Path::new("/nonexistent/phux/policy.toml"), 0);
        assert_eq!(summary(&none), None);
    }

    #[test]
    fn a_fix_the_policy_refuses_is_named() {
        let policy = read("allow-remote = false\n", 0o644);
        assert!(
            refuses(&policy, "phux pair --enable")
                .is_some_and(|r| r.starts_with("pairing is turned off"))
        );
        assert!(refuses(&policy, "phux upgrade").is_none());
        assert!(refuses(&read("", 0o644), "phux pair --enable").is_none());
    }
}
