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

    /// Another pane of the session, in no tab yet.
    async fn open_pane(&self) -> Result<ResourceId, Box<dyn std::error::Error>> {
        Ok(geometry_adoption::add_third(&self.socket).await)
    }

    /// Back to just attached: pane `a` alone, and no layout read yet.
    fn as_just_attached(&mut self) -> Outcome {
        let session = self.state.peers.focused_session.ok_or("no session")?;
        let dial = crate::attach::Dial::uds(&self.socket);
        let link = crate::attach::arrangement_link::ArrangementLink::lazy(dial, session);
        self.state.arrangement = Some(link);
        self.state.layout_read_complete = false;
        self.state.mirror.workspace = ArrangementDoc::single(self.a.clone());
        self.state.mirror.focused_resource = Some(self.a.clone());
        if let Some(link) = self.state.arrangement.as_mut() {
            link.stand_in(&self.state.mirror.workspace);
        }
        for pane in [&self.b, &self.extra] {
            self.state.mirror.panes.remove(pane);
        }
        Ok(())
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

    /// The size the server has for each of `panes`, in their order.
    async fn server_sizes(
        &self,
        panes: &[(ResourceId, (u16, u16))],
    ) -> Result<Vec<(ResourceId, (u16, u16))>, Box<dyn std::error::Error>> {
        let mut control = Connection::connect(&self.socket).await?;
        let scope = phux_protocol::wire::frame::StateScope::Server;
        let (result, _) = control
            .request(4100, Command::GetState { scope })
            .await?
            .into_parts();
        let CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::State(snapshot)) =
            result
        else {
            return Err(format!("GET_STATE returned {result:?}").into());
        };
        let sizes = panes.iter().filter_map(|(pane, _)| {
            let found = snapshot.resources.iter().find(|found| &found.id == pane)?;
            Some((pane.clone(), (found.cols, found.rows)))
        });
        Ok(sizes.collect())
    }

    async fn until(&mut self, ready: impl Fn(&SessionLoop) -> bool) {
        drive(&mut self.state, &mut self.client, &mut self.out, ready).await;
    }
}

/// Split `new` off the right of `beside`.
fn split_beside(doc: &mut ArrangementDoc, beside: &ResourceId, new: &ResourceId) {
    let split = crate::layout::LayoutMutation::Split {
        target: beside.clone(),
        new_pane: new.clone(),
        dir: crate::layout::SplitDir::Horizontal,
        ratio: 0.5,
    };
    assert!(crate::layout::apply_mutation(doc, &split).is_ok());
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

/// Both clients split the same pane. Both new panes are in the tab.
#[test]
fn two_clients_splitting_one_tab_orphan_nothing() {
    on_a_server("both-split.sock", async |scene| {
        let peers = scene.extra.clone();
        let beside = scene.a.clone();
        scene
            .peer_edit(|doc| split_beside(doc, &beside, &peers))
            .await?;
        let new = scene.open_pane().await?;
        let anchor = scene.a.clone();
        split_beside(&mut scene.state.mirror.workspace, &anchor, &new);
        scene.state.broadcast_layout().await;
        let stored = scene.stored().await?;
        assert_eq!(stored.groups.len(), 1);
        for pane in [&scene.a, &scene.b, &peers, &new] {
            assert_eq!(stored.group_of(pane), Some(0), "{pane} in {stored:?}");
        }
        Ok(())
    });
}

/// The peer closed the view this client split. There is nowhere to put the
/// new pane back, so it gets a tab of its own.
#[test]
fn a_pane_whose_split_lost_its_place_gets_its_own_tab() {
    on_a_server("split-lost.sock", async |scene| {
        let gone = scene.a.clone();
        scene
            .peer_edit(|doc| {
                doc.remove_pane(&gone);
            })
            .await?;
        let new = scene.open_pane().await?;
        let anchor = scene.a.clone();
        split_beside(&mut scene.state.mirror.workspace, &anchor, &new);
        scene.state.mirror.panes.insert(
            new.clone(),
            crate::attach::pane_state::PaneSlot::new_with_size(80, 24)?,
        );
        scene.state.broadcast_layout().await;
        scene.settle().await;
        let stored = scene.stored().await?;
        assert_eq!(stored.group_of(&new), Some(1), "{stored:?}");
        assert_eq!(stored.groups[1].stored_name(), None);
        assert_eq!(stored.group_of(&scene.a), None, "the peer closed it");
        Ok(())
    });
}

/// The same, with a popup closing between the refused save and the read after
/// it. That redraws the old layout, where the new pane looks placed already.
#[test]
fn a_frame_before_the_next_read_does_not_lose_the_new_pane() {
    on_a_server("frame-between.sock", async |scene| {
        let gone = scene.a.clone();
        scene
            .peer_edit(|doc| {
                doc.remove_pane(&gone);
            })
            .await?;
        let new = scene.open_pane().await?;
        let anchor = scene.a.clone();
        split_beside(&mut scene.state.mirror.workspace, &anchor, &new);
        scene.state.mirror.panes.insert(
            new.clone(),
            crate::attach::pane_state::PaneSlot::new_with_size(80, 24)?,
        );
        scene.state.broadcast_layout().await;
        assert!(scene.state.arrangement_read_owed);
        let popup = ResourceId::local(99);
        let mut slot = crate::attach::pane_state::PaneSlot::new_with_size(80, 24)?;
        slot.floating = Some("popup".to_owned());
        scene.state.mirror.panes.insert(popup.clone(), slot);
        let ended = FrameKind::ResourceClosed {
            terminal_id: popup,
            exit_status: Some(0),
            reason: phux_protocol::wire::frame::CloseReason::Unknown,
            signal: None,
        };
        let sidebar = scene.state.sidebar();
        (scene.state)
            .on_server_frame(&mut scene.client, &mut scene.out, sidebar, Ok(ended))
            .await?;
        let stored = scene.stored().await?;
        assert_eq!(stored.group_of(&new), Some(1), "{stored:?}");
        assert!(scene.state.mirror.arranges(&new), "and on screen");
        Ok(())
    });
}

/// The layout connection is down for that read. The pane keeps waiting for
/// its tab, the read is still owed, and the next one that works gives it one.
#[test]
fn a_pane_waiting_for_its_tab_outlasts_a_failed_read() {
    use crate::attach::input_dispatch::DeferredArrangementEdit;
    on_a_server("cut-read.sock", async |scene| {
        let pane = scene.extra.clone();
        let place = DeferredArrangementEdit::Place { pane };
        let socket = std::mem::replace(&mut scene.socket, "/nonexistent/phux.sock".into());
        scene.as_just_attached()?;
        scene.state.mirror.members.insert(scene.extra.clone());
        scene.state.deferred_arrangement_edits.push(place.clone());
        scene.settle().await;
        assert_eq!(scene.state.deferred_arrangement_edits, [place]);
        assert!(scene.state.arrangement_read_owed);
        scene.socket = socket;
        scene.as_just_attached()?;
        scene.settle().await;
        assert_eq!(scene.stored().await?.group_of(&scene.extra), Some(1));
        Ok(())
    });
}

/// The stored layout holds only another host's pane, which this attach was not
/// told of, so the first read is set aside. That is no edit of it: a save
/// waits until the layout is loaded, and then keeps the remote tab.
#[test]
fn a_layout_set_aside_is_not_written_over() {
    on_a_server("set-aside.sock", async |scene| {
        let remote = ResourceId::satellite(phux_protocol::ids::SatelliteHost::new("edge"), 4);
        let tab = remote.clone();
        scene
            .peer_edit(|doc| *doc = ArrangementDoc::single(tab))
            .await?;
        scene.as_just_attached()?;
        scene.settle().await;
        assert!(scene.state.arrangement_unloaded());
        scene.rename("mine").await;
        assert_eq!(scene.stored().await?.panes(), std::slice::from_ref(&remote));
        scene.settle().await;
        scene.rename("mine").await;
        let stored = scene.stored().await?;
        assert_eq!(stored.panes(), [remote]);
        assert_eq!(stored.groups[0].name, "mine");
        Ok(())
    });
}

/// A session holding only another host's pane: the first read is set aside.
/// The first tab this client opens then is in the layout beside the remote
/// one, and the pane it stood in with is not.
#[test]
fn the_first_tab_opened_over_a_layout_set_aside_is_kept() {
    on_a_server("first-tab.sock", async |scene| {
        let remote = ResourceId::satellite(phux_protocol::ids::SatelliteHost::new("edge"), 4);
        let tab = remote.clone();
        scene
            .peer_edit(|doc| *doc = ArrangementDoc::single(tab))
            .await?;
        // Heard of already, so nothing but the new tab asks for another read.
        let heard = remote.clone();
        scene
            .until(move |state| state.mirror.arranges(&heard))
            .await;
        scene.as_just_attached()?;
        scene.settle().await;
        let last = scene.extra.local_id();
        for chord in ["C-a", "c"] {
            key(&mut scene.state, &mut scene.client, &mut scene.out, chord).await;
        }
        let new = move |id: &ResourceId| id.local_id() > last;
        let opened = new;
        scene
            .until(move |state| state.mirror.panes.keys().any(&opened))
            .await;
        scene.until(|state| !state.arrangement_unloaded()).await;
        let made = scene.state.mirror.panes.keys().find(|id| new(id)).cloned();
        let made = made.ok_or("no new pane")?;
        let stored = scene.stored().await?;
        assert_eq!(stored.panes(), [remote, made.clone()], "{stored:?}");
        assert!(scene.state.mirror.arranges(&made), "and on screen");
        Ok(())
    });
}

/// The first layout read is slow. Meanwhile a peer adds a tab and the pane
/// this client attached to ends. What the read then brings is shown and kept.
#[test]
fn a_late_first_read_keeps_a_peers_layout() {
    on_a_server("late-read.sock", async |scene| {
        scene.as_just_attached()?;
        let added = scene.extra.clone();
        scene
            .peer_edit(|doc| doc.add_group("peer".to_owned(), added))
            .await?;
        let mut control = Connection::connect(&scene.socket).await?;
        for pane in [&scene.a, &scene.b] {
            phux_client::kill::kill_resource(&mut control, 1, pane.clone()).await?;
        }
        scene.settle().await;
        let ended = scene.a.clone();
        scene
            .until(move |state| !state.mirror.panes.contains_key(&ended))
            .await;
        let extra = scene.extra.clone();
        assert!(scene.state.mirror.arranges(&extra), "the peer's tab shows");
        scene.state.broadcast_layout().await;
        let stored = scene.stored().await?;
        assert_eq!(stored.group_of(&extra), Some(0), "{stored:?}");
        assert_eq!(stored.groups[0].name, "peer");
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

/// The panes of the tab on screen, each with the size it is drawn at.
fn drawn(state: &SessionLoop) -> Vec<(ResourceId, (u16, u16))> {
    let rects = state.view_key(state.sidebar()).rects;
    let mut sizes: Vec<_> = rects
        .into_iter()
        .map(|(pane, rect)| (pane, (rect.w, rect.h)))
        .collect();
    sizes.sort_by_key(|(pane, _)| pane.local_id());
    sizes
}

/// Moving a pane of a later tab beside one of an earlier tab also switches to
/// that tab. A plain switch resizes nothing, but this one split a pane in two
/// and gave the rest of the other tab more room: every program must learn the
/// size it is drawn at.
#[test]
fn a_pane_moved_into_an_earlier_tab_resizes_its_neighbours() {
    on_a_server("move-back.sock", async |scene| {
        let (last, beside) = (scene.b.clone(), scene.extra.clone());
        scene
            .peer_edit(|doc| {
                doc.remove_pane(&last);
                doc.add_group("second".to_owned(), last.clone());
                split_beside(doc, &last, &beside);
            })
            .await?;
        scene.settle().await;
        scene.state.mirror.workspace.active = 1;
        scene.state.mirror.focused_resource = Some(scene.b.clone());
        palette_find(
            &mut scene.state,
            &mut scene.client,
            &mut scene.out,
            "movepane",
        )
        .await;
        key(&mut scene.state, &mut scene.client, &mut scene.out, "Enter").await;
        assert_eq!(scene.state.mirror.workspace.active, 0);
        let mut want = drawn(&scene.state);
        assert_eq!(want.len(), 2, "both panes share the tab: {want:?}");
        scene.state.mirror.workspace.active = 1;
        want.extend(drawn(&scene.state));
        assert_eq!(want.len(), 3, "one pane is left behind: {want:?}");

        let mut told = Vec::new();
        for _ in 0..200 {
            told = scene.server_sizes(&want).await?;
            if told == want {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(told, want, "the server's sizes, and the drawn ones");
        Ok(())
    });
}
