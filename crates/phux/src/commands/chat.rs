//! `phux chat`: what it is asked, and the two of its verbs that a server does
//! not do: to invite somebody, and to come in with such a link.
//!
//! An invitation is a [`phux pair --only`](super::pair) of the chat's block, so
//! there is one kind of guest, one list of them and one way to take it back.

use std::path::PathBuf;
use std::process::ExitCode;

use usage::{Args, Subcommands};

use super::duration::DurationArg;
use super::json_err::{Refusal, codes};
use super::{Command, JsonOpt, pair, remote, remote_target, verbs};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// Words between people and agents
///
/// A chat is a pane that keeps what is said in it. Whoever sees it reads it,
/// and types to say something. An invited person sees that chat and nothing
/// else of this computer.
#[derive(Debug, Args)]
#[usage(
    example = "phux chat new plan",
    example = "phux chat send plan -m \"tests pass on main\"",
    example = "phux chat invite plan Ana"
)]
pub(crate) struct ChatArgs {
    #[usage(subcommand)]
    pub(crate) action: ChatAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ChatAction {
    /// Make a chat: beside this pane, else in a session of its own
    New {
        /// What it is called.
        #[usage(value_name = "NAME")]
        name: String,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Say something
    Send {
        /// The chat: its name or `@N`.
        #[usage(value_name = "CHAT", complete = super::completers::targets)]
        chat: String,
        /// What to say. Without it, what comes on the standard input.
        #[usage(short = 'm', long, value_name = "TEXT")]
        message: Option<String>,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Read what was said
    Read(ReadArgs),
    /// Add an agent: what others say goes to it as mail
    ///
    /// It answers by mail to the chat, or with `phux chat send`.
    Add {
        /// The chat: its name or `@N`.
        #[usage(value_name = "CHAT", complete = super::completers::targets)]
        chat: String,
        /// The pane that the agent runs in.
        #[usage(value_name = "PANE", complete = super::completers::targets)]
        agent: String,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Take an agent out again
    Remove {
        /// The chat: its name or `@N`.
        #[usage(value_name = "CHAT", complete = super::completers::targets)]
        chat: String,
        /// The pane that the agent runs in.
        #[usage(value_name = "PANE", complete = super::completers::targets)]
        agent: String,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Make a link that lets one person into this chat only
    ///
    /// It works once, for ten minutes. They stay for a year, or until the chat
    /// is closed. `phux pair ls` lists them and `phux pair revoke` ends it.
    Invite {
        /// The chat: its name or `@N`.
        #[usage(value_name = "CHAT", complete = super::completers::targets)]
        chat: String,
        /// Whom you invite. Others read it as `NAME (guest)`.
        #[usage(value_name = "PERSON")]
        person: String,
        /// Make a link for a browser: they need no phux, and can come back in that
        /// tab for a day at most.
        #[usage(long)]
        browser: bool,
        /// What the browser reaches this server at, if it is not the address
        /// that it listens on.
        #[usage(long, value_name = "HOST:PORT", requires("--browser"))]
        host: Option<String>,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Come in with a link you were given
    Join {
        /// The link, or `-` to read it from the standard input.
        #[usage(value_name = "LINK")]
        link: String,
        /// What to call it here, for `phux attach NAME` later.
        #[usage(long = "as", value_name = "NAME")]
        name: Option<String>,
    },
}

#[derive(Debug, Args)]
pub(crate) struct ReadArgs {
    /// The chat: its name or `@N`.
    #[usage(value_name = "CHAT", complete = super::completers::targets)]
    pub(crate) chat: String,
    /// Only what comes after line N, as `--json` numbers them.
    #[usage(long, value_name = "N")]
    pub(crate) after: Option<u64>,
    /// Wait until there is something new.
    #[usage(long)]
    pub(crate) wait: bool,
    /// How long to wait at most.
    #[usage(long, value_name = "DURATION", requires("--wait"))]
    pub(crate) timeout: Option<DurationArg>,
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Do one of those that no server is asked for.
pub(crate) fn run(args: ChatArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        ChatAction::Invite {
            chat,
            person,
            browser,
            host,
            json,
        } => {
            let way = if browser {
                Way::Browser(host)
            } else {
                Way::Phux
            };
            invite(&chat, &person, way, json.json, socket).unwrap_or_else(|code| code)
        }
        ChatAction::Join { link, name } => match join(&link, name.as_deref()) {
            Ok(code) => code,
            Err(why) => why.emit(false),
        },
        other => verbs::refused(&Command::Chat(ChatArgs { action: other })),
    }
}

/// What the invited person opens the link with.
enum Way {
    Phux,
    /// And where that reaches this server, if it was said.
    Browser(Option<String>),
}

/// Only to a chat: whoever may type into a terminal may run what they like.
fn invite(
    chat: &str,
    person: &str,
    way: Way,
    json: bool,
    socket: Option<PathBuf>,
) -> Result<ExitCode, ExitCode> {
    let at = (socket.clone()).unwrap_or_else(phux_config::socket::default_socket_path);
    let found = verbs::chat_to_share(chat, &at)?;
    let mut line = vec![
        "phux".to_owned(),
        "pair".to_owned(),
        // By its key: the name may be that of another block a moment later.
        format!("--only=^{}", found.key),
        "--may=type".to_owned(),
        format!("--as={person}"),
    ];
    match way {
        Way::Phux => line.push(format!("--name={}", found.name)),
        Way::Browser(host) => {
            line.push("--browser".to_owned());
            line.extend(host.map(|host| format!("--host={host}")));
        }
    }
    line.extend(json.then(|| "--json".to_owned()));
    let command = crate::parse_cli(line).map(|cli| cli.command);
    let Ok(Some(Command::Pair(args))) = command else {
        let message = format!(
            "{} cannot be a name, or the address is none",
            crate::output::quoted(person)
        );
        return Err(Refusal::new(codes::USAGE_ERROR, message, "", EXIT_USAGE).emit(json));
    };
    if !json {
        outln!(
            "They see this chat and that its session is called {}.",
            crate::output::quoted(&found.session)
        );
    }
    Ok(pair::run(args, socket))
}

/// Register the link under a name that nothing has yet, and show the chat.
fn join(link: &str, name: Option<&str>) -> Result<ExitCode, Refusal> {
    let refused = |why: String, remedy: &str| {
        Refusal::new(codes::REGISTRY, why, remedy.to_owned(), EXIT_FAILURE)
    };
    let link = super::host::read_link(link).map_err(|why| refused(why, ""))?;
    let read = pair::parse_connect_link(&link)
        .map_err(|why| refused(why, "paste the whole link, in quotes"))?;
    let name = match name {
        Some(name) if remote::find(name).is_some() => {
            let message = format!(
                "there is a host called {} already",
                crate::output::quoted(name)
            );
            return Err(refused(message, "choose another name with `--as`"));
        }
        Some(name) => name.to_owned(),
        None => free_name(read.name.as_deref().unwrap_or("chat"), |name| {
            remote::find(name).is_some()
        }),
    };
    let target = remote_target::RemoteTarget::parse_labeled(&name, "chat join")
        .map_err(|why| refused(why, "name it with one plain word: `--as plan`"))?;
    let again = "ask whoever invited you for a new link: each works once, for ten minutes";
    let (entry, _) =
        remote_target::pair_from_code(&target, &link, false).map_err(|why| refused(why, again))?;
    hint!("next time, `phux attach {}`", entry.name);
    Ok(crate::commands::remote_attach::run_registered(
        &entry.name,
        &entry,
        None,
    ))
}

/// `said` as a name for a host, and one that is not taken: to pair with a link
/// writes over what has its name.
fn free_name(said: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let words = said.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let name = match words.join("-") {
        none if none.is_empty() => "chat".to_owned(),
        name => name,
    };
    if !is_taken(&name) {
        return name;
    }
    let mut others = (2_u32..).map(|n| format!("{name}-{n}"));
    others.find(|name| !is_taken(name)).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::free_name;

    #[test]
    fn a_link_never_takes_the_name_of_a_host_that_is_there() {
        let taken = ["studio", "studio-2"];
        let is_taken = |name: &str| taken.contains(&name);
        assert_eq!(free_name("plan", is_taken), "plan");
        assert_eq!(free_name("studio", is_taken), "studio-3");
        assert_eq!(free_name("the plan / 2", is_taken), "the-plan-2");
        assert_eq!(free_name("日本", is_taken), "chat");
    }
}
