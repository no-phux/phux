//! A VM is bound once to a private window incarnation, selected session and
//! observed execution/publication identities. Rebinding means replacing the VM,
//! not letting an old callback look up a newly focused client or numeric handle.
use super::host::Reg;
use crate::desk::Desk;
use phux_protocol::ids::{
    AuthorityId, ResourceId, ResourceKey, ServerInstance, SessionId, SessionKey,
};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Default)]
pub(super) enum Admission {
    #[default]
    Unbound,
    Bound(Option<Source>),
    Exhausted,
}

pub(super) struct Source {
    fence: crate::features::PresentationFence,
    fingerprint: Fingerprint,
}

#[derive(PartialEq, Eq)]
struct Fingerprint {
    session: Option<u32>,
    session_key: Option<SessionKey>,
    authority: Option<AuthorityId>,
    resources: BTreeMap<ResourceId, Witness>,
}

#[derive(PartialEq, Eq)]
struct Witness {
    key: Option<ResourceKey>,
    activation: Option<(u64, ServerInstance)>,
    publication: Option<(u64, u64)>,
}

impl Source {
    fn capture(desk: &Desk) -> Option<Self> {
        Some(Self {
            fence: desk.extension_presentation_fence()?,
            fingerprint: fingerprint(desk)?,
        })
    }
    fn current(&self, desk: &Desk) -> bool {
        (self.fence)(desk) && fingerprint(desk).as_ref() == Some(&self.fingerprint)
    }
}

fn fingerprint(desk: &Desk) -> Option<Fingerprint> {
    let client = desk.connection.client.as_ref()?;
    client.with_control(|c| {
        let org = c.organization();
        if org.authority().is_some() && !org.is_live() {
            return None;
        }
        let session = c.selected_session();
        let resources = c
            .topology()
            .into_iter()
            .flat_map(|t| &t.resources)
            .filter(|r| Some(r.session_id) == session)
            .map(|r| {
                let record = org.resource_by_live(&r.id);
                let publication = client
                    .publication()
                    .acquire(&r.id)
                    .map(|f| (f.stream_id, f.bootstrap_id));
                (
                    r.id.clone(),
                    Witness {
                        key: record.map(|r| r.key),
                        activation: record
                            .and_then(|r| r.activation)
                            .map(|a| (a.id.get(), a.instance)),
                        publication,
                    },
                )
            })
            .collect();
        Some(Fingerprint {
            session,
            session_key: session
                .and_then(|id| org.session_by_live(SessionId::new(id)))
                .map(|s| s.key),
            authority: org.authority(),
            resources,
        })
    })
}

pub(super) fn palette_key(desk: &Desk, prefix: &str, plugin: &str, command: &str) -> String {
    let ui = &desk.features.plugin_ui;
    let identity =
        serde_json::to_string(&(ui.catalog_generation, ui.scope_revision, plugin, command))
            .unwrap_or_default();
    format!("{prefix}{identity}")
}

pub(super) fn command_target(desk: &Desk, identity: &str) -> Option<(String, String)> {
    let (catalog, scope, plugin, command): (u64, u64, String, String) =
        serde_json::from_str(identity).ok()?;
    let ui = &desk.features.plugin_ui;
    (catalog_current(desk)
        && source_current(desk)
        && catalog == ui.catalog_generation
        && scope == ui.scope_revision)
        .then_some((plugin, command))
}

pub(super) fn catalog_current(desk: &Desk) -> bool {
    desk.plugins
        .actions
        .snapshot
        .as_ref()
        .map_or(desk.features.plugin_ui.catalog_generation == 0, |s| {
            s.generation == desk.features.plugin_ui.catalog_generation
        })
}

pub(super) fn source_current(desk: &Desk) -> bool {
    match &desk.features.plugin_ui.admission {
        Admission::Unbound | Admission::Exhausted => false,
        Admission::Bound(None) => Source::capture(desk).is_none(),
        Admission::Bound(Some(source)) => source.current(desk),
    }
}

pub(super) fn current(desk: &Desk, reg: &Rc<Reg>) -> bool {
    super::wanted(desk)
        && catalog_current(desk)
        && source_current(desk)
        && desk
            .features
            .plugin_ui
            .running
            .iter()
            .any(|r| !r.held && Rc::ptr_eq(&r.reg, reg))
}

pub(super) fn focus_current(desk: &Desk, id: &ResourceId) -> bool {
    let Admission::Bound(Some(source)) = &desk.features.plugin_ui.admission else {
        return false;
    };
    source.current(desk)
        && source
            .fingerprint
            .resources
            .get(id)
            .is_some_and(|w| w.activation.is_some() || w.publication.is_some())
}

pub(super) fn before_poll(desk: &mut Desk) -> bool {
    if !super::wanted(desk) {
        let ui = &mut desk.features.plugin_ui;
        ui.admission = Admission::Unbound;
        return ui.stop();
    }
    let mut changed = refresh_source(desk);
    if matches!(desk.features.plugin_ui.admission, Admission::Exhausted) {
        return changed;
    }
    // Snapshot replacement is reconciled even when Desk has no client and the
    // normal feature poll will not run. No second config/manifest resolver.
    match super::load::reconcile(
        &mut desk.features.plugin_ui,
        desk.plugins.actions.snapshot.as_ref(),
    ) {
        Ok(replaced) => changed |= replaced,
        Err(why) => {
            desk.say(crate::desk::NoticeKind::Error, why);
            changed = true;
        }
    }
    changed
}

fn refresh_source(desk: &mut Desk) -> bool {
    if matches!(desk.features.plugin_ui.admission, Admission::Exhausted) || source_current(desk) {
        return false;
    }
    let first = matches!(desk.features.plugin_ui.admission, Admission::Unbound);
    let observed = Source::capture(desk);
    let ui = &mut desk.features.plugin_ui;
    let Some(revision) = ui.scope_revision.checked_add(1) else {
        ui.stop();
        ui.admission = Admission::Exhausted;
        desk.say(
            crate::desk::NoticeKind::Error,
            "Extension UI identities exhausted; reopen this window.",
        );
        return true;
    };
    ui.scope_revision = revision;
    // Unbound admits no callback. A freshly constructed VM may bind before its
    // first facts/gesture; every subsequent identity change destroys it.
    let changed = !first && ui.stop();
    ui.admission = Admission::Bound(observed);
    changed
}
