//! The pane this process runs in, and who it speaks as
//! ([`phux_client::own_pane`]), with any doubt said once on stderr.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once, PoisonError};

use phux_client::own_pane::{Caller, OwnPane, Refused};

use crate::commands::json_err::Refusal;

/// The pane of the server at `socket` this process runs in, asked once per
/// process: a verb may need it twice, and a poll every tick.
pub(crate) fn own_pane_on(socket: &Path) -> OwnPane {
    static ASKED: Mutex<Vec<(PathBuf, OwnPane)>> = Mutex::new(Vec::new());
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, own)) = asked.iter().find(|(at, _)| at == socket) {
        return own.clone();
    }
    let own = phux_client::own_pane::resolve(socket);
    asked.push((socket.to_owned(), own.clone()));
    own
}

/// The pane a verb that names none acts on ([`OwnPane::target`]).
pub(crate) fn own_terminal_id_on(socket: &Path) -> Option<u32> {
    let own = own_pane_on(socket);
    let target = own.target();
    match (own.doubt(), target) {
        (Some(doubt), None) => warn_once(format_args!(
            "{doubt}; acting as if outside a pane. Name the pane to use it anyway"
        )),
        (Some(doubt), Some(id)) if !doubt.disproved() => {
            warn_once(format_args!("{doubt}; acting on @{id}"));
        }
        _ => {}
    }
    target
}

/// [`own_terminal_id_on`] the server this process's environment selects.
pub(crate) fn own_terminal_id() -> Option<u32> {
    own_terminal_id_on(&phux_config::socket::default_socket_path())
}

/// Who this process speaks as in mail, claims and decisions.
pub(crate) fn caller(explicit: Option<&str>) -> Caller {
    Caller::new(explicit, || {
        own_pane_on(&phux_config::socket::default_socket_path())
    })
}

/// The address of [`caller`], or of what [`Caller::checked`] leaves of it.
pub(crate) fn caller_address(caller: Result<Caller, Refused>) -> Result<String, Refusal> {
    let caller = caller.map_err(|refused| {
        let Refused { refusal, exit } = refused;
        Refusal::new(refusal.code, refusal.message, &refusal.remedy, exit)
    })?;
    if let Some(note) = caller.note() {
        warn_once(format_args!(
            "{note}. Pass --as or set {} to say who you are",
            phux_work::ADDRESS_ENV
        ));
    }
    Ok(caller.address)
}

fn warn_once(args: std::fmt::Arguments<'_>) {
    static WARNED: Once = Once::new();
    WARNED.call_once(|| warn!("{args}"));
}
