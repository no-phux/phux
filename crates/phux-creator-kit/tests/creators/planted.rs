//! Creators with one fault each. A check that would pass them proves
//! nothing, so each has to be caught by the check that is there for it.

use phux_core::block::{CreatorName, ExternalId};
use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::{
    BoardSubject, EchoSubject, Form, Link, Samples, StandInSubject, Subject, TimerSubject,
};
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

    fn began(&self) -> Option<usize> {
        self.inner.began()
    }

    fn go_private(&self) -> Option<(ExternalId, String)> {
        self.inner.go_private()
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
                    if !line["proof"].is_null() {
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
        (
            "never answers a read",
            "answers_every_read_and_changes_nothing",
            |line, _| drop_all(line, "block_result"),
        ),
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
            "answers_every_read_and_changes_nothing",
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
                line["limits"]["credit"] = json!(1_000_000_000);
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

/// The five creators a review found that passed every check, and one that
/// does not look whom a message is for.
#[test]
fn every_creator_that_once_passed_is_caught() {
    let lossy: ToCore = |line, _| {
        let seq = line["item"]["record"]["source_seq"].as_u64();
        if seq.is_some_and(|seq| seq % 3 == 0) {
            vec![]
        } else {
            vec![line]
        }
    };
    caught(
        TimerSubject::default,
        "loses_no_record",
        "loses every third record",
        lossy,
        same,
    );
    // The same without numbers, so that only counting finds it.
    let unnumbered: ToCore = |mut line, n| {
        let numbered = line["item"]["record"]["source_seq"].is_u64();
        if numbered {
            line["item"]["record"]["source_seq"] = Value::Null;
        }
        if numbered && n % 3 == 0 {
            vec![]
        } else {
            vec![line]
        }
    };
    caught(
        TimerSubject::default,
        "loses_no_record",
        "loses records it never numbered",
        unnumbered,
        same,
    );
    caught(
        StandInSubject::default,
        "takes_one_answer_and_no_second",
        "takes an answer from anyone",
        |line, _| same(line),
        |line| {
            when(line, "block_answer", |line| {
                line["answer"]["by"] = the_owner();
            })
        },
    );
    caught(
        StandInSubject::default,
        "believes_no_name_without_evidence",
        "believes whoever says owner",
        |line, _| same(line),
        |line| {
            when(line, "block_call", |line| {
                if line["call"]["from"]["party"] == the_owner()["party"] {
                    line["call"]["from"] = the_owner();
                }
            })
        },
    );
    caught(
        TimerSubject::default,
        "answers_every_read_and_changes_nothing",
        "writes a record on every read",
        |line, _| same(line),
        |line| {
            when(line, "block_read", |line| {
                if line["call"]["method"] == "laps" {
                    line["type"] = json!("block_call");
                    line["call"]["method"] = json!("lap");
                    line["call"]["operation"] = json!(line["request"].to_string());
                }
            })
        },
    );
    caught(
        TimerSubject::default,
        "heeds_only_its_own_registration_and_run",
        "does not look whom a message is for",
        |line, _| same(line),
        |mut line| {
            let round = |n: &mut Value| {
                if let Some(old) = n.as_u64().filter(|n| *n > 1000) {
                    *n = json!(old - 1000);
                }
            };
            if line["type"] == "block_stop" {
                round(&mut line["run"]);
                round(&mut line["generation"]);
            }
            vec![line]
        },
    );
}

fn the_owner() -> Value {
    json!({"party": {"principal": "owner"}, "evidence": "issued", "label": null})
}

/// It starts a second program when a start is repeated: it never looks
/// whether it has that run.
#[test]
fn a_creator_that_starts_a_second_program_is_caught() {
    #[derive(Default)]
    struct Forgetful(TimerSubject);

    impl Subject for Forgetful {
        fn creator(&self) -> CreatorName {
            self.0.creator()
        }

        fn form(&self) -> Form {
            self.0.form()
        }

        fn connect(&self) -> Link {
            // Another run number is another job to it; core hears of one.
            let mut starts = 1000;
            tampered(
                self.0.connect(),
                |mut line| {
                    if line["run"].as_u64() > Some(1000) {
                        line["run"] = json!(1);
                    }
                    vec![line]
                },
                move |mut line| {
                    if line["type"] == "block_start" {
                        starts += 1;
                        line["start"]["run"] = json!(starts);
                    }
                    vec![line]
                },
            )
        }

        fn began(&self) -> Option<usize> {
            self.0.began()
        }

        fn samples(&self) -> Samples {
            self.0.samples()
        }
    }

    let verdict = check(Clock::Paused, Forgetful::default);
    assert!(
        verdict.failed("starts_once_however_often_it_is_asked"),
        "{verdict}"
    );
}

/// Faults in how it leaves and comes back.
#[test]
fn every_fault_in_coming_back_is_caught() {
    let silent: ToCreator = |line| drop_all(line, "block_closed");
    caught(
        TimerSubject::default,
        "answers_for_what_was_closed_while_it_was_away",
        "goes on with a job that was closed",
        |line, _| same(line),
        silent,
    );
    caught(
        TimerSubject::default,
        "answers_for_what_was_closed_while_it_was_away",
        "lets go of a job it was asked to run",
        |line, _| {
            when(line, "block_ended", |line| {
                line["type"] = json!("block_lost");
            })
        },
        same,
    );
    caught(
        TimerSubject::default,
        "starts_once_across_a_cut",
        "does not say what it still runs",
        |line, _| drop_all(line, "run_resumed"),
        same,
    );
    let anonymous: ToCore =
        |line, _| when(line, "creator_register", |line| line["proof"] = Value::Null);
    caught(
        StandInSubject::default,
        "takes_over_from_itself",
        "does not prove who it is",
        anonymous,
        same,
    );
    caught(
        TimerSubject::default,
        "returns_from_a_cut_after_any_message",
        "leaves out what it has when it comes back",
        |line, _| {
            let back = line["generation"].as_u64() > Some(3);
            if back {
                drop_all(line, "run_resumed")
            } else {
                same(line)
            }
        },
        same,
    );
    // It says everything again, whatever core has, and as if it were new.
    caught(
        StandInSubject::default,
        "repeats_no_record_after_it_comes_back",
        "numbers what it repeats anew",
        |line, _| {
            when(line, "block_output", |line| {
                let generation = line["generation"].as_u64().unwrap();
                let seq = &mut line["item"]["record"]["source_seq"];
                if let Some(old) = seq.as_u64() {
                    *seq = json!((generation - 1) * 4 + old);
                }
            })
        },
        |line| {
            when(line, "block_announced", |line| {
                if line["answer"]["ok"]["known"].is_object() {
                    line["answer"]["ok"]["known"]["logs"] = json!({});
                }
            })
        },
    );
    caught(
        TimerSubject::default,
        "says_again_how_a_run_ended",
        "believes that whatever it said arrived",
        |line, _| {
            let again = is(&line, "block_ended") && line["generation"].as_u64() > Some(1);
            if again { vec![] } else { vec![line] }
        },
        same,
    );
    caught(
        StandInSubject::default,
        "leaves_no_name_when_it_goes_private",
        "only leaves it out of its list",
        |line, _| drop_all(line, "block_withdraw_external"),
        same,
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
