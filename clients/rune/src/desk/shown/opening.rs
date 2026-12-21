//! First-frame waits have a deadline even when nothing else wakes the window.
//! The deadline changes the offered recovery, never the identity of a view.

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use rune::Tx;
use std::collections::HashMap;
use std::time::Duration;

use super::super::{Desk, link::Standing};

const PATIENCE: f64 = 8.0;
const SHOW_AFTER: f64 = 0.18;

/// The window's way to what it shows: each pane awaiting its first frame,
/// and a switch between sessions with what it remembers.
#[derive(Default, Debug)]
pub(in crate::desk) struct Opening {
    pub(in crate::desk) panes: HashMap<Option<ResourceId>, FirstFrame>,
    pub(in crate::desk) switch: super::switch::Switch,
    /// Keys typed while the focused terminal swaps in its next generation.
    pub(in crate::desk) waiting: Option<super::super::input::Waiting>,
}

#[derive(Debug)]
pub(in crate::desk) enum FirstFrame {
    QuietUntil { show: f64, stall: f64 },
    WaitingUntil(f64),
    Stalled,
}

impl FirstFrame {
    fn advance(&mut self, clock: f64, refused: bool, tx: &mut Tx) -> bool {
        let until = match *self {
            Self::QuietUntil { show, .. } if !refused && clock < show => return false,
            Self::QuietUntil { stall, .. } if !refused && clock < stall => {
                *self = Self::WaitingUntil(stall);
                tx.wake_after(Duration::from_secs_f64(stall - clock));
                // What says it is coming fades in where it was asked from,
                // though no input moved it.
                tx.animated();
                return true;
            }
            Self::QuietUntil { stall, .. } | Self::WaitingUntil(stall) => stall,
            Self::Stalled => return false,
        };
        if !refused && clock < until {
            return false;
        }
        *self = Self::Stalled;
        tx.animated();
        true
    }
}

impl Desk {
    fn missing_frames(
        &self,
        client: &Client,
        tree: &LayoutNode,
        missing: &mut Vec<Option<ResourceId>>,
    ) {
        match tree {
            LayoutNode::Split { left, right, .. } => {
                self.missing_frames(client, left, missing);
                self.missing_frames(client, right, missing);
            }
            LayoutNode::Leaf(id) => {
                if self.is_document(id) {
                    return;
                }
                let generation = self.view_of(id).and_then(|v| client.view_generation(v));
                if generation.unwrap_or(0) == 0 {
                    missing.push(Some(id.clone()));
                }
            }
        }
    }

    fn awaiting_frames(&self, client: &Client) -> Vec<Option<ResourceId>> {
        let mut missing = Vec::new();
        if !self.link_is_up() {
            return missing;
        }
        if let Some(tree) = &self.connection.layout {
            self.missing_frames(client, tree, &mut missing);
        }
        if let Some((target, _)) = &self.connection.wanted {
            missing.push(Some(target.clone()));
        }
        // Parked on Sessions, nothing is on its way.
        if missing.is_empty()
            && self.connection.shown.is_none()
            && !self.phone_parked()
            && self.inventory() == Standing::Opening
        {
            missing.push(None);
        }
        missing
    }

    pub(in crate::desk) fn tend_opening(&mut self, client: &Client, tx: &mut Tx) -> bool {
        self.note_shown();
        self.tend_held();
        self.remember_frames(client);
        self.tend_prefetch(tx);
        let missing = self.awaiting_frames(client);
        let opening = &mut self.connection.opening.panes;
        let before = opening.len();
        opening.retain(|id, _| missing.contains(id));
        let mut changed = before != opening.len();
        for id in missing {
            changed |= self.await_first_frame(id.as_ref(), tx);
        }
        changed | self.tend_spinner(tx)
    }

    fn await_first_frame(&mut self, id: Option<&ResourceId>, tx: &mut Tx) -> bool {
        let refused = id.as_ref().is_some_and(|id| self.view_refused(id));
        let phase = self
            .connection
            .opening
            .panes
            .entry(id.cloned())
            .or_insert_with(|| {
                tx.wake_after(Duration::from_secs_f64(SHOW_AFTER));
                FirstFrame::QuietUntil {
                    show: self.clock + SHOW_AFTER,
                    stall: self.clock + PATIENCE,
                }
            });
        let changed = phase.advance(self.clock, refused, tx);
        if changed
            && matches!(phase, FirstFrame::Stalled)
            && self.connection.shown.is_some()
            && id.as_ref().is_some_and(|id| {
                self.connection
                    .wanted
                    .as_ref()
                    .is_some_and(|(wanted, _)| wanted == *id)
            })
            && let Some(target) = id.cloned()
        {
            // The row it was asked from says so; the selection goes back
            // to what is still on screen.
            self.switch_failed(&target);
            self.fail(
                "That pane didn't load. Its picture never arrived.",
                "Try again",
                Self::refresh_terminal_streams,
            );
        }
        changed
    }

    pub(in crate::desk) fn view_refused(&self, pane: &ResourceId) -> bool {
        self.connection
            .view_intents
            .get(pane)
            .is_some_and(super::super::view_intent::ViewIntent::refused)
    }

    pub(in crate::desk) fn current_view_refused(&self, pane: &ResourceId) -> bool {
        let server = self.connection.view_server.as_deref();
        self.connection
            .view_intents
            .get(pane)
            .is_some_and(|intent| intent.of_server(server) && intent.refused())
    }

    pub(crate) fn opening_stalled(&self, pane: Option<&ResourceId>) -> bool {
        match pane {
            Some(id) if self.view_refused(id) => true,
            Some(id) => self.connection.opening.panes.iter().any(|(key, phase)| {
                key.as_ref() == Some(id) && matches!(phase, FirstFrame::Stalled)
            }),
            None => self
                .connection
                .opening
                .panes
                .values()
                .any(|phase| matches!(phase, FirstFrame::Stalled)),
        }
    }

    pub(crate) fn opening_visible(&self, pane: &ResourceId) -> bool {
        self.connection.opening.panes.iter().any(|(key, phase)| {
            key.as_ref() == Some(pane) && matches!(phase, FirstFrame::WaitingUntil(_))
        })
    }

    pub(crate) fn choose_terminal(&mut self) {
        if self.phone.is_some() {
            self.open_phone_sessions();
        } else {
            self.open_palette(crate::palette::Mode::All);
        }
    }

    /// Start a fresh attach. Nudging the old socket can succeed even when
    /// its stream never produced a frame; resyncing it would retain the
    /// refused view intent. Only durable workspace identity carries over.
    pub(crate) fn refresh_terminal_streams(&mut self) {
        if self.link_is_up() {
            self.replace_connection(super::super::link::Replacement::Retry);
            self.dial();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{self, terminal::Replica};
    use phux_client_core::layout::SplitDir;

    #[test]
    fn a_split_wait_is_quiet_until_it_takes_long_enough_to_notice() {
        let replica = Replica::new(80, 24, 1);
        let mut desk = replica.window();
        let pane = ResourceId::local(2);
        let mut tx = Tx::default();
        desk.connection.layout = Some(LayoutNode::Leaf(pane.clone()));
        assert!(!desk.tend_opening(&replica.client, &mut tx));
        assert!(!desk.opening_visible(&pane));
        desk.clock = SHOW_AFTER;
        assert!(desk.tend_opening(&replica.client, &mut tx));
        assert!(desk.opening_visible(&pane));
        assert!(!desk.opening_stalled(Some(&pane)));
        desk.clock = PATIENCE;
        assert!(desk.tend_opening(&replica.client, &mut tx));
        assert!(desk.opening_stalled(Some(&pane)));
    }

    #[test]
    fn each_missing_split_gets_its_own_deadline_and_retires_on_removal() {
        let replica = Replica::new(80, 24, 1);
        let mut rt = test_support::app(replica.window(), test_support::SIZE, 1.0);
        let left = ResourceId::local(2);
        let right = ResourceId::local(3);
        rt.update(|desk, tx| {
            desk.connection.layout = Some(LayoutNode::Leaf(left.clone()));
            desk.clock = 1.0;
            desk.tend_opening(&replica.client, tx);
            desk.clock += PATIENCE;
            desk.connection.layout = Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(LayoutNode::Leaf(left.clone())),
                right: Box::new(LayoutNode::Leaf(right.clone())),
            });
            desk.tend_opening(&replica.client, tx);
            assert!(desk.opening_stalled(Some(&left)));
            assert!(!desk.opening_stalled(Some(&right)));
            desk.clock += PATIENCE;
            desk.tend_opening(&replica.client, tx);
            assert!(desk.opening_stalled(Some(&right)));
            desk.connection.layout = Some(LayoutNode::Leaf(right));
            desk.tend_opening(&replica.client, tx);
            assert!(!desk.opening_stalled(Some(&left)));
        });
    }
}
