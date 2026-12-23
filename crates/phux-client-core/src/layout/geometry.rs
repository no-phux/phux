//! Ephemeral client-owned split ratios, separate from the shared arrangement.
//!
//! Keep topology edits and persistence on the canonical document. Resize the
//! current projection, record it, then reflow locally using the existing tiler.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;

use thiserror::Error;

use super::{ArrangementDoc, LayoutNode, ResourceId, SplitDir};

mod topology;
pub use topology::{TopologyClock, TopologySnapshot, TopologyToken};

/// Why a proposed local resize could not be recorded.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum GeometryError {
    /// The captured group is no longer in this arrangement.
    #[error("geometry group not found: {0:?}")]
    GroupNotFound([u8; 16]),
    /// A resize changed a leaf, split axis, or tree shape.
    #[error("local resize changed layout topology")]
    TopologyChanged,
    /// A ratio is non-finite or outside the client interval `[0, 1]`.
    #[error("invalid client split ratio: {0}")]
    InvalidRatio(f32),
}

/// One client's private geometry; never serialize this or its projection.
///
/// Call [`Self::reconcile`] after each shared topology fold/edit, not merely at
/// the end of a batch. Clear on connection/server/route replacement or
/// arrangement identity replacement. One value belongs to one arrangement: a
/// client showing another session sets this aside and observes again
/// ([`Self::reconcile_observed`]) on return. Config/plugin reload alone
/// does not require clearing. The same PTY still has one size under the
/// existing driving-client/size-lock policy.
#[derive(Debug, Clone, Default)]
pub struct ClientGeometry {
    groups: HashMap<[u8; 16], GroupGeometry>,
    observed: HashMap<[u8; 16], TopologyToken>,
}

#[derive(Debug, Clone)]
struct GroupGeometry {
    topology: Vec<TopologyPart>,
    // Preorder split positions address paths only under this exact witness.
    overrides: BTreeMap<usize, f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TopologyPart<L: Eq + Hash = ResourceId> {
    Split(SplitDir),
    Leaf(HashSet<L>),
}

impl ClientGeometry {
    /// Discard removed groups and geometry whose normalized topology changed.
    /// Shared ratio, group metadata, focus, and slot selection changes survive.
    pub fn reconcile(&mut self, shared: &ArrangementDoc) {
        self.groups.retain(|id, geometry| {
            shared
                .groups
                .iter()
                .find(|group| group.id == *id)
                .and_then(|group| group.state.tree.as_ref())
                .is_some_and(|tree| geometry.matches(shared, tree))
        });
        self.observed
            .retain(|id, _| shared.groups.iter().any(|group| group.id == *id));
    }

    /// Reconcile evidence collected at every canonical fold.
    ///
    /// This includes folds that disappeared before the client read. Missing or
    /// changed tokens retire only that group's geometry. Observe before local
    /// recording; first observation retires any pre-observation overrides.
    /// Tokens prove continuity only within their producer, never ownership.
    pub fn reconcile_observed(&mut self, shared: &ArrangementDoc, observation: &TopologySnapshot) {
        self.groups.retain(|id, _| {
            observation
                .group_token(*id)
                .is_some_and(|token| self.observed.get(id) == Some(&token))
        });
        self.observed = shared
            .groups
            .iter()
            .filter_map(|group| {
                observation
                    .group_token(group.id)
                    .map(|token| (group.id, token))
            })
            .collect();
        self.reconcile(shared);
    }

    /// Project private ratios onto the existing tree without changing `shared`.
    /// A mismatched topology is refused even if reconciliation was forgotten.
    /// Use this document for presentation/resize only, never shared writes.
    #[must_use]
    pub fn project<'a>(&self, shared: &'a ArrangementDoc) -> Cow<'a, ArrangementDoc> {
        let mut projected = Cow::Borrowed(shared);
        for (index, group) in shared.groups.iter().enumerate() {
            let (Some(tree), Some(geometry)) =
                (group.state.tree.as_ref(), self.groups.get(&group.id))
            else {
                continue;
            };
            if !geometry.matches(shared, tree) {
                continue;
            }
            let mut tree = tree.clone();
            geometry.apply(&mut tree);
            if group.state.tree.as_ref() != Some(&tree) {
                projected.to_mut().groups[index].state.tree = Some(tree);
            }
        }
        projected
    }

    /// Record ratio-only edits to the CURRENT projected tree of `group`.
    ///
    /// Derive `resized_tree` from `project(shared)` at commit time, not a copy
    /// retained across shared folds: this interface has no revision token.
    /// Returns whether effective ratios changed. Unmodified ratios keep using
    /// shared defaults; reverting to the current default removes an override.
    /// Finite banked endpoints `0` and `1` are valid; callers retain native
    /// cell-floor checks. Errors leave all geometry unchanged.
    ///
    /// # Errors
    /// Rejects missing groups, changed leaves/axes/topology, and invalid ratios.
    pub fn record(
        &mut self,
        shared: &ArrangementDoc,
        group: [u8; 16],
        resized_tree: &LayoutNode,
    ) -> Result<bool, GeometryError> {
        let tree = shared
            .groups
            .iter()
            .find(|candidate| candidate.id == group)
            .and_then(|group| group.state.tree.as_ref())
            .ok_or(GeometryError::GroupNotFound(group))?;
        if !same_topology(tree, resized_tree) {
            return Err(GeometryError::TopologyChanged);
        }
        let proposed = ratios(resized_tree)?;
        let defaults = ratios(tree)?;
        let topology = topology(shared, tree);
        let mut geometry = self
            .groups
            .get(&group)
            .filter(|geometry| geometry.topology == topology)
            .cloned()
            .unwrap_or_else(|| GroupGeometry {
                topology,
                overrides: BTreeMap::new(),
            });
        let changed = geometry.record_ratios(&defaults, &proposed);
        if geometry.overrides.is_empty() {
            self.groups.remove(&group);
        } else {
            self.groups.insert(group, geometry);
        }
        Ok(changed)
    }

    /// Whether no split is held away from its shared ratio: nothing would be
    /// lost by dropping this value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Forget geometry before replacing its owning connection or arrangement.
    pub fn clear(&mut self) {
        self.groups.clear();
        self.observed.clear();
    }
}

impl GroupGeometry {
    fn matches(&self, shared: &ArrangementDoc, tree: &LayoutNode) -> bool {
        self.topology == topology(shared, tree)
    }

    fn apply(&self, tree: &mut LayoutNode) {
        let mut index = 0;
        tree.for_each_ratio_mut(&mut |ratio| {
            if let Some(local) = self.overrides.get(&index) {
                *ratio = *local;
            }
            index += 1;
        });
    }

    #[allow(clippy::float_cmp)] // Exact stored ratios, not approximate measurements.
    fn record_ratios(&mut self, defaults: &[f32], proposed: &[f32]) -> bool {
        let mut changed = false;
        for (index, (&default, &ratio)) in defaults.iter().zip(proposed).enumerate() {
            let current = self.overrides.get(&index).copied().unwrap_or(default);
            if current == ratio {
                continue;
            }
            changed = true;
            if ratio == default {
                self.overrides.remove(&index);
            } else {
                self.overrides.insert(index, ratio);
            }
        }
        changed
    }
}

fn topology(shared: &ArrangementDoc, tree: &LayoutNode) -> Vec<TopologyPart> {
    let mut parts = Vec::new();
    collect_topology(shared, tree, &mut parts);
    parts
}

fn collect_topology(shared: &ArrangementDoc, tree: &LayoutNode, out: &mut Vec<TopologyPart>) {
    match tree {
        LayoutNode::Leaf(id) => {
            let members = shared
                .slot_of(id)
                .map_or_else(|| vec![id.clone()], |slot| slot.strip.clone());
            out.push(TopologyPart::Leaf(members.into_iter().collect()));
        }
        LayoutNode::Split {
            dir, left, right, ..
        } => {
            out.push(TopologyPart::Split(*dir));
            collect_topology(shared, left, out);
            collect_topology(shared, right, out);
        }
    }
}

fn same_topology(shared: &LayoutNode, proposed: &LayoutNode) -> bool {
    match (shared, proposed) {
        (LayoutNode::Leaf(a), LayoutNode::Leaf(b)) => a == b,
        (
            LayoutNode::Split {
                dir: a,
                left: al,
                right: ar,
                ..
            },
            LayoutNode::Split {
                dir: b,
                left: bl,
                right: br,
                ..
            },
        ) => a == b && same_topology(al, bl) && same_topology(ar, br),
        _ => false,
    }
}

fn ratios(tree: &LayoutNode) -> Result<Vec<f32>, GeometryError> {
    let mut out = Vec::new();
    collect_ratios(tree, &mut out);
    if let Some(&invalid) = out
        .iter()
        .find(|&ratio| !ratio.is_finite() || !(0.0..=1.0).contains(ratio))
    {
        return Err(GeometryError::InvalidRatio(invalid));
    }
    Ok(out)
}

fn collect_ratios(tree: &LayoutNode, out: &mut Vec<f32>) {
    if let LayoutNode::Split {
        ratio, left, right, ..
    } = tree
    {
        out.push(*ratio);
        collect_ratios(left, out);
        collect_ratios(right, out);
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests;
