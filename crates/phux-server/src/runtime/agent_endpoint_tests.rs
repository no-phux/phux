//! The registration read and endpoint checks, against a temp
//! `XDG_STATE_HOME`. The live request is covered in
//! `tests/lifecycle/agent_endpoint.rs`.

use std::os::unix::fs::PermissionsExt as _;

use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointAuth, EndpointRefusalCode as Code};

use super::{endpoint, registration};

/// The shipped provider with endpoint data.
fn spec() -> &'static phux_agent_rules::endpoint::EndpointSpec {
    phux_agent_rules::endpoint::for_provider("opencode").expect("opencode has endpoint data")
}

fn euid() -> u32 {
    nix::unistd::geteuid().as_raw()
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// A program environment whose `XDG_STATE_HOME` is `state`.
fn env(state: &std::path::Path) -> Vec<(String, String)> {
    vec![
        ("HOME".to_owned(), "/nonexistent/home".to_owned()),
        ("XDG_STATE_HOME".to_owned(), state.display().to_string()),
    ]
}

fn write_registration(state: &std::path::Path, json: &str) -> std::path::PathBuf {
    let dir = state.join("opencode");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("service.json");
    std::fs::write(&path, json).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    path
}

fn code(result: Result<impl std::fmt::Debug, EndpointAnswer>) -> Code {
    match result {
        Err(EndpointAnswer::Refused(refusal)) => refusal.code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn read(
    state: &std::path::Path,
) -> Result<phux_agent_rules::endpoint::Registration, EndpointAnswer> {
    registration(
        spec(),
        Some(&argv(&["opencode"])),
        Some(&env(state)),
        euid(),
    )
}

#[test]
fn a_present_registration_is_read_from_the_programs_state_home() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write_registration(
        tmp.path(),
        r#"{"id":"i","version":"2","url":"http://127.0.0.1:4096","pid":42,"password":"pw-secret"}"#,
    );
    let found = read(tmp.path()).expect("reads");
    assert_eq!(found.url, "http://127.0.0.1:4096");
    assert_eq!(found.pid, Some(42));
    assert_eq!(found.password.as_deref(), Some("pw-secret"));
}

#[test]
fn home_is_the_fallback_when_the_program_sets_no_state_home() {
    let home = tempfile::tempdir().expect("tempdir");
    write_registration(
        &home.path().join(".local/state"),
        r#"{"url":"http://127.0.0.1:1","pid":1}"#,
    );
    let env = vec![("HOME".to_owned(), home.path().display().to_string())];
    let found =
        registration(spec(), Some(&argv(&["opencode"])), Some(&env), euid()).expect("reads");
    assert_eq!(found.url, "http://127.0.0.1:1");
}

#[test]
fn missing_malformed_untrusted_and_unreadable_are_distinct() {
    let tmp = tempfile::tempdir().expect("tempdir");
    assert_eq!(code(read(tmp.path())), Code::Missing);

    let path = write_registration(tmp.path(), "{not json");
    assert_eq!(code(read(tmp.path())), Code::Malformed);
    std::fs::write(&path, r#"{"pid":1}"#).expect("write");
    assert_eq!(code(read(tmp.path())), Code::Malformed, "no url");
    std::fs::write(&path, r#"{"url":"http://127.0.0.1:1"}"#).expect("write");
    assert_eq!(code(read(tmp.path())), Code::Malformed, "no pid");
    std::fs::write(&path, vec![b' '; 70 * 1024]).expect("write");
    assert_eq!(code(read(tmp.path())), Code::Malformed, "oversized");

    std::fs::write(&path, r#"{"url":"http://127.0.0.1:1","pid":1}"#).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).expect("chmod");
    assert_eq!(code(read(tmp.path())), Code::Untrusted, "world-writable");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    assert_eq!(
        code(registration(
            spec(),
            Some(&argv(&["opencode"])),
            Some(&env(tmp.path())),
            euid() + 1
        )),
        Code::Untrusted,
        "another user's file"
    );

    assert_eq!(
        code(registration(
            spec(),
            Some(&argv(&["opencode"])),
            None,
            euid()
        )),
        Code::NoProcess,
        "unreadable environment"
    );
    assert_eq!(
        code(registration(
            spec(),
            Some(&argv(&["opencode"])),
            Some(&[]),
            euid()
        )),
        Code::NoProcess,
        "a hidden environment has no HOME"
    );
}

#[test]
fn a_private_server_or_unreadable_argv_is_not_the_shared_service() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write_registration(tmp.path(), r#"{"url":"http://127.0.0.1:1","pid":1}"#);
    for args in [
        &["opencode", "--standalone"][..],
        &["opencode", "--server", "http://127.0.0.1:9"],
        &["opencode", "--server=http://127.0.0.1:9"],
    ] {
        assert_eq!(
            code(registration(
                spec(),
                Some(&argv(args)),
                Some(&env(tmp.path())),
                euid()
            )),
            Code::NotSharedService,
            "{args:?}"
        );
    }
    assert_eq!(
        code(registration(spec(), None, Some(&env(tmp.path())), euid())),
        Code::NotSharedService
    );
}

fn registration_of(
    url: &str,
    pid: Option<i32>,
    password: Option<&str>,
) -> phux_agent_rules::endpoint::Registration {
    let mut json = serde_json::json!({ "url": url, "pid": pid.unwrap_or(1) });
    if let Some(password) = password {
        json["password"] = password.into();
    }
    let mut found = spec()
        .read_registration(json.to_string().as_bytes())
        .expect("reads");
    found.pid = pid;
    found
}

async fn answer(url: &str, alive: bool, listening: bool) -> EndpointAnswer {
    endpoint(
        "opencode",
        spec(),
        registration_of(url, Some(7), Some("pw-secret")),
        None,
        |_| alive,
        |_| async move { listening },
    )
    .await
}

fn refusal(answer: &EndpointAnswer) -> Code {
    match answer {
        EndpointAnswer::Refused(refusal) => refusal.code,
        EndpointAnswer::Endpoint(_) => panic!("expected a refusal"),
    }
}

#[tokio::test]
async fn a_live_loopback_registration_is_an_endpoint_with_basic_auth() {
    let answer = answer("http://127.0.0.1:4096/", true, true).await;
    let EndpointAnswer::Endpoint(found) = &answer else {
        panic!("endpoint, got {answer:?}");
    };
    assert_eq!(found.provider, "opencode");
    assert_eq!(found.url, "http://127.0.0.1:4096");
    assert_eq!(found.port, 4096);
    let EndpointAuth::Basic { username, password } = &found.auth else {
        panic!("basic auth");
    };
    assert_eq!(username, "opencode");
    assert_eq!(password.expose(), "pw-secret");
    assert!(!format!("{answer:?}").contains("pw-secret"));
}

#[tokio::test]
async fn non_loopback_and_stale_registrations_are_refused() {
    for url in [
        "http://192.168.1.4:4096",
        "https://127.0.0.1:4096",
        "http://evil.example:4096",
        "http://127.0.0.1:4096/path",
    ] {
        assert_eq!(
            refusal(&answer(url, true, true).await),
            Code::NotLoopback,
            "{url}"
        );
    }
    assert_eq!(
        refusal(&answer("http://127.0.0.1:1", false, true).await),
        Code::Stale
    );
    assert_eq!(
        refusal(&answer("http://127.0.0.1:1", true, false).await),
        Code::Stale
    );
}

#[tokio::test]
async fn a_registration_without_a_password_needs_no_auth() {
    let answer = endpoint(
        "opencode",
        spec(),
        registration_of("http://[::1]:9", Some(7), None),
        None,
        |_| true,
        |_| async { true },
    )
    .await;
    let EndpointAnswer::Endpoint(found) = answer else {
        panic!("endpoint");
    };
    assert_eq!(found.auth, EndpointAuth::None);
    assert_eq!(found.url, "http://[::1]:9");
}

#[tokio::test]
async fn the_probe_reaches_a_real_listener_and_not_a_closed_port() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    assert!(
        super::probe(super::loopback_addrs(
            &format!("http://127.0.0.1:{port}"),
            port
        ))
        .await
    );
    drop(listener);
    assert!(
        !super::probe(super::loopback_addrs(
            &format!("http://127.0.0.1:{port}"),
            port
        ))
        .await
    );
    assert!(super::process_alive(
        i32::try_from(std::process::id()).expect("pid")
    ));
}

#[test]
fn the_provider_is_read_where_phuxs_acp_host_runs_it() {
    // Group 10: phux's ACP host (10) runs `opencode acp` (11) and a helper (12).
    let members = |leader: i32| {
        if leader == 10 {
            vec![10, 11, 12]
        } else {
            vec![leader]
        }
    };
    let table = |pid: i32| match pid {
        10 => Some(argv(&["/usr/local/bin/phux", "agent", "host"])),
        11 => Some(argv(&["/Users/me/.opencode/bin/opencode", "acp"])),
        12 => Some(argv(&["git", "status"])),
        20 => Some(argv(&["-opencode"])),
        _ => None,
    };
    let found = |leader| super::provider_process(spec(), leader, members, table);
    assert_eq!(found(10), 11, "the host's provider child");
    assert_eq!(found(20), 20, "the provider leads the job itself");
    assert_eq!(found(30), 30, "no provider: the leader, as before");
    let none = |_: i32| vec![10, 12];
    assert_eq!(super::provider_process(spec(), 10, none, table), 10);
}

#[test]
fn forward_policy_admits_standard_loopback_and_requires_allowlist_for_other_127_aliases() {
    assert!(super::forward_policy_admits(
        "http://127.0.0.1:4096",
        4096,
        &[]
    ));
    assert!(super::forward_policy_admits("http://[::1]:4096", 4096, &[]));
    assert!(super::forward_policy_admits(
        "http://localhost:4096",
        4096,
        &[]
    ));
    assert!(!super::forward_policy_admits(
        "http://127.0.0.2:4096",
        4096,
        &[]
    ));
    assert!(super::forward_policy_admits(
        "http://127.0.0.2:4096",
        4096,
        &["127.0.0.2:4096".to_owned()]
    ));
}

#[tokio::test]
async fn disallowed_remote_127_alias_refuses_before_liveness_probe() {
    let answer = endpoint(
        "opencode",
        spec(),
        registration_of("http://127.0.0.2:4096", Some(7), Some("pw")),
        Some(&[]),
        |_| false,
        |_| async { false },
    )
    .await;
    assert_eq!(refusal(&answer), Code::ForwardDisabled);
}
