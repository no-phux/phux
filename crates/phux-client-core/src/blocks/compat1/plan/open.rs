//! Making a block, a tab or a session.

use phux_core::block::{
    FlavorRef, HostKey, LayoutNode, NewBlock, NewStack, NewTab, OnEnd, Opaque, PlaceAt, Reach,
    Share, Side, StartNow,
};
use phux_core::{Attrs, SessionKey, SessionLifetime};
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExt2};
use phux_protocol::ids::ResourceKind;
use phux_protocol::wire::frame::{
    CreatePlacement, EntryTarget, ExitPolicy, LaunchMode, LaunchSpec, SessionLifetime as Lifetime,
};

use super::{NewPane, Step, Steps};
use crate::blocks::compat1::Compat1;
use crate::blocks::compat1::answer::{no, not_here};
use crate::blocks::compat1::tabs::{direction, ratio};
use crate::blocks::outcome::Refused;

impl Compat1 {
    pub(super) fn make_session(
        &self,
        name: &str,
        lifetime: SessionLifetime,
        attrs: &Attrs,
        tabs: &[NewTab],
        options: &[Opaque],
        ensure: bool,
    ) -> Result<Step, Box<Refused>> {
        let launch = match tabs {
            [] => None,
            [tab] => {
                let block = only_block(tab)?;
                let plain = tab.name.is_none() && !tab.locked && block.name.is_none();
                self.needs(plain && block.on_end == OnEnd::Remove)?;
                self.needs(block.start == StartNow::Yes)?;
                let (kind, launch) = self.launch(block, options)?;
                self.needs(kind == ResourceKind::Terminal)?;
                Some(Box::new(launch))
            }
            _ => return Err(not_here()),
        };
        Ok(Step::Session {
            name: name.to_owned(),
            lifetime: wire_lifetime(lifetime),
            attrs: wire_attrs(attrs),
            launch,
            ensure,
        })
    }

    pub(super) fn open_block(
        &self,
        block: &NewBlock,
        options: &[Opaque],
        at: &PlaceAt,
        on: Option<HostKey>,
        locked: bool,
    ) -> Steps {
        self.needs(on.is_none() || on == self.authority)?;
        self.needs(!locked || self.has(ServerFeatureExt::TabLock))?;
        let (kind, launch) = self.launch(block, options)?;
        let session = self.target(at)?;
        let nowhere = matches!(at, PlaceAt::Detached { .. });
        if kind == ResourceKind::Process {
            self.needs(self.has2(ServerFeatureExt2::Process))?;
            if !nowhere {
                return Err(no("invalid", "a job has no picture to put in a tab"));
            }
        }
        // A lock needs to know which tab it was.
        let placement = self.placement(at, session).filter(|_| !locked);
        let then = (placement.is_none() && !nowhere).then(|| at.clone());
        Ok(vec![Step::Create(Box::new(NewPane {
            session,
            kind,
            launch,
            name: block.name.clone(),
            on_exit: match block.on_end {
                OnEnd::Remove => ExitPolicy::Remove,
                OnEnd::Keep => ExitPolicy::Retain,
            },
            mode: match block.start {
                StartNow::Later => LaunchMode::Deferred,
                _ => LaunchMode::Immediate,
            },
            placement,
            then,
            locked,
        }))])
    }

    /// The place, if 1.x can make a block right there.
    fn placement(&self, at: &PlaceAt, session: SessionKey) -> Option<CreatePlacement> {
        if !self.has(ServerFeatureExt::CreatePlacement) {
            return None;
        }
        match at {
            PlaceAt::NewTab {
                index: None,
                name: None,
                ..
            } => Some(CreatePlacement::NewGroup),
            PlaceAt::Beside {
                block,
                side: side @ (Side::Right | Side::Below),
                share,
            } => {
                let layout = self.layout(session)?;
                let entry = layout.entry(*block)?;
                let EntryTarget::Member(resource) = entry.target else {
                    return None;
                };
                let old = self.resources.get(block)?;
                let run = old.activation.as_ref().filter(|_| old.live.is_some())?;
                Some(CreatePlacement::Beside {
                    entry: entry.entry,
                    resource,
                    instance: run.instance,
                    activation: run.id,
                    dir: direction(side.axis()),
                    ratio: ratio(share.unwrap_or(Share::HALF)),
                })
            }
            _ => None,
        }
    }

    /// What 1.x starts for a new block, if it can be one of its.
    fn launch(
        &self,
        block: &NewBlock,
        options: &[Opaque],
    ) -> Result<(ResourceKind, LaunchSpec), Box<Refused>> {
        let plain = block.key.is_none()
            && block.bound_to.is_none()
            && block.runs_in.is_none()
            && block.external.is_none()
            && !block.borrow
            && block.reach == Reach::Granted
            && block.start != StartNow::AlreadyRunning;
        self.needs(plain)?;
        let kind = kind(&block.made_by).ok_or_else(not_here)?;
        let options = options.first().filter(|options| !options.bytes.is_empty());
        let Some(options) = options else {
            self.needs(kind == ResourceKind::Terminal)?;
            return Ok((kind, LaunchSpec::default()));
        };
        self.needs(&*options.format == LAUNCH)?;
        let launch = serde_json::from_slice(&options.bytes);
        let launch = launch.map_err(|why| no("invalid", format!("its options: {why}")))?;
        let launch = wire_launch(launch).filter(|(of, _)| *of == kind);
        launch.ok_or_else(|| no("invalid", "its options are for something else"))
    }
}

/// The format of options that are a 1.x launch, as JSON.
const LAUNCH: &str = "v1.launch/1";

/// 1.x has no request that makes several.
pub(super) fn only_block(tab: &NewTab) -> Result<&NewBlock, Box<Refused>> {
    match &tab.layout {
        LayoutNode::Leaf(NewStack { blocks, .. }) if blocks.len() == 1 => Ok(&blocks[0]),
        _ => Err(not_here()),
    }
}

fn kind(made_by: &FlavorRef) -> Option<ResourceKind> {
    match (&*made_by.creator.to_string(), &*made_by.flavor.to_string()) {
        ("phux.terminal", "shell" | "command") => Some(ResourceKind::Terminal),
        ("phux.job", "command") => Some(ResourceKind::Process),
        _ => None,
    }
}

fn wire_launch(launch: phux_core::LaunchSpec) -> Option<(ResourceKind, LaunchSpec)> {
    let text = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
    match launch {
        phux_core::LaunchSpec::Terminal(old) => {
            let spec = LaunchSpec::new(old.argv)
                .with_cwd(old.cwd.map(text))
                .with_env(old.env)
                .with_restore(old.restore)
                .with_size(old.size);
            Some((ResourceKind::Terminal, spec))
        }
        phux_core::LaunchSpec::Process(old) => {
            let spec = LaunchSpec::new(old.argv)
                .with_cwd(old.cwd.map(text))
                .with_env(old.env);
            Some((ResourceKind::Process, spec))
        }
        _ => None,
    }
}

pub(super) const fn wire_lifetime(lifetime: SessionLifetime) -> Lifetime {
    match lifetime {
        SessionLifetime::Persistent => Lifetime::Persistent,
        SessionLifetime::Ephemeral => Lifetime::Ephemeral,
    }
}

fn wire_attrs(attrs: &Attrs) -> Vec<(String, String)> {
    let directory = attrs.directory.as_ref();
    let directory = directory.map(|path| path.to_string_lossy().into_owned());
    let named = [
        ("project.link", attrs.project_link.clone()),
        ("project", attrs.project.clone()),
        ("directory", directory),
        ("host", attrs.host_label.clone()),
        ("mission.task", attrs.mission_task.clone()),
    ];
    let named = named.into_iter();
    let mut out: Vec<_> = named
        .filter_map(|(name, value)| Some((name.to_owned(), value?)))
        .collect();
    if let Some(repository) = &attrs.repository {
        out.extend(repository.to_attrs());
    }
    out
}
