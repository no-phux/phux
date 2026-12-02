//! Disk edits show up on the next share command. The startup snapshot does not.

use std::path::{Path, PathBuf};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use super::dispatch_local;
use crate::runtime::commands::routing::CommandContext;
use crate::state::{ClientId, SharedState};
use crate::test_support::StateHome;

struct Disk {
    dir: PathBuf,
    root: PathBuf,
    config: PathBuf,
    state: SharedState,
    _home: StateHome,
}

impl Disk {
    fn open() -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("phux-live-dispatch-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("notes");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let home = dir.join("xdg");
        std::fs::create_dir_all(&home).unwrap();
        let home_guard = crate::test_support::hold_state_home(&home);
        let config = dir.join("config.toml");
        let open = share_text(&root, "");
        std::fs::write(&config, &open).unwrap();
        let startup = phux_config::parse_str(&open, Path::new("config.toml"))
            .unwrap()
            .share;
        let state = SharedState::new();
        state.with_mut(|server| {
            let mut env = (*server.config().server_env).clone();
            env.share = startup;
            server.config_mut().server_env = std::sync::Arc::new(env);
            server.clients_mut().set_peer_identity(
                ClientId(1),
                crate::test_support::peer(phux_protocol::policy::TransportType::UnixSocket),
            );
        });
        let door = state.with(|server| server.federation().adopter().share().clone());
        let path = config.clone();
        door.set_config_reader(move || read_share(&path));
        Self {
            dir,
            root,
            config,
            state,
            _home: home_guard,
        }
    }

    fn exclude_secret(&self) {
        std::fs::write(&self.config, share_text(&self.root, "\"secret\"")).unwrap();
    }

    fn command(&self, request: ShareRequest) -> CommandResult {
        let (tx, _rx) = tokio::sync::mpsc::channel(4);
        let ctx = CommandContext::for_test(&self.state, ClientId(1), &tx);
        let command = Command::Share {
            name: "notes".to_owned(),
            request,
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(dispatch_local(&ctx, command, None))
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn share_text(root: &Path, excludes: &str) -> String {
    format!(
        "[share]\nenabled = true\nexcludes = [{excludes}]\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
        root.display()
    )
}

fn read_share(
    path: &Path,
) -> Result<
    (
        phux_config::ShareCfg,
        Vec<phux_config::SatelliteConfigEntry>,
    ),
    String,
> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    phux_config::parse_str(&text, Path::new("config.toml"))
        .map(|config| (config.share, Vec::new()))
        .map_err(|error| error.to_string())
}

fn answer(result: CommandResult) -> ShareAnswer {
    match result {
        CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text).unwrap(),
        other => panic!("{other:?}"),
    }
}

fn write_secret(disk: &Disk) {
    let wrote = disk.command(ShareRequest::Write {
        path: "secret".to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: b"hidden".to_vec(),
        end: true,
        base_rev: None,
    });
    assert!(matches!(wrote, CommandResult::OkWith(_)), "{wrote:?}");
}

#[test]
fn a_disk_exclude_withholds_the_next_read() {
    let read = {
        let disk = Disk::open();
        write_secret(&disk);
        disk.exclude_secret();
        answer(disk.command(ShareRequest::Read {
            path: "secret".to_owned(),
            offset: 0,
            max: 64,
        }))
    };
    assert!(
        matches!(
            read,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        ),
        "{read:?}"
    );
}

#[test]
fn a_disk_exclude_withholds_the_next_ls() {
    let listed = {
        let disk = Disk::open();
        write_secret(&disk);
        disk.exclude_secret();
        answer(disk.command(ShareRequest::Ls {
            prefix: String::new(),
        }))
    };
    let ShareAnswer::Ls { entries, .. } = listed else {
        panic!("{listed:?}");
    };
    let rev = entries
        .iter()
        .find(|entry| entry.name == "secret")
        .map(|entry| entry.rev);
    assert_eq!(rev, Some(0), "{entries:?}");
}

#[test]
fn a_disk_exclude_withholds_the_next_changes() {
    let listed = {
        let disk = Disk::open();
        write_secret(&disk);
        disk.exclude_secret();
        answer(disk.command(ShareRequest::Changes {
            after: 0,
            wait_secs: 0,
            limit: 10,
        }))
    };
    let ShareAnswer::Changes { changes, .. } = listed else {
        panic!("{listed:?}");
    };
    assert!(
        changes.iter().all(|change| change.path != "secret"),
        "{changes:?}"
    );
}
