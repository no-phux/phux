//! Live `[share]` reads. A command and a scan tick see a config edit with
//! no restart, and a moved root is not served from the previous store.

use std::sync::{Arc, Mutex};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::CommandResult;

fn door_over(body: &Arc<Mutex<String>>) -> crate::hub::adopt::share::ShareDoor {
    let door = crate::hub::adopt::share::ShareDoor::default();
    let body = Arc::clone(body);
    door.set_config_reader(move || {
        let text = body
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let config = phux_config::parse_str(&text, std::path::Path::new("config.toml"))
            .map_err(|error| error.to_string())?;
        Ok((config.share, Vec::new()))
    });
    door
}

fn decoded(result: CommandResult) -> ShareAnswer {
    match result {
        CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) => {
            serde_json::from_str(&text).unwrap()
        }
        other => panic!("{other:?}"),
    }
}

fn read_of(
    door: &crate::hub::adopt::share::ShareDoor,
    state: &std::path::Path,
    path: &str,
) -> CommandResult {
    super::share_with_door(
        door,
        state,
        "notes",
        ShareRequest::Read {
            path: path.to_owned(),
            offset: 0,
            max: 64,
        },
        "live",
    )
}

#[test]
fn an_edited_exclude_is_withheld_on_the_next_read_ls_and_changes() {
    let dir = std::env::temp_dir().join(format!("phux-live-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("notes");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let state = dir.join("state");
    let open = format!(
        "[share]\nenabled = true\nexcludes = []\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
        root.display()
    );
    let closed = format!(
        "[share]\nenabled = true\nexcludes = [\"secret\"]\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
        root.display()
    );
    let body = Arc::new(Mutex::new(open));
    let door = door_over(&body);
    let wrote = super::share_with_door(
        &door,
        &state,
        "notes",
        ShareRequest::Write {
            path: "secret".to_owned(),
            if_absent: false,
            idempotency_key: None,
            upload_id: None,
            offset: 0,
            data: b"hidden".to_vec(),
            end: true,
            base_rev: None,
        },
        "live",
    );
    assert!(matches!(wrote, CommandResult::OkWith(_)), "{wrote:?}");
    *body.lock().unwrap() = closed;
    let answer = decoded(read_of(&door, &state, "secret"));
    assert!(
        matches!(
            answer,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        ),
        "{answer:?}"
    );
    let listed = decoded(super::share_with_door(
        &door,
        &state,
        "notes",
        ShareRequest::Ls {
            prefix: String::new(),
        },
        "live",
    ));
    let ShareAnswer::Ls { entries, .. } = listed else {
        panic!("{listed:?}");
    };
    let rev = entries
        .iter()
        .find(|entry| entry.name == "secret")
        .map(|entry| entry.rev);
    assert_eq!(rev, Some(0), "{entries:?}");
    assert_changes_omit(&body, &state);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_changes_omit(body: &Arc<Mutex<String>>, state: &std::path::Path) {
    let cancel = tokio_util::sync::CancellationToken::new();
    let changes = super::follow_reading(
        std::sync::Arc::new({
            let body = Arc::clone(body);
            move || {
                let text = body
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                phux_config::parse_str(&text, std::path::Path::new("config.toml"))
                    .map(|config| config.share)
                    .map_err(|error| error.to_string())
            }
        }),
        state,
        "notes",
        ShareRequest::Changes {
            after: 0,
            wait_secs: 0,
            limit: 10,
        },
        &cancel,
        (true, "live", &[]),
    );
    let changes = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(changes);
    let answer = decoded(changes);
    let ShareAnswer::Changes { changes, .. } = answer else {
        panic!("{answer:?}");
    };
    assert!(
        changes.iter().all(|change| change.path != "secret"),
        "{changes:?}"
    );
}

#[test]
fn a_moved_root_is_not_served_from_the_old_store() {
    let dir = std::env::temp_dir().join(format!("phux-live-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let first = dir.join("a");
    let second = dir.join("b");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(first.join("note"), b"old").unwrap();
    std::fs::write(second.join("note"), b"new").unwrap();
    let state = dir.join("state");
    let cfg_for = |root: &std::path::Path| phux_config::ShareCfg {
        enabled: true,
        entries: vec![phux_config::ShareEntry {
            name: "notes".to_owned(),
            path: root.display().to_string(),
            joined: phux_config::JoinedAccess::Rw,
            exclude: Vec::new(),
        }],
        ..phux_config::ShareCfg::default()
    };
    let opened = super::open_and_read(
        None,
        &cfg_for(&first),
        &state,
        "notes",
        super::journal::FeedLens::owner(),
        0,
        1,
    )
    .unwrap()
    .0;
    let again = super::open_and_read(
        Some(opened),
        &cfg_for(&second),
        &state,
        "notes",
        super::journal::FeedLens::owner(),
        0,
        1,
    )
    .unwrap()
    .0;
    assert_eq!(again.root_path(), &second.canonicalize().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}
