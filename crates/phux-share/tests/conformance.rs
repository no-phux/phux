//! The checks every creator has to pass, and what a repeated call does.

#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::sync::Arc;

use phux_core::block::{CreatorName, Opaque};
use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::{Form, Link, Linked, MethodSample, On, Opens, Samples, Subject};
use phux_resource::creator::Local;
use phux_share::words::{LIST, READ};
use phux_share::{CREATOR, FLAVOR, JSON, Shares};
use tempfile::TempDir;

#[derive(Debug)]
struct Share {
    linked: Linked,
    folder: TempDir,
}

impl Share {
    fn new() -> Self {
        // One that may be shared: a Mac's own temporary folder is in `/private`.
        let folder = if cfg!(target_os = "macos") {
            tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
        } else {
            tempfile::tempdir().unwrap()
        };
        std::fs::write(folder.path().join("a.md"), "words").unwrap();
        Self {
            linked: Linked::new(Arc::new(Shares::default())),
            folder,
        }
    }
}

fn json(text: String) -> Opaque {
    Opaque {
        format: JSON.into(),
        bytes: text.into_bytes().into(),
    }
}

impl Subject for Share {
    fn creator(&self) -> CreatorName {
        CREATOR.parse().unwrap()
    }

    fn form(&self) -> Form {
        Form::Linked
    }

    fn connect(&self) -> Link {
        self.linked.connect()
    }

    fn hand_over(&self) -> Local<()> {
        let linked = self.linked.clone();
        Box::pin(async move { linked.hand_over().await })
    }

    fn samples(&self) -> Samples {
        let folder = self.folder.path().display();
        let reads = [(LIST, r#"{"path":""}"#), (READ, r#"{"path":"a.md"}"#)];
        let reads = reads.map(|(method, args)| MethodSample {
            method: method.parse().unwrap(),
            on: On::Block,
            args: json(args.to_owned()),
        });
        Samples {
            opens: Some(Opens {
                flavor: FLAVOR.parse().unwrap(),
                good: json(format!(r#"{{"folder":"{folder}"}}"#)),
                bad: json("{}".to_owned()),
            }),
            comes_back: true,
            reads: reads.into(),
            ..Samples::default()
        }
    }
}

#[test]
fn a_share_conforms() {
    let verdict = check(Clock::Real, Share::new);
    assert_eq!(verdict.failures(), Vec::<String>::new(), "{verdict}");
    let skipped = [
        "starts_once_across_a_cut",
        "says_again_how_a_run_ended",
        "loses_no_record",
        "does_a_repeated_call_once",
        "refuses_a_stranger_core_let_through",
        "believes_no_name_without_evidence",
        "takes_input_in_order",
        "takes_a_size_and_goes_on",
        "serves_a_picture_of_its_stream",
        "keeps_to_its_credit",
        "takes_one_answer_and_no_second",
        "asks_again_after_it_comes_back",
        "repeats_no_record_after_it_comes_back",
        "leaves_alone_what_was_closed_here",
        "takes_over_from_itself",
        "stays_away_once_it_was_replaced",
        "returns_from_a_cut_after_any_message",
        "leaves_no_name_when_it_goes_private",
    ];
    assert_eq!(verdict.skipped(), skipped, "{verdict}");
}
