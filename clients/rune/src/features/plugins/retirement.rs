//! Retired sessions retain their private courier until concrete presentation
//! cleanup and the owned action worker settle. Unknown delivery is never retried.
use super::dialogue::{OwnedPane, Scope};
use phux_plugin::session::ActionSession;
use phux_plugin::wire::EffectValue;
use phux_protocol::ids::OperationId;

pub(crate) const MAX_RETIREMENTS: usize = 16;

pub(super) fn pane(
    desk: &crate::desk::Desk,
    id: &phux_protocol::ids::ResourceId,
    t: &crate::ui::Tokens,
) -> Option<rune::El> {
    use crate::ui::Paint;
    desk.plugin_presentation_retiring(id).then(|| {
        rune::col()
            .key("extension-retiring")
            .w_full()
            .h_full()
            .center()
            .child(
                rune::text("Closing extension…")
                    .font(t.ty.label)
                    .color(t.roles.text.dim.paint()),
            )
    })
}

pub(crate) enum Pending {
    Spawn(u32),
    Layout {
        operation: OperationId,
        value: EffectValue,
        closing: Option<String>,
    },
}

pub(crate) struct Retirement {
    pub(crate) scope: Scope,
    /// Keep the endpoint itself: its private `TempDir` is not replaceable state.
    pub(crate) session: Option<ActionSession>,
    pub(crate) completed: bool,
    pub(crate) panes: Vec<OwnedPane>,
    pub(crate) pending: Option<Pending>,
    pub(crate) unresolved: Vec<super::dialogue::UnresolvedCreation>,
    pub(crate) creations: Vec<super::dialogue::Creation>,
    pub(crate) courier: Option<super::dialogue::Courier>,
    pub(crate) courier_start: Option<super::dialogue::Preparing>,
    pub(crate) cleanup: Option<OperationId>,
    pub(crate) blocked: bool,
    pub(crate) requested_arrangement: bool,
    pub(crate) warned: Option<std::time::Instant>,
    pub(crate) started: std::time::Instant,
}
