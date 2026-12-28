//! `phux chat`.
//!
//! A chat is a block of the creator [`phux.chat`](CREATOR), so whatever works
//! on a block works on it. What is here makes one, and is for those who say
//! and read things from a script or as an agent.

use std::io::Read as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use phux_chat::{
    ADD, After, CHAT, CREATOR, Line, MEMBER, Member, OPTIONS, Page, READ, READ_ARGS, REMOVE, SAID,
    What,
};
use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_config::socket::default_socket_path;
use phux_core::SessionLifetime;
use phux_core::block::{BlockKey, FlavorRef, Opaque};
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{self as wire, Change};
use phux_resource::creator::{TELL, TELL_FORMAT, Tell, WhenBusy};
use serde::Serialize;
use uuid::Uuid;

use super::agent_log::{json, read_json};
use super::open::{attrs_at, beside, is_taken, put};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::chat::{ChatAction, ChatArgs, ReadArgs};
use crate::commands::new::{check_name, name_taken};
use crate::commands::{Command, SpawnSplit};

pub(super) async fn run(mut server: Server, action: ChatAction) -> Done {
    match action {
        ChatAction::New { name, json } => {
            server.json |= json.json;
            new(server, &name).await
        }
        ChatAction::Send {
            chat,
            message,
            json,
        } => {
            server.json |= json.json;
            send(server, &chat, message).await
        }
        ChatAction::Read(args) => {
            server.json |= args.json.json;
            read(server, &args).await
        }
        ChatAction::Add { chat, agent, json } => {
            server.json |= json.json;
            let member = server.reader(&agent).await?;
            change(server, &chat, ADD, &member, "is in it now").await
        }
        ChatAction::Remove { chat, agent, json } => {
            server.json |= json.json;
            let found = server.chat(&chat).await?;
            let member = server.member_of(&found, &agent).await?;
            change(server, &chat, REMOVE, &member, "is out of it").await
        }
        // They need no server, or ask it before they do anything else.
        action @ (ChatAction::Invite { .. } | ChatAction::Join { .. }) => {
            Err(super::no_command(&Command::Chat(ChatArgs { action })))
        }
    }
}

fn once() -> wire::OperationId {
    wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes())
}

/// A chat to open.
fn opening(name: &str) -> Result<Opening, LinkError> {
    let broken = |what: &str| LinkError::Nonsense(what.to_owned());
    let made_by = FlavorRef {
        creator: CREATOR.parse().map_err(|_| broken(CREATOR))?,
        flavor: CHAT.parse().map_err(|_| broken(CHAT))?,
        from: None,
        base: None,
    };
    let options = Opaque {
        format: OPTIONS.into(),
        bytes: b"{}".as_slice().into(),
    };
    let mut opening = Opening::new(made_by, options);
    opening.block.name = Some(name.to_owned());
    Ok(opening)
}

/// Beside the block that this was typed in. Elsewhere it gets a session of its
/// own, whose name is all that a guest sees beside the chat.
async fn new(mut server: Server, name: &str) -> Done {
    check_name(name)?;
    let chat = opening(name)?;
    let made = if server.own_block().await?.is_some() {
        let at = beside(&mut server, ".", SpawnSplit::Vertical, 0.5).await;
        put(&mut server, chat, None, at).await?
    } else {
        let here = std::env::current_dir().ok();
        let here = here.filter(|_| crate::commands::attach::far::asked().is_none());
        let attrs = here.as_deref().map_or_default(attrs_at);
        let create = Request::create_session(
            name.to_owned(),
            SessionLifetime::Persistent,
            attrs,
            &[OpenTab::of(chat)],
        );
        let applied = match server.make(None, &create).await {
            Err(why) if is_taken(&why) => return Err(name_taken(name)),
            applied => applied?,
        };
        server.made(&applied).await?
    };
    Ok(super::open::say_made(&server, made))
}

async fn send(mut server: Server, chat: &str, message: Option<String>) -> Done {
    let text = match message {
        Some(text) => text,
        None => typed()?,
    };
    let found = server.chat(chat).await?;
    server.tells(once(), found.block, &text).await?;
    Ok(say_done(&server, &found))
}

/// What is said, from the standard input.
fn typed() -> Result<String, Refusal> {
    let mut text = String::new();
    let read = std::io::stdin().read_to_string(&mut text);
    read.map_err(|why| {
        let remedy = "give it with `-m`";
        let message = format!("could not read what to say: {why}");
        Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_USAGE)
    })?;
    Ok(text)
}

#[derive(Serialize)]
struct Changed {
    schema_version: u32,
    chat: String,
}

fn say_done(server: &Server, chat: &wire::Match) -> ExitCode {
    if !server.json {
        return ExitCode::SUCCESS;
    }
    crate::output::json(&Changed {
        schema_version: 1,
        chat: address(chat),
    })
}

fn address(block: &wire::Match) -> String {
    crate::commands::attach::far::address(&phux_protocol::ids::ResourceId::local(block.alias.0))
}

async fn change(mut server: Server, chat: &str, method: &str, member: &Member, now: &str) -> Done {
    let found = server.chat(chat).await?;
    let args = json(MEMBER, member)?;
    server.call_once(once(), found.block, method, args).await?;
    if !server.json {
        outln!("{} {now}", crate::human::printable(&member.at));
    }
    Ok(say_done(&server, &found))
}

/// What `--json` answers.
#[derive(Serialize)]
struct Lines<'a> {
    schema_version: u32,
    chat: String,
    #[serde(flatten)]
    page: &'a Page,
}

async fn read(mut server: Server, args: &ReadArgs) -> Done {
    let found = server.chat(&args.chat).await?;
    let session = same(&found.session).map_err(LinkError::from)?;
    // Before the first read, so that nothing falls between the two.
    if args.wait {
        server.keep(session).await?;
    }
    let mut page = server.lines(found.block, args.after).await?;
    if args.wait && (args.after.is_none() || page.lines.is_empty()) {
        let after = args.after.unwrap_or(page.last);
        let more = server.waits(found.block, after);
        page = match args.timeout {
            None => more.await?,
            Some(limit) => {
                let within = Duration::from_secs(limit.secs_ceil());
                let more = tokio::time::timeout(within, more).await;
                more.map_err(|_| {
                    let message = format!("nobody said anything in {}", address(&found));
                    Refusal::new(codes::TIMEOUT, message, "", EXIT_FAILURE)
                })??
            }
        };
    }
    if server.json {
        return Ok(crate::output::json(&Lines {
            schema_version: 1,
            chat: address(&found),
            page: &page,
        }));
    }
    for line in &page.lines {
        print(line);
        if let Some(how) = line.undone_by(&address(&found)) {
            outln!("    {how}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The lines of a text after the first stand in, so that none passes for a
/// line of somebody else.
fn print(line: &Line) {
    let at = line.at.to_zoned(jiff::tz::TimeZone::system());
    let at = at.strftime("%Y-%m-%d %H:%M");
    let by = crate::human::printable(&line.by);
    match &line.what {
        What::Said(text) => {
            let mut lines = text.trim_end().lines().map(crate::human::printable);
            outln!("{at} {by}: {}", lines.next().unwrap_or_default());
            for more in lines {
                outln!("    {more}");
            }
        }
        What::Added(member) => outln!("{at} {by} added {}", member.at),
        What::Removed(member) => outln!("{at} {by} took {} out", member.at),
    }
}

impl Server {
    /// The chat that a target means.
    async fn chat(&mut self, target: &str) -> Result<wire::Match, Refusal> {
        let found = self.block(target).await?;
        let row = self.row(&found).await?;
        if row.creator.as_deref() == Some(CREATOR) {
            return Ok(found);
        }
        let message = format!("{} is no chat", address(&found));
        let remedy = "`phux chat new NAME` makes one";
        Err(Refusal::new(
            codes::WRONG_RESOURCE_KIND,
            message,
            remedy,
            EXIT_USAGE,
        ))
    }

    /// The same of a block where an agent can read mail. What converses is told
    /// things itself, and where nobody can type no program reads any.
    async fn reader(&mut self, target: &str) -> Result<Member, Refusal> {
        let found = self.block(target).await?;
        let facts = self.facts(&found).await?;
        if facts.controllable && !facts.converses {
            return self.member(target).await;
        }
        Err(Refusal::new(
            codes::WRONG_RESOURCE_KIND,
            format!("nobody reads mail in {}", address(&found)),
            "name the pane that an agent runs in",
            EXIT_USAGE,
        ))
    }

    /// The agent in the block that a target means.
    async fn member(&mut self, target: &str) -> Result<Member, Refusal> {
        let found = self.block(target).await?;
        let block: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
        let at = format!("@{}", found.alias.0);
        Ok(Member { block, at })
    }

    /// The same of one that is in the chat, and whose block may be gone.
    async fn member_of(&mut self, chat: &wire::Match, target: &str) -> Result<Member, Refusal> {
        let page = self.lines(chat.block, None).await?;
        let mut members = page.members.into_iter();
        match members.find(|member| member.at == target) {
            Some(member) => Ok(member),
            None => self.member(target).await,
        }
    }

    /// Tell a block something.
    async fn tells(
        &mut self,
        operation: wire::OperationId,
        block: wire::BlockRef,
        text: &str,
    ) -> Result<(), Refusal> {
        let tell = Tell {
            text: text.to_owned(),
            when_busy: WhenBusy::default(),
        };
        let args = json(TELL_FORMAT, &tell)?;
        let told = self.call_once(operation, block, TELL, args);
        told.await.map(drop)
    }

    /// Have a block do something. A server that is replaced just then is asked
    /// again, and it is done only once.
    async fn call_once(
        &mut self,
        operation: wire::OperationId,
        block: wire::BlockRef,
        method: &str,
        args: wire::Opaque,
    ) -> Result<wire::Opaque, Refusal> {
        let call = self
            .link
            .call_block_as(operation, block, method, args.clone());
        match call.await {
            Err(why) if why.is_lost() => {}
            answer => return Ok(answer?),
        }
        self.again().await?;
        let call = self.link.call_block_as(operation, block, method, args);
        Ok(call.await?)
    }

    async fn lines(&mut self, chat: wire::BlockRef, after: Option<u64>) -> Result<Page, Refusal> {
        let mut page: Page = self.part(chat, after).await?;
        // All of it, when a number was named.
        while after.is_some()
            && let Some(last) = page.lines.last().map(|line| line.seq)
            && last < page.last
        {
            let more = self.part(chat, Some(last)).await?;
            page.last = more.last;
            if more.lines.is_empty() {
                break;
            }
            page.lines.extend(more.lines);
        }
        Ok(page)
    }

    async fn part(&mut self, chat: wire::BlockRef, after: Option<u64>) -> Result<Page, Refusal> {
        let args = json(READ_ARGS, &After { after })?;
        let answer = match self.link.read_block(chat, READ, args.clone()).await {
            Err(why) if why.is_lost() => {
                self.again().await?;
                self.link.read_block(chat, READ, args).await?
            }
            answer => answer?,
        };
        Ok(read_json(&answer)?)
    }

    fn has(&self, chat: wire::BlockKey) -> Result<bool, Refusal> {
        let key: BlockKey = same(&chat).map_err(LinkError::from)?;
        let view = self.link.mirror().view();
        Ok(view.is_none_or(|view| view.block(key).is_some()))
    }

    /// Wait for a line after that one.
    async fn waits(&mut self, chat: wire::BlockRef, after: u64) -> Result<Page, Refusal> {
        loop {
            let before = self.link.news();
            let page = self.lines(chat, Some(after)).await?;
            if !page.lines.is_empty() {
                return Ok(page);
            }
            if self.link.news() != before {
                continue;
            }
            loop {
                match self.link.next().await {
                    Ok(message) if may_be_more(&message, chat.block) => break,
                    // To read it again says that it is gone.
                    Ok(_) if !self.has(chat.block)? => break,
                    Ok(_) => {}
                    Err(why) if why.is_lost() => {
                        self.again().await?;
                        break;
                    }
                    Err(why) => return Err(why.into()),
                }
            }
        }
    }
}

/// Whether somebody may have said something, or the chat may be gone.
fn may_be_more(message: &ToClient, chat: wire::BlockKey) -> bool {
    match message {
        ToClient::EventSent(event) => match event.event.change.known() {
            Some(Change::Custom { block, name }) => *block == chat && name == SAID,
            Some(Change::Missed) => true,
            _ => false,
        },
        // It lost some.
        ToClient::SessionViewed(_) => true,
        _ => false,
    }
}

/// A chat that somebody is to be invited to.
pub(crate) struct Shared {
    pub(crate) key: BlockKey,
    pub(crate) name: String,
    /// What its session is called, which they see too.
    pub(crate) session: String,
}

/// The chat that `target` means on the server at `socket`.
pub(crate) fn chat_to_share(target: &str, socket: &Path) -> Result<Shared, ExitCode> {
    let (runtime, server) = super::there(socket.to_owned(), false)?;
    let found = server.and_then(|mut server| runtime.block_on(shared(&mut server, target)));
    runtime.shutdown_background();
    found.map_err(|refusal| refusal.emit(crate::json_output_requested()))
}

async fn shared(server: &mut Server, target: &str) -> Result<Shared, Refusal> {
    let found = server.chat(target).await?;
    let host = server.host().await?;
    let mut sessions = host.sessions.iter();
    let session = sessions.find(|line| line.session.key == found.session);
    Ok(Shared {
        key: same(&found.block.block).map_err(LinkError::from)?,
        name: found.name.clone().unwrap_or_else(|| "chat".to_owned()),
        session: session.map_or_else(String::new, |line| line.session.name.clone()),
    })
}

/// Say `text` in those of `to` that are blocks which can be told things, as a
/// chat is: nobody reads mail there. Without a server there are none.
pub(crate) fn said_there(
    to: &[String],
    text: &str,
    letter: phux_work::OperationId,
) -> Result<(), Refusal> {
    let blocks: Vec<_> = to.iter().filter_map(|to| block_here(to)).collect();
    if blocks.is_empty() {
        return Ok(());
    }
    let Ok((runtime, Ok(mut server))) = super::there(default_socket_path(), false) else {
        return Ok(());
    };
    let said = runtime.block_on(async {
        for block in blocks {
            let Ok(found) = server.block(block).await else {
                continue;
            };
            if server.row(&found).await?.converses {
                let operation = said_once(letter, found.block.block);
                server.tells(operation, found.block, text).await?;
            }
        }
        Ok(())
    });
    runtime.shutdown_background();
    said
}

/// The same for this letter and block each time, so that a letter which is sent
/// again is not said again.
fn said_once(letter: phux_work::OperationId, block: wire::BlockKey) -> wire::OperationId {
    let both = format!("{} {block}", letter.to_hex());
    let id = phux_work::OperationId::derive_bytes(both.as_bytes()).to_hex();
    Uuid::parse_str(&id).map_or_else(
        |_| once(),
        |id| wire::OperationId::from_bytes(*id.as_bytes()),
    )
}

/// The `@7` in `@7` and `pi@7`, which is a block of this server.
fn block_here(address: &str) -> Option<&str> {
    let at = address.rfind('@')?;
    let (who, block) = address.split_at(at);
    let is_number = block.len() > 1 && block.bytes().skip(1).all(|byte| byte.is_ascii_digit());
    (is_number && !who.contains('/')).then_some(block)
}

#[cfg(test)]
mod tests {
    use super::block_here;

    #[test]
    fn mail_names_a_block_by_its_number() {
        for (address, block) in [
            ("@7", Some("@7")),
            ("pi@7", Some("@7")),
            ("hub/@7", None),
            ("reviewer@login", None),
            ("ana", None),
            ("@", None),
        ] {
            assert_eq!(block_here(address), block, "{address}");
        }
    }
}
