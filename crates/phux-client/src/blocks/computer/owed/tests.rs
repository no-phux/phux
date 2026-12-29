use std::error::Error;

use phux_protocol::v2::client::Act;
use phux_protocol::v2::server::Done;
use phux_protocol::v2::{FOR_RUN, Refusal};
use phux_protocol::wire::frame::ErrorCode;

use super::*;
use crate::blocks::link::tests::welcome;

type Tested = Result<(), Box<dyn Error>>;

const KEY: wire::OperationId = wire::OperationId::from_bytes([1; 16]);

fn minds_the_run() -> HelloOk {
    welcome(Some(vec![FOR_RUN.to_owned()]))
}

fn another(hello: &HelloOk) -> HelloOk {
    HelloOk {
        server: wire::InstanceId::from_bytes([9; 16]),
        ..hello.clone()
    }
}

fn key() -> Once {
    Once::Input {
        block: wire::BlockRef {
            host: wire::HostKey::from_bytes([2; 16]),
            block: wire::BlockKey::from_bytes([3; 16]),
        },
        run: wire::RunId(5),
        act: Act::Typed,
        input: wire::Opaque::new("terminal.bytes/1", vec![b'a']),
    }
}

fn typed() -> Owed {
    let mut owed = Owed::default();
    owed.add(KEY, key());
    owed
}

/// What goes out, with the number it has.
fn sends(owed: &mut Owed, hello: &HelloOk, number: u32) -> Result<ask::SendInput, Box<dyn Error>> {
    let mut due = owed.due(hello.server, &|| number)?;
    match (due.pop(), due.is_empty()) {
        (Some(FromClient::SendInput(sent)), true) => Ok(sent),
        other => Err(format!("{other:?}").into()),
    }
}

fn other_run(number: u32) -> ToClient {
    let refusal = Refusal {
        reason: "other_run".to_owned(),
        why: Vec::new(),
        blocks: Vec::new(),
        tabs: Vec::new(),
        held_by: None,
        again_in_ms: None,
        extra: phux_protocol::v2::Extra::default(),
    };
    let no = Failed {
        request_id: Some(number),
        code: ErrorCode::PreconditionFailed,
        message: "another program is there now".to_owned(),
        refusal: Some(Box::new(refusal)),
        outcome: None,
        operation: None,
    };
    no.into()
}

#[test]
fn a_key_is_sent_again_as_the_same_one_for_the_same_run() -> Tested {
    let (hello, mut owed) = (minds_the_run(), typed());
    let first = sends(&mut owed, &hello, 7)?;
    assert_eq!((first.operation, first.run), (KEY, Some(wire::RunId(5))));
    let next = another(&hello);
    assert!(owed.again(&next).is_empty());
    let again = sends(&mut owed, &next, 8)?;
    assert_eq!((again.operation, again.run), (first.operation, first.run));
    let done = Done {
        request_id: 8,
        operation: None,
    };
    let became = owed.hear(&done.into(), next.server);
    assert!(matches!(became[..], [(KEY, Became::Done(None))]));
    assert!(owed.is_empty());
    Ok(())
}

#[test]
fn a_key_for_a_program_that_is_gone_is_said_not_to_be_typed() -> Tested {
    let (hello, mut owed) = (minds_the_run(), typed());
    sends(&mut owed, &hello, 7)?;
    assert!(owed.again(&hello).is_empty());
    sends(&mut owed, &hello, 8)?;
    let became = owed.hear(&other_run(8), hello.server);
    assert!(
        matches!(became[..], [(KEY, Became::NotSent(_))]),
        "{became:?}"
    );
    Ok(())
}

/// The server before it may have typed it, and crashed.
#[test]
fn what_another_server_did_with_a_key_is_not_known() -> Tested {
    let (hello, mut owed) = (minds_the_run(), typed());
    sends(&mut owed, &hello, 7)?;
    let next = another(&hello);
    assert!(owed.again(&next).is_empty());
    sends(&mut owed, &next, 8)?;
    let became = owed.hear(&other_run(8), next.server);
    assert!(
        matches!(became[..], [(KEY, Became::Unknown(_))]),
        "{became:?}"
    );
    Ok(())
}

#[test]
fn a_server_that_does_not_mind_the_run_gets_no_key_after_a_break() -> Tested {
    let hello = welcome(None);
    let mut kept = typed();
    let over = kept.again(&hello);
    assert!(matches!(&over[..], [(KEY, Became::NotSent(_))]), "{over:?}");
    let mut sent = typed();
    sends(&mut sent, &hello, 7)?;
    let over = sent.again(&hello);
    assert!(matches!(&over[..], [(KEY, Became::Unknown(_))]), "{over:?}");
    assert!(kept.is_empty() && sent.is_empty());
    Ok(())
}

#[test]
fn a_decision_is_sent_once_and_a_break_leaves_it_open() -> Tested {
    let hello = minds_the_run();
    let decided = || {
        let mut owed = Owed::default();
        let id = "a".repeat(32);
        owed.add(KEY, Once::Decide { id, approve: true });
        owed
    };
    let mut done = decided();
    assert!(done.again(&hello).is_empty(), "it was not sent yet");
    let due = done.due(hello.server, &|| 7)?;
    assert!(matches!(&due[..], [FromClient::BlockCall(call)] if call.method == APPROVE));
    let null = wire::Opaque::new(phux_protocol::v2::host::JSON, b"null".to_vec());
    let answer = phux_protocol::v2::server::BlockResult {
        request_id: 7,
        operation: None,
        result: null,
    };
    let over = done.hear(&answer.into(), hello.server);
    assert!(matches!(&over[..], [(KEY, Became::Done(None))]), "{over:?}");

    let mut sent = decided();
    sent.due(hello.server, &|| 7)?;
    let over = sent.again(&hello);
    assert!(matches!(&over[..], [(KEY, Became::Unknown(_))]), "{over:?}");
    Ok(())
}

/// The server knows it by its name, and does it once.
#[test]
fn a_call_is_sent_again_under_the_same_name() -> Tested {
    let hello = minds_the_run();
    let mut owed = Owed::default();
    let block = wire::BlockRef {
        host: wire::HostKey::from_bytes([2; 16]),
        block: wire::BlockKey::from_bytes([3; 16]),
    };
    let (method, args) = (wire::TELL.to_owned(), wire::Opaque::new(wire::TELL, "{}"));
    owed.add(
        KEY,
        Once::Call {
            block,
            method,
            args,
        },
    );
    for number in [7, 8] {
        let due = owed.due(hello.server, &|| number)?;
        let [FromClient::BlockCall(call)] = &due[..] else {
            return Err(format!("{due:?}").into());
        };
        assert_eq!(
            (call.operation, &*call.to),
            (KEY, &wire::Target::Block(block))
        );
        assert!(owed.again(&hello).is_empty());
    }
    Ok(())
}

/// The server may have forgotten by then that it did it.
#[test]
fn what_was_asked_for_long_ago_is_not_done_a_second_time() -> Tested {
    let hello = minds_the_run();
    let changed = || {
        let mut owed = Owed::default();
        let session = phux_core::SessionKey::from_bytes([4; 16]);
        let change = Request::rename_session(session, "work".to_owned());
        owed.add(KEY, Once::Change(change));
        owed
    };
    let mut sent = changed();
    assert_eq!(sent.due(hello.server, &|| 7)?.len(), 1);
    assert!(sent.again(&hello).is_empty());
    sent.0[0].since -= ASKED_FOR * 2;
    let over = sent.again(&hello);
    assert!(matches!(over[..], [(KEY, Became::Unknown(_))]), "{over:?}");
    let mut kept = changed();
    kept.0[0].since -= ASKED_FOR * 2;
    let over = kept.again(&hello);
    assert!(matches!(over[..], [(KEY, Became::NotSent(_))]), "{over:?}");
    Ok(())
}

/// Half a line and its Enter may be another command.
#[test]
fn nothing_goes_in_behind_a_key_that_did_not() -> Tested {
    let hello = minds_the_run();
    let many = || {
        let mut owed = Owed::default();
        for _ in 0..ON_THE_WAY + 2 {
            owed.add(KEY, key());
        }
        owed
    };
    let next = std::cell::Cell::new(0);
    let number = || {
        next.set(next.get() + 1);
        next.get()
    };
    let mut owed = many();
    assert_eq!(owed.due(hello.server, &number)?.len(), ON_THE_WAY);
    let over = owed.hear(&other_run(3), hello.server);
    // Each says why the first did not, so that a person hears it.
    let ToClient::Failed(no) = other_run(3) else {
        return Err("no refusal".into());
    };
    let is_said = |(_, how): &Settled| matches!(how, Became::NotSent(why) if *why == no.message);
    assert!(over.len() == 3 && over.iter().all(is_said), "{over:?}");
    assert!(owed.due(hello.server, &number)?.is_empty());

    let mut owed = many();
    owed.0[0].since -= TYPED_FOR * 2;
    let over = owed.again(&hello);
    let old = "it was typed too long ago for what is there now";
    let is_said = |(_, how): &Settled| matches!(how, Became::NotSent(why) if why == old);
    assert!(
        over.len() == ON_THE_WAY + 2 && over.iter().all(is_said),
        "{over:?}"
    );
    Ok(())
}
