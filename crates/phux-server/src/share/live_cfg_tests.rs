//! Live `[share]` reads. A command and a scan tick see a config edit with
//! no restart, and a moved root is not served from the previous store.

use std::sync::{Arc, Mutex};

use phux_protocol::share::{ShareAnswer, ShareCode};
use phux_protocol::wire::frame::CommandResult;

use super::test_fix::{answer, ls, read, write};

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

fn read_of(
    door: &crate::hub::adopt::share::ShareDoor,
    state: &std::path::Path,
    path: &str,
) -> CommandResult {
    super::share_with_door(door, state, "notes", read(path), "live")
}

#[test]
fn an_edited_exclude_is_withheld_on_the_next_read_ls_and_changes() {
    let scratch = crate::test_support::share_test_scratch();
    let dir = scratch.path();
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
    let wrote = super::share_with_door(&door, &state, "notes", write("secret", b"hidden"), "live");
    let wrote = answer(wrote);
    assert!(
        matches!(wrote, ShareAnswer::Write { staged: false, .. }),
        "{wrote:?}"
    );
    *body.lock().unwrap() = closed;
    let hidden = answer(read_of(&door, &state, "secret"));
    assert!(
        matches!(
            hidden,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        ),
        "{hidden:?}"
    );
    let listed = answer(super::share_with_door(
        &door,
        &state,
        "notes",
        ls(""),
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
        super::test_fix::changes(0, 0, 10),
        &cancel,
        (true, "live", &[]),
    );
    let changes = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(changes);
    let answer = answer(changes);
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
    let scratch = crate::test_support::share_test_scratch();
    let dir = scratch.path();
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
}
