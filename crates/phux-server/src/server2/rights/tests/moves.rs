//! Nobody comes to more by moving a block.

use super::guest::same;
use super::*;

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

/// What the owner is asked for here is not to be had without a word there, nor
/// by somebody who only looks for now.
#[tokio::test(start_paused = true)]
async fn a_move_is_no_way_round_an_approval() -> Tested {
    let moves = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let why = Why::Hidden;
        let session = place.theirs;
        let takes = Request::place(block, PlaceAt::Detached { session, why });
        let less = "observe,organize,input";
        let mut guest = place.guest(&[
            &format!("{less},?terminate@session:{}", place.ours),
            &format!("{less},terminate@session:{session}"),
        ])?;
        let close = Request::close(CloseTarget::Block(block), 0);
        assert_eq!(reason(guest.apply(&close).await?), "needs_approval");
        assert_eq!(reason(guest.apply(&takes).await?), "gives_rights");
        guest.leave();

        let mut mover = place.guest(&[
            &format!("{less}@session:{}", place.ours),
            &format!("{less}@session:{session}"),
        ])?;
        let scopes = [
            &*format!("observe@session:{}", place.ours),
            &*format!("observe,input@session:{session}"),
        ];
        let looks = place.join_as(&scoped_grant(&parse_scopes(&scopes), None)?, true);
        assert_eq!(reason(mover.apply(&takes).await?), "gives_rights");
        looks.leave();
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
