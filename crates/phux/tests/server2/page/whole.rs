//! What a page's address has that may let somebody in, or do something, is for
//! who may do everything.

use phux_core::block::OnEnd;
use phux_core::{LaunchSpec, TerminalLaunch};

use super::guest::{Host, is_refused};
use super::*;
use crate::goes_on::review;
use crate::life::command;

const ADDRESS: &str = "http://me:key@a.invalid/c?do=it";

fn is_kept(what: &str, said: &str) {
    for secret in ["key@", "do=it"] {
        assert!(!said.contains(secret), "{what} has {secret}");
    }
}

fn sees_none_of_it(client: &Client) -> guest::Tested {
    let view = client.mirror.view().ok_or("no view")?;
    is_kept("the session", &format!("{view:?}"));
    Ok(())
}

#[test]
fn only_who_may_do_everything_reads_all_of_an_address() -> guest::Tested {
    let mut host = Host::new(&no_browser())?;
    let page = host.failed(&json!({"url": ADDRESS}))?;
    let read = review(&mut host.owner, page)?;
    assert_eq!(read.note.as_deref(), Some("http://a.invalid/c…"));
    assert_eq!(read.whole.as_deref(), Some(ADDRESS));
    assert!(!read.is_cut);
    sees_none_of_it(&host.owner)?;

    let mut guest = host.guest("guest", "observe,input@page");
    let no = review(&mut guest, page).map_err(|no| no.to_string());
    is_refused("review", &no);
    sees_none_of_it(&guest)?;

    let long = format!("http://a.invalid/?{}", "x".repeat(5000));
    let page = host.failed(&json!({"url": long}))?;
    let read = review(&mut host.owner, page)?;
    let whole = read.whole.ok_or("nothing")?;
    assert!(
        read.is_cut && whole.ends_with("(cut: 922 more bytes)"),
        "{whole}"
    );
    let no = host
        .here
        .phux(&["pair", "--only", &format!("^{page}"), "--may", "start"])?;
    assert!(
        no.code != Some(0) && no.err.contains("script file"),
        "{no:?}"
    );

    for (what, args) in [
        ("the list", &["ls", "--json"][..]),
        ("the audit log", &["audit", "tail", "--json"]),
    ] {
        is_kept(what, &host.here.phux(args)?.out);
    }
    let written = std::fs::read_to_string(host.log())?;
    assert!(!written.is_empty());
    is_kept("the log", &written);
    Ok(())
}

/// What an environment is set to runs something too, and is as secret.
#[test]
fn only_who_may_do_everything_reads_what_an_environment_is_set_to() -> guest::Tested {
    let mut host = Host::new(&no_browser())?;
    let mut opening = command(&[]);
    let launch = LaunchSpec::Terminal(TerminalLaunch {
        argv: ["/bin/sh", "-c", "exit 3"].map(str::to_owned).to_vec(),
        env: vec![("LD_THIS".to_owned(), "key@ do=it".to_owned())],
        ..TerminalLaunch::default()
    });
    opening.options.bytes = serde_json::to_vec(&launch)?.into();
    opening.block.on_end = OnEnd::Keep;
    let open = Request::open_tab(host.session, None, &OpenTab::of(opening));
    let block = made(&host.owner.done(&open));
    host.owner.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let read = review(&mut host.owner, block)?;
    assert_eq!(read.env_names, ["LD_THIS"]);
    let whole = read.whole.ok_or("nothing")?;
    assert!(
        whole.starts_with("sets ") && whole.contains("LD_THIS=key@ do=it"),
        "{whole}"
    );

    sees_none_of_it(&host.owner)?;
    let mut guest = host.guest("guest", "observe,input@host");
    let no = review(&mut guest, block).map_err(|no| no.to_string());
    is_refused("review", &no);
    is_kept("the list", &host.here.phux(&["ls", "--json"])?.out);
    is_kept(
        "the audit log",
        &host.here.phux(&["audit", "tail", "--json"])?.out,
    );
    is_kept("the log", &std::fs::read_to_string(host.log())?);
    Ok(())
}
