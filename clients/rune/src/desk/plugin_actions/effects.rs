//! Effects execute only on the native event loop, after captured-scope admission.
use super::{Dialogue, Prompt, Waiting};
use crate::desk::{Desk, NoticeKind};
use phux_plugin::wire::{
    Effect, EffectRequest, EffectResult, EffectValue, PaneFact, ResizeDirection,
};
use phux_protocol::ids::ResourceId;

pub(super) const fn success(value: EffectValue) -> EffectResult {
    EffectResult::Success { value }
}
pub(super) fn refused(reason: impl Into<String>) -> EffectResult {
    EffectResult::Refused {
        reason: reason.into(),
    }
}

impl Desk {
    pub(super) fn apply_plugin_effect(&mut self, d: &mut Dialogue, request: EffectRequest) -> bool {
        let id = request.id;
        if !self.plugin_dialogue_current(d) {
            d.reply(
                id,
                EffectResult::Stale {
                    reason: "Captured scope changed.".into(),
                },
            );
            return false;
        }
        match request.effect {
            Effect::Pick { title, items } => {
                d.prompt = Some(Prompt {
                    serial: d.serial,
                    request: id,
                    title,
                    items: Some(items),
                    edit: rune::TextEdit::default(),
                    selected: 0,
                });
                true
            }
            Effect::Input { title, initial } => {
                d.prompt = Some(Prompt {
                    serial: d.serial,
                    request: id,
                    title,
                    items: None,
                    edit: rune::TextEdit::new(initial),
                    selected: 0,
                });
                true
            }
            Effect::Notify { message, error } => {
                self.say(
                    if error {
                        NoticeKind::Error
                    } else {
                        NoticeKind::Info
                    },
                    message,
                );
                d.reply(id, success(EffectValue::Notified))
            }
            Effect::Paste { text } => self.plugin_paste(d, id, &text),
            Effect::ListPaths { query } => self.plugin_list_paths(d, id, &query),
            Effect::ReadScreen => {
                let result = self.plugin_read_screen(d);
                d.reply(id, result)
            }
            effect => self.plugin_pane_effect(d, id, effect),
        }
    }

    fn plugin_pane_effect(&mut self, d: &mut Dialogue, id: u64, effect: Effect) -> bool {
        let result = match effect {
            Effect::ReadPanes => {
                let panes = self.plugin_pane_facts(d);
                let captured = panes
                    .iter()
                    .find(|p| p.pane == d.scope.resource.to_string())
                    .cloned()
                    .map(Box::new);
                success(EffectValue::Panes { panes, captured })
            }
            Effect::FocusPane { pane } => self.plugin_focus(d, &pane),
            Effect::ResizePane { direction, amount } => {
                return self.plugin_resize(d, id, direction, amount);
            }
            Effect::OpenPane { pane, placement } => {
                return self.plugin_open(d, id, &pane, placement);
            }
            Effect::ClosePane { handle } => return self.plugin_close(d, id, &handle),
            _ => EffectResult::ProtocolFailure {
                reason: "Effect routed incorrectly.".into(),
            },
        };
        let result = if self.plugin_dialogue_current(d) {
            result
        } else {
            EffectResult::Stale {
                reason: "Captured scope changed before the effect reply.".into(),
            }
        };
        d.reply(id, result)
    }

    fn plugin_pane_facts(&self, d: &Dialogue) -> Vec<PaneFact> {
        let Some(client) = self.connection.client.as_ref() else {
            return Vec::new();
        };
        let mut rows = self.addressable().to_vec();
        rows.sort_by_key(|row| row.id != d.scope.resource);
        let mut budget = phux_plugin::wire::MAX_FRAME_BYTES / 2 - 1024;
        rows.into_iter()
            .filter(|row| {
                client.with_control(|control| {
                    control
                        .organization()
                        .resource_by_live(&row.id)
                        .is_some_and(|record| {
                            Some(record.session.to_string()) == d.scope.target.session
                        })
                })
            })
            .take(phux_plugin::wire::MAX_ITEMS)
            .map(|row| {
                let pane = self
                    .connection
                    .topology
                    .as_ref()
                    .and_then(|topo| topo.pane(&row.id));
                PaneFact {
                    pane: row.id.to_string(),
                    target: client.with_control(|c| {
                        super::capture_target(c, Some(&row.id), Some(d.scope.group))
                    }),
                    title: bounded(&row.label, 512),
                    cwd: pane.and_then(|p| p.cwd.as_ref().map(|cwd| bounded(cwd, 1024))),
                    agent: self
                        .activities
                        .agent_name(&row.id)
                        .map(|name| bounded(name, 256)),
                    state: self
                        .activities
                        .agent_state(&row.id)
                        .map(|state| bounded(state, 128)),
                }
            })
            .take_while(|fact| {
                let size = serde_json::to_vec(fact).map_or(usize::MAX, |bytes| bytes.len() + 1);
                if size > budget {
                    return false;
                }
                budget -= size;
                true
            })
            .collect()
    }

    fn plugin_focus(&mut self, d: &Dialogue, pane: &str) -> EffectResult {
        let Some(fact) = self
            .plugin_pane_facts(d)
            .into_iter()
            .find(|p| p.pane == pane)
        else {
            return refused("Pane is not in the captured session.");
        };
        let Some(target) = self
            .on_screen()
            .into_iter()
            .find(|p| p.to_string() == fact.pane)
        else {
            return refused("Pane is not visible in this client.");
        };
        let current = self.connection.client.as_ref().is_some_and(|client| {
            client.with_control(|control| {
                super::session::matches_dialogue_control(d, control)
                    && super::capture_target(control, Some(&target), Some(d.scope.group))
                        == fact.target
                    && fact.target.resource.is_some()
                    && fact.target.activation.is_some()
                    && fact.target.instance.is_some()
            })
        });
        if !current {
            return refused("Destination execution identity is missing or changed.");
        }
        self.focus_pane(&target);
        if self.shown_resource() == Some(&target) {
            success(EffectValue::Focused)
        } else {
            refused("Pane has no live local view.")
        }
    }

    fn plugin_resize(
        &mut self,
        d: &mut Dialogue,
        id: u64,
        direction: ResizeDirection,
        amount: u16,
    ) -> bool {
        let result = self.prepare_plugin_resize(d, direction, amount);
        d.reply(
            id,
            result.map_or_else(|result| result, |()| success(EffectValue::Resized)),
        )
    }

    fn prepare_plugin_resize(
        &mut self,
        d: &Dialogue,
        direction: ResizeDirection,
        amount: u16,
    ) -> Result<(), EffectResult> {
        if !self.plugin_dialogue_current(d) {
            return Err(refused("Captured resize scope retired."));
        }
        let client = self
            .connection
            .client
            .clone()
            .ok_or_else(|| refused("Disconnected."))?;
        let (session, doc) = self
            .effective_arrangement(&client)
            .ok_or_else(|| refused("No live arrangement."))?;
        if session != d.scope.session {
            return Err(refused("Captured resize session changed."));
        }
        let tree = resized_group(&doc, &d.scope, direction, amount)?;
        if !self.plugin_dialogue_current(d) {
            return Err(refused(
                "Captured resize scope changed before local commit.",
            ));
        }
        self.record_client_geometry(&client, d.scope.group, &tree)
            .map(|_| ())
            .map_err(|why| refused(format!("Local resize refused: {why}")))
    }

    fn plugin_paste(&self, d: &mut Dialogue, id: u64, text: &str) -> bool {
        let Some(client) = self.connection.client.as_ref() else {
            return d.reply(id, refused("Disconnected."));
        };
        if self.is_document(&d.scope.resource) {
            return d.reply(id, refused("Captured resource is not an execution."));
        }
        let delivery = client.with_control(|control| {
            if !super::session::matches_dialogue_control(d, control) {
                return None;
            }
            Some(control.apply_paste(&d.scope.resource, text))
        });
        let Some(delivery) = delivery else {
            return d.reply(id, refused("Input scope changed."));
        };
        d.waiting = Some(Waiting::Paste {
            request: id,
            delivery,
        });
        true
    }

    pub(in crate::desk) fn plugin_paste_delivered(
        &mut self,
        delivery: u64,
        outcome: phux_client_runtime::control::DeliveryOutcome,
    ) -> bool {
        let Some(mut d) = self.plugins.dialogue.take() else {
            return false;
        };
        let Some(Waiting::Paste {
            request,
            delivery: pending,
        }) = d.waiting
        else {
            self.plugins.dialogue = Some(d);
            return false;
        };
        if pending != delivery {
            self.plugins.dialogue = Some(d);
            return false;
        }
        d.waiting = None;
        let result = match (self.plugin_dialogue_current(&d), outcome) {
            (false, _) => EffectResult::Stale {
                reason: "Captured scope retired.".into(),
            },
            (true, phux_client_runtime::control::DeliveryOutcome::Delivered) => {
                success(EffectValue::Pasted)
            }
            (true, phux_client_runtime::control::DeliveryOutcome::Refused) => {
                refused("Untrusted input policy refused the paste.")
            }
            (true, phux_client_runtime::control::DeliveryOutcome::Unknown) => {
                EffectResult::UnknownDelivery {
                    reason:
                        "Paste delivery is unknown; inspect the original execution before retrying."
                            .into(),
                }
            }
        };
        if d.reply(request, result) {
            self.plugins.dialogue = Some(d);
        } else {
            self.close_plugin_presentations(&mut d);
        }
        true
    }
}

fn resized_group(
    doc: &phux_client_core::layout::ArrangementDoc,
    scope: &super::Scope,
    direction: ResizeDirection,
    amount: u16,
) -> Result<phux_client_core::layout::LayoutNode, EffectResult> {
    let group = doc
        .groups
        .iter()
        .find(|g| g.id == scope.group)
        .ok_or_else(|| refused("Captured group missing."))?;
    let tree = group
        .state
        .tree
        .as_ref()
        .ok_or_else(|| refused("No live layout."))?;
    let (path, ratio) = resize(
        tree,
        &scope.resource,
        direction,
        f32::from(amount) / 100.0,
        Vec::new(),
    )
    .ok_or_else(|| refused("No matching split boundary."))?;
    super::super::layout::with_ratio(tree, &path, ratio)
        .ok_or_else(|| refused("Captured split boundary changed."))
}

fn bounded(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn resize(
    tree: &phux_client_core::layout::LayoutNode,
    target: &ResourceId,
    direction: ResizeDirection,
    delta: f32,
    path: Vec<bool>,
) -> Option<(Vec<bool>, f32)> {
    use phux_client_core::layout::{LayoutNode, SplitDir, leaves};
    let LayoutNode::Split {
        dir,
        ratio,
        left,
        right,
    } = tree
    else {
        return None;
    };
    let in_left = leaves(left).contains(target);
    let in_right = leaves(right).contains(target);
    if !in_left && !in_right {
        return None;
    }
    let mut child = path.clone();
    child.push(in_right);
    let nested = resize(
        if in_left { left } else { right },
        target,
        direction,
        delta,
        child,
    );
    if nested.is_some() {
        return nested;
    }
    let change = match (dir, direction) {
        (SplitDir::Horizontal, ResizeDirection::Left)
        | (SplitDir::Vertical, ResizeDirection::Up) => -delta,
        (SplitDir::Horizontal, ResizeDirection::Right)
        | (SplitDir::Vertical, ResizeDirection::Down) => delta,
        _ => return None,
    };
    Some((path, (*ratio + change).clamp(0.1, 0.9)))
}
