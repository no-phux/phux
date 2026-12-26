//! [`BlocksHost`]: Rex's server methods on a 2.0 server.
//!
//! # Ids
//!
//! A script passes them back as it got them:
//!
//! | Rex thing | phux thing | Id |
//! | --- | --- | --- |
//! | session | session | `session:<key>` |
//! | window | tab | `window:<session key>/<tab key>` |
//! | layer | the tab's layout | `layer:<session key>/<tab key>` |
//! | split | a split in that layout | `split:<session key>/<tab key>/p<path>`, a step `0` (before) or `1` (after) at a time from the root |
//! | block | block, of any kind | `block:<number>` |
//!
//! A session may also be named by its name, and a block as `@7` or `7`. A call
//! that names a block but no session is about the block's session.
//!
//! Every block says as `kind` who makes it and as what, such as
//! `phux.terminal/shell`. What a kind can do beyond being placed, named and
//! closed is asked through `block.call`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::host::{ApiError, Args, EventSink, Host, Level, Listen};
use crate::rex::CLIENT_METHODS;
use crate::rex::terminal::PREFIX;

mod change;
mod data;
mod events;
mod ids;
mod line;
mod open;
mod resolve;
mod server;
mod sessions;
mod terminal;
mod view;

use events::Listener;
use line::{Line, internal};

/// A [`Host`] whose server methods run on a 2.0 server, over one connection
/// that is made on first use and again after it broke.
#[derive(Debug)]
pub struct BlocksHost {
    runtime: tokio::runtime::Runtime,
    line: RefCell<Line>,
    listener: Listener,
}

impl BlocksHost {
    /// Nothing is asked of the server yet, so a script that needs none runs
    /// without one.
    ///
    /// # Errors
    ///
    /// `internal` if the async runtime cannot start.
    pub fn deferred(socket: &Path) -> Result<Self, ApiError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        Ok(Self {
            runtime: runtime.map_err(|why| internal(format!("starting a runtime: {why}")))?,
            line: RefCell::new(Line::new(PathBuf::from(socket))),
            listener: Listener::default(),
        })
    }
}

impl Host for BlocksHost {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        if CLIENT_METHODS.contains(&method) {
            let why = format!("{method} needs a phux client");
            return Err(ApiError::new("needs_client", why));
        }
        let mut line = self.line.borrow_mut();
        self.runtime.block_on(dispatch(&mut line, method, args))
    }

    fn listen(&self, listen: &Listen, events: EventSink) -> Result<(), ApiError> {
        let socket = self.line.borrow().socket().to_owned();
        self.listener.start(&socket, listen, events)
    }

    fn log(&self, level: Level, message: &str) {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "[{}] {message}", level.as_str());
    }
}

async fn dispatch(line: &mut Line, method: &str, args: Args) -> Result<Value, ApiError> {
    if let Some(method) = method.strip_prefix(PREFIX) {
        return terminal::call(line, method, args).await;
    }
    let args = &args;
    if let Some(method) = method.strip_prefix(data::PREFIX) {
        return data::call(line, method, args).await;
    }
    match method {
        "server.status" => server::status(line).await,
        "server.version" => Ok(crate::rex::version()),
        "client.list" => server::clients(line, args).await,
        "client.set_label" => server::set_label(args),
        "target.resolve" => resolve::resolve(line, args).await,
        "session.list" => sessions::list(line).await,
        "session.view" => sessions::view(line, args).await,
        "session.attach" => sessions::attach(line, args).await,
        "session.detach" => sessions::detach(line, args).await,
        "session.list_blocks" => sessions::list_blocks(line, args).await,
        "session.describe_block" => sessions::describe_block(line, args).await,
        _ => change(line, method, args).await,
    }
}

/// What opens, changes or closes something.
async fn change(line: &mut Line, method: &str, args: &Args) -> Result<Value, ApiError> {
    match method {
        "session.create" => open::create_session(line, args).await,
        "session.new_window" => open::new_window(line, args).await,
        "session.new_split" => open::new_split(line, args).await,
        "session.new_block" => open::new_block(line, args).await,
        "session.set_label" => change::set_label(line, args).await,
        "session.set_block_label" => change::set_block_label(line, args).await,
        "session.set_window_label" => change::set_window_label(line, args).await,
        "session.swap_blocks" => change::swap(line, args).await,
        "session.move_block" => change::move_block(line, args).await,
        "session.resize_pane" => change::resize_pane(line, args).await,
        "session.destroy" => change::destroy(line, args).await,
        "session.close_window" => change::close_window(line, args).await,
        "block.close" => change::close_block(line, args).await,
        "block.call" => change::call_block(line, args).await,
        _ => Err(ApiError::unsupported(method)),
    }
}
