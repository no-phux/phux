//! What the runtime needs from the program that runs it.
//!
//! The runtime turns `rex.*` calls into [`Host`] calls in Rex's own
//! vocabulary: server methods such as `session.view`, client actions such as
//! `pane.zoom`, and prompts. A host maps them onto phux. The terminal UI and
//! Rune are hosts with a client, so they can focus, zoom, and float panes for
//! the person who pressed the key; `phux lua do` is a host without one.

use std::fmt;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use serde_json::{Map, Value};

/// JSON arguments of a call.
pub type Args = Map<String, Value>;

/// Where a piece of Lua work came from, as `ctx.origin` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A key binding.
    Key,
    /// The command palette.
    Palette,
    /// The command line.
    Cli,
    /// An API call.
    Api,
    /// A script run with `phux lua do`.
    Script,
    /// A timer from `rex.after` or `rex.every`.
    Timer,
    /// An event handler from `rex.on`.
    Event,
}

impl Origin {
    /// The word Rex uses for this origin.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Palette => "palette",
            Self::Cli => "cli",
            Self::Api => "api",
            Self::Script => "script",
            Self::Timer => "timer",
            Self::Event => "event",
        }
    }

    /// Parses Rex's word for an origin.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "key" => Self::Key,
            "palette" => Self::Palette,
            "cli" => Self::Cli,
            "api" => Self::Api,
            "script" => Self::Script,
            "timer" => Self::Timer,
            "event" => Self::Event,
            _ => return None,
        })
    }
}

/// What a piece of Lua work applies to: the `ctx` table an action receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    /// The session the work applies to.
    pub session_id: Option<String>,
    /// The block (pane) the work applies to, usually the focused one.
    pub block_id: Option<String>,
    /// The client that asked for the work.
    pub client_id: Option<String>,
    /// How the work was started.
    pub origin: Origin,
    /// The label of the other server the block lives on, if any.
    pub server: Option<String>,
}

impl Scope {
    /// A scope with only an origin.
    #[must_use]
    pub const fn new(origin: Origin) -> Self {
        Self {
            session_id: None,
            block_id: None,
            client_id: None,
            origin,
            server: None,
        }
    }
}

/// A failed call: the `nil, err` a Lua caller sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    /// A stable code, such as `not_found` or `bad_request`.
    pub code: String,
    /// A sentence that says what went wrong.
    pub message: String,
}

impl ApiError {
    /// An error with a code and a message.
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// `bad_request` with a message.
    #[must_use]
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new("bad_request", message)
    }

    /// `not_found` with a message.
    #[must_use]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", message)
    }

    /// `unsupported`: phux has no equivalent of this method.
    #[must_use]
    pub fn unsupported(what: &str) -> Self {
        Self::new("unsupported", format!("{what} is not supported on phux"))
    }

    /// `no_client`: the work needs a client and none is available.
    #[must_use]
    pub fn no_client(what: &str) -> Self {
        Self::new(
            "no_client",
            format!("{what} needs a phux client, and none ran this"),
        )
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code={})", self.message, self.code)
    }
}

impl std::error::Error for ApiError {}

/// An item in a [`Prompt::Pick`] list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickItem {
    /// What the pick returns for the item.
    pub id: String,
    /// The main text.
    pub title: String,
    /// A second, quieter line.
    pub subtitle: Option<String>,
    /// An icon name.
    pub icon: Option<String>,
    /// Short text at the far end of the row.
    pub detail: Option<String>,
    /// Starts ticked, with `multiple`.
    pub selected: bool,
}

/// The fields `rex.ui.input` and `rex.ui.pick` share.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptText {
    /// Names the question.
    pub title: String,
    /// The hint shown while the field is empty.
    pub placeholder: Option<String>,
    /// The text the field starts with.
    pub value: Option<String>,
    /// The label of the row that submits.
    pub confirm: Option<String>,
    /// Seconds to wait for an answer.
    pub timeout: f64,
}

/// A question for the person, from `rex.ui.input` or `rex.ui.pick`.
#[derive(Debug, Clone, PartialEq)]
pub enum Prompt {
    /// A line of text.
    Input(PromptText),
    /// A choice from a list.
    Pick {
        /// Title, filter field and timeout.
        text: PromptText,
        /// The list, in order.
        items: Vec<PickItem>,
        /// Whether several items can be ticked.
        multiple: bool,
        /// Whether typed text is an answer too.
        allow_other: bool,
    },
}

/// The answer to a [`Prompt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The text typed into an input prompt.
    Text(String),
    /// The id of the item picked.
    Id(String),
    /// The ids ticked, in the order of the items.
    Ids(Vec<String>),
    /// Typed text accepted by `allow_other`.
    Other(String),
    /// No answer, with Rex's reason word and, for `failed`, a detail.
    None {
        /// `cancelled`, `timeout`, `no_client`, `unsupported`, `busy`, or `failed`.
        reason: String,
        /// Says what failed, for `failed`.
        detail: Option<String>,
    },
}

impl Answer {
    /// No answer for a reason.
    #[must_use]
    pub fn none(reason: &str) -> Self {
        Self::None {
            reason: reason.to_owned(),
            detail: None,
        }
    }
}

/// How loud a log line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// `debug`.
    Debug,
    /// `info`.
    Info,
    /// `warn`.
    Warn,
    /// `error`.
    Error,
}

impl Level {
    /// Parses Rex's level word.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warn" => Self::Warn,
            "error" => Self::Error,
            _ => return None,
        })
    }

    /// Rex's level word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// An event a script hears, by Rex's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostEvent {
    /// The event name, such as `block_closed` or `terminal.title_changed`.
    pub name: String,
    /// The session it happened in.
    pub session_id: Option<String>,
    /// The block it happened to, for a block event.
    pub block_id: Option<String>,
    /// The event's fields.
    pub fields: Args,
}

/// The event of a value that changed.
pub(crate) const DATA_CHANGED: &str = "phux.data_changed";

/// Where a host sends the events a script hears. Cheap to clone; sending
/// after the script ends does nothing.
#[derive(Debug, Clone)]
pub struct EventSink {
    to: Sender<crate::runtime::Inbox>,
    /// How the keys of the values begin that the script may hear of. `None`
    /// is all.
    values: Option<String>,
}

impl EventSink {
    pub(crate) const fn new(to: Sender<crate::runtime::Inbox>) -> Self {
        Self { to, values: None }
    }

    /// The same, for a script that may only know of values whose keys begin
    /// with `prefix`.
    #[must_use]
    pub fn with_values(self, prefix: &str) -> Self {
        Self {
            values: Some(prefix.to_owned()),
            ..self
        }
    }

    /// Whether the script may hear of it. That any value may have changed names
    /// none.
    fn may_hear(&self, event: &HostEvent) -> bool {
        let Some(prefix) = self.values.as_ref().filter(|_| event.name == DATA_CHANGED) else {
            return true;
        };
        let key = event.fields.get("key").and_then(serde_json::Value::as_str);
        key.is_none_or(|key| key.starts_with(prefix.as_str()))
    }

    /// Delivers an event. Returns `false` once the script is gone, so the
    /// host can stop following events.
    #[must_use]
    pub fn send(&self, event: HostEvent) -> bool {
        !self.may_hear(&event) || self.to.send(crate::runtime::Inbox::Event(event)).is_ok()
    }
}

/// Which sessions a script hears events from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    /// Every session, including later ones.
    All,
    /// These sessions.
    Sessions(Vec<String>),
}

/// The program that runs the runtime and maps Rex calls onto phux.
///
/// Every method is called on the runtime's thread and may block.
pub trait Host {
    /// Calls a server method by Rex's full name, such as `session.view` or
    /// a block method such as `com.superlogical.terminal.process`.
    ///
    /// # Errors
    ///
    /// The error the caller sees as `nil, err`.
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError>;

    /// Performs a client action, such as `pane.zoom`, in the client that
    /// started the work.
    ///
    /// # Errors
    ///
    /// [`ApiError::no_client`] when there is no client to ask.
    fn perform(&self, action: &str, args: Args, scope: &Scope) -> Result<Value, ApiError> {
        let _ = (args, scope);
        Err(ApiError::no_client(action))
    }

    /// Runs an action a script doesn't define itself, such as one from the
    /// configuration file, as `rex.invoke` does in a script.
    ///
    /// # Errors
    ///
    /// When no such action exists or it failed.
    fn invoke(&self, name: &str, args: Args, scope: &Scope) -> Result<Value, ApiError> {
        let _ = (args, scope);
        Err(ApiError::not_found(format!("unknown action {name:?}")))
    }

    /// Asks the person a question and waits for the answer.
    fn prompt(&self, prompt: &Prompt, scope: &Scope) -> Answer {
        let _ = (prompt, scope);
        Answer::none("no_client")
    }

    /// Starts sending events from `listen` to `events`. Called again when the
    /// set changes; the latest call wins.
    ///
    /// # Errors
    ///
    /// When the host can't follow events.
    fn listen(&self, listen: &Listen, events: EventSink) -> Result<(), ApiError> {
        let _ = (listen, events);
        Err(ApiError::unsupported("events"))
    }

    /// The labels of the other servers a script may call.
    fn servers(&self) -> Vec<String> {
        Vec::new()
    }

    /// A host whose calls go to the server labelled `label`.
    fn server(&self, label: &str) -> Option<Rc<dyn Host>> {
        let _ = label;
        None
    }

    /// Writes a log line.
    fn log(&self, level: Level, message: &str);
}
