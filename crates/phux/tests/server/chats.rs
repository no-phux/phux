//! `phux chat`, as people, agents and guests use it on a real server.

use serde_json::Value;

use crate::guests::{Host, Tested};
use crate::line::Computer;
use crate::server::until;

mod devices;
#[cfg(target_os = "linux")]
mod rests;

/// A chat in a session of its own, and what it is called: `@N`.
fn made(host: &Host, name: &str) -> Tested<String> {
    let made = host.here.phux(&["chat", "new", name, "--json"])?.json();
    assert_eq!(made["session"], name, "{made}");
    assert_eq!(made["block"]["creator"], "phux.chat", "{made}");
    assert_eq!(made["block"]["name"], name, "{made}");
    Ok(format!("@{}", made["terminal_id"]))
}

/// Who said what, in order, and the number of each.
fn said(computer: &Computer, chat: &str, after: u64) -> Tested<Vec<(u64, String, String)>> {
    let after = after.to_string();
    let read = computer.phux(&["chat", "read", chat, "--after", &after, "--json"])?;
    let read = read.json();
    let lines = read["lines"].as_array().ok_or("no lines")?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let line = |line: &Value| {
        let seq = line["seq"].as_u64().unwrap_or_default();
        (seq, text(&line["by"]), text(&line["said"]))
    };
    Ok(lines.iter().map(line).collect())
}

/// Several speak at once, and the server is killed and replaced: everybody
/// reads the same, in one order, and nothing twice or not at all.
#[test]
fn everybody_reads_the_same_whatever_happens_to_the_server() -> Tested {
    let mut host = Host::new()?;
    made(&host, "talk")?;
    let mut speakers = Vec::new();
    for n in 0..8 {
        let text = format!("from {n}");
        let mut one = host.here.command(&["chat", "send", "talk", "-m", &text]);
        speakers.push(one.spawn()?);
    }
    for mut one in speakers {
        assert!(one.wait()?.success());
    }
    let before = said(&host.here, "talk", 0)?;
    let numbers: Vec<_> = before.iter().map(|(seq, ..)| *seq).collect();
    assert_eq!(numbers, (1..=8).collect::<Vec<_>>());
    let mut texts: Vec<_> = before.iter().map(|(_, _, text)| text.clone()).collect();
    texts.sort();
    let all: Vec<_> = (0..8).map(|n| format!("from {n}")).collect();
    assert_eq!(texts, all);

    // Not asked to end.
    host.server.kill()?;
    host.follows()?;
    host.here
        .does(&["chat", "send", "talk", "-m", "after it"])?;
    host.here.does(&["upgrade", "--json"])?;
    host.here
        .does(&["chat", "send", "talk", "-m", "after the upgrade"])?;
    let now = said(&host.here, "talk", 0)?;
    assert_eq!(now[..8], before[..]);
    let more: Vec<_> = now[8..]
        .iter()
        .map(|(seq, _, text)| (*seq, &**text))
        .collect();
    assert_eq!(more, [(9, "after it"), (10, "after the upgrade")]);
    Ok(())
}

/// Who waits hears of it at once, and only of what is new.
#[test]
fn who_waits_reads_what_comes() -> Tested {
    let host = Host::new()?;
    made(&host, "talk")?;
    host.here.does(&["chat", "send", "talk", "-m", "old"])?;
    let args = ["chat", "read", "talk", "--wait", "--after", "1", "--json"];
    // Had it not waited, it would come back with nothing.
    let mut waits = host.here.command(&args);
    let waits = waits.stdout(std::process::Stdio::piped()).spawn()?;
    host.here.does(&["chat", "send", "talk", "-m", "new"])?;
    let read = waits.wait_with_output()?;
    let read: Value = serde_json::from_slice(&read.stdout)?;
    assert_eq!(read["lines"].as_array().map(Vec::len), Some(1), "{read}");
    assert_eq!(read["lines"][0]["said"], "new");
    let args = ["chat", "read", "talk", "--wait", "--timeout", "1s"];
    assert_ne!(host.here.phux(&args)?.code, Some(0), "nobody said anything");
    Ok(())
}

/// The one who was invited speaks there by their name, and has nothing else.
#[test]
fn a_guest_has_the_chat_and_nothing_else() -> Tested {
    let host = Host::new()?;
    let chat = made(&host, "talk")?;
    let other = format!("box/{}", made(&host, "among-us")?);
    host.here.does(&["chat", "send", "talk", "-m", "hello"])?;
    let no = host
        .here
        .phux(&["chat", "invite", "secret", "Ana", "--json"])?;
    assert_ne!(no.code, Some(0), "into a terminal: {no:?}");
    assert!(no.err.contains("no chat"), "{no:?}");

    let pair = host.asks_for_a_link(&["chat", "invite", "talk", "Ana", "--json"]);
    assert_eq!(pair["only"]["may"], "type", "{pair}");
    let ana = Computer::new()?;
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    let there = format!("box/{chat}");
    ana.does(&["chat", "send", &there, "-m", "hi, it is me"])?;
    let read = said(&host.here, "talk", 0)?;
    assert_eq!(read, said(&ana, &there, 0)?);
    let last = read.last().ok_or("nothing was said")?;
    assert_eq!((&*last.1, &*last.2), ("Ana (guest)", "hi, it is me"));

    let listed = ana.phux(&["ls", "--json", "--remote", "box"])?;
    assert!(listed.out.contains("talk"), "{listed:?}");
    for hidden in ["secret", "among-us"] {
        assert!(!listed.out.contains(hidden), "{listed:?}");
    }
    for args in [
        &["snapshot", "box/@1"][..],
        &["send-keys", "box/@1", "x"],
        &["chat", "read", &other],
        &["chat", "send", &other, "-m", "x"],
        &["chat", "add", &there, "box/@1"],
        &["chat", "invite", &there, "Bo"],
        &["chat", "new", "mine", "--remote", "box"],
        &["kill", "--yes", &there],
        &["rename", &there, "mine"],
    ] {
        let said = ana.phux(args)?;
        assert_ne!(said.code, Some(0), "{args:?}: {said:?}");
    }
    host.here.does(&["kill", "--yes", &chat])?;
    until("the guest's end", || {
        let said = ana.phux(&["chat", "read", &there]).ok()?;
        (said.code != Some(0)).then_some(())
    });
    Ok(())
}

/// The link names the computer, which gets another name when one has that.
#[test]
fn a_guest_comes_in_with_the_link() -> Tested {
    let host = Host::new()?;
    let chat = made(&host, "talk")?;
    let ana = Computer::new()?;
    for (who, name) in [("Ana", "the-talk"), ("Bo", "the-talk-2")] {
        let pair = host.asks_for_a_link(&["chat", "invite", "talk", who, "--json"]);
        let link = host.link(&pair)?.replace("?url=", "?name=the%20talk&url=");
        // There is no terminal to show it in.
        let join = ana.phux(&["chat", "join", &link])?;
        assert_ne!(join.code, Some(0), "{join:?}");
        let there = format!("{name}/{chat}");
        ana.does(&["chat", "send", &there, "-m", "I am in"])?;
        let read = said(&host.here, "talk", 0)?;
        let last = read.last().ok_or("nothing was said")?;
        assert_eq!(
            (&*last.1, &*last.2),
            (&*format!("{who} (guest)"), "I am in")
        );
    }
    let taken = ana.phux(&["chat", "join", "phux://connect?url=x", "--as", "the-talk"])?;
    assert_ne!(taken.code, Some(0));
    Ok(())
}

/// An agent gets what the others say, once, and answers by mail.
#[test]
fn an_agent_is_in_it_by_mail() -> Tested {
    let host = Host::new()?;
    let chat = made(&host, "talk")?;
    host.here.does(&["chat", "send", "talk", "-m", "before"])?;
    host.here.does(&["chat", "add", "talk", "@1"])?;
    host.here
        .does(&["chat", "send", "talk", "-m", "tests pass"])?;
    let read = || {
        let args = ["mail", "read", "--as", "@1", "--all", "--peek", "--json"];
        let read = host.here.phux(&args).ok()?.json();
        Some(read["mail"].as_array()?.clone())
    };
    let letters = until("the letter", || read().filter(|all| !all.is_empty()));
    assert_eq!(letters.len(), 1, "{letters:?}");
    assert_eq!(letters[0]["from"], *chat, "{letters:?}");
    let body = letters[0]["body"].as_str().unwrap_or_default();
    assert!(
        body.contains("tests pass") && !body.contains("before"),
        "{body}"
    );

    // From where it runs, so that the server knows who it is.
    let operation = "0123456789abcdef0123456789abcdef";
    let answer = format!(
        "'{}' mail send {chat} -t chat -m merged --operation-id {operation}",
        crate::server::built("phux").to_string_lossy()
    );
    let twice = format!("{answer}; {answer}; echo ans\"\"wered");
    host.here.does(&["send-keys", "@1", &twice, "Enter"])?;
    until("the answer", || {
        let seen = host.here.phux(&["snapshot", "@1"]).ok()?;
        seen.out.contains("answered").then_some(())
    });
    let all = said(&host.here, "talk", 0)?;
    let answers: Vec<_> = all.iter().filter(|line| line.2 == "merged").collect();
    assert_eq!(answers.len(), 1, "{all:?}");
    assert!(answers[0].1.contains("@1"), "{all:?}");
    let letters = read().ok_or("no mail")?;
    assert_eq!(letters.len(), 1, "its own words came back: {letters:?}");

    host.here.does(&["chat", "remove", "talk", "@1"])?;
    host.here
        .does(&["chat", "send", "talk", "-m", "without it"])?;
    assert_eq!(read().ok_or("no mail")?.len(), 1);
    Ok(())
}

/// Nobody would read there what the chat sends.
#[test]
fn only_who_reads_mail_is_added() -> Tested {
    let host = Host::new()?;
    made(&host, "talk")?;
    let other = made(&host, "other")?;
    let no = host.here.phux(&["chat", "add", "talk", &other, "--json"])?;
    assert_ne!(no.code, Some(0), "{no:?}");
    assert!(no.err.contains("nobody reads mail"), "{no:?}");
    let read = host.here.phux(&["chat", "read", "talk", "--json"])?.json();
    assert_eq!(read["members"], serde_json::json!([]), "{read}");
    Ok(())
}

/// One letter to two chats is said in both, and once in each when it is sent
/// again.
#[test]
fn a_letter_to_two_chats_is_said_in_both() -> Tested {
    let host = Host::new()?;
    let chats = [made(&host, "plan-a")?, made(&host, "plan-b")?];
    let operation = "0123456789abcdef0123456789abcdef";
    let [one, other] = &chats;
    let letter = [
        "mail",
        "send",
        one,
        other,
        "-t",
        "chat",
        "-m",
        "merged",
        "--operation-id",
        operation,
    ];
    host.here.does(&letter)?;
    host.here.does(&letter)?;
    for chat in &chats {
        let said = said(&host.here, chat, 0)?;
        let texts: Vec<_> = said.iter().map(|(_, _, text)| &**text).collect();
        assert_eq!(texts, ["merged"], "{chat}");
    }
    Ok(())
}

/// As a chat sends it that was told of by mail: both have it, and neither says
/// it. Only phux in Blood has `--letter-only`.
#[test]
fn a_letter_only_is_stored_and_said_in_no_chat() -> Tested {
    if std::env::var_os("PHUX_TEST_NO_RUST").is_none() {
        return Ok(());
    }
    let host = Host::new()?;
    let chat = made(&host, "letters")?;
    let to = [&*chat, "@77", "-t", "chat", "-m", "merged"];
    let only = [&["mail", "send", "--letter-only"][..], &to[..]].concat();
    host.here.does(&only)?;
    assert!(said(&host.here, &chat, 0)?.is_empty());
    let read = ["mail", "read", "--as", "@77", "--json"];
    let read = host.here.phux(&read)?;
    assert!(read.out.contains("merged"), "{read:?}");
    Ok(())
}
