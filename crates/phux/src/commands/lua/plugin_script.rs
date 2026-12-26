//! `phux lua script`: a plugin's `[[lua.scripts]]` event script, run as the
//! server's `[[startup]]` sidecar.
//!
//! The server already gives the process its plugin folder as the working
//! directory, `PHUX_SOCKET`, and a log file for stdout and stderr; it
//! restarts the process when it exits. This runs the script against that
//! server, hearing every session, with only the capabilities the manifest
//! granted and the plugin budget for each handler, until the script stops.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use phux_lua::{
    ApiError, Args, Budget, Capabilities, EventSink, Grant, Host, Kind, Level, Listen, Options,
    Runtime,
};
use serde_json::Value;

/// Lua 5.1's `print` writes to a buffered stdout, which is a log file here:
/// lines would wait until the script exits. This one stamps each line with
/// the UTC time, as rexd's log does, and writes it out at once.
const PRINT: &str = r##"
local date, flush, select, tostring, write = os.date, io.flush, select, tostring, io.write
function print(...)
  write(date("!%Y-%m-%dT%H:%M:%SZ "))
  for i = 1, select("#", ...) do
    if i > 1 then write("\t") end
    write(tostring((select(i, ...))))
  end
  write("\n")
  flush()
end
"##;

/// Run the script until it stops; the exit code is the script's.
pub(super) fn run(path: &Path, capabilities: Option<&str>, socket: Option<PathBuf>) -> ExitCode {
    match run_inner(path, capabilities, socket) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(message) => {
            log(Level::Error, &message);
            ExitCode::FAILURE
        }
    }
}

fn run_inner(
    path: &Path,
    capabilities: Option<&str>,
    socket: Option<PathBuf>,
) -> Result<i32, String> {
    let root = std::env::current_dir().map_err(|e| format!("the plugin folder: {e}"))?;
    let capabilities = granted(capabilities, &root)?;
    let socket = socket
        .or_else(phux_lua::default_socket)
        .ok_or_else(|| "no phux server socket".to_owned())?;
    let server =
        connected(&socket).map_err(|e| format!("connecting to {}: {e}", socket.display()))?;
    let own = std::env::var("PHUX_PLUGIN_ID").unwrap_or_default();
    let own = (!capabilities.is_all()).then(|| format!("{own}/"));
    let host = PluginHost { server, own };
    let options = Options {
        listen_all: true,
        rex_bin: phux_lua::shim::install(),
        capabilities,
        budget: Budget::PLUGIN,
        ..Options::default()
    };
    let runtime = Runtime::new(Kind::Script, Rc::new(host), options).map_err(|e| e.to_string())?;
    let prelude = runtime.run_script_str("print", PRINT);
    if let Some(error) = prelude.error {
        return Err(error);
    }
    log(Level::Info, &format!("running {}", path.display()));
    let end = runtime.run_script_file(path);
    match &end.error {
        Some(error) => log(Level::Error, error),
        None => log(Level::Info, &format!("stopped with code {}", end.code)),
    }
    Ok(end.code)
}

/// The server, once it has answered: a script without one has nothing to do,
/// and is started again.
fn connected(socket: &Path) -> Result<Rc<dyn Host>, ApiError> {
    let server = super::server(socket)?;
    server.call("server.status", Args::new())?;
    Ok(server)
}

/// The manifest's grant, plus reading the plugin's own folder, which the
/// script runs in: its modules and data files are part of it.
fn granted(json: Option<&str>, plugin_root: &Path) -> Result<Capabilities, String> {
    let mut capabilities = match json {
        Some(json) => serde_json::from_str::<Capabilities>(json)
            .map_err(|e| format!("--capabilities: {e}"))?,
        None => Capabilities::NONE,
    };
    if let Grant::Only(paths) = &mut capabilities.read {
        paths.push(plugin_root.to_path_buf());
    }
    Ok(capabilities)
}

/// The server. No client and no configuration actions: an event script reacts, it is not pressed.
struct PluginHost {
    server: Rc<dyn Host>,
    /// How the keys of its values begin. None when it may use everyone's.
    own: Option<String>,
}

impl Host for PluginHost {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        if let (Some(own), true) = (&self.own, method.starts_with("phux.data.")) {
            only_own(own, method, &args)?;
        }
        self.server.call(method, args)
    }

    fn listen(&self, listen: &Listen, events: EventSink) -> Result<(), ApiError> {
        let events = match &self.own {
            Some(own) => events.with_values(own),
            None => events,
        };
        self.server.listen(listen, events)
    }

    fn log(&self, level: Level, message: &str) {
        log(level, message);
    }
}

/// A script without every grant neither reads nor changes the values of others.
fn only_own(own: &str, method: &str, args: &Args) -> Result<(), ApiError> {
    // The one that the method reads: another beside it says nothing.
    let field = if method == "phux.data.list" {
        "prefix"
    } else {
        "key"
    };
    let named = args.get(field).and_then(Value::as_str);
    if named.is_some_and(|key| key.starts_with(own)) {
        return Ok(());
    }
    let why = format!("without every grant, its {field} has to begin with {own:?}");
    Err(ApiError::new("permission_denied", why))
}

/// One stamped line on stderr, which the server sends to the script's log.
fn log(level: Level, message: &str) {
    let now = jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ");
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{now} [{}] {message}", level.as_str());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_may_read_its_own_folder_and_nothing_else_by_default() {
        let root = Path::new("/plugins/acme");
        let none = granted(None, root).unwrap();
        assert_eq!(none.read, Grant::Only(vec![root.to_path_buf()]));
        assert_eq!(none.exec, Grant::NONE);
        assert_eq!(none.write, Grant::NONE);
        assert!(!none.network);

        let some = granted(
            Some(r#"{"exec":["say"],"read":["~/notes"],"write":false,"network":true}"#),
            root,
        )
        .unwrap();
        assert_eq!(some.exec, Grant::Only(vec!["say".to_owned()]));
        assert_eq!(
            some.read,
            Grant::Only(vec![PathBuf::from("~/notes"), root.to_path_buf()])
        );
        assert!(some.network);

        let all = granted(
            Some(r#"{"exec":true,"read":true,"write":true,"network":true}"#),
            root,
        );
        assert!(all.unwrap().is_all());
    }

    #[test]
    fn a_bad_grant_is_an_error_not_a_wider_one() {
        let error = granted(Some(r#"{"exec":"yes"}"#), Path::new("/p")).unwrap_err();
        assert!(error.starts_with("--capabilities:"), "{error}");
    }
}
