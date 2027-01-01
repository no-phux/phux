//! What is asked of a chat while its program rests, as it does when it ends.
//! The server in Rust has it inside.

use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::*;

/// The program of the chats that this server runs.
fn program(server: u32) -> Option<String> {
    let threads = fs::read_dir(format!("/proc/{server}/task")).ok()?;
    let children = threads
        .flatten()
        .filter_map(|thread| fs::read_to_string(thread.path().join("children")).ok());
    let children = children.collect::<Vec<_>>().join(" ");
    let mut children = children.split_whitespace();
    let is_it = |pid: &&str| {
        let words = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        words.split(|byte| *byte == 0).any(|word| word == b"chat")
    };
    children.find(is_it).map(str::to_owned)
}

fn is_ended(server: u32) -> Tested {
    let pid = until("the program", || program(server));
    assert!(Command::new("kill").args(["-9", &pid]).status()?.success());
    until("its end", || {
        (program(server).as_ref() != Some(&pid)).then_some(())
    });
    Ok(())
}

/// Who asked hears what became of it, also when the server goes on in a new
/// process meanwhile, and the chat is there again.
#[test]
fn a_chat_goes_on_after_its_program_ended() -> Tested {
    let host = Host::new()?;
    made(&host, "talk")?;
    let server = host.server.id();
    if program(server).is_none() {
        return Ok(());
    }
    is_ended(server)?;
    host.here.does(&["chat", "send", "talk", "-m", "first"])?;

    is_ended(server)?;
    let mut send = host.here.command(&["chat", "send", "talk", "-m", "late"]);
    let send = send.stderr(Stdio::piped()).spawn()?;
    // That one is here, and who counts them.
    let counts = "return #assert(rex.call('client.list', {})).clients";
    until("the question", || {
        let all = host
            .here
            .phux(&["lua", "do", "--json", "-e", counts])
            .ok()?
            .out;
        (all.trim().parse::<u32>().ok()? > 1).then_some(())
    });
    let began = Instant::now();
    host.here.does(&["upgrade", "--json"])?;
    assert!(began.elapsed() < Duration::from_secs(15));
    let ended = send.wait_with_output()?;
    let heard = String::from_utf8(ended.stderr)?;
    let is_said = ended.status.success();
    assert!(
        is_said || heard.contains("nothing was asked of it"),
        "{heard}"
    );
    // Nobody has to ask twice after that.
    let now = said(&host.here, "talk", 0)?;
    assert_eq!(now.len(), 1 + usize::from(is_said), "{now:?}");
    host.here.does(&["chat", "send", "talk", "-m", "after"])?;
    assert_eq!(said(&host.here, "talk", 0)?.len(), now.len() + 1);
    Ok(())
}
