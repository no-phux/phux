//! A TUI beside another client on a real server: its saves keep what the
//! other client did, and closing a tab ends the panes stacked in it.
use super::*;
use crate::layout::ArrangementDoc;
use phux_client::layout_ops::LayoutOps;

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// Run `scene` on a real server, attached to its session `portable` (panes
/// `a` and `b` side by side in one tab).
fn on_a_server(name: &'static str, scene: impl AsyncFnOnce(&mut Scene) -> Outcome) {
    phux_server_testkit::run_local(async {
        let (server, socket) = Server::start(name).await;
        let (a, b, _) = seed(&socket).await;
        let extra = geometry_adoption::add_third(&socket).await;
        let (state, client, out) = Box::pin(open(&socket)).await;
        let mut scene_state = Scene {
            socket,
            a,
            b,
            extra,
            state,
            client,
            out,
        };
        let outcome = scene(&mut scene_state).await;
        drop(scene_state);
        server.stop().await;
        assert!(outcome.is_ok(), "{outcome:?}");
    });
}

struct Scene {
    socket: std::path::PathBuf,
    a: ResourceId,
    b: ResourceId,
    /// A pane of the session in no tab yet.
    extra: ResourceId,
    state: SessionLoop,
    client: Connection,
    out: Vec<u8>,
}

impl Scene {
    async fn stored(&self) -> Result<ArrangementDoc, Box<dyn std::error::Error>> {
        self.peer_edit(|_| {}).await
    }

    /// Another client's edit of the session's arrangement; what it stored.
    async fn peer_edit(
        &self,
        change: impl FnOnce(&mut ArrangementDoc),
    ) -> Result<ArrangementDoc, Box<dyn std::error::Error>> {
        let mut control = Connection::connect(&self.socket).await?;
        let session = self.state.peers.focused_session.ok_or("no session")?;
        let mut ops = LayoutOps::new(&mut control, session, 4000);
        let read = ops.read().await?;
        let mut document = read.clone();
        change(&mut document);
        Ok(ops.save(&read, &document).await?)
    }

    async fn settle(&mut self) {
        self.state.arrangement_read_owed = true;
        settle_read(&mut self.state, &mut self.client, &mut self.out).await;
    }

    async fn rename(&mut self, name: &str) {
        self.state.mirror.workspace.active = 0;
        self.state.mirror.workspace.rename_active(name.to_owned());
        self.state.broadcast_layout().await;
    }

    async fn until(&mut self, ready: impl Fn(&SessionLoop) -> bool) {
        drive(&mut self.state, &mut self.client, &mut self.out, ready).await;
    }
}

/// The other client's tab lands after this client's last read. Saving a
/// rename keeps it, and so does the save after that.
#[test]
fn a_save_keeps_the_tab_a_peer_just_added() {
    on_a_server("peer-tab.sock", async |scene| {
        let added = scene.extra.clone();
        scene
            .peer_edit(|doc| doc.add_group("peer".to_owned(), added))
            .await?;
        for name in ["mine", "still mine"] {
            scene.rename(name).await;
            let stored = scene.stored().await?;
            assert_eq!(stored.groups[0].name, name);
            assert_eq!(stored.group_of(&scene.extra), Some(1));
        }
        Ok(())
    });
}

/// A pane ends while this client sits idle, just after the other client added
/// a tab. Folding the pane out saves nothing over that tab.
#[test]
fn an_exit_seen_by_an_idle_tui_keeps_a_peers_new_tab() {
    on_a_server("idle-exit.sock", async |scene| {
        let added = scene.extra.clone();
        scene
            .peer_edit(|doc| doc.add_group("peer".to_owned(), added))
            .await?;
        let mut control = Connection::connect(&scene.socket).await?;
        phux_client::kill::kill_resource(&mut control, 1, scene.b.clone()).await?;
        let dying = scene.b.clone();
        scene
            .until(move |state| !state.mirror.arranges(&dying))
            .await;
        assert_eq!(scene.stored().await?.group_of(&scene.extra), Some(1));
        Ok(())
    });
}

/// Both clients rename one tab. This one's name is not saved, it says so, and
/// it shows the name that was. The next edit starts from there, and lands.
#[test]
fn an_edit_of_a_tab_a_peer_just_changed_is_reported_not_saved() {
    on_a_server("same-tab.sock", async |scene| {
        scene
            .peer_edit(|doc| doc.groups[0].rename("theirs".to_owned()))
            .await?;
        scene.rename("mine").await;
        assert_eq!(scene.stored().await?.groups[0].name, "theirs");
        assert!(scene.state.arrangement_read_owed);
        scene.settle().await;
        assert_eq!(scene.state.mirror.workspace.groups[0].name, "theirs");
        scene.rename("mine").await;
        assert_eq!(scene.stored().await?.groups[0].name, "mine");
        Ok(())
    });
}

/// `close-tab` ends the pane hidden behind the one its stack shows. It was
/// the session's only tab: the session stays.
#[test]
fn closing_a_tab_closes_stacked_panes() {
    on_a_server("close-stack.sock", async |scene| {
        let (tab, to) = (scene.b.clone(), scene.a.clone());
        scene
            .peer_edit(|doc| {
                let _ = doc.add_tab(&tab, &to);
            })
            .await?;
        scene.settle().await;
        for chord in ["C-a", "S-x", "y"] {
            key(&mut scene.state, &mut scene.client, &mut scene.out, chord).await;
        }
        scene
            .until(|state| state.mirror.workspace.groups.is_empty())
            .await;
        let mut control = Connection::connect(&scene.socket).await?;
        let inventory = fetch_all(&mut control, 1).await;
        let live = |id: &ResourceId| inventory.resource_by_live(id).is_some();
        assert!(!live(&scene.a) && !live(&scene.b), "still running");
        assert!(live(&scene.extra), "another pane was closed");
        assert!(inventory.session_named("portable").is_some());
        Ok(())
    });
}
