//! What to run in a new terminal, as Rex says it.

use serde_json::{Map, Value};

use super::terminal::CREATOR;
use crate::host::ApiError;

/// What to run in one new block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Launch {
    /// The program and its arguments; empty for the server's default shell.
    pub(crate) argv: Vec<String>,
    /// The working directory.
    pub(crate) cwd: Option<String>,
    /// The block's label.
    pub(crate) label: Option<String>,
    /// Text typed into the block once it starts.
    pub(crate) initial_input: Option<String>,
}

/// phux makes Terminals only.
pub(crate) fn check_flavor(flavor: Option<&Value>) -> Result<(), ApiError> {
    match flavor {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(name)) if name.starts_with(CREATOR) => Ok(()),
        Some(other) => Err(ApiError::unsupported(&format!("block flavor {other}"))),
    }
}

/// A terminal's options: `command`, `shell`, `cwd`, `initial_input`.
/// `exit` is accepted and ignored: phux removes a pane whose program exits.
pub(crate) fn parse_options(value: Option<&Value>) -> Result<Launch, ApiError> {
    let empty = Map::new();
    let options = match value {
        Some(Value::Object(options)) => options,
        None | Some(Value::Null) => &empty,
        Some(_) => return Err(ApiError::bad_request("options must be a table")),
    };
    let command = command(options.get("command"))?;
    let shell = string(options.get("shell"), "shell")?;
    Ok(Launch {
        argv: argv(command, shell.as_deref()),
        cwd: string(options.get("cwd"), "cwd")?,
        label: None,
        initial_input: string(options.get("initial_input"), "initial_input")?,
    })
}

/// `command` as a list of words; a string is one shell command line.
fn command(value: Option<&Value>) -> Result<Option<Command>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(line)) => Ok(Some(Command::Line(line.clone()))),
        Some(Value::Array(words)) => words
            .iter()
            .map(|word| word.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .map(|words| Some(Command::Words(words)))
            .ok_or_else(|| ApiError::bad_request("command must be a list of strings")),
        Some(_) => Err(ApiError::bad_request("command must be a list of strings")),
    }
}

/// A command as Rex accepts it.
enum Command {
    /// A list: the program and its arguments.
    Words(Vec<String>),
    /// A string: a line for a shell.
    Line(String),
}

/// The argv phux runs. `shell = "none"` runs the words directly; any other
/// named shell runs them as `shell -c LINE`; with no shell the words run
/// directly, as phux runs every argv.
fn argv(command: Option<Command>, shell: Option<&str>) -> Vec<String> {
    let named = shell.filter(|shell| !shell.is_empty() && *shell != "none");
    match (command, named) {
        (None, None) => Vec::new(),
        (None, Some(shell)) => vec![shell.to_owned()],
        (Some(Command::Words(words)), None) => words,
        (Some(Command::Words(words)), Some(shell)) => {
            let line = words.iter().map(|word| quote(word)).collect::<Vec<_>>();
            vec![shell.to_owned(), "-c".to_owned(), line.join(" ")]
        }
        (Some(Command::Line(line)), shell) => {
            vec![shell.unwrap_or("/bin/sh").to_owned(), "-c".to_owned(), line]
        }
    }
}

/// One word quoted for a POSIX shell.
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./=:,+@%".contains(&byte));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

pub(crate) fn string(value: Option<&Value>, name: &str) -> Result<Option<String>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ApiError::bad_request(format!("{name} must be a string"))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn shells_wrap_commands_and_none_runs_them_directly() {
        let launch = |options| parse_options(Some(&options)).unwrap().argv;
        assert_eq!(
            launch(json!({"command": ["echo", "it's"], "shell": "/bin/bash"})),
            ["/bin/bash", "-c", r"echo 'it'\''s'"]
        );
        assert_eq!(launch(json!({"command": ["ls"], "shell": "none"})), ["ls"]);
        assert_eq!(launch(json!({"shell": "/bin/zsh"})), ["/bin/zsh"]);
        assert!(launch(json!({})).is_empty());
    }
}
