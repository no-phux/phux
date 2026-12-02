use super::*;

#[test]
fn every_spelling_of_dotgit_is_refused() {
    for name in [
        ".git",
        ".GIT",
        ".Git.",
        ".git ",
        ".git. .",
        "git~1",
        "GIT~1",
        ".g\u{200c}it",
        "\u{feff}.git",
        ".gi\u{206f}t",
    ] {
        assert!(is_dotgit(name), "{name:?}");
        assert!(relative(&format!("src/{name}/config")).is_err(), "{name:?}");
    }
    for name in [".github", ".gitignore", "git", ".gitx", "dotgit"] {
        assert!(!is_dotgit(name), "{name:?}");
    }
}

#[test]
fn a_dot_component_is_invalid_and_not_rewritten() {
    assert!(relative("src/.").is_err());
    assert!(SharePath::parse("src/.").is_err());
}

#[test]
fn collapsed_forms_are_refused() {
    for path in ["a//b", "a/./b", "a/", "./a", "a/../b", "/a", "", "a/b/"] {
        assert!(relative(path).is_err(), "{path:?}");
    }
    assert_eq!(relative("src/main.rs").unwrap().as_str(), "src/main.rs");
}

#[test]
fn nul_and_overlong_paths_are_refused() {
    assert!(relative("a/\0b").is_err());
    let long = format!("a/{}", "b".repeat(MAX_PATH_BYTES));
    assert!(long.len() > MAX_PATH_BYTES);
    assert!(relative(&long).is_err());
}

#[test]
fn reserved_names_fold_case() {
    for path in [
        ".phux-share",
        ".PHUX-SHARE",
        "notes/.phux-share",
        ".phux-tmp-1",
        "dir/.PHUX-TMP-9",
        "a/.phux-share.",
        ".phux-\u{200c}share",
        "\u{feff}.phux-share",
        ".phux-share\u{206f}",
        ".PHUX-\u{200c}SHARE",
    ] {
        assert!(SharePath::parse(path).is_err(), "{path}");
    }
    assert!(SharePath::parse("notes/today").is_ok());
}

#[test]
fn control_characters_are_refused() {
    assert!(SharePath::parse("a/\nb").is_err());
    assert!(SharePath::parse("a/\u{7f}b").is_err());
}

#[test]
fn a_does_not_contain_a_x_while_reserved_names_still_fold() {
    let grant = SharePath::parse("a").unwrap();
    assert!(grant.contains(&SharePath::parse("a/x").unwrap()));
    assert!(!grant.contains(&SharePath::parse("A/x").unwrap()));
    assert!(SharePath::parse(".phux-share").is_err());
    assert!(SharePath::parse(".PHUX-SHARE").is_err());
    assert!(SharePath::parse("notes/.Phux-Share").is_err());
}

#[test]
fn a_grant_on_a_does_not_cover_ab() {
    let grant = SharePath::parse("a").unwrap();
    assert!(grant.contains(&SharePath::parse("a/b").unwrap()));
    assert!(!grant.contains(&SharePath::parse("A/b").unwrap()));
    assert!(!grant.contains(&SharePath::parse("A/B/c").unwrap()));
    assert!(!grant.contains(&SharePath::parse("ab/x").unwrap()));
    assert!(!grant.contains(&SharePath::parse("a").unwrap()));
    assert!(!grant.contains(&SharePath::parse("b/a").unwrap()));
}

#[test]
fn a_move_must_contain_both_paths() {
    let grant = SharePath::parse("notes").unwrap();
    let source = SharePath::parse("notes/a").unwrap();
    let inside = SharePath::parse("notes/b").unwrap();
    let outside = SharePath::parse("other/b").unwrap();
    assert!(both_contained(&grant, &source, &inside));
    assert!(!both_contained(&grant, &source, &outside));
}

#[test]
fn the_root_home_and_dotgit_are_refused() {
    assert!(validate_share_root(Path::new("/"), None).is_err());
    assert!(validate_share_root(Path::new("/tmp/repo/.git/objects"), None).is_err());
    assert!(validate_share_root(Path::new("relative"), None).is_err());
    let home = Path::new(if cfg!(target_os = "macos") {
        "/Users/example"
    } else {
        "/home/example"
    });
    assert!(validate_share_root(home, Some(home)).is_err());
    assert!(validate_share_root(home.parent().unwrap(), Some(home)).is_err());
    assert!(validate_share_root(Path::new("/Users"), Some(home)).is_err());
    assert!(validate_share_root(&home.join("shares/notes"), Some(home)).is_ok());
}

#[test]
fn system_directories_and_their_children_are_refused() {
    for path in [
        "/etc",
        "/etc/passwd",
        "/usr",
        "/usr/bin",
        "/bin",
        "/sbin",
        "/var",
        "/var/log",
        "/System",
        "/Library",
        "/private",
        "/private/etc",
        "/proc",
        "/sys",
        "/dev",
        "/boot",
        "/lib",
        "/LIB64",
        "/opt",
        "/root",
        "/run",
        "/srv",
        "/nix",
        "/Applications",
        "/tmp",
        "/USR",
        "/tmp/../etc",
        "/etc/../etc",
    ] {
        assert!(
            validate_share_root(Path::new(path), None).is_err(),
            "{path}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_into_a_system_directory_is_refused() {
    let parent = if cfg!(target_os = "macos") {
        std::env::home_dir().expect("home for share root fixture")
    } else {
        std::env::temp_dir()
    };
    let dir = parent.join(format!("phux-share-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink("/etc", dir.join("link")).unwrap();
    let home = Some(Path::new("/home/example"));
    assert!(validate_share_root(&dir.join("link"), home).is_err());
    assert!(validate_share_root(&dir.join("link").join("passwd"), home).is_err());
    assert!(validate_share_root(&dir, home).is_ok(), "{}", dir.display());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_home_is_refused_and_tmp_children_are_not_the_tmp_rule() {
    let path = Path::new("/data/phux/notes");
    assert_eq!(
        validate_share_root(path, None).unwrap_err().reason(),
        "HOME is not set"
    );
    assert_eq!(
        validate_share_root(path, Some(Path::new("")))
            .unwrap_err()
            .reason(),
        "HOME is not set"
    );
    assert!(super::is_system_path(Path::new("/tmp")));
    assert!(super::is_system_path(Path::new("/TMP")));
    assert!(!super::is_system_path(Path::new("/tmp/phux-share-child")));
    assert!(super::is_system_path(Path::new("/USR/bin")));
}

#[test]
fn excluded_names_fold_like_dotgit() {
    for name in [
        ".ENV",
        ".env.",
        ".env ",
        "NODE_MODULES",
        "node_modules.",
        ".Venv.",
        ".VENV",
        "Target",
        "TARGET ",
        "n\u{200c}ode_modules",
        ".e\u{200c}nv",
        "t\u{feff}arget",
        ".v\u{206f}env",
        ".GIT",
    ] {
        assert!(
            is_excluded_name(name, DEFAULT_EXCLUDES),
            "{name:?} key {}",
            component_key(name)
        );
    }
    assert_eq!(component_key("secret/"), component_key("secret"));
    assert_eq!(component_key("Secret/"), component_key("secret"));
    assert!(is_excluded_name("secret", &["secret/"]));
    for name in [
        ".env.local",
        "targets",
        "node_modules_bak",
        "venv",
        ".github",
    ] {
        assert!(!is_excluded_name(name, DEFAULT_EXCLUDES), "{name:?}");
    }
    let notes = SharePath::parse("notes/today").unwrap();
    assert!(!path_is_excluded(&notes, DEFAULT_EXCLUDES));
    let nested = SharePath::parse("src/NODE_MODULES/index.js").unwrap();
    assert!(path_is_excluded(&nested, DEFAULT_EXCLUDES));
    assert!(SharePath::parse(".env").is_ok());
    assert!(is_temp_component(".PHUX-TMP-3-1"));
    assert!(is_temp_component(".phux-\u{200c}tmp-3-1"));
    assert!(is_store_component(".PHUX-SHARE."));
    assert!(!is_store_component(".env"));
}
