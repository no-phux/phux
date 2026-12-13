//! Why a timeline is not live, and what its pane says about it: one short
//! sentence on what is wrong and what the person can do, above the
//! session's "Open its pane" button.

use phux_client_runtime::control::EndpointError;
use phux_protocol::agent_endpoint::EndpointRefusalCode as Code;
use phux_protocol::wire::frame::ErrorCode;

/// What stopped a pane reaching its OpenCode server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Why {
    /// The phux server's typed refusal.
    Refused(Code),
    /// The phux server refused the request: no input on the session's
    /// terminal or on the server.
    Denied,
    /// The phux server does not hand out agent endpoints.
    Unsupported,
    /// No connection to the phux server right now.
    NotConnected,
    /// The phux server was temporarily overloaded (`ResourceExhausted`).
    Busy,
    /// The phux server answered with an error this window has no words
    /// for: an unknown session, or an answer it can't read.
    Unreadable,
    /// The session is on a machine linked behind the window's server.
    Satellite(String),
    /// Its port could not be forwarded here; the forward's own words.
    Forward(String),
    /// OpenCode asks for a sign-in this window can't give.
    Auth,
    /// OpenCode turned the password away.
    Rejected,
    /// OpenCode's service doesn't have the session.
    UnknownSession,
}

impl Why {
    /// What an `AGENT_SESSION_ENDPOINT` that was not answered means here.
    pub(super) const fn from_error(error: &EndpointError) -> Self {
        match error {
            EndpointError::NotConnected | EndpointError::Disconnected => Self::NotConnected,
            EndpointError::Unsupported => Self::Unsupported,
            EndpointError::Refused {
                code: ErrorCode::PermissionDenied,
                ..
            } => Self::Denied,
            EndpointError::Refused {
                code: ErrorCode::ResourceExhausted,
                ..
            } => Self::Busy,
            EndpointError::Refused { .. } => Self::Unreadable,
        }
    }

    /// Whether asking again may get a different answer without anything
    /// in this window changing: a service that starts, a file that is
    /// fixed, a program that is started, a connection that comes back.
    /// The rest wait for the pane to be shown again or a new connection.
    pub(super) const fn retries(&self) -> bool {
        match self {
            Self::Refused(code) => matches!(
                code,
                Code::NoProcess
                    | Code::Missing
                    | Code::Untrusted
                    | Code::Malformed
                    | Code::Stale
                    | Code::NotLoopback
            ),
            Self::NotConnected
            | Self::Busy
            | Self::Forward(_)
            | Self::Rejected
            | Self::UnknownSession => true,
            Self::Denied
            | Self::Unsupported
            | Self::Unreadable
            | Self::Satellite(_)
            | Self::Auth => false,
        }
    }

    /// Whether a recovered Phux transport should retry this immediately.
    pub(super) const fn transport_retryable(&self) -> bool {
        matches!(self, Self::NotConnected | Self::Busy | Self::Forward(_))
    }

    /// The pane's sentence, for the window's server on `machine`.
    pub(super) fn sentence(&self, machine: &str) -> String {
        match self {
            Self::Refused(code) => refused(*code, machine),
            Self::Denied => "You can't type into this session, so its timeline isn't shown. \
                             Ask for input access, or use the terminal."
                .to_owned(),
            Self::Unsupported => format!(
                "phux on {machine} is too old to share OpenCode sessions. Update phux there."
            ),
            Self::NotConnected => {
                format!("Not connected to {machine}. The timeline returns when phux reconnects.")
            }
            Self::Busy => {
                format!("phux on {machine} is busy right now. Trying again shortly.")
            }
            Self::Unreadable => "phux couldn't look up this session's OpenCode server. \
                                 Update phux on both machines, or use the terminal."
                .to_owned(),
            Self::Satellite(host) => format!(
                "This session is on {host}, which is linked behind {machine}. Its timeline \
                 can't be reached from here; use the terminal."
            ),
            Self::Forward(why) => format!(
                "Couldn't forward OpenCode's port from {machine}: {why}. Trying again shortly."
            ),
            Self::Auth => "OpenCode asks for a sign-in this window doesn't support. \
                           Update phux here, or use the terminal."
                .to_owned(),
            Self::Rejected => "OpenCode turned down the password phux passed on. \
                               Trying again shortly."
                .to_owned(),
            Self::UnknownSession => "OpenCode's background service doesn't have this session. \
                                     It may run on a private server; use the terminal."
                .to_owned(),
        }
    }
}

fn refused(code: Code, machine: &str) -> String {
    match code {
        Code::NoEndpoint => format!(
            "phux on {machine} doesn't know where OpenCode listens. Update phux there, or \
             use the terminal."
        ),
        Code::ForwardDisabled => format!(
            "{machine} doesn't forward ports, so OpenCode there can't be reached. Set \
             [forward] tcp = true in its phux config, or use the terminal."
        ),
        Code::NoProcess => "Nothing is running in this session's terminal. Start OpenCode \
                            there and the timeline appears."
            .to_owned(),
        Code::NotSharedService => "This OpenCode runs a private server phux can't reach. \
                                   Start it without --standalone or --server to see the \
                                   timeline."
            .to_owned(),
        Code::Missing => "OpenCode's background service isn't running. Start it with \
                          ‘opencode service start’ and the timeline appears."
            .to_owned(),
        Code::Untrusted => "OpenCode's service.json can be changed by other users, so phux \
                            won't use it. Make it writable only by you."
            .to_owned(),
        Code::Malformed => "OpenCode's service.json can't be read. Restart OpenCode's \
                            background service."
            .to_owned(),
        Code::Stale => "OpenCode's background service has stopped. Start it with \
                        ‘opencode service start’ and the timeline reconnects."
            .to_owned(),
        Code::NotLoopback => "OpenCode's service listens beyond this machine, so phux won't \
                              connect to it. Set it to listen on 127.0.0.1."
            .to_owned(),
        Code::Unknown => format!(
            "phux on {machine} gave an answer this window doesn't understand. Update phux \
             here."
        ),
    }
}

/// Why a file didn't join the prompt (`compose::attach`): one short
/// sentence under the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unattached {
    /// Over OpenCode's limit for one file.
    TooBig(String),
    /// The prompt already carries as many files as one may.
    TooMany,
    /// It would take the prompt's files past what one prompt carries.
    TooMuch(String),
    /// Not an image, a PDF or text.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    Kind(String),
    /// A folder, not a file.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    Folder(String),
    /// It couldn't be read.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    Unreadable(String),
    /// Already attached.
    Again(String),
    /// The model picked reads no such file: what it is (`images`, `PDFs`)
    /// and the model's name.
    Model { what: &'static str, model: String },
}

/// A file name short enough for a sentence.
fn short(name: &str) -> String {
    const MOST: usize = 40;
    if name.chars().count() <= MOST {
        return name.to_owned();
    }
    let kept: String = name.chars().take(MOST - 1).collect();
    format!("{kept}…")
}

impl Unattached {
    pub(super) fn sentence(&self) -> String {
        use super::compose::attach::{MOST_FILES, MOST_MB, TOGETHER_MB};
        match self {
            Self::TooBig(name) => format!(
                "{} is over {MOST_MB} MB, the most OpenCode takes in one file.",
                short(name)
            ),
            Self::TooMany => {
                format!("A prompt carries up to {MOST_FILES} files. Remove one to add another.")
            }
            Self::TooMuch(name) => format!(
                "{} would take this prompt past {TOGETHER_MB} MB of files. Send these first.",
                short(name)
            ),
            #[cfg(any(test, target_os = "linux", target_os = "macos"))]
            Self::Kind(name) => format!(
                "{} isn't an image, a PDF or a text file, so it can't go with a prompt.",
                short(name)
            ),
            #[cfg(any(test, target_os = "linux", target_os = "macos"))]
            Self::Folder(name) => {
                format!(
                    "{} is a folder. Attach the files in it instead.",
                    short(name)
                )
            }
            #[cfg(any(test, target_os = "linux", target_os = "macos"))]
            Self::Unreadable(name) => format!(
                "phux couldn't read {}. Check that it still exists and that you can open it.",
                short(name)
            ),
            Self::Again(name) => format!("{} is already attached.", short(name)),
            Self::Model { what, model } => {
                format!("{model} doesn't read {what}. Pick another model to attach one.")
            }
        }
    }
}
