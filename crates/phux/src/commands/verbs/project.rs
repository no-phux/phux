//! `phux project`: the session of a checkout, made in one
//! request with all that its recipe asks for.

use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same, terminal};
use phux_client::project_identity::discover;
use phux_client::session::same_place;
use phux_client_core::blocks::{OpenStack, OpenTab, Opening, Request};
use phux_core::SessionLifetime;
use phux_core::block::{FlavorRef, LayoutNode, Opaque, Split};
use phux_core::resource::TerminalLaunch;
use phux_core::session::Attrs;
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::AttachTarget;

use super::open::is_taken;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes, done, there};
use crate::commands::attach::interactive_tty_preflight;
use crate::commands::launch::{self, Ready};
use crate::commands::ls::local_hostname;
use crate::commands::project::recipe::{PanePlan, TabPlan, What};
use crate::commands::{JsonOpt, LaunchArgs, SpawnSplit};
use crate::output::quoted;

/// The session a checkout is to have.
pub(crate) struct Checkout<'a> {
    /// Its name in `config.toml`, if it has one.
    pub(crate) project: Option<&'a str>,
    /// What its worktrees have in common.
    pub(crate) label: String,
    pub(crate) root: &'a Path,
    pub(crate) session: String,
}

/// Make or find that session, and show it. `recipe` reads what goes into a new
/// one, and may ask the person whether it may run.
pub(crate) fn open(
    socket: &Path,
    want: Checkout<'_>,
    recipe: impl FnOnce() -> Result<Vec<TabPlan>, ExitCode>,
) -> ExitCode {
    match there(socket.to_owned(), true) {
        Ok((runtime, server)) => done(runtime, server, |server| opened(server, want, recipe)),
        Err(code) => code,
    }
}

async fn opened(
    mut server: Server,
    want: Checkout<'_>,
    recipe: impl FnOnce() -> Result<Vec<TabPlan>, ExitCode>,
) -> Done {
    if !server.json {
        if let Err(code) = interactive_tty_preflight() {
            return Ok(code);
        }
        server.check_outside().await?;
    }
    let is_new = !server.has_session_of(&want).await?;
    let created = if is_new {
        let plans = match recipe() {
            Ok(plans) => plans,
            Err(code) => return Ok(code),
        };
        let mut tabs = Vec::new();
        for plan in plans {
            match server.tab(plan).await? {
                Ok(tab) => tabs.push(tab),
                Err(code) => return Ok(code),
            }
        }
        // The question may have waited for an hour.
        server.again().await?;
        make(&mut server, &want, &tabs).await?
    } else {
        false
    };
    if !server.json {
        let target = AttachTarget::ByName(want.session);
        return server.present(target, None).await;
    }
    let first = server.first_of(&want.session).await?;
    Ok(crate::output::json(&serde_json::json!({
        "schema_version": 1,
        "project": want.project,
        "path": want.root,
        "session": want.session,
        "created": created,
        "terminal_id": first,
    })))
}

/// Whether it was made here. Somebody else may have been faster, and that is
/// as good if it is for the same checkout.
async fn make(server: &mut Server, want: &Checkout<'_>, tabs: &[OpenTab]) -> Result<bool, Refusal> {
    let attrs = Attrs {
        project: Some(want.label.clone()),
        directory: Some(want.root.to_owned()),
        repository: discover(want.root, &local_hostname(), want.project).map(Box::new),
        ..Attrs::default()
    };
    let lifetime = SessionLifetime::Persistent;
    let create = Request::create_session(want.session.clone(), lifetime, attrs, tabs);
    match server.make(None, &create).await {
        Ok(applied) if server.json => server.made(&applied).await.map(|_| true),
        // Whoever looks at it sees what became of its programs.
        Ok(_) => Ok(true),
        Err(why) if is_taken(&why) => {
            server.has_session_of(want).await?;
            Ok(false)
        }
        Err(why) => Err(why.into()),
    }
}

impl Server {
    /// The number of the block that its first tab begins with. A session that
    /// was emptied has none.
    async fn first_of(&mut self, session: &str) -> Result<Option<u32>, Refusal> {
        let line = self.known_session(session).await?;
        self.watch(&line).await?;
        let view = self.view()?;
        let first = view
            .tabs()
            .next()
            .and_then(|tab| Some(tab.layout.leaves().first()?.default_front()));
        Ok(first
            .and_then(|key| view.block(key))
            .map(|block| block.alias.0))
    }

    /// Whether the session is there. One of that name that was made elsewhere
    /// is refused.
    async fn has_session_of(&mut self, want: &Checkout<'_>) -> Result<bool, Refusal> {
        let Some(line) = self.session(&want.session).await? else {
            return Ok(false);
        };
        let attrs: Attrs = same(&line.session.attrs).map_err(LinkError::from)?;
        if (attrs.directory.as_deref()).is_some_and(|at| same_place(at, want.root)) {
            return Ok(true);
        }
        let name = quoted(&want.session);
        let message = format!(
            "there is a session {name}, and it was not made for {}",
            want.root.display()
        );
        let remedy = format!("`phux rename {name} NAME` gives that one another name");
        Err(Refusal::new(
            codes::WORKSPACE,
            message,
            remedy,
            EXIT_FAILURE,
        ))
    }

    async fn tab(&mut self, plan: TabPlan) -> Result<Result<OpenTab, ExitCode>, Refusal> {
        let mut openings = Vec::new();
        for pane in plan.panes {
            match self.pane(pane).await? {
                Ok(opening) => openings.push(Some(opening)),
                Err(code) => return Ok(Err(code)),
            }
        }
        let layout = laid_out(plan.layout, &mut openings)
            .ok_or_else(|| LinkError::Nonsense("a recipe has a pane twice".to_owned()))?;
        Ok(Ok(OpenTab {
            name: Some(plan.name),
            locked: false,
            layout,
        }))
    }

    async fn pane(&mut self, pane: PanePlan) -> Result<Result<Opening, ExitCode>, Refusal> {
        let mut launch = TerminalLaunch {
            cwd: Some(pane.cwd.clone()),
            env: pane.env.into_iter().collect(),
            ..TerminalLaunch::default()
        };
        match pane.what {
            What::Block { flavor, options } => {
                return self.other(&pane.label, &flavor, options).await.map(Ok);
            }
            What::Program(argv) => launch.argv = argv.unwrap_or_default(),
            What::Integration(name) => {
                let args = LaunchArgs {
                    integration: Some(name),
                    list: false,
                    print: false,
                    acp: false,
                    session: None,
                    json: JsonOpt { json: self.json },
                    target: None,
                    split: SpawnSplit::Vertical,
                    ratio: 0.5,
                    cwd: Some(pane.cwd),
                    extra: Vec::new(),
                };
                let ready = match launch::prepare(args) {
                    Ready::Done(code) => return Ok(Err(code)),
                    Ready::Native => return Err(super::no_acp()),
                    Ready::Terminal(ready) => ready,
                };
                launch.argv = ready.argv().to_vec();
                launch.env.extend(ready.env());
                launch.restore = ready.restore().map_err(LinkError::Nonsense)?;
            }
        }
        Ok(Ok(terminal(launch)?))
    }

    /// A block of any kind that a creator on this server makes.
    async fn other(
        &mut self,
        label: &str,
        flavor: &str,
        options: Option<serde_json::Value>,
    ) -> Result<Opening, Refusal> {
        let all = self.link.flavors(None, None).await?;
        let all = all.iter().map(|(line, _)| &line.made_by);
        let all = all.map(|by| format!("{}/{}", by.creator, by.flavor));
        let there = format!("there are {}", all.collect::<Vec<_>>().join(", "));
        let refused =
            |message: String| Refusal::new(codes::WORKSPACE, message, there.clone(), EXIT_USAGE);
        let (creator, name) = match flavor.split_once('/') {
            Some((creator, name)) => (Some(creator), name),
            None => (None, flavor),
        };
        let creator = creator.map(str::parse::<wire::CreatorName>).transpose();
        let creator = creator.map_err(|why| refused(format!("{label}: {why}")))?;
        let mut found = self.link.flavors(Some(name), creator.as_ref()).await?;
        if found.len() > 1 {
            found.retain(|(line, _)| line.default);
        }
        let (Some((line, usual)), None) = (found.pop(), found.pop()) else {
            let message = format!(
                "{label}: no single kind of block is called {}",
                quoted(flavor)
            );
            return Err(refused(message));
        };
        if line.made_by.creator.as_str() == "phux.terminal" {
            let message = format!("{label}: a terminal is asked for with `command`");
            let remedy = "a pane without `command` and `block` is your shell";
            return Err(Refusal::new(codes::WORKSPACE, message, remedy, EXIT_USAGE));
        }
        let made_by: FlavorRef = same(&*line.made_by).map_err(LinkError::from)?;
        let told = Opaque {
            format: usual.format.as_str().into(),
            bytes: options.map_or(usual.bytes, |options| options.to_string().into()),
        };
        Ok(Opening::new(made_by, told))
    }
}

/// The layout with the blocks in it. `None` when one is there twice.
fn laid_out(
    node: LayoutNode<usize>,
    panes: &mut [Option<Opening>],
) -> Option<LayoutNode<OpenStack>> {
    Some(match node {
        LayoutNode::Leaf(pane) => LayoutNode::Leaf(OpenStack {
            blocks: vec![panes.get_mut(pane)?.take()?],
            front: 0,
        }),
        LayoutNode::Split(split) => {
            let Split {
                axis,
                share,
                first,
                second,
                ..
            } = *split;
            let first = laid_out(first, panes)?;
            LayoutNode::split(axis, share, first, laid_out(second, panes)?)
        }
    })
}

/// Put a session under the name of a project, or take it out.
pub(crate) fn link(socket: &Path, session: &str, project: Option<&str>) -> ExitCode {
    let link = async |mut server: Server| {
        let line = server.known_session(session).await?;
        let key = same(&line.session.key).map_err(LinkError::from)?;
        let project = project.map(|name| name.trim().to_owned());
        let request = Request::set_project(key, project.clone());
        server.done(&request).await?;
        let name = &line.session.name;
        if server.json {
            return Ok(crate::output::json(&serde_json::json!({
                "schema_version": 1,
                "session": name,
                "session_id": line.session.key,
                "project": project,
            })));
        }
        match project {
            Some(project) => outln!("linked session {} to {}", quoted(name), quoted(project)),
            None => outln!("unlinked session {}", quoted(name)),
        }
        Ok(ExitCode::SUCCESS)
    };
    match there(socket.to_owned(), false) {
        Ok((runtime, server)) => done(runtime, server, link),
        Err(code) => code,
    }
}
