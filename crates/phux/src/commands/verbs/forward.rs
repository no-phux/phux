//! `phux forward`. It runs until Ctrl-C, or until other clients
//! have ended all that it listened for.
//!
//! While the server is away the ports here stay taken, and refuse. When it is
//! back they work again, and the ones there are asked for anew.

mod here;
mod keys;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::Link;
use phux_client::blocks::forward::{Calls, Failed, Here, to_here};
use phux_client_runtime::control::forward::{LocalTarget, target_label};
use phux_config::machine_policy::Feature;
use phux_protocol::forward::{ForwardListener, ForwardSpec};
use phux_protocol::v2::forward::{ANNOUNCE, LIST, LISTEN, NEXT, Named, News, STOP};
use serde_json::json;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{Done, EXIT_USAGE, Refusal, Server, codes, connect_within};
use crate::commands::attach::far::{given_up, last_try};
use crate::commands::forward::{Plan, Spec};
use crate::commands::forward_list::{closed_json, listed_json, print_table};
use crate::commands::{ForwardAction, ForwardArgs};

/// How long to wait before the server is asked for again.
const AGAIN: Duration = Duration::from_secs(1);

/// How long it may take to be there again. The server here takes up to 12 s
/// to dial a linked computer.
const DIALS: Duration = Duration::from_secs(20);

/// How long a port there is asked for again. A server that has not noticed yet
/// that the old connection is gone holds it for that.
const STILL_HELD: Duration = Duration::from_secs(35);

pub(super) async fn run(mut server: Server, args: ForwardArgs) -> Done {
    match args.action {
        Some(ForwardAction::Ls { json, .. }) => list(&mut server, json).await,
        Some(ForwardAction::Close { id, json, .. }) => close(&mut server, id, json).await,
        None => tokio::select! {
            done = forward(server, args) => done,
            _ = tokio::signal::ctrl_c() => Ok(ExitCode::SUCCESS),
        },
    }
}

async fn forward(mut server: Server, args: ForwardArgs) -> Done {
    if let Some(no) = crate::commands::policy::locked(Feature::Forwarding) {
        return Err(Refusal::from_error(no, EXIT_USAGE));
    }
    let mut plan = match Plan::parse(&args) {
        Ok(plan) => plan,
        Err(code) => return Ok(code),
    };
    if args.agent {
        return keys::serve(server, args.yes).await;
    }
    if !plan.forwards_anything() {
        error!("nothing to forward: give -L, -R, a pane (@N), or --agent");
        return Ok(ExitCode::from(EXIT_USAGE));
    }
    if let Some(pane) = &plan.pane {
        let of = server.block(&pane.target()).await?;
        let ports = super::resource::ports(&mut server, &of).await?;
        let ports = ports.ok_or_else(|| {
            let what = of.made_by.flavor.as_str();
            let message = format!(
                "cannot tell which ports {} listens on: its {what} does not say",
                pane.label()
            );
            Refusal::new(codes::CLI_ERROR, message, "", super::EXIT_FAILURE)
        })?;
        plan.pane_ports = match pane.pick(&ports.ports) {
            Ok(ports) => ports,
            Err(why) => {
                error!("{why}");
                return Ok(ExitCode::FAILURE);
            }
        };
    }
    Forwards::begin(server, &plan).await
}

async fn list(server: &mut Server, json: bool) -> Done {
    let listed = server.link.read_host(LIST, &json!({})).await?;
    let listed: Vec<ForwardListener> = serde_json::from_value(listed)
        .map_err(|why| Refusal::new(codes::TRANSPORT, why.to_string(), "", super::EXIT_FAILURE))?;
    if json {
        return Ok(crate::output::json(&listed_json(&listed)));
    }
    print_table(&listed);
    Ok(ExitCode::SUCCESS)
}

async fn close(server: &mut Server, id: u64, json: bool) -> Done {
    server.link.call_host(STOP, &json!(Named { id })).await?;
    if json {
        return Ok(crate::output::json(&closed_json(id)));
    }
    outln!("Closed forward listener {id}");
    Ok(ExitCode::SUCCESS)
}

/// All that one run forwards.
struct Forwards {
    /// Where the server listens.
    socket: PathBuf,
    /// The server, while it is there, for the ports here.
    server: watch::Sender<Option<Calls>>,
    here: Vec<Local>,
    there: Vec<Reverse>,
    /// Those that the server could not listen for again yet.
    held: Vec<Reverse>,
}

/// A port here that reaches one there. Dropped, it is over, and so is all
/// that it carries.
struct Local {
    listens: Here,
    /// Its number on the server, which only lists it.
    id: Option<u64>,
}

/// A port there that reaches one here.
struct Reverse {
    spec: ForwardSpec,
    to: LocalTarget,
    id: Option<u64>,
}

impl Reverse {
    /// What it reaches is only ever what was typed here.
    fn of(spec: &Spec) -> Self {
        let to = if spec.unix {
            LocalTarget::Unix(spec.host.clone())
        } else {
            LocalTarget::Tcp {
                host: spec.host.clone(),
                port: spec.port,
            }
        };
        let (host, port) = to.listed();
        let spec = ForwardSpec {
            listen_host: spec.bind.clone(),
            listen_port: spec.local_port,
            host,
            port,
        };
        Self { spec, to, id: None }
    }

    fn at(&self) -> String {
        target_label(&self.spec.listen_host, self.spec.listen_port)
    }

    /// Have the server listen, on the same port as before once it did.
    async fn listen(&mut self, calls: &Calls) -> Result<(), Failed> {
        self.id = None;
        let asked = calls.call(LISTEN, &self.spec).get::<ForwardListener>();
        let listens = asked.await?;
        self.spec.listen_port = listens.spec.listen_port;
        self.id = Some(listens.id);
        let there = target_label(&listens.spec.listen_host, listens.spec.listen_port);
        if self.spec.listen_host == "localhost" && listens.spec.listen_host != "localhost" {
            let port = listens.spec.listen_port;
            let to = self.to.label();
            warn!("the server could not also listen on [::1]:{port}; only {there} reaches {to}");
        }
        Ok(())
    }
}

impl Forwards {
    async fn begin(server: Server, plan: &Plan) -> Done {
        let (calls, _) = watch::channel(None);
        let here = match here::all(plan, &calls) {
            Ok(here) => here,
            Err(why) => {
                error!("{why}");
                return Ok(ExitCode::FAILURE);
            }
        };
        let here = here.into_iter().map(|listens| Local { listens, id: None });
        let mut all = Self {
            socket: server.socket,
            server: calls,
            here: here.collect(),
            there: plan.reverse.iter().map(Reverse::of).collect(),
            held: Vec::new(),
        };
        all.serve(server.link).await
    }

    async fn serve(&mut self, mut link: Link) -> Done {
        let mut is_first = true;
        loop {
            let (calls, over) = Calls::over(link);
            let served = self.served(&calls, is_first).await;
            self.server.send_replace(None);
            match served {
                Ok(()) => {
                    info!(
                        "no forward is left: other clients closed them, or the server could not listen again"
                    );
                    return Ok(ExitCode::SUCCESS);
                }
                Err(Failed::Refused(why)) => {
                    error!("{why}");
                    return Ok(ExitCode::FAILURE);
                }
                Err(Failed::Lost) => {}
            }
            // Another client may have asked this one to leave.
            if let Ok(why) = over.await
                && !why.is_lost()
            {
                return Err(why.into());
            }
            warn!("lost the phux connection; open connections were closed, reconnecting");
            link = back(&self.socket).await?;
            is_first = false;
        }
    }

    /// Until the server is away, or nothing is left.
    async fn served(&mut self, calls: &Calls, is_first: bool) -> Result<(), Failed> {
        self.listen_there(calls, is_first).await?;
        self.announce(calls).await?;
        self.server.send_replace(Some(calls.clone()));
        if is_first {
            self.print();
        } else {
            info!("reconnected");
        }
        let until = Instant::now() + STILL_HELD;
        while !(self.here.is_empty() && self.there.is_empty() && self.held.is_empty()) {
            match self.news(calls, until).await? {
                None => {}
                Some(News::Accepted { listener, id }) => {
                    let of = self.there.iter().find(|one| one.id == Some(listener));
                    if let Some(of) = of {
                        let carried = to_here(calls.clone(), id, of.to.clone());
                        tokio::spawn(async move {
                            if let Err(why) = carried.await {
                                warn!("{why}");
                            }
                        });
                    }
                }
                Some(News::Stopped { listener }) => self.was_stopped(listener),
            }
        }
        Ok(())
    }

    /// What the server says next. Meanwhile the ports in [`Self::held`] are
    /// asked for again.
    async fn news(&mut self, calls: &Calls, until: Instant) -> Result<Option<News>, Failed> {
        let next = calls.read(NEXT, &json!({})).get();
        tokio::pin!(next);
        while !self.held.is_empty() {
            tokio::select! {
                news = &mut next => return news,
                () = tokio::time::sleep(AGAIN) => self.ask_again(calls, until).await?,
            }
        }
        if self.here.is_empty() && self.there.is_empty() {
            return Ok(None);
        }
        next.await
    }

    /// At first all have to listen. Later the others go on without one.
    async fn listen_there(&mut self, calls: &Calls, is_first: bool) -> Result<(), Failed> {
        let mut all = std::mem::take(&mut self.there);
        all.append(&mut self.held);
        let mut all = all.into_iter();
        while let Some(mut one) = all.next() {
            match one.listen(calls).await {
                Ok(()) => self.there.push(one),
                Err(Failed::Refused(_)) if !is_first => self.held.push(one),
                Err(why) => {
                    // The next connection asks for them all.
                    self.held.push(one);
                    self.held.extend(all);
                    return Err(why);
                }
            }
        }
        Ok(())
    }

    async fn ask_again(&mut self, calls: &Calls, until: Instant) -> Result<(), Failed> {
        let is_last = Instant::now() >= until;
        for mut one in std::mem::take(&mut self.held) {
            match one.listen(calls).await {
                Ok(()) => self.there.push(one),
                Err(Failed::Refused(why)) if is_last => {
                    let to = one.to.label();
                    warn!("{why}; nothing more reaches {to} that way");
                }
                Err(_) => self.held.push(one),
            }
        }
        Ok(())
    }

    /// Have the server list those here. It lists only so many of one client,
    /// and the others work as well.
    async fn announce(&mut self, calls: &Calls) -> Result<(), Failed> {
        let mut is_any = false;
        for one in &mut self.here {
            let spec = one.listens.spec();
            one.id = match calls.call(ANNOUNCE, &spec).get::<ForwardListener>().await {
                Ok(listed) => Some(listed.id),
                Err(Failed::Refused(_)) if is_any => None,
                Err(why) => return Err(why),
            };
            is_any = true;
        }
        Ok(())
    }

    fn was_stopped(&mut self, listener: u64) {
        for one in self.here.extract_if(.., |one| one.id == Some(listener)) {
            let (at, to) = (one.listens.at, one.listens.to());
            warn!("another client closed the forward on {at}; nothing more reaches {to}");
        }
        for one in self.there.extract_if(.., |one| one.id == Some(listener)) {
            let (port, to) = (one.spec.listen_port, one.to.label());
            warn!(
                "another client closed the forward from the server's port {port}; nothing more reaches {to}"
            );
        }
    }

    fn print(&self) {
        for one in &self.here {
            let (at, to) = (one.listens.at, one.listens.to());
            outln!("Forwarding {at} to {to} on the server; Ctrl-C stops");
        }
        for one in &self.there {
            let (at, to) = (one.at(), one.to.label());
            outln!("Forwarding {at} on the server to {to} here; Ctrl-C stops");
        }
    }
}

/// The server, once it is there again. Refused when it can't be reached any
/// more, as when it takes this computer no longer.
async fn back(socket: &Path) -> Result<Link, Refusal> {
    let mut said = None;
    loop {
        match connect_within(socket, DIALS).await {
            Ok(link) => return Ok(link),
            Err(why) if why.err.code == codes::UNSUPPORTED_SERVER => return Err(why),
            Err(_) => {}
        }
        if let Some(why) = given_up(socket) {
            return Err(why);
        }
        // Once for each reason.
        let why = last_try(socket).filter(|why| said.as_ref() != Some(why));
        if let Some(why) = why {
            warn!("{why}; trying again");
            said = Some(why);
        }
        tokio::time::sleep(AGAIN).await;
    }
}
