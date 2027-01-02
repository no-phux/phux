//! What is to do for a goal, and the store of 1.x that lies beside mail and claims.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Programs, Tested, crosses, makes, says};
use crate::line::Computer;

/// What there is of phux 1.x. Mail and claims are in the same file.
fn old_tasks(store: &Path) -> rusqlite::Result<String> {
    let all = "SELECT group_concat(quote(id) || repo || title || state || revision || updated_at)
               FROM objective";
    rusqlite::Connection::open(store)?.query_row(all, [], |row| row.get(0))
}

/// The store of phux 1.x with a task in it, where the released one looks for it.
fn old_store(here: &Computer) -> Tested<PathBuf> {
    let dir = here.home.path().join("state/phux/work");
    std::fs::create_dir_all(&dir)?;
    let store = dir.join("work-v1.sqlite");
    rusqlite::Connection::open(&store)?.execute_batch(
        "CREATE TABLE objective (id BLOB, repo TEXT, alias_number INTEGER, display_alias TEXT,
             title TEXT, description TEXT, state TEXT, revision INTEGER, created_at TEXT,
             updated_at TEXT, archived INTEGER);
         INSERT INTO objective VALUES (x'01', 'a', 1, 'a/1', 'old', '', 'todo', 1, '1', '1', 0);",
    )?;
    Ok(store)
}

/// A mission as one server wrote it is the same under the other, to the last byte.
#[test]
fn nobodys_mission_is_lost() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let store = old_store(&here)?;
    let old = old_tasks(&store)?;
    let mut server = here.starts(&["--session", "other"])?;
    let pane = makes(&here, "work", &["/bin/cat"])?;
    here.does(&["mission", "new", "Ship it", "-s", "work"])?;
    for title in ["open", "proved", "dropped"] {
        here.does(&["mission", "add", title])?;
    }
    let brief = "two lines,\n\"quoted\" and é";
    here.does(&["mission", "add", "with a brief", "-m", brief])?;
    here.does(&["mission", "say", "half of it", "-t", "1"])?;
    here.does(&["mission", "done", "-t", "2", "--", "echo", "fine"])?;
    here.does(&["mission", "drop", "3"])?;
    let tile: Value =
        serde_json::from_str(&says(&here, &["mission", "board", "-s", "work", "--json"])?)?;
    let tile = format!("@{}", tile["terminal_id"]);
    let board = || says(&here, &["mission", "--json"]);
    let was = board()?;
    for word in ["half of it", "echo", "dropped", "two lines"] {
        assert!(was.contains(word), "{word}: {was}");
    }

    crosses(&here, server.id(), &programs.blood)?;
    here.does(&["send-keys", &pane, "in Blood", "Enter"])?;
    let left = here.phux(&["snapshot", &tile])?;
    assert!(left.err.contains("Your tasks are kept."), "{left:?}");
    // The plugin shows the same there, once it is on.
    let off = here.phux(&["mission", "--json"])?;
    assert!(off.err.contains("plugin_off"), "{off:?}");
    let told = says(&here, &["update", "--after"])?;
    assert!(told.contains("You have a mission in work."), "{told}");
    here.does(&["plugin", "enable", "mission"])?;
    let told = says(&here, &["update", "--after"])?;
    assert!(!told.contains("You have a mission"), "{told}");
    let tasks = |said: &str| -> Tested<Value> {
        let said: Value = serde_json::from_str(said)?;
        Ok(said["missions"].clone())
    };
    assert_eq!(tasks(&board()?)?, tasks(&was)?);
    let new: Value =
        serde_json::from_str(&says(&here, &["mission", "board", "-s", "work", "--json"])?)?;
    let new = format!("@{}", new["terminal_id"]);
    let shown = crate::server::until("the new board", || {
        let said = here.phux(&["snapshot", &new]).ok()?;
        said.out.contains("with a brief").then_some(said.out)
    });
    assert!(shown.contains("Ship it"), "{shown}");
    // Off means off, and the board says so.
    here.does(&["plugin", "disable", "mission"])?;
    crate::server::until("the board says that it is off", || {
        let said = here.phux(&["snapshot", &new]).ok()?;
        said.err
            .contains("`phux plugin enable mission` turns it on")
            .then_some(())
    });
    here.does(&["plugin", "enable", "mission"])?;
    let mail = [
        "mail", "send", "bob", "-m", "hello", "-t", "a", "--as", "ann",
    ];
    here.does(&mail)?;
    here.does(&["claim", "take", "/work", "--as", "ann"])?;
    assert_eq!(old_tasks(&store)?, old);

    crosses(&here, server.id(), &programs.rust)?;
    assert_eq!(board()?, was);
    // That one knows nobody who shows the new board, and lets go of it when asked.
    let away = here.phux(&["snapshot", &new])?;
    assert_ne!(away.code, Some(0), "{away:?}");
    here.does(&["kill", &new, "--yes"])?;
    assert_eq!(board()?, was);
    assert_eq!(old_tasks(&store)?, old);
    assert!(says(&here, &["mail", "read", "--as", "bob"])?.contains("hello"));
    assert!(says(&here, &["claim", "list"])?.contains("/work"));
    // And it goes on there.
    here.does(&["mission", "reopen", "2"])?;
    assert_ne!(board()?, was);
    here.stops()?;
    server.wait()?;
    Ok(())
}
