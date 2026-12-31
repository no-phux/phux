//! What changes or ends a thing: `rename`, `lock`, `kill`
//! and `rm`.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client::kill::KillDocument;
use phux_client::session::rename_document;
use phux_client_core::blocks::{Request, SessionView};
use phux_core::block::{BlockKey, CloseTarget, TabKey};
use phux_core::{Key16 as _, SessionKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::Target;

use super::aim::{SessionLine, read};
use super::children::Asks;
use super::open::named;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, LIST, Refusal, Server, codes};
use crate::commands::attach::far::{as_written, on_there};
use crate::commands::confirm::confirmed_for;
use crate::commands::kill::nothing_to_kill;
use crate::commands::new::check_name;
use crate::commands::{DetachArgs, KillArgs, LockArgs, RenameArgs, RmArgs, UnlockArgs};
use crate::output::quoted;

/// What a target can mean where not only blocks are meant. The records of its
/// session are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Thing {
    Session(SessionKey),
    Tab(TabKey),
    Block(BlockKey),
}

impl Thing {
    const fn close(self) -> CloseTarget {
        match self {
            Self::Session(session) => CloseTarget::Session(session),
            Self::Tab(tab) => CloseTarget::Tab(tab),
            Self::Block(block) => CloseTarget::Block(block),
        }
    }

    /// A key says by itself not what it is of, so a question does.
    fn kind(&self, target: &str) -> &'static str {
        match self {
            Self::Tab(_) if target.starts_with('^') => "tab ",
            Self::Session(_) if target.starts_with('^') => "session ",
            _ => "",
        }
    }
}

impl Server {
    /// What a target means. A name is a session's before it is a block's, as
    /// everywhere.
    pub(super) async fn thing(&mut self, target: &str) -> Result<Thing, Refusal> {
        let said = read(target)?;
        if said.of.is_none() {
            match &said.target {
                Target::Named(name) => {
                    if let Some(session) = self.session(name.as_str()).await? {
                        return Ok(Thing::Session(self.watch(&session).await?));
                    }
                }
                Target::Tab(session, tab) => {
                    let session = self.known_session(session.as_str()).await?;
                    return self
                        .tab_called(&session, tab.as_str())
                        .await
                        .map(Thing::Tab);
                }
                _ => {}
            }
        }
        match self.block_in_view(target).await {
            Err(why) if why.err.cause_code() == Some("not_one_block") => {
                self.by_key(&said.target).await?.ok_or(why)
            }
            block => block.map(Thing::Block),
        }
    }

    /// The session or the tab with this key. The server has said that it is one
    /// of them, and the only one.
    async fn by_key(&mut self, target: &Target) -> Result<Option<Thing>, Refusal> {
        let Target::Key(_, start) = target else {
            return Ok(None);
        };
        let host = self.host().await?;
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            let session = self.watch(line).await?;
            if session.matches_prefix(start.as_str()) {
                return Ok(Some(Thing::Session(session)));
            }
            let mut tabs = self.view()?.tabs();
            if let Some(tab) = tabs.find(|tab| tab.key.matches_prefix(start.as_str())) {
                return Ok(Some(Thing::Tab(tab.key)));
            }
        }
        Ok(None)
    }

    /// The one block a target means, with the records of its session read.
    pub(super) async fn block_in_view(&mut self, target: &str) -> Result<BlockKey, Refusal> {
        let found = self.block(target).await?;
        let session = same(&found.session).map_err(LinkError::from)?;
        self.link.watch(session).await?;
        Ok(same(&found.block.block).map_err(LinkError::from)?)
    }

    pub(super) async fn tab_called(
        &mut self,
        of: &SessionLine,
        name: &str,
    ) -> Result<TabKey, Refusal> {
        self.watch(of).await?;
        let view = self.view()?;
        let mut tabs = view.tabs().filter(|tab| tab.name.as_deref() == Some(name));
        let refuse = |code, what: &str| {
            let message = format!("{what} in {} called {}", of.session.name, quoted(name));
            Refusal::new(code, message, "", EXIT_USAGE)
        };
        match (tabs.next(), tabs.next()) {
            (Some(tab), None) => Ok(tab.key),
            (Some(_), Some(_)) => Err(refuse(codes::AMBIGUOUS_TARGET, "there are several tabs")),
            (None, _) => Err(refuse(codes::NO_SUCH_TARGET, "there is no tab")),
        }
    }

    /// The records that were read last.
    pub(super) fn view(&self) -> Result<&SessionView, Refusal> {
        self.link.mirror().view().ok_or_else(|| {
            Refusal::new(
                codes::NO_SUCH_TARGET,
                "it has just gone",
                LIST,
                EXIT_FAILURE,
            )
        })
    }
}

pub(super) async fn rename(mut server: Server, args: RenameArgs) -> Done {
    let name = args.new_name;
    let request = match server.thing(&args.target).await? {
        Thing::Session(session) => {
            check_name(&name)?;
            Request::rename_session(session, name.clone())
        }
        Thing::Tab(tab) => Request::rename_tab(tab, Some(name.clone())),
        Thing::Block(block) => Request::rename_block(block, Some(name.clone())),
    };
    server.done(&request).await?;
    if server.json {
        return Ok(crate::output::json(&rename_document(
            &as_written(&args.target),
            &name,
        )));
    }
    outln!(
        "renamed {}{} to {}",
        quoted(&args.target),
        on_there(),
        quoted(&name)
    );
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn lock(server: Server, args: LockArgs) -> Done {
    set_locked(server, &args.target, true).await
}

pub(super) async fn unlock(server: Server, args: UnlockArgs) -> Done {
    set_locked(server, &args.target, false).await
}

/// Lock a tab, by its name or by a block that is in it.
async fn set_locked(mut server: Server, target: &str, locked: bool) -> Done {
    let tab = match server.thing(target).await? {
        Thing::Tab(tab) => Some(tab),
        Thing::Block(block) => server.view()?.tab_of(block),
        Thing::Session(_) => None,
    };
    let tab = tab.ok_or_else(|| {
        let message = format!("{} is no tab, and in none", quoted(target));
        let remedy =
            "name a tab as `SESSION:NAME` or by its key, or a block that is in it, such as `@7`";
        Refusal::new(codes::NO_SUCH_TARGET, message, remedy, EXIT_USAGE)
    })?;
    server.done(&Request::lock_tab(tab, locked)).await?;
    let verb = if locked { "lock" } else { "unlock" };
    if server.json {
        return Ok(crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": verb,
            "target": as_written(target),
            "key": tab.to_string(),
        })));
    }
    outln!("{verb}ed {}{}", quoted(target), on_there());
    Ok(ExitCode::SUCCESS)
}

impl Server {
    /// The open tasks that go with a session, for the question before it.
    /// Nothing is asked with `--yes`, and a mission that can't be read keeps no
    /// session alive.
    async fn tasks_that_go(&mut self, thing: &Thing, yes: bool) -> String {
        let Thing::Session(session) = thing else {
            return String::new();
        };
        if yes {
            return String::new();
        }
        let Ok(tasks) = self.open_tasks(*session).await else {
            return " and what it has of a mission, which could not be read".to_owned();
        };
        match &tasks[..] {
            [] => String::new(),
            [task] => format!(" and the open task of its mission: {task}"),
            tasks => format!(
                " and {} open tasks of its mission: {}",
                tasks.len(),
                tasks.join(", ")
            ),
        }
    }
}

pub(super) async fn kill(mut server: Server, args: KillArgs) -> Done {
    let json = server.json;
    let Some(target) = args.target else {
        return Err(nothing_to_kill());
    };
    if matches!(read(&target).map(|said| said.target), Ok(Target::Tag(_))) {
        let asks = Asks {
            json,
            yes: args.yes.yes,
            children: args.children,
        };
        return kill_tagged(server, &target, asks).await;
    }
    let operation = named(args.idempotency_key.as_deref())?;
    let thing = match server.thing(&target).await {
        Ok(thing) => thing,
        // Gone, as it should be when this was asked before. When its name
        // means something else by now, the server refuses the second use.
        Err(why) => match server.done_before(operation).await? {
            Some(done) if done.is_close == Some(true) => return Ok(killed(json, &target, None)),
            _ => return Err(why),
        },
    };
    let ended = server.view()?.takes_along(thing.close()).ends;
    let ends = ended.len();
    let several = if ends > 1 {
        format!(" ({ends} blocks)")
    } else {
        String::new()
    };
    let tasks = server.tasks_that_go(&thing, args.yes.yes).await;
    let action = format!("kill {}{target}{several}{tasks}", thing.kind(&target));
    let asks = Asks {
        json,
        yes: args.yes.yes,
        children: args.children,
    };
    let children = match server.children_to_end(&ended, &action, asks).await? {
        Ok(children) => children,
        Err(code) => return Ok(code),
    };
    server.end_all(&children).await?;
    server
        .make(operation, &Request::close(thing.close(), 0))
        .await?;
    let members =
        matches!(thing, Thing::Session(_)).then(|| u32::try_from(ends).unwrap_or(u32::MAX));
    Ok(killed(json, &target, members))
}

/// `#tag` ends every block that has it, as 1.x does.
async fn kill_tagged(mut server: Server, target: &str, asks: Asks) -> Done {
    let found = server.tagged(target).await?;
    let several = if found.len() > 1 {
        format!(" ({} blocks)", found.len())
    } else {
        String::new()
    };
    let ended = found.iter().map(|one| same(&one.block.block));
    let ended: Vec<BlockKey> = ended.collect::<Result<_, _>>().map_err(LinkError::from)?;
    let action = format!("kill {target}{several}");
    let children = match server.children_to_end(&ended, &action, asks).await? {
        Ok(children) => children,
        Err(code) => return Ok(code),
    };
    server.end_all(&children).await?;
    server.end_all(&ended).await?;
    let members = u32::try_from(found.len()).ok();
    Ok(killed(
        asks.json,
        target,
        members.filter(|_| found.len() > 1),
    ))
}

fn killed(json: bool, target: &str, members: Option<u32>) -> ExitCode {
    if json {
        return crate::output::json(&KillDocument::new(&as_written(target), members, members));
    }
    outln!("killed {target}{}", on_there());
    ExitCode::SUCCESS
}

pub(super) async fn rm(mut server: Server, args: RmArgs) -> Done {
    let json = server.json;
    let target = &args.target;
    // 1.x refuses a tag that names several. One match is that block.
    if matches!(read(target).map(|said| said.target), Ok(Target::Tag(_))) {
        let found = server.tagged(target).await?;
        if found.len() != 1 {
            let message = format!("'{target}' names {} blocks; rm takes one", found.len());
            let remedy = "name one block (`@N` or a key `^ab23cd`)";
            return Err(Refusal::new(
                codes::SELECTOR_NOT_SINGLE,
                message,
                remedy,
                EXIT_FAILURE,
            ));
        }
    }
    let thing = server.thing(target).await?;
    let tasks = server.tasks_that_go(&thing, args.yes).await;
    let action = format!("remove {}{target}{tasks}", thing.kind(target));
    if let Err(code) = confirmed_for(json, args.yes, &action) {
        return Ok(code);
    }
    let ends = server.view()?.takes_along(thing.close()).ends.len();
    if matches!(thing, Thing::Session(_)) && ends > 0 {
        let message = format!("there are still {ends} blocks in {}", quoted(target));
        let kill = kill_command(target);
        let remedy = format!("remove them first, or end all of it with `{kill}`");
        let refusal = Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE);
        return Err(refusal);
    }
    if let Err(mut why) = server.done(&Request::close_if_empty(thing.close())).await {
        if why.err.cause_code() == Some("still_running") {
            why.err.remedy = server.ends_what_runs(&thing, target);
        }
        return Err(why);
    }
    if json {
        return Ok(crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "rm",
            "target": as_written(target),
        })));
    }
    outln!("removed {}{}", quoted(target), on_there());
    Ok(ExitCode::SUCCESS)
}

/// What ends `target`, to be run on this computer.
fn kill_command(target: &str) -> String {
    phux_core::escape_command(&["phux".to_owned(), "kill".to_owned(), as_written(target)])
}

impl Server {
    /// The command that ends what `rm` leaves alone, and what stays then.
    fn ends_what_runs(&self, thing: &Thing, target: &str) -> String {
        let kill = kill_command(target);
        let block = match thing {
            Thing::Block(key) => self.view().ok().and_then(|view| view.block(*key)),
            _ => None,
        };
        let made_by = block.map(|block| block.made_by.creator.as_str());
        if made_by == Some(phux_share::CREATOR) {
            format!("`{kill}` ends the share; the folder on disk stays as it is")
        } else {
            format!("`{kill}` ends it")
        }
    }
}

/// Make the clients leave that show a session, or all that show any.
pub(super) async fn detach(mut server: Server, args: DetachArgs) -> Done {
    let session = match &args.session {
        Some(name) => Some(server.known_session(name).await?.session.key),
        None => None,
    };
    let host = server.host().await?;
    let shows = |client: &&wire::Kept<wire::ClientLine>| {
        client.session.is_some() && (session.is_none() || client.session == session)
    };
    let clients = host.clients.iter().filter(shows).count();
    let whom = args.session.as_ref().map_or_else(
        || "detach every client".to_owned(),
        |name| format!("detach the clients of {name}"),
    );
    if let Err(code) = confirmed_for(server.json, args.yes, &whom) {
        return Ok(code);
    }
    server.link.detach_others(session).await?;
    if server.json {
        return Ok(crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "session": args.session,
            "detached": clients,
        })));
    }
    outln!("phux: detached {clients} client(s)");
    Ok(ExitCode::SUCCESS)
}
