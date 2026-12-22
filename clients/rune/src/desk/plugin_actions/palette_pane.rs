//! A plugin's `[[panes]]` row in the palette: open the declared program as
//! an ordinary terminal the person owns, like the terminal UI's pane rows.
//! No dialogue and no invocation data; the plugin's variables only.
use super::pane_command::local_package_route;
use crate::desk::{Desk, NoticeKind};
use phux_client_core::layout::SplitDir;
use phux_config::plugin::PluginPanePlacement;
use phux_plugin::ActionSource;

impl Desk {
    pub(in crate::desk) fn open_plugin_pane(&mut self, plugin: &str, pane: &str, generation: u64) {
        if self.plugins.actions.snapshot.as_ref().map(|s| s.generation) != Some(generation) {
            return self.say(
                NoticeKind::Info,
                "Plugin palette row retired; choose from the current catalog.",
            );
        }
        let Some(shown) = self.shown_resource().cloned() else {
            return self.say(NoticeKind::Info, "Open a terminal first.");
        };
        let target = self
            .capture_plugin_context(ActionSource::RunePalette)
            .target;
        let opened =
            local_package_route(&shown, &target).and_then(|()| self.declared_pane(plugin, pane));
        let (title, placement, spawn) = match opened {
            Ok(opened) => opened,
            Err(why) => return self.say(NoticeKind::Error, why),
        };
        match placement {
            PluginPanePlacement::Split => self.split_with(shown, SplitDir::Horizontal, spawn),
            // A zoomed pane fills the window; a tab of its own does the same.
            PluginPanePlacement::Tab | PluginPanePlacement::Zoomed => self.new_tab_with(spawn),
            PluginPanePlacement::Overlay => {
                if let Some(why) = self.popup_refusal() {
                    return self.say(NoticeKind::Info, why);
                }
                let spawn = phux_client_runtime::control::SpawnRequest {
                    session_id: self
                        .connection
                        .client
                        .as_ref()
                        .and_then(|c| c.selected_session()),
                    ..spawn
                };
                self.declared_popup(None, title, spawn);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::desk::Desk;
    use crate::palette::Target;
    use phux_client_runtime::Client;
    use phux_client_runtime::control::Status;
    use phux_plugin::catalog::{
        CatalogEntry, CatalogSnapshot, Contribution, ContributionId, ContributionKind,
    };
    use phux_protocol::wire::frame::FrameKind;
    use std::sync::Arc;

    type Spawn = (
        Option<Vec<String>>,
        Option<String>,
        Option<Vec<(String, String)>>,
    );

    /// An attached window on a local socket with one declared split pane.
    fn window(transport: &'static str) -> (Arc<Client>, rune::Runtime<Desk>) {
        let (client, mut rt) = crate::test_support::input_fixture();
        rt.state.connection.status = Status::Attached;
        rt.state.connection.action_transport = Some(transport);
        rt.frame(0.0);
        let _ = client.take_outbound();
        let pane = serde_json::from_value(serde_json::json!({
            "id": "galaxy", "title": "HoloRune: agent galaxy",
            "command": ["sh", "fleet.sh"], "placement": "split"
        }))
        .unwrap();
        rt.state.plugins.actions.snapshot = Some(CatalogSnapshot {
            generation: 3,
            rows: Vec::new(),
            entries: vec![CatalogEntry {
                id: ContributionId::new(ContributionKind::Pane, "io.phall.holorune", "galaxy"),
                plugin_root: "/opt/holorune/phux".into(),
                contribution: Contribution::Pane(pane),
            }],
            manifests: Vec::new(),
        });
        (client, rt)
    }

    fn spawns(client: &Client) -> Vec<Spawn> {
        client
            .take_outbound()
            .iter()
            .filter_map(|bytes| match FrameKind::decode(bytes).expect("a frame").0 {
                FrameKind::SpawnResource {
                    command, cwd, env, ..
                } => Some((command, cwd, env)),
                _ => None,
            })
            .collect()
    }

    /// Pick the row as the palette drew it (`generation` 3), then run a
    /// row of `generation` as if the catalog had moved on meanwhile.
    fn pick(rt: &mut rune::Runtime<Desk>, generation: u64) {
        rt.update(|d, tx| {
            d.palette_open = true;
            d.palette_query.text = "agent galaxy".into();
            d.palette_run_target(
                Target::PluginPane {
                    plugin: "io.phall.holorune".into(),
                    pane: "galaxy".into(),
                    generation,
                },
                tx,
            );
        });
        rt.frame(0.0);
    }

    #[test]
    fn the_palette_lists_a_declared_pane_and_opens_it_beside_the_focus() {
        let (client, mut rt) = window("uds");
        rt.state.palette_query.text = "agent galaxy".into();
        assert!(rt.state.palette_hits().iter().any(|hit| hit.item.target
            == Target::PluginPane {
                plugin: "io.phall.holorune".into(),
                pane: "galaxy".into(),
                generation: 3,
            }));
        pick(&mut rt, 3);
        let sent = spawns(&client);
        let [(command, cwd, env)] = sent.as_slice() else {
            panic!("one spawn, got {sent:?}; notice {:?}", rt.state.notice);
        };
        assert_eq!(
            command.as_deref(),
            Some(&["sh".into(), "fleet.sh".into()][..])
        );
        assert_eq!(cwd.as_deref(), Some("/opt/holorune/phux"));
        let env = env.as_ref().expect("plugin variables");
        let var = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(var("PHUX_PLUGIN_ID"), Some("io.phall.holorune"));
        assert_eq!(var("PHUX_PLUGIN_PANE_ID"), Some("galaxy"));
        assert_eq!(var("PHUX_PLUGIN_ROOT"), Some("/opt/holorune/phux"));
        assert_eq!(
            var("PHUX_ACTION_CONTEXT"),
            None,
            "a palette pane has no invocation"
        );
    }

    #[test]
    fn a_remote_server_or_a_retired_row_starts_nothing() {
        let (client, mut rt) = window("quic");
        pick(&mut rt, 3);
        assert!(spawns(&client).is_empty());
        let said = rt.state.notice.as_ref().expect("a refusal");
        assert!(format!("{said:?}").contains("client-local"), "{said:?}");
        // A row drawn from an older catalog never reaches the dispatcher.
        let (client, mut rt) = window("uds");
        pick(&mut rt, 2);
        assert!(spawns(&client).is_empty());
        rt.update(|d, _| d.open_plugin_pane("io.phall.holorune", "galaxy", 2));
        rt.frame(0.0);
        assert!(spawns(&client).is_empty());
        let said = rt.state.notice.as_ref().expect("a retired note");
        assert!(format!("{said:?}").contains("retired"), "{said:?}");
    }
}
