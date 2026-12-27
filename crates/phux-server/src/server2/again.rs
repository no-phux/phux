//! A block that is started again: what it would run, who has to say yes to
//! that, and that nothing else is started.
//!
//! Its creator says what would run, for it alone knows what goes on where it
//! was. It says too whether that is for the owner to agree to. What a person
//! read is kept here with the block as it was, and their yes starts these
//! bytes, whatever the creator would say by then.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use futures_util::future::join_all;
use phux_core::actor::PrincipalKind;
use phux_core::block::{Block, BlockKey, CreatorName, Evidence, Op, Opaque, Outcome, RunId};
use phux_core::{Revision, Stamp};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Apply;
use phux_protocol::v2::host::{ReviewAsked, Reviewed};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{Refused, Review, StartSummary, Status};
use sha2::{Digest, Sha256};
use tokio::time::error::Elapsed;

use super::asks::{Answer, not_found};
use super::calls::MOST_CALLS;
use super::client::Client;
use super::host::{Host, Server};
use super::same;
use crate::creators::Registry;
use crate::edge2::No;

/// How long a creator may take to say what would run.
const SAYS_WITHIN: Duration = Duration::from_secs(5);

/// Most bytes of a command line, a folder and names that are answered. Longer
/// ones could not be read before a yes.
const MOST_READ: usize = 256 * 1024;

/// What a person read of a block.
#[derive(Debug)]
pub(super) struct Read {
    revision: Revision,
    review: Review,
    /// Whether it is what the block was made with ([`super::starters`]).
    as_made: bool,
}

impl Read {
    /// Whether that would still run, for all that is known of keys.
    fn holds(&self, server: &Server, block: BlockKey) -> bool {
        self.as_made || !server.registry.around().begins_as_made(block)
    }
}

fn read_again() -> No {
    let why = "what it would run was not read, or may have changed since: read it again";
    No::new(ErrorCode::PreconditionFailed, "not_reviewed", why)
}

/// A request to start a block again that came without the options.
#[derive(Debug, Clone, Copy)]
pub(super) struct Again {
    block: BlockKey,
    /// What they are, for who read them.
    digest: Option<[u8; 32]>,
}

impl Again {
    pub(super) fn of(ask: &Apply) -> Option<Self> {
        let wire::Op::RunAgain {
            block,
            options_digest,
            ..
        } = &*ask.op
        else {
            return None;
        };
        let has_none = ask.options.as_ref().is_none_or(Vec::is_empty);
        has_none.then(|| Self {
            block: BlockKey::from_bytes(*block.as_bytes()),
            digest: *options_digest,
        })
    }
}

fn digest(options: &Opaque) -> [u8; 32] {
    Sha256::digest(&options.bytes).into()
}

fn is_over(block: &Block) -> bool {
    let run = block.run.as_ref();
    run.is_none_or(|run| !run.state.may_be_running())
}

/// Ask its creator what a block would run now.
async fn ask(host: &Host, block: BlockKey) -> Result<Read, Refused> {
    let late = |_| Refused::new("its creator did not say in time what would run");
    ask_soon(host, block).await.map_err(late)?
}

/// The same, or that its creator says nothing.
async fn ask_soon(host: &Host, block: BlockKey) -> Result<Result<Read, Refused>, Elapsed> {
    let asked = host.with(|server, _| {
        let of = server.registry.model().block(block);
        let revision = of.map(|of| of.revision);
        let revision = revision.ok_or_else(|| Refused::new("it has just gone"))?;
        let as_made = server.registry.around().begins_as_made(block);
        Ok((revision, as_made, server.registry.review_block(block)?))
    });
    let (revision, as_made, says) = match asked {
        Ok(asked) => asked,
        Err(why) => return Ok(Err(why)),
    };
    let said = tokio::time::timeout(SAYS_WITHIN, says).await?;
    let review = said.unwrap_or_else(|_| Err(Refused::new("its creator went away")));
    Ok(review.map(|mut review| {
        host.with(|server, _| server.leave_to_person(block, &mut review));
        Read {
            revision,
            review,
            as_made,
        }
    }))
}

/// Answer what a block would run. The client may do everything, but it is not
/// told of what it may not see.
pub(super) async fn read(
    host: &Host,
    client: u32,
    asked: ReviewAsked,
) -> Result<Reviewed, Refused> {
    let block = BlockKey::from_bytes(*asked.block.as_bytes());
    let may = host.with(|server, _| {
        let one = server.clients.get(&client);
        let row = one.and_then(|one| server.known_to(one, block));
        let row = row.ok_or_else(|| not_found("that block"))?;
        // Until it ends that may still change, but not while a key starts it.
        if is_over(row) || server.registry.around().begins_as_made(block) {
            Ok((one.is_some_and(is_the_owner), row.made_by.creator.clone()))
        } else {
            let why = "it is still running";
            Err(No::new(ErrorCode::PreconditionFailed, "still_running", why))
        }
    });
    let (may_agree, creator) = may.map_err(|no| Refused::new(no.message))?;
    host.come(&creator).await.map_err(Refused::new)?;
    let read = ask(host, block).await?;
    let review = &read.review;
    let said = &review.summary;
    let texts = said.argv.iter().chain(&said.env_names).chain(&said.note);
    let texts = texts.map(String::len);
    let folder = said.directory.as_deref().map(Path::to_string_lossy);
    let length = texts.sum::<usize>() + folder.as_ref().map_or(0, |folder| folder.len());
    if length > MOST_READ {
        return Err(Refused::new("what it would run is too long to show"));
    }
    let answer = Reviewed {
        argv: said.argv.clone(),
        directory: folder.map(Into::into),
        env_names: said.env_names.clone(),
        note: said.note.clone(),
        needs_owner: review.needs_owner,
        may_agree,
        revision: wire::Revision(read.revision.0),
        options_digest: digest(&review.options),
    };
    host.with(|server, _| server.read.insert(block, read));
    Ok(answer)
}

/// Why it can't be told that a person is at this client, which is in no block.
pub(super) fn doubt(one: &Client) -> Option<&'static str> {
    if one.has_left {
        return Some(
            "this program was started in or for a block, and is not in it: start it from outside of \
             phux, or say yes in another window",
        );
    }
    (one.caller.evidence != Evidence::Issued)
        .then_some("phux can't tell which program asks (its server has to see your processes)")
}

/// Whether this is the owner, and not a program that runs in a block of this
/// computer or may do so. What runs on another device of theirs can't be told
/// from them.
pub(super) fn is_the_owner(one: &Client) -> bool {
    one.rights.is_owners() && is_outside(one) && one.kind == PrincipalKind::Human
}

fn is_outside(one: &Client) -> bool {
    one.caller.block.is_none() && doubt(one).is_none()
}

/// Whether the owner said yes before, to whoever has this key.
fn has_the_key(one: &Client, block: &Block) -> bool {
    one.rights.is_key_to(block.key) && is_outside(one)
}

fn may_start(one: &Client, block: &Block, review: &Review) -> Answer {
    if !review.needs_owner || is_the_owner(one) || has_the_key(one, block) {
        return Ok(());
    }
    let at = block.alias.0;
    let is_outside = one.caller.block.is_none();
    let doubt = doubt(one).filter(|_| is_outside);
    let how = doubt.unwrap_or("press Enter in it, and not from inside of another block");
    let why = format!("@{at} would run a command again, and only a person may say so: {how}");
    Err(No::new(ErrorCode::PreconditionFailed, "needs_owner", why))
}

impl Server {
    /// The block, if this client may know of it.
    pub(super) fn known_to(&self, one: &Client, block: BlockKey) -> Option<&Block> {
        let row = self.known.block(block)?;
        one.viewer().sees_row(row).then_some(row)
    }

    /// Start a block again with what the client read, or with what its creator
    /// says now.
    pub(super) fn run_again(
        &mut self,
        client: u32,
        mut ask: Apply,
        again: Again,
        now: Stamp,
    ) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let row = self.known_to(one, again.block);
        let row = row.ok_or_else(|| not_found("that block"))?;
        if let Some(wanted) = again.digest {
            let read = self.read.get(&again.block);
            let read = read.filter(|read| digest(&read.review.options) == wanted);
            let read = read.filter(|read| read.holds(self, again.block));
            let read = read.ok_or_else(read_again)?;
            may_start(one, row, &read.review)?;
            let options = &read.review.options;
            ask.options = Some(vec![wire::Opaque::new(
                &options.format,
                options.bytes.clone(),
            )]);
            return self.apply_with(client, ask, None, now);
        }
        let may_all = !one.rights.holds();
        // What is refused, or waits for the owner, does so before its creator
        // is asked.
        self.change(client, (ask.clone(), None), now, Registry::would)?;
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        if one.calls >= MOST_CALLS {
            let why = "this client waits for too many answers";
            return Err(No::new(ErrorCode::ResourceExhausted, "busy", why));
        }
        let Some(host) = self.host() else {
            return Ok(());
        };
        if let Some(one) = self.clients.get_mut(&client) {
            one.calls += 1;
        }
        tokio::task::spawn_local(async move {
            let said = self::ask(&host, again.block).await;
            host.with(|server, now| server.said(client, ask, (again.block, may_all), said, now));
        });
        Ok(())
    }

    /// Its creator said what it would run.
    fn said(
        &mut self,
        client: u32,
        ask: Apply,
        (block, may_all): (BlockKey, bool),
        said: Result<Read, Refused>,
        now: Stamp,
    ) {
        let Some(one) = self.clients.get_mut(&client) else {
            return;
        };
        one.calls -= 1;
        let (request, operation) = (ask.request_id, ask.operation);
        // The owner approved this while it was asked for: that still holds.
        let is_approved = may_all && one.rights.holds();
        let start = |server: &mut Self| server.start_said(client, ask, block, said, now);
        let done = if is_approved {
            self.as_approved(client, start)
        } else {
            start(self)
        };
        if let Err(no) = done {
            self.say(client, no.failed(Some(request), Some(operation)));
        }
    }

    fn start_said(
        &mut self,
        client: u32,
        ask: Apply,
        block: BlockKey,
        said: Result<Read, Refused>,
        now: Stamp,
    ) -> Answer {
        let read =
            said.map_err(|why| No::new(ErrorCode::PreconditionFailed, "not_reviewed", why.why))?;
        // A key may have been given while its creator was asked.
        if !read.holds(self, block) {
            return Err(read_again());
        }
        let review = read.review;
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let row = self.known_to(one, block);
        may_start(one, row.ok_or_else(|| not_found("that block"))?, &review)?;
        self.apply_with(client, ask, Some(review.options), now)
    }

    /// Forget what was read of blocks that are not as they were.
    pub(super) fn forget_read(&mut self) {
        let known = &self.known;
        self.read.retain(|block, read| {
            let row = known.block(*block);
            row.is_some_and(|row| row.revision == read.revision)
        });
    }
}

/// A block that is over, with the run that ended. One that came along from
/// 1.x had none here.
pub(super) type Ended = (BlockKey, Option<RunId>);
/// The same by who made them.
pub(super) type Over = BTreeMap<CreatorName, Vec<Ended>>;

pub(super) fn over(host: &Host) -> Over {
    let mut over = Over::new();
    host.with(|server, _| {
        for block in server.known.blocks().filter(|block| is_over(block)) {
            let of = over.entry(block.made_by.creator.clone()).or_default();
            of.push((block.key, run_of(block)));
        }
    });
    over
}

/// What ended with a server, of any kind: nobody saw how, and nobody had asked
/// it to stop. It may be an earlier server than the last one, if nothing was to
/// begin by itself then.
pub(super) fn with_a_server(host: &Host) -> Vec<Ended> {
    let ended = |block: &Block| {
        let run = block.run.as_deref()?;
        let outcome = run.outcome.as_ref()?;
        let is_so = *outcome == Outcome::Unobserved.into() && run.stop.is_none();
        (is_so && block.facts.can_run_again).then_some((block.key, Some(run.id)))
    };
    host.with(|server, _| server.known.blocks().filter_map(ended).collect())
}

fn run_of(block: &Block) -> Option<RunId> {
    block.run.as_ref().map(|run| run.id)
}

/// After a start of the server, of what was `over` before anyone came in: start
/// `ended` again where nobody has to agree to that, once. Every other one says
/// what it would run, without the arguments, as these may hold a secret. No
/// creator waits for another one.
pub(super) async fn stopped(host: &Host, over: Over, ended: &[Ended]) {
    let all = over.into_iter();
    join_all(all.map(|(creator, blocks)| stopped_of(host, creator, blocks, ended))).await;
}

/// The same for one that ended only after others came in.
pub(super) async fn late(host: &Host, block: BlockKey, run: RunId) {
    let creator = host.with(|server, _| {
        let block = server.known.block(block)?;
        Some(block.made_by.creator.clone())
    });
    if let Some(creator) = creator {
        stopped_of(
            host,
            creator,
            vec![(block, Some(run))],
            &[(block, Some(run))],
        )
        .await;
    }
}

/// The same for the blocks of one creator. One that does not answer is asked
/// once.
async fn stopped_of(host: &Host, creator: CreatorName, blocks: Vec<Ended>, ended: &[Ended]) {
    if blocks.iter().any(|block| ended.contains(block))
        && let Err(why) = host.come_or_wait(&creator).await
    {
        tracing::info!(%creator, why, "its blocks stay as they ended");
        return;
    }
    for (block, run) in blocks {
        // Somebody may have started it meanwhile, and it may have ended again.
        let is_as_it_was = |row: &Block| run_of(row) == run;
        if !host.with(|server, _| server.known.block(block).is_some_and(is_as_it_was)) {
            continue;
        }
        let goes_on = ended.contains(&(block, run));
        match ask_soon(host, block).await {
            Ok(Ok(read)) if read.review.needs_owner || !goes_on => {
                let seen = (block, read.revision);
                host.with(|server, now| server.name_stopped(seen, read.review.summary, now));
            }
            Ok(Ok(read)) => by_itself(host, block, read.revision, read.review.options),
            Ok(Err(why)) => {
                tracing::info!(%block, why = why.why, "a block stays as it ended");
            }
            Err(_) => {
                tracing::warn!(%creator, "it does not say what would run: its blocks stay as they ended");
                return;
            }
        }
    }
}

fn by_itself(host: &Host, block: BlockKey, expected: Revision, options: Opaque) {
    let op = Op::RunAgain {
        block,
        expected,
        options_digest: Some(digest(&options)),
    };
    let done = host.with(|server, now| server.settle(&op, vec![options], now));
    if let Err(why) = done {
        tracing::warn!(%block, %why, "a block was not started again");
    }
}

impl Server {
    /// The program itself said this while it ran, and nobody else does now.
    fn name_stopped(
        &mut self,
        (block, seen): (BlockKey, Revision),
        said: StartSummary,
        now: Stamp,
    ) {
        // It may have been started meanwhile, and speaks for itself.
        let row = self.known.block(block);
        if row.is_none_or(|row| row.revision != seen) {
            return;
        }
        let program = said.argv.first().map(Path::new);
        let name = program.and_then(Path::file_name);
        let title = Status {
            title: name.map(|name| name.to_string_lossy().into_owned()),
            ..Status::default()
        };
        let note = Status {
            note: said.note,
            ..Status::default()
        };
        let directory = Status {
            directory: said.directory,
            ..Status::default()
        };
        // Everyone in the session gets this, so it is held to what a creator
        // may say of a block that runs.
        let within = |status: Status| status.check().map_or_default(|()| status);
        let status = Status {
            title: within(title).title,
            note: within(note).note,
            ..within(directory)
        };
        let status = same::status(&status).into();
        let news = self.live.status(&self.known, block, status, now);
        self.announce(&news);
    }
}
