//! `phux server restore`: another store in the place of a 2.0 server's, when
//! its own is damaged.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::blocks::Runs;
use phux_config::socket::{default_socket_path, is_line_one};
use phux_server::org_store::v2::Error as Store;
use phux_server::server2::{Error, begin_anew, copies, dir_of, restore, restore_old};

use crate::commands::ssh_bootstrap::shell_quote;
use crate::commands::update::handoff::typed_at;

/// What the person asked for. The newest backup, if nothing.
pub(super) struct Wanted {
    pub(super) from: Option<PathBuf>,
    pub(super) empty: bool,
    pub(super) from_1x: bool,
}

/// What takes the store's place.
enum With {
    /// The person named it, or it is the newest.
    Backup {
        copy: PathBuf,
        is_named: bool,
    },
    Nothing,
    Old,
}

/// See the module docs.
pub(super) fn run(socket: Option<PathBuf>, wanted: Wanted, yes: bool, json: bool) -> ExitCode {
    let socket = socket.unwrap_or_else(default_socket_path);
    let with = match with(&socket, wanted) {
        Ok(with) => with,
        Err(why) => return refuse(json, &why),
    };
    let action = match &with {
        With::Backup { copy, .. } => format!(
            "put the server's sessions back as they were on {}",
            made(copy)
        ),
        With::Nothing => "begin with no sessions, which computers linked to this one see as a \
                          new computer"
            .to_owned(),
        With::Old => "put the sessions of phux 1.x in the place of those here".to_owned(),
    };
    if let Err(code) = crate::commands::confirm::confirmed_for(json, yes, &action) {
        return code;
    }
    crate::output::prose_as_json(json, "server restore", || match put(&socket, &with) {
        Ok(said) => {
            for line in said {
                outln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            let of_another = matches!(why, Error::Store(Store::OtherHost(_)));
            error!("server restore: {why}");
            if of_another {
                hint!("name it with `--from` to take it all the same");
            }
            ExitCode::FAILURE
        }
    })
}

fn refuse(json: bool, why: &str) -> ExitCode {
    crate::output::prose_as_json(json, "server restore", || {
        error!("server restore: {why}");
        ExitCode::FAILURE
    })
}

fn with(socket: &Path, wanted: Wanted) -> Result<With, String> {
    if is_line_one(socket) || Runs::at(socket).is_other() {
        return Err(format!(
            "the server at {} is not a 2.0 one, and keeps no backups",
            socket.display()
        ));
    }
    if wanted.empty {
        return Ok(With::Nothing);
    }
    if wanted.from_1x {
        return Ok(With::Old);
    }
    let from = wanted.from;
    let is_named = from.is_some();
    let newest = || copies(&dir_of(socket).ok()?).into_iter().next();
    let copy = from.or_else(newest);
    let with = copy.map(|copy| With::Backup { copy, is_named });
    with.ok_or_else(|| {
        format!(
            "there is no backup; `{} --empty` begins without one",
            command(socket)
        )
    })
}

fn put(socket: &Path, with: &With) -> Result<Vec<String>, Error> {
    let dir = dir_of(socket)?;
    let (kept, said) = match with {
        With::Backup { copy, is_named } => {
            // It may have another name after that.
            let of = made(copy);
            let done = restore(&dir, copy, *is_named)?;
            let mut said = vec![format!("the sessions are back as of {of}")];
            if !done.is_certain {
                said.push(
                    "old notes and links may name other blocks: nobody can say which numbers \
                     were in use"
                        .to_owned(),
                );
            }
            (done.kept, said)
        }
        With::Nothing => (
            begin_anew(&dir)?,
            vec!["the next start begins with no sessions".to_owned()],
        ),
        With::Old => (
            restore_old(&dir)?,
            vec!["the next start begins with the sessions of phux 1.x".to_owned()],
        ),
    };
    let first = kept.first();
    let old = first.map(|old| format!("the store it replaced is now {}", old.display()));
    Ok(said.into_iter().chain(old).collect())
}

/// When a copy was made.
fn made(copy: &Path) -> String {
    let time = copy.metadata().and_then(|file| file.modified()).ok();
    let time = time.and_then(|time| jiff::Timestamp::try_from(time).ok());
    time.map_or_else(
        || format!("an unknown day ({})", copy.display()),
        |time| time.strftime("%Y-%m-%d %H:%M UTC").to_string(),
    )
}

fn command(socket: &Path) -> String {
    let socket = shell_quote(&socket.display().to_string());
    format!("phux server restore --socket {socket}")
}

/// What to do about a store that keeps the server from starting: words to go
/// behind why it did.
pub(super) fn ways_out(why: &Error, socket: &Path) -> Option<String> {
    let backups = match why {
        Error::Store(Store::Damaged { backups, .. }) => backups,
        // That is somebody's whose service starts one too.
        Error::Store(Store::InUse(_)) => {
            let status = typed_at(socket, "status");
            let at = socket.display();
            return Some(format!(
                "A server runs on {at} already; `{status}` tells of it"
            ));
        }
        _ => return None,
    };
    let command = command(socket);
    let back = backups.first().map_or_else(String::new, |copy| {
        format!("`{command}` puts it back as of {}; ", made(copy))
    });
    Some(format!(
        "{back}`{command} --empty` begins with no sessions; the damaged files are kept"
    ))
}
