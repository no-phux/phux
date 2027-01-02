use std::fs;
use std::path::{Path, PathBuf};

use phux_config::{RESUME_TOKEN_PLACEHOLDER, RestoreCfg, RestoreProgram, RestoreTrust};
use phux_core::block::Opaque;
use phux_core::{LaunchSpec, ProgramResume, ResumeToken, TerminalLaunch};
use phux_protocol::v2::terminal::Conversation;
use tempfile::TempDir;

use super::{Saved, Ways, folder, folders, is_shell, then_shell};
use crate::server::terminal::{as_made, has_run};

const AGENT: &str = r#"schema_version = 1
id = "acme"
display_name = "Acme"
kind = "terminal-agent"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_ACME_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]

[agent_identity]
name = "acme"
kind = "acme"

[launch]
command = ["/bin/acme", "--go"]
working_directory = "workspace"
"#;

fn install(root: &Path) -> std::io::Result<()> {
    fs::create_dir_all(root.join("integrations"))?;
    fs::write(
        root.join("phux-plugin.toml"),
        "id = 'test.acme'\nname = 'Acme'\nversion = '0.1.0'\nmin_phux_version = '0.0.2'\n",
    )?;
    fs::write(root.join("integrations/acme.toml"), AGENT)?;
    let manifest = root.join("phux-plugin.toml");
    let config = format!("[[plugins]]\nmanifest = {manifest:?}\n");
    fs::write(root.join("config.toml"), config)
}

fn runs(argv: &[&str]) -> TerminalLaunch {
    TerminalLaunch {
        argv: argv.iter().map(|&arg| arg.to_owned()).collect(),
        cwd: Some("/".into()),
        ..TerminalLaunch::default()
    }
}

/// What is started for that, and whether the owner has to agree.
fn next(
    root: &TempDir,
    restore: &RestoreCfg,
    ended: &TerminalLaunch,
    saved: &Saved,
) -> (TerminalLaunch, bool) {
    let config = root.path().join("config.toml");
    let ways = Ways {
        restore,
        shell: ("/opt/fish", false),
        config: &config,
    };
    ways.next(ended, saved)
}

fn talks(provider: &str, id: &str) -> Saved {
    Saved {
        conversation: Some(Conversation {
            provider: provider.to_owned(),
            native_id: id.to_owned(),
            closed: false,
        }),
        ..Saved::default()
    }
}

#[test]
fn an_agent_goes_on_with_its_conversation() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    install(root.path())?;
    let restore = RestoreCfg::default();
    let was = runs(&["/bin/acme", "--go"]);

    let (go, asks) = next(&root, &restore, &was, &talks("acme", "one"));
    assert!(!asks);
    assert_eq!(go.argv, ["/bin/acme", "--go", "--resume", "one"]);
    let env = [("PHUX_ACME_SESSION_ID".to_owned(), "one".to_owned())];
    assert_eq!(go.env, env);
    // What was started is on record by then. It has begun another since.
    let (then, asks) = next(&root, &restore, &go, &talks("acme", "two"));
    assert!(!asks);
    assert_eq!(then.argv, ["/bin/acme", "--go", "--resume", "two"]);

    // One that never said so, and one that nobody knows, wait.
    let (_, asks) = next(&root, &restore, &was, &Saved::default());
    assert!(asks);
    let (_, asks) = next(&root, &restore, &was, &talks("other", "one"));
    assert!(asks);

    // `phux launch` gave it its conversation.
    let given = |plugin: &str| TerminalLaunch {
        restore: Some(
            format!(
                "{{\"plugin_id\":\"{plugin}\",\"integration_id\":\"acme\",\"native_id\":\"three\"}}"
            )
            .into_bytes(),
        ),
        ..was.clone()
    };
    let (go, asks) = next(&root, &restore, &given("test.acme"), &Saved::default());
    assert!(!asks);
    assert_eq!(go.argv.last().map(String::as_str), Some("three"));
    let (_, asks) = next(&root, &restore, &given("other"), &Saved::default());
    assert!(asks);
    Ok(())
}

#[test]
fn only_a_shell_starts_without_a_word() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let restore = RestoreCfg::default();
    let asks = |argv: &[&str]| next(&root, &restore, &runs(argv), &Saved::default()).1;
    assert!(!asks(&[]));
    assert!(!asks(&["/opt/fish", "-l"]));
    assert!(asks(&["/opt/fish", "-c", "rm x"]));
    assert!(asks(&["make"]));
    let with = TerminalLaunch {
        env: vec![("BASH_ENV".to_owned(), "/x".to_owned())],
        ..runs(&["/opt/fish"])
    };
    assert!(next(&root, &restore, &with, &Saved::default()).1);
    let argv = ["fish".to_owned()];
    assert!(is_shell(&argv, ["/opt/fish"].into_iter()));
    assert!(!is_shell(&argv, ["fish"].into_iter()));
    Ok(())
}

fn record() -> ProgramResume {
    ProgramResume {
        argv: vec!["ed".to_owned(), "x".to_owned()],
        cwd: Some("/".into()),
        pid: 7,
        started: 8,
        uid: rustix::process::geteuid().as_raw(),
        time: 9,
        tried: false,
        trusted: true,
        env: vec![
            ("CODEX_HOME".to_owned(), "/c".to_owned()),
            ("LD_PRELOAD".to_owned(), "/l".to_owned()),
        ],
    }
}

fn says(record: ProgramResume) -> Saved {
    Saved {
        program: Some(Box::new(record)),
        ..Saved::default()
    }
}

#[test]
fn an_agent_can_say_in_its_own_report_which_conversation_it_has() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    install(root.path())?;
    let on = RestoreCfg {
        program_resume: true,
        ..RestoreCfg::default()
    };
    let goes_on = |restore: &RestoreCfg, argv: &[&str]| {
        let argv = argv.iter().map(|&arg| arg.to_owned()).collect();
        let report = ProgramResume {
            argv,
            trusted: false,
            ..record()
        };
        next(&root, restore, &runs(&["acme"]), &says(report))
    };
    let said = ["/opt/9/acme", "--resume", "four", "--more"];
    let (go, asks) = goes_on(&on, &said);
    assert!(!asks);
    assert_eq!(go.argv, ["/bin/acme", "--go", "--resume", "four"]);
    assert!(goes_on(&RestoreCfg::default(), &said).1, "it is off");
    // Of another program, and one that names no conversation.
    assert!(goes_on(&on, &["/opt/9/other", "--resume", "four"]).1);
    assert!(goes_on(&on, &["/opt/9/acme", "--more", "four"]).1);
    Ok(())
}

#[test]
fn a_program_that_is_listed_is_tried_once_and_leaves_the_shell() -> std::io::Result<()> {
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    let mut restore = RestoreCfg {
        program_resume: true,
        ..RestoreCfg::default()
    };
    let shell = runs(&[]);
    let (go, _) = next(&root, &restore, &shell, &says(record()));
    assert_eq!(go.argv, shell.argv, "nobody listed it");

    restore.trust = vec![RestoreTrust {
        command: "ed".to_owned(),
    }];
    let (go, asks) = next(&root, &restore, &shell, &says(record()));
    assert!(!asks);
    assert_eq!(go.argv, ["ed", "x"]);
    assert_eq!(go.env, [("CODEX_HOME".to_owned(), "/c".to_owned())]);
    assert_eq!(folder(&go, &Saved::default()), Some("/".into()));
    assert!(then_shell(&go, ("/opt/fish", false)).is_some());

    // The server fell over again before the program said anything.
    let (after, asks) = next(&root, &restore, &go, &says(record()));
    assert!(!asks);
    assert_eq!(after.argv, shell.argv);
    assert_eq!(after.env, []);
    assert!(then_shell(&after, ("/opt/fish", false)).is_none());
    // That one had it said anew.
    let anew = ProgramResume {
        time: 10,
        ..record()
    };
    let (go, _) = next(&root, &restore, &after, &says(anew));
    assert_eq!(go.argv, ["ed", "x"]);

    let other = ProgramResume {
        trusted: false,
        ..record()
    };
    let (go, _) = next(&root, &restore, &shell, &says(other));
    assert_eq!(go.argv, shell.argv);
    Ok(())
}

/// 1.x had it in the launch, and it is tried like any other.
#[test]
fn a_program_that_told_1x_how_is_tried_once() -> std::io::Result<()> {
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    let restore = RestoreCfg {
        program_resume: true,
        trust: vec![RestoreTrust {
            command: "ed".to_owned(),
        }],
        ..RestoreCfg::default()
    };
    let came = TerminalLaunch {
        program_resume: Some(Box::new(record())),
        ..runs(&[])
    };
    let (go, asks) = next(&root, &restore, &came, &Saved::default());
    assert!(!asks);
    assert_eq!(go.argv, ["ed", "x"]);
    let (after, _) = next(&root, &restore, &go, &Saved::default());
    assert_eq!(after.argv, came.argv, "once");

    // What said it since is what counts.
    let since = ProgramResume {
        argv: vec!["ed".to_owned(), "y".to_owned()],
        pid: 10,
        ..record()
    };
    let (go, _) = next(&root, &restore, &came, &says(since));
    assert_eq!(go.argv, ["ed", "y"]);
    Ok(())
}

/// One that was converted has in its options what its last run left.
#[test]
fn as_it_was_made_it_has_nothing_of_a_run() -> Result<(), Box<dyn std::error::Error>> {
    let options = |launch: &TerminalLaunch| -> serde_json::Result<Opaque> {
        let bytes = serde_json::to_vec(&LaunchSpec::Terminal(launch.clone()))?;
        Ok(Opaque {
            format: crate::server::terminal::OPTIONS.into(),
            bytes: bytes.into(),
        })
    };
    let made = runs(&["make", "all"]);
    let left = TerminalLaunch {
        last_cwd: Some("/usr".into()),
        resume: Some(ResumeToken {
            app: "ed".to_owned(),
            token: "x".to_owned(),
        }),
        program_resume: Some(Box::new(record())),
        ..made.clone()
    };
    assert_eq!(folder(&left, &Saved::default()), Some("/usr".into()));
    let was = Saved {
        directory: Some("/gone".to_owned()),
        ..Saved::default()
    };
    let all = [PathBuf::from("/gone"), "/usr".into(), "/".into()];
    assert_eq!(folders(&left, &was), all, "why it can't is told of each");
    let clean = as_made(options(&left)?);
    assert_eq!(clean, options(&made)?);
    let ran = options(&TerminalLaunch {
        program_resume: None,
        ..left.clone()
    })?;
    assert_eq!(has_run(options(&left)?), ran);
    assert_eq!(has_run(ran.clone()), ran);
    let tried = options(&TerminalLaunch {
        program_resume: Some(Box::new(ProgramResume {
            tried: true,
            ..record()
        })),
        ..made
    })?;
    assert_eq!(has_run(tried.clone()), tried);
    assert_eq!(as_made(tried.clone()), tried);
    // One without either, and that of something else, stay to the byte.
    assert_eq!(as_made(clean.clone()), clean);
    let other = Opaque {
        format: "page/1".into(),
        ..options(&left)?
    };
    assert_eq!(as_made(other.clone()), other);
    Ok(())
}

#[test]
fn a_token_starts_only_what_the_config_says() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let mut restore = RestoreCfg::default();
    let saved = Saved {
        token: Some(ResumeToken {
            app: "ed".to_owned(),
            token: "t1".to_owned(),
        }),
        ..Saved::default()
    };
    assert!(next(&root, &restore, &runs(&["ed"]), &saved).1);
    restore.program = vec![RestoreProgram {
        app: "ed".to_owned(),
        command: vec!["ed".to_owned(), RESUME_TOKEN_PLACEHOLDER.to_owned()],
    }];
    let (go, asks) = next(&root, &restore, &runs(&["ed"]), &saved);
    assert!(!asks);
    assert_eq!(go.argv, ["ed", "t1"]);
    Ok(())
}
