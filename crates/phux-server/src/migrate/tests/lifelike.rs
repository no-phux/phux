//! What the report of an ordinary, well-used server looks like. Its text is
//! in `report.txt`: read it when it changes.

use phux_core::resource::{DocumentLaunch, SurfaceLaunch, TreeLaunch};
use phux_core::*;

use super::*;

/// Builds an organization one pane at a time, in the words of a person.
struct Desk {
    sessions: Vec<(Session, Vec<Group>)>,
    resources: Vec<Resource>,
    ids: u8,
}

fn words(all: &[&str]) -> Vec<String> {
    all.iter().map(ToString::to_string).collect()
}

fn terminal(argv: &[&str], number: u32) -> LaunchSpec {
    LaunchSpec::Terminal(TerminalLaunch {
        argv: words(argv),
        env: vec![("API_TOKEN".to_owned(), "hunter2".to_owned())],
        pane_id: Some(number),
        ..TerminalLaunch::default()
    })
}

fn claude(native_id: &str) -> LaunchSpec {
    LaunchSpec::Agent(AgentLaunch {
        provider: "claude".to_owned(),
        native_id: Some(native_id.to_owned()),
    })
}

impl Desk {
    const fn id(&mut self) -> [u8; 16] {
        self.ids += 1;
        let mut id = [0xc3; 16];
        id[0] = self.ids.wrapping_mul(53);
        id[1] = self.ids;
        id
    }

    fn session(&mut self, name: &str) -> usize {
        let (key, layout) = (self.id(), self.id());
        let session = Session {
            key: SessionKey::from_bytes(key),
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            awaiting_organization: false,
            members: Vec::new(),
            arrangement: Some(ArrangementKey::from_bytes(layout)),
            attrs: Attrs::default(),
            created: Stamp(1),
            revision: Revision::FIRST,
            recent: None,
        };
        self.sessions.push((session, Vec::new()));
        self.sessions.len() - 1
    }

    /// A pane or what is bound to one, and whether it runs.
    fn add(
        &mut self,
        session: usize,
        launch: LaunchSpec,
        runs: bool,
        parent: Option<ResourceKey>,
    ) -> ResourceKey {
        let key = ResourceKey::from_bytes(self.id());
        let state = if runs {
            ExecState::Running
        } else {
            ExecState::Completed
        };
        let mut run = Activation::starting(
            ActivationId::FIRST,
            InstanceId::from_bytes([9; 16]),
            Stamp(u64::from(self.ids)),
        );
        run.state = state;
        self.sessions[session].0.members.push(key);
        self.resources.push(Resource {
            key,
            session: self.sessions[session].0.key,
            name: None,
            kind: launch.kind(),
            provenance: Provenance {
                created_by: Actor::owner(),
                operation: OperationId::from_bytes([1; 16]),
                parent,
            },
            launch: Some(launch),
            on_exit: ExitPolicy::Retain,
            durable_result: false,
            activation: Some(run),
            revision: Revision::FIRST,
        });
        key
    }

    fn last(&mut self) -> Option<&mut Resource> {
        self.resources.last_mut()
    }

    fn tab(&mut self, session: usize, name: Option<&str>, locked: bool, shows: &[EntryTarget]) {
        let mut tree = None;
        for target in shows {
            let leaf = LayoutNode::Leaf(EntryRef::new(self.id(), target.clone()));
            tree = Some(match tree {
                None => leaf,
                Some(left) => LayoutNode::Split {
                    dir: SplitDir::Horizontal,
                    ratio: 0.5,
                    left: Box::new(left),
                    right: Box::new(leaf),
                },
            });
        }
        let id = self.id();
        self.sessions[session].1.extend(tree.map(|tree| Group {
            id,
            name: name.map(ToOwned::to_owned),
            tree,
            locked,
        }));
    }

    fn org(self) -> Checked<Org> {
        let authority = Authority {
            id: AuthorityId::from_bytes([3; 16]),
            inbox_session: self.sessions[0].0.key,
        };
        let (sessions, groups): (Vec<_>, Vec<_>) = self.sessions.into_iter().unzip();
        let layouts: Vec<_> = sessions
            .iter()
            .zip(groups)
            .filter_map(|(session, groups)| {
                Some(Arrangement {
                    key: session.arrangement?,
                    owner: ArrangementOwner::Session(session.key),
                    groups,
                    revision: Revision::FIRST,
                })
            })
            .collect();
        let none = InstanceId::from_bytes([0; 16]);
        let resources = self.resources;
        Ok(Org::restore(
            authority,
            none,
            sessions,
            resources,
            layouts,
            [],
        )?)
    }
}

/// A week of work: an editor, a test run, two agents, an app on screen.
pub(super) fn desk() -> Checked<Old> {
    let shown = EntryTarget::Member;
    let mut desk = Desk {
        sessions: Vec::new(),
        resources: Vec::new(),
        ids: 0,
    };
    let [_, work, review, app, mirror, notes] = [
        "intake",
        "work",
        "review",
        "app test",
        "mirror-app",
        "notes\u{1b}[31m",
    ]
    .map(|name| desk.session(name));

    let editor = desk.add(work, terminal(&["nvim", "src/lib.rs"], 3), true, None);
    let shell = desk.add(work, terminal(&[], 4), true, Some(editor));
    let tests = desk.add(
        work,
        terminal(&["/usr/bin/cargo", "watch", "-x", "test"], 7),
        true,
        None,
    );
    if let Some(row) = desk.last() {
        row.name = Some("tests".to_owned());
    }
    let top = desk.add(work, terminal(&["htop"], 15), true, None);
    let elsewhere = EntryTarget::Satellite {
        host: "mini".to_owned(),
        id: 4,
    };
    desk.tab(work, Some("editor"), false, &[shown(editor), shown(shell)]);
    desk.tab(work, Some("2"), true, &[shown(tests), shown(shell)]);
    desk.tab(work, Some("build box"), false, &[elsewhere]);
    desk.sessions[work].0.recent = Some(editor);

    let agent = desk.add(review, terminal(&["claude"], 12), true, None);
    if let Some(row) = desk.last() {
        row.name = Some("reviewer".to_owned());
    }
    let before = desk.add(review, terminal(&["claude", "--resume"], 7), false, None);
    let talk = desk.add(review, claude("6f1c"), true, Some(agent));
    let talk_before = desk.add(review, claude("6f1c"), false, Some(before));
    let gone = ResourceKey::from_bytes([1; 16]);
    let left = desk.add(review, claude("90ab"), false, Some(gone));
    desk.tab(review, None, false, &[shown(agent)]);
    desk.tab(review, Some("old run"), false, &[shown(before)]);
    // Left behind when its pane was moved here.
    let plan = LaunchSpec::Document(DocumentLaunch {
        content_type: "text/markdown".to_owned(),
    });
    let plan = desk.add(work, plan, true, Some(agent));
    if let Some(row) = desk.last() {
        row.name = Some("review plan".to_owned());
    }
    desk.tab(work, Some("plan"), false, &[shown(plan)]);

    let runner = terminal(&["/opt/phux", "agent", "app", "run", "Safari"], 21);
    let runner = desk.add(app, runner, true, None);
    let target = || "Safari".to_owned();
    let picture = LaunchSpec::Surface(SurfaceLaunch { target: target() });
    let picture = desk.add(app, picture, true, Some(runner));
    let tree = LaunchSpec::Tree(TreeLaunch { target: target() });
    let tree = desk.add(app, tree, true, Some(runner));
    desk.tab(app, None, false, &[shown(runner), shown(picture)]);
    desk.tab(app, Some("inspector"), true, &[shown(tree)]);

    let argv = ["/opt/phux", "agent", "surface", "mirror", "App"];
    let pane = desk.add(mirror, terminal(&argv, 9), true, None);
    if let Some(row) = desk.last() {
        row.provenance.created_by = Actor::system();
    }
    desk.tab(mirror, None, false, &[shown(pane)]);
    desk.sessions[mirror].0.lifetime = SessionLifetime::Ephemeral;

    let list = desk.add(notes, terminal(&["less", "todo.md"], 18), true, None);
    desk.tab(notes, Some("1"), false, &[shown(list)]);

    let live = Live {
        numbers: BTreeMap::from([
            (talk, 13),
            (talk_before, 8),
            (left, 6),
            (plan, 30),
            (picture, 22),
            (tree, 23),
        ]),
        next: Some(41),
        closing: BTreeSet::from([top]),
        ..Live::default()
    };
    let from = Source {
        what: "the phux server on this Mac, 22 December 2026, 19:40".to_owned(),
        files: "/Users/you/.local/state/phux/org".into(),
    };
    Ok(Old::of(&desk.org()?, 812, live, from))
}

#[test]
fn the_report_is_what_a_person_can_act_on() -> Checked {
    let old = desk()?;
    let new = convert(&old, &standing())?;
    every_old_key_is_accounted_for(&old, &new)?;
    numbers_are_kept(&old, &new)?;
    let text = new.report.to_string();
    assert!(!text.contains("hunter2") && !text.contains("todo.md"));
    let file = crate::org_store::v1::tests::crate_path("src/migrate/tests/report.txt");
    let want = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        text == want,
        "the report reads otherwise than report.txt:\n{text}"
    );
    Ok(())
}

/// Its JSON has every key, for whoever wants to follow one.
#[test]
fn the_json_of_the_report_has_the_keys() -> Checked {
    let new = convert(&desk()?, &standing())?;
    let json = serde_json::to_value(&new.report)?;
    let notes = json["notes"].as_array().ok_or("no notes")?;
    assert!(notes.len() > 8);
    for note in notes {
        let about = ["block", "tab", "session", "tree"].iter();
        let mut about = about.filter_map(|name| note.get(name)).peekable();
        assert!(about.peek().is_some(), "{note}");
        for thing in about {
            let key = thing["key"].as_str().ok_or_else(|| note.to_string())?;
            assert_eq!(key.len(), 26, "{note}");
        }
    }
    assert!(
        json["not_here"]
            .as_array()
            .is_some_and(|all| all.len() == 5)
    );
    Ok(())
}
