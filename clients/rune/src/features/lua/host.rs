//! The server the Lua worker sees from the window.
//!
//! The window reaches its server through the client runtime, which speaks
//! no Rex. Until it does, Lua's server calls (`rex.sessions`, `rex.exec`
//! on a pane, ...) fail with `unsupported` and a reason, the way they fail
//! in the terminal client attached over SSH. What the window itself does
//! (splits, focus, tabs, the palette, questions) never reaches this: the
//! worker hands it to the window.

use phux_lua::{ApiError, Args, Host, Level};
use serde_json::Value;

/// Rex's server methods, refused with the reason.
pub(super) struct Window;

impl Host for Window {
    fn call(&self, method: &str, _args: Args) -> Result<Value, ApiError> {
        Err(ApiError::new(
            "unsupported",
            format!(
                "{method}: the desktop app runs Lua without server calls yet; `phux attach` runs them"
            ),
        ))
    }

    /// The worker logs through the window (`Request::Log`), never here.
    fn log(&self, _level: Level, _message: &str) {}
}
