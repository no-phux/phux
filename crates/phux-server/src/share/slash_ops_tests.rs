//! A trailing slash on an exclude is the name, for every mutating op.

use phux_protocol::share::ShareRequest;

use super::test_fix::{Fix, edit, is_forbidden, write};

/// A share parsed from config whose `secret/` exclude hides `secret/a/b`.
fn parsed() -> Fix {
    let mut fix = Fix::new();
    std::fs::create_dir_all(fix.root.join("secret/a")).unwrap();
    std::fs::write(fix.root.join("secret/a/b"), b"hidden").unwrap();
    let text = format!(
        "[share]\nenabled = true\nexcludes = [\"secret/\"]\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
        fix.root.display()
    );
    fix.cfg = phux_config::parse_str(&text, std::path::Path::new("config.toml"))
        .expect("share config")
        .share;
    fix
}

#[test]
fn a_trailing_slash_exclude_refuses_every_mutating_op() {
    let cases = [
        ("write", write("secret/a/b", b"nope")),
        ("edit", edit("secret/a/b", b"hidden", b"nope")),
        (
            "rm",
            ShareRequest::Rm {
                path: "secret/a/b".to_owned(),
                base_rev: None,
            },
        ),
        (
            "mv",
            ShareRequest::Mv {
                from: "keep.txt".to_owned(),
                to: "secret/a/b".to_owned(),
                from_rev: None,
                to_rev: None,
            },
        ),
        (
            "restore",
            ShareRequest::Restore {
                path: "secret/a/gone".to_owned(),
            },
        ),
    ];
    for (op, request) in cases {
        let fix = parsed();
        std::fs::write(fix.root.join("keep.txt"), b"public").unwrap();
        let answer = fix.run(request);
        assert!(is_forbidden(&answer), "{op} {answer:?}");
    }
}
