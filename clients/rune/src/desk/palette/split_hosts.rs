//! A hub workspace can place a terminal on another linked machine.

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_client_runtime::control::{ControlPlane, Status};
use phux_protocol::ids::ResourceId;

use crate::desk::{Desk, NoticeKind};
use crate::palette::{Item, Mode, Target};

impl Desk {
    pub(in crate::desk) fn open_split_hosts(&mut self) {
        let Some(focused) = self.shown_resource().cloned() else {
            self.say(NoticeKind::Info, "Open a pane to split first.");
            return;
        };
        self.open_palette(Mode::SplitHosts);
        self.connection.split_picker = Some((focused, self.connection.view_choice));
        if let Some(client) = &self.connection.client {
            client.with_control(ControlPlane::refresh_topology);
        }
    }

    pub(super) fn split_host_items(&self) -> Vec<Item> {
        let (Some((focused, choice)), Some(topology)) = (
            self.connection.split_picker.as_ref(),
            self.connection.topology.as_ref(),
        ) else {
            return Vec::new();
        };
        if *choice != self.connection.view_choice
            || Some(focused) != self.shown_resource()
            || self.connection.status != Status::Attached
        {
            return Vec::new();
        }
        let current = focused.host();
        let local = self.machines.current.as_deref().unwrap_or("This computer");
        let hosts = std::iter::once(None).chain(topology.reachable_satellites.iter().map(Some));
        hosts
            .filter(|host| *host != current)
            .flat_map(|host| {
                let name = host.map_or(local, |host| host.as_str());
                [
                    ("Right", SplitDir::Horizontal),
                    ("Down", SplitDir::Vertical),
                ]
                .map(|(label, dir)| Item {
                    title: format!("Split {label} on {name}"),
                    detail: String::new(),
                    kind: "action",
                    target: Target::SplitHost(host.cloned(), dir),
                })
            })
            .collect()
    }

    /// Use the hub's configured name when this window is attached remotely.
    pub(crate) fn mixed_pane_host<'a>(&'a self, id: &'a ResourceId) -> Option<&'a str> {
        if !matches!(self.connection.layout, Some(LayoutNode::Split { .. }))
            || !self.on_screen().iter().any(|pane| pane.host() != id.host())
        {
            return None;
        }
        Some(id.host().map_or_else(
            || self.machines.current.as_deref().unwrap_or("This computer"),
            |host| host.as_str(),
        ))
    }
}
