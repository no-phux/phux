//! What a terminal's methods take and answer: `com.superlogical.terminal.*`.

use base64::Engine as _;
use phux_client::attach::input::StdinParser;
use phux_client::snapshot::{
    SCREEN_FORMAT_HTML, SCREEN_FORMAT_NONE, SCREEN_FORMAT_UNWRAP, SCREEN_FORMAT_VT, ScreenState,
};
use phux_protocol::input::InputEvent;
use serde_json::{Map, Value, json};

use super::args;
use crate::host::{ApiError, Args};

/// What Rex calls whoever makes terminals, and the kind it makes.
pub(crate) const CREATOR: &str = "com.superlogical.terminal";

/// Whether a flavor is one of a terminal: `CREATOR.shell` as Rex says it, or
/// `CREATOR/shell`. Another creator's name may begin the same.
pub(crate) fn makes(flavor: &str) -> bool {
    let Some(rest) = flavor.strip_prefix(CREATOR) else {
        return false;
    };
    rest.is_empty() || rest.starts_with('/') || (rest.starts_with('.') && !rest.contains('/'))
}
pub(crate) const FLAVOR: &str = "com.superlogical.terminal.shell";
/// The prefix of a terminal block method.
pub(crate) const PREFIX: &str = "com.superlogical.terminal.";

/// What typing `text` is: `\r` is Enter, and escape sequences are keys.
pub(crate) fn events_of(text: &str) -> Vec<InputEvent> {
    let mut parser = StdinParser::default();
    let mut events = parser.feed(text.as_bytes());
    events.extend(parser.flush());
    events
}

/// A `format` request's rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Html,
    Vt,
}

impl Format {
    fn parse(word: Option<&str>) -> Result<Self, ApiError> {
        match word {
            None | Some("text" | "plain") => Ok(Self::Text),
            Some("html") => Ok(Self::Html),
            Some("vt") => Ok(Self::Vt),
            Some(other) => Err(ApiError::bad_request(format!(
                "unknown format {other:?}, want \"text\", \"html\", or \"vt\""
            ))),
        }
    }

    const fn wire(self, unwrap: bool) -> u8 {
        let base = match self {
            Self::Text => return SCREEN_FORMAT_NONE,
            Self::Html => SCREEN_FORMAT_HTML,
            Self::Vt => SCREEN_FORMAT_VT,
        };
        if unwrap {
            base | SCREEN_FORMAT_UNWRAP
        } else {
            base
        }
    }
}

/// What a `format` call asks for: the screen and its scrollback. phux trims
/// every line, so `trim` changes nothing; the `extra_*` options are not offered.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reading {
    format: Format,
    unwrap: bool,
    /// 0 for all of it.
    max_bytes: usize,
}

impl Reading {
    pub(crate) fn of(args: &Args) -> Result<Self, ApiError> {
        let max_bytes = args::integer(args, "max_bytes")?.unwrap_or(0);
        if max_bytes < 0 {
            return Err(ApiError::bad_request("max_bytes must not be negative"));
        }
        Ok(Self {
            format: Format::parse(args::optional(args, "format")?)?,
            unwrap: args::flag(args, "unwrap")?,
            max_bytes: usize::try_from(max_bytes).unwrap_or(usize::MAX),
        })
    }

    /// The rendering to ask the server for.
    pub(crate) const fn wire(self) -> u8 {
        self.format.wire(self.unwrap)
    }

    pub(crate) fn answer(self, screen: ScreenState) -> Result<Value, ApiError> {
        let content = render(screen, self.format, self.unwrap)?;
        Ok(limit(content, self.max_bytes))
    }
}

/// The capture as `format` asks.
fn render(screen: ScreenState, format: Format, unwrap: bool) -> Result<String, ApiError> {
    if format == Format::Text {
        let screen = phux_client::snapshot::project(screen, unwrap, None);
        let mut lines = screen.scrollback;
        lines.extend(screen.lines);
        return Ok(lines.join("\n"));
    }
    let rendered = screen.rendered.ok_or_else(|| {
        ApiError::unsupported(&format!(
            "this format ({})",
            screen
                .rendered_error
                .unwrap_or_else(|| "no rendering".to_owned())
        ))
    })?;
    if format == Format::Html {
        return Ok(rendered.data);
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(rendered.data)
        .map_err(|err| ApiError::new("internal", format!("malformed VT capture: {err}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `content`, cut to `max_bytes` when that is set. phux has no `blob_read`
/// for the rest, so a cut reply has `eof` false and no `id`.
fn limit(mut content: String, max_bytes: usize) -> Value {
    if max_bytes == 0 {
        return json!({ "content": content });
    }
    let total = content.len();
    let mut end = max_bytes.min(total);
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    content.truncate(end);
    json!({ "content": content, "total": total, "eof": end == total })
}

/// The program in front in a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Foreground {
    pub(crate) name: String,
    /// That is the shell the terminal was started with.
    pub(crate) is_pane_shell: bool,
}

/// `process`: the foreground process and its directory, and how the program
/// exited. phux knows no pids or users.
pub(crate) fn process(
    foreground: Option<Foreground>,
    cwd: Option<String>,
    exit: Option<i32>,
) -> Value {
    let mut out = Map::new();
    out.insert("last_exit".into(), exit.map_or(Value::Null, last_exit));
    if let Some(program) = foreground {
        let mut named = Map::new();
        named.insert("name".into(), program.name.into());
        if let Some(cwd) = cwd {
            named.insert("cwd".into(), cwd.into());
        }
        if program.is_pane_shell {
            out.insert("child".into(), Value::Object(named.clone()));
        }
        out.insert("foreground".into(), Value::Object(named));
    }
    if let Some(home) = std::env::var_os("HOME") {
        out.insert("home".into(), home.to_string_lossy().into_owned().into());
    }
    Value::Object(out)
}

fn last_exit(code: i32) -> Value {
    if code == 0 {
        return json!({ "exit_code": 0 });
    }
    json!({ "exit_code": code, "error": format!("exit status {code}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flavor_of_another_creator_is_no_terminal() {
        for one in ["", ".shell", "/shell"] {
            assert!(makes(&format!("{CREATOR}{one}")), "{one}");
        }
        for other in ["box/shell", ".app/x", "box"] {
            assert!(!makes(&format!("{CREATOR}{other}")), "{other}");
        }
    }

    #[test]
    fn formats_parse_with_plain_as_text() {
        assert_eq!(Format::parse(None), Ok(Format::Text));
        assert_eq!(Format::parse(Some("plain")), Ok(Format::Text));
        assert_eq!(Format::parse(Some("vt")), Ok(Format::Vt));
        assert!(Format::parse(Some("pdf")).is_err());
        assert_eq!(Format::Text.wire(true), SCREEN_FORMAT_NONE);
        assert_eq!(
            Format::Html.wire(true),
            SCREEN_FORMAT_HTML | SCREEN_FORMAT_UNWRAP
        );
    }

    #[test]
    fn limit_cuts_on_a_character_boundary() {
        assert_eq!(limit("héllo".into(), 0), json!({"content": "héllo"}));
        assert_eq!(
            limit("héllo".into(), 2),
            json!({"content": "h", "total": 6, "eof": false})
        );
        assert_eq!(
            limit("hi".into(), 10),
            json!({"content": "hi", "total": 2, "eof": true})
        );
    }

    #[test]
    fn a_text_capture_is_scrollback_then_screen() {
        let screen = ScreenState {
            lines: vec!["$ ls".into(), String::new()],
            scrollback: vec!["old".into()],
            ..ScreenState::default()
        };
        assert_eq!(
            render(screen, Format::Text, false),
            Ok("old\n$ ls\n".into())
        );
    }
}
