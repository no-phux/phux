//! Guests at a server: who has less than the owner, and what they get.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::FreshKeys as _;
use phux_core::block::{CloseTarget, PlaceAt, Why};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::ToClient;
use tokio::task::LocalSet;

use guest::{
    DISPLAY, LINE, NAMES_A_BLOCK, Place, Tested, is_answer, lease, lease_an_hour, opening, read,
    reason, same, send, why,
};

use super::*;
use crate::policy::testing::{parse_scopes, scoped_grant};
use crate::state::OsKeys;

mod guest;

/// The verbs of a session but one, as a grant names them.
fn all_but(lacks: Verb, session: SessionKey) -> String {
    let verbs = Verb::ALL.into_iter().filter(|verb| *verb != lacks);
    let verbs: Vec<_> = verbs.map(|verb| verb.name().to_lowercase()).collect();
    format!("{}@session:{session}", verbs.join(","))
}

#[tokio::test(start_paused = true)]
async fn each_right_is_asked_for() -> Tested {
    let asked = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let shell = Request::open_tab(place.ours, None, &OpenTab::of(opening(LINE)?));
        let renamed = Request::rename_block(block, Some("mine".to_owned()));
        let closed = Request::close(CloseTarget::Block(block), 0);
        for (lacks, by_name) in [
            (Verb::Observe, None),
            (Verb::Input, Some(&NAMES_A_BLOCK[2..4])),
            (Verb::Bind, Some(&NAMES_A_BLOCK[4..])),
            (Verb::Create, None),
            (Verb::Organize, None),
            (Verb::Terminate, None),
        ] {
            let mut guest = place.guest(&[&all_but(lacks, place.ours)])?;
            let at = guest.here(block);
            for message in by_name.into_iter().flatten() {
                let answer = guest.ask(|request| message(at, request)).await?;
                assert_eq!(reason(answer), "not_allowed", "{lacks:?}");
            }
            let sees = lacks != Verb::Observe;
            let no = if sees { "not_allowed" } else { "not_found" };
            let answer = guest.view(block).await?;
            assert_eq!(reason(answer), if sees { "done" } else { no });
            for (needs, change) in [
                (Verb::Create, &shell),
                (Verb::Organize, &renamed),
                (Verb::Terminate, &closed),
            ] {
                let may = needs != lacks && (sees || needs == Verb::Create);
                if may && needs == Verb::Terminate {
                    // The next one needs it.
                    continue;
                }
                let answer = guest.apply(change).await?;
                let expected = if may { "done" } else { no };
                assert_eq!(reason(answer), expected, "{lacks:?} {needs:?}");
            }
            // A session is not the machine.
            let host = guest.ask(|request_id| {
                let leave = ask::DetachClients {
                    request_id,
                    caller: None,
                    session: None,
                    asked_by: None,
                };
                leave.into()
            });
            assert_eq!(reason(host.await?), "not_allowed");
        }
        Ok(())
    };
    LocalSet::new().run_until(asked).await
}

/// One word more would say that something is there.
#[tokio::test(start_paused = true)]
async fn what_is_hidden_is_not_there() -> Tested {
    let hides = async {
        let place = Place::new().await?;
        let hidden = place.block(LINE, place.theirs).await?;
        let never = BlockKey::from_bytes(OsKeys.fresh());
        let all = format!("*@session:{}", place.ours);
        let mut guest = place.guest(&[&all])?;
        for message in NAMES_A_BLOCK {
            let mut said = Vec::new();
            for key in [hidden, never] {
                let at = guest.here(key);
                let answer = guest.ask(|request| message(at, request)).await?;
                let no = answer.err().ok_or("it was done")?;
                assert_eq!(why(&no), "not_found");
                said.push((no.code, no.message, no.refusal, no.outcome));
            }
            assert_eq!(said[0], said[1]);
        }
        for change in [
            |key| Request::rename_block(key, None),
            |key| Request::close(CloseTarget::Block(key), 0),
        ] {
            let mut said = Vec::new();
            for key in [hidden, never] {
                let no = guest
                    .apply(&change(key))
                    .await?
                    .err()
                    .ok_or("it was done")?;
                said.push((
                    no.code,
                    no.message.replace(&key.to_string(), ""),
                    no.refusal,
                ));
            }
            assert_eq!(said[0], said[1]);
        }
        let theirs = Request::rename_session(place.theirs, "mine".to_owned());
        assert_eq!(reason(guest.apply(&theirs).await?), "not_found");
        Ok(())
    };
    LocalSet::new().run_until(hides).await
}

/// In the middle of typing: what it had sent is typed, and it hears of nothing
/// that comes after.
#[tokio::test(start_paused = true)]
async fn a_block_that_leaves_is_taken_from_who_types_in_it() -> Tested {
    let leaves = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let less = format!("observe@session:{}", place.theirs);
        let all = format!("*@session:{}", place.ours);
        for (scopes, sees) in [(&[&*all][..], false), (&[&*all, &*less][..], true)] {
            let mut owner = place.join(&ConnectionGrant::owner());
            let to = |session| {
                let why = Why::Hidden;
                Request::place(block, PlaceAt::Detached { session, why })
            };
            assert_eq!(reason(owner.apply(&to(place.ours)).await?), "done");
            let mut guest = place.guest(scopes)?;
            let stream = guest.view(block).await?.map_err(|no| no.message)?;
            let at = guest.here(block);
            let taken = guest.ask(|request| lease(at, request)).await?;
            assert_eq!(reason(taken), "done");
            guest.types(stream, "one");
            assert_eq!(guest.sees(1).await?, ["one"]);

            guest.types(stream, "two");
            guest.tell(read(at, 9));
            // Not a moment between that and this.
            owner.tell_apply(&to(place.theirs))?;
            guest.types(stream, "three");
            let mut heard = guest.sees(if sees { 3 } else { 2 }).await?;
            heard.sort();
            if sees {
                let all = ["a result", "two", "you may not type into it"];
                assert_eq!(heard, all);
            } else {
                assert_eq!(heard, ["BlockGone", "refused: not_found"]);
            }
            owner.until(is_answer).await?;
            // Nor does it hold the keyboard still.
            owner.view(block).await?.map_err(|no| no.message)?;
            let free = owner.ask(|request| send(at, request)).await?;
            assert_eq!(reason(free), "done");
            assert_eq!(owner.sees(1).await?, ["sent"]);
            assert_eq!(guest.seen()?, if sees { &["sent"][..] } else { &[] });
        }
        Ok(())
    };
    LocalSet::new().run_until(leaves).await
}

/// Who took the keyboard for a time holds it after they left, but not where
/// they were never let in.
#[tokio::test(start_paused = true)]
async fn a_block_that_leaves_is_not_held_by_who_left() -> Tested {
    let leaves = async {
        let place = Place::new().await?;
        let all = format!("*@session:{}", place.ours);
        for (is_guest, then) in [(true, "done"), (false, "held")] {
            let block = place.block(LINE, place.ours).await?;
            let to = |session| {
                let why = Why::Hidden;
                Request::place(block, PlaceAt::Detached { session, why })
            };
            let grant = scoped_grant(&parse_scopes(&[&all]), None)?;
            let (mut holder, mut other) = if is_guest {
                (place.join(&grant), place.join(&ConnectionGrant::owner()))
            } else {
                let everywhere = scoped_grant(&parse_scopes(&["*@global"]), None)?;
                (
                    place.join(&ConnectionGrant::owner()),
                    place.join(&everywhere),
                )
            };
            let at = other.here(block);
            let taken = holder.ask(|request| lease_an_hour(at, request)).await?;
            assert_eq!(reason(taken), "done");
            holder.leave();
            assert_eq!(reason(other.apply(&to(place.ours)).await?), "done");
            let still = other.ask(|request| send(at, request)).await?;
            assert_eq!(reason(still), "held");
            assert_eq!(reason(other.apply(&to(place.theirs)).await?), "done");
            let sent = other.ask(|request| send(at, request)).await?;
            assert_eq!(reason(sent), then);
        }
        Ok(())
    };
    LocalSet::new().run_until(leaves).await
}

#[tokio::test(start_paused = true)]
async fn a_grant_on_a_block_goes_with_it() -> Tested {
    let leaves = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut guest = place.guest(&[&format!("observe@resource:{block}")])?;
        guest.view(block).await?.map_err(|no| no.message)?;
        let every = wire::Subscription {
            host: true,
            every_session: true,
            ..wire::Subscription::default()
        };
        let ask = guest.ask(|request_id| {
            let subscribe = ask::Subscribe {
                request_id,
                caller: None,
                to: Box::new(every),
                asked_by: None,
            };
            subscribe.into()
        });
        assert_eq!(reason(ask.await?), "done");
        let mut owner = place.join(&ConnectionGrant::owner());
        let to = PlaceAt::Detached {
            session: place.theirs,
            why: Why::Hidden,
        };
        let moved = owner.apply(&Request::place(block, to)).await?;
        assert_eq!(reason(moved), "done");
        let at = owner.here(block);
        let sent = owner.ask(|request| send(at, request)).await?;
        assert_eq!(reason(sent), "done");
        // It sees another session now, and has to be told to read it.
        let is_output = |one: &ToClient| matches!(one, ToClient::Output(_));
        let heard = guest.until(is_output).await?;
        let theirs = wire::SessionKey::from_bytes(*place.theirs.as_bytes());
        let is_missed = |one: &ToClient| {
            matches!(one, ToClient::EventSent(event) if event.session == Some(theirs)
                && event.event.change == wire::Open::Known(wire::Change::Missed))
        };
        assert!(heard.iter().any(is_missed), "{heard:?}");
        Ok(())
    };
    LocalSet::new().run_until(leaves).await
}

/// Nothing here knows what a display is: its creator says what it takes.
#[tokio::test(start_paused = true)]
async fn content_of_a_class_takes_a_grant_that_names_it() -> Tested {
    let named = async {
        let place = Place::new().await?;
        let block = place.block(DISPLAY, place.ours).await?;
        let session = place.ours;
        let opens = Request::open_tab(session, None, &OpenTab::of(opening(DISPLAY)?));
        let whole = "*@global";
        let mut guest = place.guest(&[whole])?;
        assert_eq!(reason(guest.view(block).await?), "not_allowed");
        assert_eq!(reason(guest.apply(&opens).await?), "not_allowed");
        let before = place.host.with(|server, _| server.known.blocks().count());
        assert_eq!(before, 1);
        // Nor may who sees it type into it.
        for (scope, types, seen) in [
            (
                "observe,create@display",
                "not_allowed",
                &["this view takes no such input"][..],
            ),
            ("*@display", "done", &["sent", "typed"]),
        ] {
            let mut guest = place.guest(&[whole, scope])?;
            let stream = guest.view(block).await?.map_err(|no| no.message)?;
            assert_eq!(reason(guest.apply(&opens).await?), "done");
            let at = guest.here(block);
            for message in [lease, send] {
                let answer = guest.ask(|request| message(at, request)).await?;
                assert_eq!(reason(answer), types);
            }
            guest.types(stream, "typed");
            assert_eq!(guest.sees(seen.len()).await?, seen);
        }
        Ok(())
    };
    LocalSet::new().run_until(named).await
}

/// A move is no way to more than the owner gave, whatever way it is made.
#[tokio::test(start_paused = true)]
async fn nobody_gains_a_right_by_moving() -> Tested {
    let moves = async {
        let place = Place::new().await?;
        let (here, there) = (
            place.block(LINE, place.ours).await?,
            place.block(LINE, place.theirs).await?,
        );
        let mut owner = place.join(&ConnectionGrant::owner());
        let hidden = |session| {
            let why = Why::Hidden;
            PlaceAt::Detached { session, why }
        };
        let tab = |block| {
            let of = |server: &Server| server.known.tab_of(block).map(|tab| tab.key);
            place.host.with(|server, _| of(server)).ok_or("in no tab")
        };
        let new_tab = |session| PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        };
        // The owner took one to where the guest may only look.
        let left = place.block(LINE, place.ours).await?;
        let took = Request::place(left, hidden(place.theirs));
        let took = owner.apply(&took).await?.map_err(|no| no.message)?;
        let back = Request::undo(same(&took.operation)?);

        let all = format!("*@session:{}", place.ours);
        let less = format!("observe,organize@session:{}", place.theirs);
        let mut guest = place.guest(&[&all, &less])?;
        for (way, request) in [
            ("alone", Request::place(there, new_tab(place.ours))),
            ("hidden", Request::place(there, hidden(place.ours))),
            (
                "stacked",
                Request::place(there, PlaceAt::Stack { with: here }),
            ),
            ("swapped", Request::swap(here, there)),
            ("its tab", Request::move_tab(tab(there)?, place.ours, 0)),
        ] {
            let no = guest.apply(&request).await?.err().ok_or(way)?;
            assert_eq!(why(&no), "gives_rights", "{way}");
            assert!(
                no.message.contains(&there.to_string()),
                "{way}: {}",
                no.message
            );
        }
        // Its old tab is nobody's but the owner's to bring back.
        assert_eq!(reason(guest.apply(&back).await?), "not_allowed");
        // Nor for somebody else, who sees only where it goes.
        let mut third = place.guest(&[&format!("observe@session:{}", place.theirs)])?;
        let gives = Request::place(here, hidden(place.theirs));
        assert_eq!(reason(guest.apply(&gives).await?), "gives_rights");
        assert_eq!(reason(third.view(here).await?), "not_found");
        // What gives nobody more is theirs to do, and the owner may do all.
        let renamed = Request::rename_session(place.ours, "other".to_owned());
        assert_eq!(reason(guest.apply(&renamed).await?), "done");
        let within = Request::place(here, hidden(place.ours));
        assert_eq!(reason(guest.apply(&within).await?), "done");
        assert_eq!(reason(owner.apply(&gives).await?), "done");
        assert_eq!(reason(third.view(here).await?), "done");
        Ok(())
    };
    LocalSet::new().run_until(moves).await
}

/// Closing leaves a block where it was, and so does taking that back.
#[tokio::test(start_paused = true)]
async fn a_close_taken_back_gives_nobody_more() -> Tested {
    let closes = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut guest = place.guest(&[&format!("*@session:{}", place.ours)])?;
        let mut other = place.guest(&[&format!("*@session:{}", place.theirs)])?;
        let close = Request::close(CloseTarget::Block(block), 60_000);
        assert_eq!(reason(guest.apply(&close).await?), "done");
        assert_eq!(
            reason(guest.apply(&Request::undo_close(None)).await?),
            "done"
        );
        assert_eq!(reason(guest.view(block).await?), "done");
        assert_eq!(reason(other.view(block).await?), "not_found");
        Ok(())
    };
    LocalSet::new().run_until(closes).await
}

#[tokio::test(start_paused = true)]
async fn what_needs_an_approval_says_so() -> Tested {
    let held = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut guest = place.guest(&["observe,?terminate@global"])?;
        let closed = Request::close(CloseTarget::Block(block), 0);
        assert_eq!(reason(guest.apply(&closed).await?), "needs_approval");
        let renamed = Request::rename_block(block, None);
        assert_eq!(reason(guest.apply(&renamed).await?), "not_allowed");
        Ok(())
    };
    LocalSet::new().run_until(held).await
}

pub(in crate::server2) fn a_model() -> Model {
    let host = phux_core::block::HostKey::from_bytes([1; 16]);
    let intake = SessionKey::from_bytes([2; 16]);
    Model::new(host, intake, crate::state::now_stamp())
}

#[test]
fn only_the_owners_own_device_sees_all() -> Tested {
    let model = a_model();
    let whole = scoped_grant(&parse_scopes(&[crate::workload::PAIRED_DEVICE_SCOPE]), None)?;
    let less = scoped_grant(&parse_scopes(&["observe,input@global"]), None)?;
    let is_owners = |grant: ConnectionGrant| Rights::new(&grant, false, &model).is_owners();
    assert!(is_owners(whole.clone().with_kind(PrincipalKind::Human)));
    assert!(!is_owners(whole));
    assert!(!is_owners(less.with_kind(PrincipalKind::Human)));
    Ok(())
}
