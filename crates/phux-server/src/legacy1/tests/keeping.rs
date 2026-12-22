//! When the model is kept, read again and given up.

use phux_core::block::{Model, Record};
use phux_core::{
    Actor, Applied, ArrangementOwner, Attrs, AuthorityId, Command, EntryRef, EntryTarget,
    FreshKeys, Group, InstanceId, LayoutNode, Op, OperationId, Org, Reply, SequentialKeys,
    SessionKey, SessionLifetime, SplitDir, Stamp, apply,
};

use super::super::take::tab_key;
use super::super::{Compare, Followed, Kept, Lost, READS, SAME_KIND, Step};

pub(super) const INTAKE: SessionKey = SessionKey::from_bytes([8; 16]);

/// 1.x with a model beside it, as a release has them.
pub(super) struct Server {
    pub(super) org: Org,
    keys: SequentialKeys,
    pub(super) kept: Kept,
}

impl Server {
    pub(super) fn new() -> Self {
        let id = AuthorityId::from_bytes([9; 16]);
        let mut org = Org::new(id, INTAKE, InstanceId::from_bytes([7; 16]), Stamp(1));
        let mut keys = SequentialKeys::default();
        org.ensure_arrangements(&mut keys);
        Self {
            kept: Kept::start(&org),
            org,
            keys,
        }
    }

    /// 1.x carries out `op`.
    pub(super) fn commit(&mut self, op: Op) -> Result<Applied, String> {
        let command = Command {
            operation: OperationId::from_bytes(self.keys.fresh()),
            op,
        };
        let applied = apply(
            &self.org,
            &command,
            &Actor::owner(),
            Stamp(2),
            &mut self.keys,
        )
        .map_err(|refused| format!("{refused:?}"))?;
        self.org.commit(&applied.transition);
        Ok(applied)
    }

    /// 1.x carries out `op`, and the model hears of `told`, as a release
    /// would follow it.
    fn run(&mut self, op: Op, told: &Op) -> Result<Followed, String> {
        let applied = self.commit(op)?;
        let step = Step {
            op: told,
            transition: &applied.transition,
            org: &self.org,
            now: Stamp(2),
        };
        Ok(self.kept.follow(&step, Compare::Touched))
    }

    pub(super) fn follow(&mut self, op: &Op) -> Result<Followed, String> {
        self.run(op.clone(), op)
    }

    /// Follow `op`, which the model must do the same. Its id and answer.
    pub(super) fn in_step(&mut self, op: &Op) -> Result<(OperationId, Reply), String> {
        match self.follow(op)? {
            Followed::InStep => {}
            followed => return Err(format!("{followed:?}")),
        }
        let last = self
            .org
            .receipts()
            .max_by_key(|row| (row.at, row.operation));
        let last = last.ok_or("no receipt")?;
        Ok((last.operation, last.reply))
    }

    fn arrange(&mut self, groups: Vec<Group>) -> Result<Followed, String> {
        let key = self.org.session(&INTAKE).and_then(|row| row.arrangement);
        let row = key.and_then(|key| self.org.arrangement(&key));
        self.follow(&Op::ArrangementReplace {
            owner: ArrangementOwner::Session(INTAKE),
            expected: row.ok_or("no layout")?.revision,
            groups,
            slot_tabs: true,
        })
    }
}

fn create(name: &str) -> Op {
    Op::SessionCreate {
        name: name.to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: Attrs::default(),
        resource: None,
    }
}

fn rename(name: &str) -> Op {
    Op::SessionRename {
        session: INTAKE,
        name: name.to_owned(),
    }
}

/// A layout deeper than the server lets through, and core alone does not mind.
fn deep() -> Vec<Group> {
    let entry = |id: u8| {
        let target = EntryTarget::Satellite {
            host: "attic".to_owned(),
            id: 1,
        };
        LayoutNode::Leaf(EntryRef::new([id; 16], target))
    };
    let tree = (2..=66).fold(entry(1), |inner, id| LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: Box::new(inner),
        right: Box::new(entry(id)),
    });
    vec![Group {
        id: [5; 16],
        name: None,
        tree,
        locked: false,
    }]
}

fn is_about_the_deep_tab(kept: &Kept) -> bool {
    let tab = Record::Tab(tab_key(INTAKE, [5; 16]));
    let Err(Lost::Broken(broken)) = kept.model() else {
        return false;
    };
    broken.iter().all(|broken| broken.record == tab)
}

#[test]
fn records_that_make_no_model_are_remembered_until_the_next_start() -> Result<(), String> {
    let mut server = Server::new();
    let gave_up = server.arrange(deep())?;
    assert!(matches!(gave_up, Followed::GaveUp(_)), "{gave_up:?}");
    assert!(is_about_the_deep_tab(&server.kept));

    // Something else, which would look the same in the old model.
    assert_eq!(server.follow(&create("other"))?, Followed::OutOfStep);
    assert!(is_about_the_deep_tab(&server.kept));
    // A start finds the same, and says the same.
    server.kept = Kept::start(&server.org);
    assert!(is_about_the_deep_tab(&server.kept));

    // Mending it is not a start.
    assert_eq!(server.arrange(Vec::new())?, Followed::OutOfStep);
    assert!(server.kept.model().is_err());
    server.kept = Kept::start(&server.org);
    assert!(server.kept.model().is_ok());
    assert_eq!(server.follow(&create("more"))?, Followed::InStep);
    Ok(())
}

#[test]
fn a_request_that_keeps_differing_ends_the_model() -> Result<(), String> {
    let mut server = Server::new();
    for time in 1..SAME_KIND {
        let differs = server.run(rename(&format!("is {time}")), &rename("told"))?;
        assert!(matches!(differs, Followed::ReadAgain(_)), "{differs:?}");
        let name = server
            .kept
            .model()
            .ok()
            .and_then(|model: &Model| model.session(INTAKE).map(|row| row.name.clone()));
        assert_eq!(name, Some(format!("is {time}")), "read from 1.x");
    }
    let differs = server.run(rename("last"), &rename("told"))?;
    assert!(matches!(differs, Followed::GaveUp(_)), "{differs:?}");
    let about = Lost::Differs(vec![Record::Session(INTAKE)]);
    assert_eq!(server.kept.model().err(), Some(&about));
    assert_eq!(server.follow(&rename("again"))?, Followed::OutOfStep);
    Ok(())
}

#[test]
fn everything_is_read_only_so_often() -> Result<(), String> {
    let mut server = Server::new();
    server.kept.reads = READS - 1;
    let once = server.run(rename("one"), &rename("told"))?;
    assert!(matches!(once, Followed::ReadAgain(_)), "{once:?}");
    let differs = server.run(create("two"), &rename("told"))?;
    assert!(matches!(differs, Followed::GaveUp(_)), "{differs:?}");
    Ok(())
}

/// Why debug builds compare everything: a release looks only at what changed.
#[test]
fn comparing_everything_finds_what_was_missed_before() -> Result<(), String> {
    for (compare, finds) in [(Compare::Touched, false), (Compare::All, true)] {
        let mut server = Server::new();
        server.commit(create("missed"))?;
        let op = create("seen");
        let applied = server.commit(op.clone())?;
        let step = Step {
            op: &op,
            transition: &applied.transition,
            org: &server.org,
            now: Stamp(2),
        };
        let followed = server.kept.follow(&step, compare);
        assert_eq!(followed != Followed::InStep, finds, "{followed:?}");
    }
    Ok(())
}
