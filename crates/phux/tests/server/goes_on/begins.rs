//! An agent that is at its first screen, and has no conversation yet.

use super::{Home, Tested};

#[test]
fn an_agent_goes_on_with_what_was_begun_in_its_session() -> Tested {
    let mut home = Home::new("")?;
    let agent = home.home.path().join("plugin/agent.sh");
    let agent = agent.to_str().ok_or("no text")?;
    let made = home.phux(&["new", "--json", "-s", "work", "--", "/bin/sh", agent]);
    let at = format!("@{}", made.json()["terminal_id"]);
    home.ran(&["agent"]);
    let does = |home: &Home, args: &[&str]| {
        let done = home.phux(&[&["agent"], args].concat());
        assert_eq!((done.code, done.err.as_str()), (Some(0), ""), "{done:?}");
    };
    let open = ["session", "open", "--provider", "acme", "--fresh"];
    let fresh = r#"{"id":"one","directory":"/","agent":"a","model":{"provider":"p","id":"m"}}"#;
    // Closed before anything was said, it was never a conversation.
    does(&home, &[&open[..], &[fresh, &at]].concat());
    does(&home, &["session", "close", &at]);
    does(&home, &[&open[..], &[fresh, &at]].concat());
    does(&home, &["emit", &at, "--type", "prompt"]);
    home.again(libc::SIGKILL)?;
    home.ran(&["agent", "agent --resume one"]);
    Ok(())
}
