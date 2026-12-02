//! A populated server for the painted galleries: sessions, terminals, agent
//! reports, and the frame as the app shows it.

use phux_client_runtime::control::{
    Event, PaneDescriptor, ResourceDescriptor, SessionDescriptor, Topology,
};
use phux_protocol::ids::{ResourceId, ResourceKind, SessionKey};
use rune::Runtime;

use crate::desk::Desk;

/// Session `id` with nothing set: no key, clients, members or project.
pub(crate) fn bare_session(id: u32, name: &str) -> SessionDescriptor {
    SessionDescriptor {
        id,
        name: name.to_owned(),
        attached_client_count: 0,
        keep_empty: false,
        created_at_unix_secs: 0,
        key: None,
        touched: None,
        lifetime: None,
        revision: None,
        members: 0,
        arrangement: None,
        awaiting_organization: false,
        project: None,
        project_link: None,
    }
}

pub(crate) fn session(id: u32, name: impl Into<String>, key: u8) -> SessionDescriptor {
    SessionDescriptor {
        attached_client_count: 1,
        keep_empty: true,
        key: SessionKey::new([key; 16]),
        touched: Some(u64::from(100 - id)),
        ..bare_session(id, &name.into())
    }
}

/// Terminal `id` of session `session_id`, 80 by 24, with nothing else set.
pub(crate) fn bare_pane(id: u32, session_id: u32, session_name: &str) -> PaneDescriptor {
    PaneDescriptor {
        terminal_id: ResourceId::local(id),
        session_id,
        session_name: session_name.to_owned(),
        cols: 80,
        rows: 24,
        title: None,
        cwd: None,
        is_focused: false,
        key: None,
        revision: None,
        name: None,
        activation: None,
        exec: None,
        foreground: None,
        icon: None,
        parent: None,
        unseen: None,
        ports: None,
    }
}

/// Terminal `id` in `session`, titled `title`, at `~/workspace/phux` unless
/// `cwd` says otherwise.
pub(crate) fn pane(
    id: u32,
    session: &SessionDescriptor,
    title: impl Into<String>,
    cwd: Option<&str>,
) -> PaneDescriptor {
    let title = title.into();
    PaneDescriptor {
        cols: 120,
        rows: 40,
        title: Some(title.clone()),
        cwd: Some(cwd.unwrap_or("~/workspace/phux").to_owned()),
        is_focused: id == 1,
        name: Some(title),
        ..bare_pane(id, session.id, &session.name)
    }
}

/// An agent of `kind`, named for it, reporting `state` in terminal `id`.
pub(crate) fn agent(id: u32, kind: &str, state: &str) -> Event {
    let record = serde_json::json!({"name": kind, "kind": kind, "state": state});
    agent_metadata(ResourceId::local(id), Some(&record))
}

/// An agent named `name`, of no known kind, reporting `state` in `terminal`.
pub(crate) fn agent_named(terminal: ResourceId, name: &str, state: &str) -> Event {
    agent_metadata(
        terminal,
        Some(&serde_json::json!({"name": name, "state": state})),
    )
}

/// `terminal`'s agent metadata: `record`, or `None` when the agent clears it.
pub(crate) fn agent_metadata(terminal: ResourceId, record: Option<&serde_json::Value>) -> Event {
    Event::AgentMetadata {
        terminal_id: terminal,
        value: record.map(|record| serde_json::to_vec(record).expect("an agent record")),
    }
}

/// Every pane of `topology` as a terminal resource.
pub(crate) fn terminal_resources(topology: &mut Topology) {
    topology.resources = (topology.panes.iter())
        .map(|p| ResourceDescriptor {
            id: p.terminal_id.clone(),
            kind: ResourceKind::Terminal,
            session_id: p.session_id,
            parent: None,
            title: p.title.clone(),
            cells: Some((120, 40)),
        })
        .collect();
}

/// The settled frame as the app shows it, blended in sRGB, at `size`
/// points times `scale`: it must paint more than grey. Written as
/// `family/<file>.png` under `RUNE_SNAP_DIR` ([`super::snap`]).
pub(crate) fn paint(
    gpu: &rune::render::Gpu,
    rt: &mut Runtime<Desk>,
    size: (f32, f32),
    scale: f32,
    family: &str,
    file: &str,
) -> Vec<u8> {
    let (pixels, px) = settled_pixels(gpu, rt, size, scale, file);
    super::snap::png(family, file, px, &pixels);
    pixels
}

/// [`paint`], with the frame's review projection beside its PNG.
pub(crate) fn paint_frame(
    gpu: &rune::render::Gpu,
    rt: &mut Runtime<Desk>,
    size: (f32, f32),
    scale: f32,
    family: &str,
    (file, scenario): (&str, &str),
) -> Vec<u8> {
    let (pixels, px) = settled_pixels(gpu, rt, size, scale, file);
    super::snap::frame(family, file, rt, px, &pixels, scenario);
    pixels
}

fn settled_pixels(
    gpu: &rune::render::Gpu,
    rt: &mut Runtime<Desk>,
    size: (f32, f32),
    scale: f32,
    file: &str,
) -> (Vec<u8>, (u32, u32)) {
    rt.set_srgb_blend(true);
    super::drive::settle(rt);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a fixed size"
    )]
    let px = ((size.0 * scale) as u32, (size.1 * scale) as u32);
    let pixels = crate::ui::offscreen_as_app(gpu, rt, px);
    assert!(
        pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]),
        "{file} painted nothing but grey"
    );
    (pixels, px)
}
