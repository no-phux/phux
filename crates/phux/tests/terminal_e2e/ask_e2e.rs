//! A `phux ask` in the attached TUI: `C-a q` shows the question and its
//! choices, a key answers it, and typing into the pane first does not drop it.

use crate::common;

use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(20);

fn is_asked(server: &common::ServerGuard) -> Result<(), String> {
    let questions = || server.run(&["agent", "questions", "@1"]);
    let asked = common::eventually(DEADLINE, || {
        questions().1.contains("Deploy the branch to staging?")
    });
    if asked {
        return Ok(());
    }
    let shown = server.run(&["snapshot", "@1"]);
    Err(format!(
        "the pane never asked: {:?}; it shows {shown:?}",
        questions()
    ))
}

/// As the list shows them, for the shell shows what is typed too.
fn assert_shown(client: &common::PtyAttach) {
    for text in ["╭ Deploy the branch to staging?", "1 Yes", "2 No"] {
        assert!(
            client.has_shown(text),
            "{text} not shown: {}",
            client.screen()
        );
    }
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn c_a_q_shows_a_question_and_a_key_answers_it() -> Result<(), Box<dyn std::error::Error>> {
    let server = common::ServerGuard::builder("ask")
        .env("SHELL", "/bin/sh")
        .seed_command("exec /bin/sh")
        .start();
    let mut client = common::PtyAttach::start(&server.socket, &[], (120, 40), &[]);
    client.await_painted(&["+ session", "$"], DEADLINE);
    let phux = crate::runner::phux_bin();
    client.send(
        format!(
            "x=$('{phux}' ask --wait --id q1 --suggest Yes --suggest No \"@$PHUX_TERMINAL_ID\" \
             'Deploy the branch to staging?') && echo got=$x\r"
        )
        .as_bytes(),
    );
    is_asked(&server)?;
    // Typed and erased: the question must outlive it.
    client.send(b"abc\x7f\x7f\x7f");
    client.send(b"\x01q");
    client.await_painted(&["Dismiss the question"], DEADLINE);
    assert_shown(&client);
    // Past "Read all of it" and "Yes".
    client.send(b"\x1b[B\x1b[B\r");
    client.await_painted(&["got=No"], DEADLINE);
    Ok(())
}

/// Asked while no client was attached: attaching later still shows the
/// question on `C-a q`, and a key answers it.
#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_question_asked_while_detached_is_shown_after_attach() -> Result<(), Box<dyn std::error::Error>>
{
    let phux = crate::runner::phux_bin();
    let server = common::ServerGuard::builder("ask-detached")
        .env("SHELL", "/bin/sh")
        .seed_command(format!(
            "x=$('{phux}' ask --wait --id q2 --suggest Yes --suggest No \"@$PHUX_TERMINAL_ID\" \
             'Deploy the branch to staging?') && echo got=$x; exec /bin/sh"
        ))
        .start();
    is_asked(&server)?;
    let mut client = common::PtyAttach::start(&server.socket, &[], (120, 40), &[]);
    client.await_painted(&["+ session"], DEADLINE);
    // The question is read after the first paint, and nothing on the screen says
    // it has come: until then the key finds none. Press again only when no list
    // opened, for an open one takes the keys as its filter.
    let list = "Dismiss the question";
    let opened = common::eventually(DEADLINE, || {
        client.send(b"\x01q");
        common::eventually(Duration::from_secs(3), || client.has_shown(list))
    });
    assert!(opened, "no question opened: {}", client.screen());
    assert_shown(&client);
    // Past "Read all of it" and "Yes".
    client.send(b"\x1b[B\x1b[B\r");
    client.await_painted(&["got=No"], DEADLINE);
    Ok(())
}
