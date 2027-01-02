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
    reason, send, why,
};

use super::super::views::MOST_VIEWS;
use super::*;
use crate::policy::testing::{parse_scopes, scoped_grant};
use crate::state::OsKeys;

mod clipboard;
mod declared;
mod every;
pub(in crate::server) mod guest;
mod in_a_browser;
mod lacking;
mod links;
mod looking;
mod moves;
mod notices;
mod shown_by_link;
mod somewhere;
pub(in crate::server) mod stopped;
mod unnamed;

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

/// What is put out is looked through for each view.
#[tokio::test(start_paused = true)]
async fn a_client_has_no_more_views_than_can_be_looked_through() -> Tested {
    let full = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        for _ in 0..MOST_VIEWS {
            owner.view(block).await?.map_err(|no| no.message)?;
        }
        let no = owner.view(block).await?.err().ok_or("one too many")?;
        assert_eq!(
            no.code,
            phux_protocol::wire::frame::ErrorCode::ResourceExhausted
        );
        // Others have room.
        let mut other = place.join(&ConnectionGrant::owner());
        other.view(block).await?.map_err(|no| no.message)?;
        Ok(())
    };
    LocalSet::new().run_until(full).await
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

pub(in crate::server) fn a_model() -> Model {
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

/// Whoever is invited to one block may type there. A question in it is for
/// those who have more, and so is one that waits for the owner.
#[tokio::test(start_paused = true)]
async fn a_guest_of_one_block_answers_nothing_in_it() -> Tested {
    let asked = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let first: wire::AskId = "1".parse()?;
        let answers = |at| {
            let first = first.clone();
            move |request_id| {
                FromClient::from(ask::AskAnswer {
                    request_id,
                    caller: None,
                    block: at,
                    ask: first.clone(),
                    revision: 1,
                    operation: wire::OperationId::from_bytes(OsKeys.fresh()),
                    reply: Box::new(wire::Private(wire::Open::Known(wire::Reply::Confirm(true)))),
                    asked_by: None,
                })
            }
        };
        let one = format!("observe,input@resource:{block}");
        let all = format!("observe,input@session:{}", place.ours);
        let guests = [
            (place.guest(&[&one])?, true),
            (place.guest(&[&one, "observe@global"])?, true),
            (place.guest(&[&all])?, false),
            (place.guest(&[&one, &all])?, false),
        ];
        for (mut guest, is_refused) in guests {
            let at = guest.here(block);
            let typed = guest.ask(|request| send(at, request)).await?;
            assert_eq!(reason(typed), "done");
            let answer = reason(guest.ask(answers(at)).await?);
            // There is no such question, which who may answer is told.
            assert_eq!(answer == "not_allowed", is_refused, "{answer}");
        }
        Ok(())
    };
    LocalSet::new().run_until(asked).await
}
