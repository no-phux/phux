//! Creators with one fault each. A check that would pass them proves
//! nothing, so each has to be caught by the check that is there for it.

use phux_core::block::CreatorName;
use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::{BoardSubject, EchoSubject, Form, Link, Samples, StandInSubject, Subject};
use phux_resource::creator::Local;
use serde_json::{Value, json};

use super::support::tampered;

/// Changes one message a creator says. The number counts them, from 0, per
/// connection.
type ToCore = fn(Value, usize) -> Vec<Value>;
/// Changes one message it hears.
type ToCreator = fn(Value) -> Vec<Value>;

struct Faulty<S> {
    inner: S,
    to_core: ToCore,
    to_creator: ToCreator,
}

impl<S: Subject> Subject for Faulty<S> {
    fn creator(&self) -> CreatorName {
        self.inner.creator()
    }

    fn form(&self) -> Form {
        self.inner.form()
    }

    fn connect(&self) -> Link {
        let mut n = 0;
        let to_core = self.to_core;
        tampered(
            self.inner.connect(),
            move |line| {
                n += 1;
                to_core(line, n - 1)
            },
            self.to_creator,
        )
    }

    fn hand_over(&self) -> Local<()> {
        self.inner.hand_over()
    }

    fn stir(&self) -> bool {
        self.inner.stir()
    }

    fn samples(&self) -> Samples {
        self.inner.samples()
    }
}

fn is(line: &Value, what: &str) -> bool {
    line["type"] == what
}

fn same(line: Value) -> Vec<Value> {
    vec![line]
}

/// Do `change` to messages of one type.
fn when(mut line: Value, what: &str, change: impl FnOnce(&mut Value)) -> Vec<Value> {
    if is(&line, what) {
        change(&mut line);
    }
    vec![line]
}

fn drop_all(line: Value, what: &str) -> Vec<Value> {
    if is(&line, what) { vec![] } else { vec![line] }
}

/// Assert that `fault` in a creator from `make` fails the check `by`.
fn caught<S: Subject>(
    make: fn() -> S,
    by: &str,
    fault: &str,
    to_core: ToCore,
    to_creator: ToCreator,
) {
    let verdict = check(Clock::Paused, || Faulty {
        inner: make(),
        to_core,
        to_creator,
    });
    assert!(verdict.failed(by), "{fault}: not caught by {by}\n{verdict}");
}

/// What it does, the check that is there for it, and how it does it.
type Fault = (&'static str, &'static str, ToCore);

/// Faults in what a program of its own answers.
#[test]
fn every_wrong_answer_is_caught() {
    let cases: &[Fault] = &[
        (
            "declares something else each time",
            "registers_the_same_way_twice",
            |line, _| {
                when(line, "creator_register", |line| {
                    if !line["last"].is_null() {
                        line["declaration"]["version"] = json!("other");
                    }
                })
            },
        ),
        (
            "gives a repeated call another answer",
            "does_a_repeated_call_once",
            |line, n| {
                when(line, "block_result", |line| {
                    line["answer"]["ok"]["format"] = json!(format!("n/{n}"));
                })
            },
        ),
        ("never answers a read", "answers_every_read", |line, _| {
            drop_all(line, "block_result")
        }),
        (
            "lets everyone in",
            "refuses_a_stranger_core_let_through",
            |line, _| {
                when(line, "block_result", |line| {
                    line["answer"] = json!({"ok": {"format": "text/plain", "bytes": ""}});
                })
            },
        ),
        (
            "says it did what it does not have",
            "answers_a_method_it_does_not_have",
            |line, _| {
                when(line, "block_result", |line| {
                    line["answer"] = json!({"ok": {"format": "text/plain", "bytes": ""}});
                })
            },
        ),
        (
            "takes every answer",
            "takes_one_answer_and_no_second",
            |line, _| {
                when(line, "answer_taken", |line| {
                    line["verdict"] = json!("taken");
                })
            },
        ),
        (
            "forgets what it asked",
            "asks_again_after_it_comes_back",
            |line, _| {
                if line["generation"] == 1 {
                    same(line)
                } else {
                    drop_all(line, "block_ask")
                }
            },
        ),
    ];
    for (fault, by, to_core) in cases {
        caught(StandInSubject::default, by, fault, *to_core, same);
    }
}

/// Faults in what it says by itself.
#[test]
fn every_wrong_word_is_caught() {
    let cases: &[Fault] = &[
        (
            "makes up a new id each time it announces",
            "comes_back_to_the_same_blocks",
            |line, n| {
                when(line, "block_announce", |line| {
                    line["announce"]["external"] = json!(format!("x-{}-{n}", line["generation"]));
                })
            },
        ),
        (
            "numbers what it repeats anew",
            "repeats_no_record_after_it_comes_back",
            |line, _| {
                when(line, "block_output", |line| {
                    let generation = line["generation"].as_u64().unwrap();
                    if let Some(seq) = line["item"]["record"]["source_seq"].as_u64() {
                        line["item"]["record"]["source_seq"] = json!(generation * 1000 + seq);
                    }
                })
            },
        ),
        (
            "speaks under its old registration",
            "comes_back_to_the_same_blocks",
            |line, _| when(line, "block_output", |line| line["generation"] = json!(1)),
        ),
        (
            "never finishes its list",
            "comes_back_to_the_same_blocks",
            |line, _| drop_all(line, "list_done"),
        ),
        (
            "says nothing to a message it does not know",
            "goes_on_beside_a_newer_host",
            |line, _| drop_all(line, "unsupported"),
        ),
        (
            "writes to an output it did not declare",
            "does_a_repeated_call_once",
            |line, _| {
                when(line, "block_output", |line| {
                    line["output"] = json!("gossip");
                })
            },
        ),
        (
            "signs with someone else's people",
            "does_a_repeated_call_once",
            |line, _| {
                when(line, "block_output", |line| {
                    let by = &mut line["item"]["record"]["by"];
                    if !by.is_null() {
                        by["party"]["outside"]["creator"] = json!("phux.agent");
                    }
                })
            },
        ),
        (
            "speaks about a block that is not there",
            "answers_every_read",
            |line, _| {
                when(line, "block_status", |line| {
                    line["block"] = json!("aaaaaaaaaaaaaaaaaaaaaaaaaa");
                });
                // It says a status only when asked something, so say one.
                let made_up = json!({
                    "type": "block_status", "block": "aaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "run": 1, "generation": 1, "activity": "idle",
                });
                vec![made_up]
            },
        ),
    ];
    for (fault, by, to_core) in cases {
        caught(StandInSubject::default, by, fault, *to_core, same);
    }
}

/// Faults that are a message it did not heed.
#[test]
fn a_creator_that_does_not_listen_is_caught() {
    caught(
        StandInSubject::default,
        "leaves_alone_what_was_closed_here",
        "goes on about what was closed",
        |line, _| same(line),
        |line| drop_all(line, "block_closed"),
    );
    caught(
        StandInSubject::default,
        "keeps_to_its_credit",
        "believes it has all the credit in the world",
        |line, _| same(line),
        |line| {
            when(line, "creator_ready", |line| {
                line["limits"]["output"] = json!(1_000_000_000);
            })
        },
    );
    caught(
        EchoSubject::default,
        "stops_when_asked_and_ends_once",
        "does not stop",
        |line, _| same(line),
        |line| drop_all(line, "block_stop"),
    );
}

/// Faults in something that is started, typed into and drawn.
#[test]
fn every_fault_planted_in_a_linked_creator_is_caught() {
    let cases: &[Fault] = &[
        ("ends twice", "stops_when_asked_and_ends_once", |line, _| {
            let again = is(&line, "block_ended").then(|| line.clone());
            std::iter::once(line).chain(again).collect()
        }),
        (
            "starts what it can't run",
            "says_why_it_can_not_start",
            |line, _| {
                when(line, "block_failed", |line| {
                    line["type"] = json!("block_started");
                })
            },
        ),
        (
            "approves what it can't run",
            "reviews_without_starting",
            |line, _| {
                when(line, "start_review", |line| {
                    line["answer"] = json!({"ok": {
                        "options": {"format": "toy.echo/1", "bytes": ""},
                        "summary": {"argv": []}, "needs_owner": false,
                    }});
                })
            },
        ),
        ("skips a chunk", "takes_input_in_order", |line, _| {
            when(line, "block_output", |line| {
                if line["item"]["chunk"]["seq"] == 3 {
                    line["item"]["chunk"]["seq"] = json!(4);
                }
            })
        }),
        (
            "shows input out of order",
            "takes_input_in_order",
            |line, _| {
                when(line, "block_output", |line| {
                    let chunk = &mut line["item"]["chunk"];
                    let swapped = match chunk["seq"].as_u64() {
                        Some(2) => "Yg==",
                        Some(3) => "YQ==",
                        _ => return,
                    };
                    chunk["body"] = json!(swapped);
                })
            },
        ),
        (
            "draws a picture that claims too little",
            "serves_a_picture_of_its_stream",
            |line, _| {
                when(line, "block_cut", |line| {
                    if line["answer"]["ok"].is_object() {
                        line["answer"]["ok"]["after"] = json!(0);
                    }
                })
            },
        ),
        (
            "never takes its runs back",
            "comes_back_to_the_same_blocks",
            |line, _| drop_all(line, "run_resumed"),
        ),
        ("never judges input", "takes_input_in_order", |line, _| {
            drop_all(line, "input_taken")
        }),
        (
            "can not go on from what it saved",
            "saves_what_a_later_run_can_start_from",
            |line, _| {
                when(line, "block_saved", |line| {
                    line["answer"] = json!({"failed": {"why": "no"}});
                })
            },
        ),
        (
            "falls over when it gets a size",
            "takes_a_size_and_goes_on",
            |line, _| {
                let cut = !line["item"]["cut"].is_null();
                let mut end = line.clone();
                end["type"] = json!("block_ended");
                end["outcome"] = json!({"exited": {"code": 1}});
                if cut { vec![end] } else { vec![line] }
            },
        ),
    ];
    for (fault, by, to_core) in cases {
        caught(EchoSubject::default, by, fault, *to_core, same);
    }
    caught(
        BoardSubject::default,
        "stops_at_once_when_told_to",
        "ends the wrong run",
        |line, _| when(line, "block_ended", |line| line["generation"] = json!(9)),
        same,
    );
}

/// A start that is repeated must not start twice. Nothing on the link could
/// do that to a good creator, so this one forgets what it started.
#[test]
fn a_creator_that_starts_twice_is_caught() {
    // A second program would greet again and end again.
    let greeting = |line: Value, n: usize| -> Vec<Value> {
        let second = is(&line, "block_started") && n > 3;
        let again = second.then(|| {
            json!({
                "type": "block_output", "block": line["block"], "run": line["run"],
                "generation": line["generation"], "output": "screen",
                "item": {"chunk": {"seq": 1, "body": "aGk="}},
            })
        });
        std::iter::once(line).chain(again).collect()
    };
    caught(
        EchoSubject::default,
        "starts_once_however_often_it_is_asked",
        "starts another program",
        greeting,
        same,
    );
}
