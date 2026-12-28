//! What a page's address has that may let somebody in, or do something, is for
//! who may do everything.

use super::guest::{Host, is_refused};
use super::*;
use crate::goes_on::review;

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
