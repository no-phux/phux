//! Who a program is that asks before its start is on record, or after its block
//! is gone.

use std::os::unix::process::{CommandExt as _, parent_id};
use std::pin::pin;
use std::process::{Child, Command};
use std::sync::Arc;

use phux_client_core::blocks::OpenTab;
use phux_core::block::{BlockKey, CreatorName, Evidence, FlavorName, Opaque};
use phux_creator_kit::toy::Echo;
use phux_resource::creator::{
    BlockPort, Call, CallFailed, Creator, CreatorPort, Declaration, Local, Refused, Resume, Review,
    Start, StartFailed, Started,
};
use phux_resource::proc_query::proc_identity;
use tokio::net::UnixStream;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::*;
use crate::auth::ConnectionIdentity;
use crate::creators::{ConnId, Said};
use crate::policy::{ConnectionGrant, ScopedPolicy};
use crate::server::again::is_the_owner;
use crate::server::listeners::{Guests, Who};
use crate::server::rights::tests::guest::{Place, opening, same};

const NAME: &str = "toy.program";

/// A line with a program of its own, as a terminal has.
#[derive(Debug)]
struct Programs {
    echo: Echo,
    name: CreatorName,
    runs: UnboundedSender<Child>,
}

impl Programs {
    fn run(&self) -> std::io::Result<u32> {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        // SAFETY: `setsid` is async-signal-safe.
        unsafe {
            command.pre_exec(|| Ok(nix::unistd::setsid().map(drop)?));
        }
        let child = command.spawn()?;
        let pid = child.id();
        self.runs.send(child).map_err(std::io::Error::other)?;
        Ok(pid)
    }
}

impl Creator for Programs {
    fn declare(&self) -> Declaration {
        let mut said = self.echo.declare();
        said.name = self.name.clone();
        said
    }

    fn registered(&self, core: CreatorPort) {
        self.echo.registered(core);
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        let pid = self.run();
        let started = self.echo.start(start, core);
        Box::pin(async move {
            let pid = pid.map_err(|why| StartFailed {
                stage: "program".into(),
                errno: why.raw_os_error(),
                why: why.to_string(),
            })?;
            Ok(Started {
                proc: proc_identity(pid.cast_signed()),
                ..started.await?
            })
        })
    }

    fn review(
        &self,
        flavor: &FlavorName,
        saved: &Opaque,
        kept: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        self.echo.review(flavor, saved, kept)
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.echo.resume(resume, core)
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        self.echo.call(call)
    }
}

/// A block whose program runs, and the server has not heard so yet.
struct Young {
    place: Place,
    block: BlockKey,
    child: Child,
    line: (ConnId, Said),
}

impl Drop for Young {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl Young {
    async fn new() -> Tested<Self> {
        let place = Place::new().await?;
        let (runs, mut started) = unbounded_channel();
        let programs = Arc::new(Programs {
            echo: Echo::default(),
            name: NAME.parse()?,
            runs,
        });
        let (id, said, pump) = place.link(NAME, programs).await?;
        pump.abort();
        let mut owner = place.join(&ConnectionGrant::owner());
        let opens = Request::open_tab(place.ours, None, &OpenTab::of(opening(NAME)?));
        let made = owner.apply(&opens).await?.map_err(|no| no.message)?;
        let block = same(&made.blocks.first().ok_or("no block")?.block.block)?;
        let child = started.try_recv()?;
        Ok(Self {
            place,
            block,
            child,
            line: (id, said),
        })
    }

    /// What was said of it is heard from now on.
    fn goes_on(&self) -> JoinHandle<()> {
        let (id, said) = self.line.clone();
        tokio::task::spawn_local(self.place.host.clone().pump(id, said))
    }

    fn pid(&self) -> i32 {
        self.child.id().cast_signed()
    }

    /// Who that process is, once it said hello.
    async fn who(&self, pid: i32) -> Tested<Who> {
        let (_there, here) = UnixStream::pair()?;
        let mut identity = ConnectionIdentity::from(peer_identity_from_uds(&here)?);
        identity.peer.pid = Some(pid.cast_unsigned());
        let guests = Guests::new(Arc::new(ScopedPolicy::local()));
        let who = guests.who(&self.place.host, &identity).await;
        who.ok_or_else(|| "it was not let in".into())
    }

    fn counts_as_the_owner(&self, who: Who) -> bool {
        let guest = self.place.lets_in(who, &Hello::new("a program"));
        let of = |server: &Server| server.clients.get(&guest.id).is_some_and(is_the_owner);
        self.place.host.with(|server, _| of(server))
    }
}

#[tokio::test(start_paused = true)]
async fn a_program_is_in_its_block_also_when_it_asks_at_once() -> Tested {
    local(async {
        let young = Young::new().await?;
        let mut asks = pin!(young.who(young.pid()));
        tokio::select! {
            biased;
            _ = &mut asks => return Err("it did not wait".into()),
            () = tokio::task::yield_now() => {}
        }
        drop(young.goes_on());
        let who = asks.await?;
        assert_eq!(who.caller.block.map(|of| of.block), Some(young.block));
        assert_eq!(who.caller.evidence, Evidence::SameSession);
        assert!(!young.counts_as_the_owner(who));
        Ok(())
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_program_whose_start_is_never_on_record_is_not_the_owner() -> Tested {
    local(async {
        let young = Young::new().await?;
        let who = young.who(young.pid()).await?;
        assert_eq!(who.caller.block, None);
        assert_eq!(who.caller.evidence, Evidence::Unconfirmed);
        assert!(!young.counts_as_the_owner(who));
        Ok(())
    })
    .await
}

/// The person's own programs are not below the server.
#[tokio::test(start_paused = true)]
async fn nobody_else_waits_for_a_start() -> Tested {
    local(async {
        let young = Young::new().await?;
        let before = Instant::now();
        let who = young.who(parent_id().cast_signed()).await?;
        assert_eq!(before.elapsed(), Duration::ZERO);
        assert_eq!(who.caller.evidence, Evidence::Issued);
        assert!(young.counts_as_the_owner(who));
        // Nor does this server itself.
        let own = young.who(std::process::id().cast_signed()).await?;
        assert_eq!(before.elapsed(), Duration::ZERO);
        assert_eq!(own.caller.evidence, Evidence::Issued);
        Ok(())
    })
    .await
}

/// It ignored that it was told to end, and asks once the block is gone.
#[tokio::test(start_paused = true)]
async fn a_program_that_outlives_its_block_is_not_the_owner() -> Tested {
    local(async {
        let young = Young::new().await?;
        drop(young.goes_on());
        let who = young.who(young.pid()).await?;
        assert_eq!(who.caller.block.map(|of| of.block), Some(young.block));
        let mut owner = young.place.join(&ConnectionGrant::owner());
        let closes = Request::close(CloseTarget::Block(young.block), 0);
        owner.apply(&closes).await?.map_err(|no| no.message)?;
        let who = young.who(young.pid()).await?;
        assert_eq!(who.caller.block, None);
        assert_eq!(who.caller.evidence, Evidence::Unconfirmed);
        assert!(who.has_left);
        assert!(!young.counts_as_the_owner(who));
        Ok(())
    })
    .await
}

/// A hook runs in the session of the server, and so does what it starts.
#[tokio::test(start_paused = true)]
async fn what_the_server_runs_itself_is_not_taken_for_such_a_program() -> Tested {
    local(async {
        let young = Young::new().await?;
        drop(young.goes_on());
        let mut hook = Command::new("/bin/sleep");
        let mut hook = hook.arg("60").process_group(0).spawn()?;
        let who = young.who(hook.id().cast_signed()).await;
        hook.kill()?;
        hook.wait()?;
        let who = who?;
        assert_eq!(who.caller.evidence, Evidence::Issued);
        assert!(!who.has_left);
        Ok(())
    })
    .await
}
