//! The ports core hands a linked creator.

use std::sync::{Arc, Mutex};

use phux_core::block::{
    BlockKey, BlockRef, CreatorGeneration, CreatorName, Evidence, ExternalId, Outcome, Party, RunId,
};
use phux_resource::creator::{
    Adapt, Announce, Announced, BlockIo, BlockPort, Body, Claim, CoreSide, Credits, Cut, CutWhy,
    Declaration, InputVerdict, Item, Local, NewRecord, Receipt, Refused, Report, RunAt, StreamSide,
    Tag, Withdrawn, vouched,
};
use serde_json::json;

use super::declarations::declaration;

#[derive(Debug, Default, Clone)]
struct Heard(Arc<Mutex<Vec<String>>>);

impl Heard {
    fn add(&self, what: String) {
        self.0.lock().unwrap().push(what);
    }
}

impl CoreSide for Heard {
    fn report(&self, at: RunAt, report: Report) {
        let what = match report {
            Report::BlockOutput {
                output,
                item: Item::Record(record),
            } => {
                format!("{output} {}", record.kind)
            }
            Report::BlockEnded { .. } => "ended".to_owned(),
            other => format!("{other:?}"),
        };
        self.add(format!("{} {what}", at.generation));
    }

    fn stream(&self, _: RunAt, _: &Tag) -> Arc<dyn StreamSide> {
        Arc::new(self.clone())
    }

    fn announce(
        &self,
        _: CreatorGeneration,
        _: Announce,
        _: Arc<dyn BlockIo>,
    ) -> Local<Result<Announced, Refused>> {
        Box::pin(std::future::ready(Err(Refused::new("not here"))))
    }

    fn withdraw(&self, _: RunAt, _: Withdrawn) {}

    fn withdraw_external(&self, _: CreatorGeneration, _: ExternalId, _: Withdrawn) {}

    fn rebind(&self, _: RunAt, _: Option<BlockKey>, _: Option<BlockRef>) {}

    fn list_done(&self, _: CreatorGeneration) {}
}

impl StreamSide for Heard {
    fn chunk(&self, seq: u64, body: Body) {
        self.add(format!("chunk {seq} of {}", body.len()));
    }

    fn cut(&self, why: CutWhy, cut: Cut) {
        self.add(format!("cut {why:?} after {}", cut.after));
    }
}

fn port(heard: &Heard) -> BlockPort {
    let mut json = declaration();
    json["flavors"][0]["outputs"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "name": "screen", "delivery": "stream", "formats": ["a/1"],
            "watch": {"verbs": ["observe"]},
        }));
    let mut read = Declaration::read(&json).unwrap().declaration;
    let at = RunAt {
        block: BlockKey::from_bytes([1; 16]),
        run: RunId::FIRST,
        generation: CreatorGeneration(4),
    };
    BlockPort::new(
        at,
        Arc::new(read.flavors.remove(0)),
        Arc::new(heard.clone()),
    )
}

#[test]
fn a_port_writes_only_what_its_flavor_declares() {
    let heard = Heard::default();
    let port = port(&heard);
    port.log("screen").unwrap_err();
    port.stream("events").unwrap_err();
    port.snapshot("events").unwrap_err();
    port.stream("nothing").unwrap_err();
    port.log("events").unwrap().add(NewRecord {
        kind: "said".parse().unwrap(),
        at: None,
        source_seq: None,
        by: None,
        withheld: false,
        body: Body::default(),
    });
    port.ended(Outcome::Unobserved);
    assert_eq!(*heard.0.lock().unwrap(), ["4 events said", "4 ended"]);
}

#[test]
fn a_stream_counts_every_chunk_once_and_goes_on_after_an_upgrade() {
    let heard = Heard::default();
    let port = port(&heard);
    let mut screen = port.stream("screen").unwrap();
    assert_eq!(screen.write(b"ab".to_vec()), 1);
    assert_eq!(screen.write(b"c".to_vec()), 2);
    screen.cut(
        CutWhy::Resized,
        Cut {
            format: "a/1".parse().unwrap(),
            size: None,
            after: screen.seq(),
            leaves_out: false,
            body: Body::default(),
        },
    );
    let mut later = port.stream("screen").unwrap().after(screen.seq());
    assert_eq!(later.write(b"d".to_vec()), 3);
    assert_eq!(
        *heard.0.lock().unwrap(),
        [
            "chunk 1 of 2",
            "chunk 2 of 1",
            "cut Resized after 2",
            "chunk 3 of 1"
        ]
    );
}

#[test]
fn a_creator_vouches_only_for_its_own_people_and_never_gives_evidence() {
    let acme: CreatorName = "acme.board".parse().unwrap();
    let at = |creator: &str| Claim {
        party: Party::Outside {
            creator: creator.parse().unwrap(),
            id: "alice".parse().unwrap(),
            kind: phux_core::block::OutsideKind::Person.into(),
        },
        label: Some("Alice".to_owned()),
    };
    let alice = vouched(at("acme.board"), &acme).unwrap();
    assert_eq!(
        alice.evidence,
        Evidence::Vouched { by: acme.clone() }.into()
    );
    vouched(at("other.service"), &acme).unwrap_err();
    let mut long = at("acme.board");
    long.label = Some("A".repeat(257));
    vouched(long, &acme).unwrap_err();
}

#[test]
fn a_receipt_dropped_untold_says_nobody_knows() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let receipt = || {
        let told = told.clone();
        Receipt::new(move |verdict| told.lock().unwrap().push(verdict))
    };
    receipt().say(InputVerdict::Taken);
    drop(receipt());
    assert_eq!(
        *told.lock().unwrap(),
        [InputVerdict::Taken, InputVerdict::Unknown]
    );
}

/// One viewer of a shared stream may need it in fewer colors.
#[test]
fn a_shared_stream_can_be_fitted_to_one_viewer() {
    let plain = Adapt::new(|chunk| Body::from(chunk.to_ascii_lowercase()));
    assert_eq!(plain.fit(&Body::from("RED")), Body::from("red"));
}

#[test]
fn a_credit_comes_back_when_it_is_dropped() {
    let credits = Credits::new(1);
    let held = credits.try_take().unwrap();
    assert!(held.is_from(&credits) && !held.is_from(&Credits::new(1)));
    assert!(credits.try_take().is_none());
    drop(held);
    assert_eq!(credits.free(), 1);
}
