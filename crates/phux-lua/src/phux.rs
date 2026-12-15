//! [`PhuxHost`]: Rex's server methods on a phux server.
//!
//! # Ids
//!
//! Ids are opaque to scripts but round-trip through every method:
//!
//! | Rex thing | phux thing | Id |
//! | --- | --- | --- |
//! | session | session | `session:<durable key>` (`session:<name>` from a server without keys) |
//! | window | arrangement group (a tab) | `window:<session key>/<group id, 32 hex digits>` |
//! | layer | the window's tiled layout | `layer:<session key>/<group id>` |
//! | split | a split in the group's tree | `split:<session key>/<group id>/p<path>`, the path a run of `0` (before) and `1` (after) steps from the root |
//! | block | Terminal | `block:<id>` (`block:<host>/@<id>` on a satellite) |
//!
//! A session id may also be the session's name, and a block id `@7` or `7`.
//! A call that names a block but no session acts in the block's session.
//!
//! # What phux can't do
//!
//! Focus, zoom, floating layers and which window shows are client-local
//! in phux (`docs/organization.md`; ADR-0049 forbids headless focus
//! edits), so [`CLIENT_METHODS`] answer `needs_client` here: a host with a
//! client handles them first. Methods phux has no equivalent of answer
//! `unsupported`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::host::{ApiError, Args, EventSink, Host, Level, Listen};

mod args;
mod conn;
mod dirs;
mod edits;
mod errors;
mod events;
pub(crate) mod ids;
mod layout;
mod resolve;
mod server;
mod sessions;
mod spawn;
mod terminal;
mod view;

use conn::Ctx;

/// Methods that act on a client's view (focus, zoom, layers, undo), which
/// only a host with a client can perform.
pub const CLIENT_METHODS: &[&str] = &[
    "session.focus_block",
    "session.focus_direction",
    "session.focus_next_pane",
    "session.focus_previous_pane",
    "session.focus_window",
    "session.focus_next_window",
    "session.focus_previous_window",
    "session.zoom_block",
    "session.new_layer",
    "session.float_block",
    "session.close_layer",
    "session.resize_layer",
    "session.raise_layer",
    "session.lower_layer",
    "session.set_layer_state",
    "client.undo_close",
];

/// The socket of the phux server this user runs: `$PHUX_SOCKET`, else the
/// profile's default.
#[must_use]
#[allow(
    clippy::unnecessary_wraps,
    reason = "a host without a default server answers None"
)]
pub fn default_socket() -> Option<PathBuf> {
    Some(phux_config::socket::default_socket_path())
}

/// A [`Host`] whose server methods run on a phux server, over one
/// connection that is reopened when it breaks.
#[derive(Debug)]
pub struct PhuxHost {
    runtime: tokio::runtime::Runtime,
    ctx: RefCell<Ctx>,
    listener: events::Listener,
}

impl PhuxHost {
    /// Connects to the server at `socket`.
    ///
    /// # Errors
    ///
    /// `internal` when no server answers there.
    pub fn connect(socket: &Path) -> Result<Self, ApiError> {
        let host = Self::deferred(socket)?;
        host.runtime.block_on(host.ctx.borrow_mut().conn())?;
        Ok(host)
    }

    /// Connect on first server use so local scripts can run offline.
    ///
    /// # Errors
    ///
    /// `internal` if the async runtime cannot start.
    pub fn deferred(socket: &Path) -> Result<Self, ApiError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| errors::internal(format!("starting a runtime: {error}")))?;
        Ok(Self {
            runtime,
            ctx: RefCell::new(Ctx::new(socket.to_path_buf())),
            listener: events::Listener::default(),
        })
    }

    /// The canonical id of the session that holds `block_id`.
    #[must_use]
    pub fn session_of_block(&self, block_id: &str) -> Option<String> {
        let mut ctx = self.ctx.borrow_mut();
        let snapshot = self.runtime.block_on(ctx.snapshot()).ok()?;
        let block = conn::find_block(&snapshot, block_id).ok()?;
        conn::session_of(&snapshot, block).map(ids::session_id)
    }
}

impl Host for PhuxHost {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        if CLIENT_METHODS.contains(&method) {
            return Err(ApiError::new(
                "needs_client",
                format!("{method} needs a phux client"),
            ));
        }
        let mut ctx = self.ctx.borrow_mut();
        self.runtime.block_on(dispatch(&mut ctx, method, args))
    }

    fn listen(&self, listen: &Listen, events: EventSink) -> Result<(), ApiError> {
        let mut ctx = self.ctx.borrow_mut();
        self.runtime.block_on(ctx.conn())?;
        self.listener.start(ctx.socket(), listen, events)
    }

    fn log(&self, level: Level, message: &str) {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "[{}] {message}", level.as_str());
    }
}

/// Runs one server method.
async fn dispatch(ctx: &mut Ctx, method: &str, args: Args) -> Result<Value, ApiError> {
    if let Some(block_method) = method.strip_prefix(terminal::PREFIX) {
        return terminal::call(ctx, block_method, args).await;
    }
    match method {
        "server.status" => server::status(ctx).await,
        "server.version" => Ok(server::version()),
        "client.list" => server::list(&args),
        "client.set_label" => server::set_label(&args),
        "target.resolve" => resolve::resolve(ctx, &args).await,
        "block.close" => edits::close_block(ctx, &args).await,
        "session.list" => sessions::list(ctx).await,
        _ if method.starts_with("session.") => session(ctx, method, &args).await,
        _ => Err(ApiError::unsupported(method)),
    }
}

/// Runs one `session.*` method.
async fn session(ctx: &mut Ctx, method: &str, args: &Args) -> Result<Value, ApiError> {
    match method {
        "session.view" => sessions::view(ctx, args).await,
        "session.attach" => sessions::attach(ctx, args).await,
        "session.detach" => sessions::detach(ctx, args).await,
        "session.list_blocks" => sessions::list_blocks(ctx, args).await,
        "session.describe_block" => sessions::describe_block(ctx, args).await,
        "session.create" => spawn::create_session(ctx, args).await,
        "session.destroy" => edits::destroy(ctx, args).await,
        "session.set_label" => edits::set_label(ctx, args).await,
        "session.set_block_label" => edits::set_block_label(ctx, args).await,
        "session.set_window_label" => edits::set_window_label(ctx, args).await,
        "session.close_window" => edits::close_window(ctx, args).await,
        "session.new_window" => spawn::new_window(ctx, args).await,
        "session.new_split" => spawn::new_split(ctx, args).await,
        "session.new_block" => spawn::new_block(ctx, args).await,
        "session.swap_blocks" => edits::swap(ctx, args).await,
        "session.move_block" => edits::move_block(ctx, args).await,
        "session.resize_pane" => edits::resize_pane(ctx, args).await,
        _ => Err(ApiError::unsupported(method)),
    }
}

#[cfg(test)]
mod tests;
