//! A start that waits. Its creator says first what it would run: the owner is
//! shown that, and nothing else runs on their yes.

use phux_core::Stamp;
use phux_protocol::v2::client::FromClient;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::Refused;

use crate::edge2::No;
use crate::server2::again::{Again, MOST_SHOWN, Read, ask_with_maker};
use crate::server2::asks::{Answer, Head};
use crate::server2::host::Server;

/// Nobody says yes to what they can't see whole.
pub(super) fn check_length(sent: Option<&str>) -> Answer {
    let length = sent.map_or(0, str::len);
    if length <= MOST_SHOWN {
        return Ok(());
    }
    let why = format!(
        "the owner has to see all of it before a yes: it is {length} bytes long, and at most \
         {MOST_SHOWN} are shown; make it shorter, or put it in a script file"
    );
    Err(No::new(ErrorCode::ResourceExhausted, "too_long", why))
}

impl Server {
    /// Ask what it would run, and keep it with that.
    pub(super) fn hold_start(
        &mut self,
        client: u32,
        message: FromClient,
        again: Again,
        now: Stamp,
    ) -> Answer {
        // Whether it could wait at all is said at once.
        self.as_approved(client, |server| server.would(client, &message, now))?;
        let limits = self.settings.now().approvals;
        self.approvals.check_room(&limits, client, &message)?;
        let Some(host) = self.waits_for_creator(client)? else {
            return Ok(());
        };
        tokio::task::spawn_local(async move {
            let said = ask_with_maker(&host, again.block).await;
            host.with(|server, now| {
                if !server.heard_creator(client) {
                    return;
                }
                let head = Head::of(&message);
                if let Err(no) = server.hold_said(client, message, again, said, now) {
                    server.refuse(client, &head, no);
                }
            });
        });
        Ok(())
    }

    fn hold_said(
        &mut self,
        client: u32,
        message: FromClient,
        again: Again,
        said: Result<Read, Refused>,
        now: Stamp,
    ) -> Answer {
        let read = self.may_run(client, again, said)?;
        self.keep(client, message, Some(read), now)
    }
}

#[cfg(test)]
mod tests {
    use phux_client_core::blocks::Request;
    use phux_core::block::RunState;
    use phux_protocol::v2::Opaque;
    use phux_protocol::v2::client::Target;
    use phux_protocol::v2::server::ToClient;
    use tokio::task::LocalSet;

    use super::super::tests::{call, decides, waits};
    use super::MOST_SHOWN;
    use crate::policy::ConnectionGrant;
    use crate::server2::makers::tests::is_held;
    use crate::server2::rights::tests::guest::{
        CLEAR, DISPLAY, Guest, Place, Tested, WHOLE, is_answer, reason, why,
    };
    use crate::server2::rights::tests::stopped::{ended, runs_again, stop, until};

    /// It needs a right that this guest has with an approval only.
    const LATE: &str = "toy.late";
    const ASKS: &str = "observe,create,input,?signal@global";

    async fn is_refused(guest: &mut Guest) -> Tested<String> {
        match guest.until(is_answer).await?.pop() {
            Some(ToClient::Failed(no)) => Ok(why(&no)),
            other => Err(format!("{other:?}").into()),
        }
    }

    #[tokio::test]
    async fn the_owner_reads_what_a_start_runs_and_that_runs() -> Tested {
        let test = async {
            let place = Place::new().await?;
            place.link_line(LATE).await?;
            let block = ended(&place, LATE, "vi").await?;
            let mut owner = place.join(&ConnectionGrant::owner());
            let mut guest = place.guest(&[ASKS])?;
            let again: Request = runs_again(&place, block)?;
            guest.tell_apply(&again)?;
            let one = is_held(&mut owner).await?;
            assert_eq!(one.sent, Some(format!("vi\n'{WHOLE}'")));
            decides(&mut owner, &one, true)
                .await?
                .map_err(|no| no.message)?;
            until(&place, block, RunState::Running).await;

            // It ran since, so that yes is for nothing any more.
            stop(&place, block).await?;
            guest.tell_apply(&runs_again(&place, block)?)?;
            let one = is_held(&mut owner).await?;
            let own = owner.apply(&runs_again(&place, block)?).await?;
            own.map_err(|no| no.message)?;
            until(&place, block, RunState::Running).await;
            stop(&place, block).await?;
            assert!(decides(&mut owner, &one, true).await?.is_err());
            Ok(())
        };
        LocalSet::new().run_until(test).await
    }

    #[tokio::test]
    async fn what_the_owner_cannot_see_whole_does_not_wait() -> Tested {
        let test = async {
            let place = Place::new().await?;
            place.link_line(LATE).await?;
            let long = "x".repeat(MOST_SHOWN + 1);
            let block = ended(&place, LATE, &long).await?;
            let mut owner = place.join(&ConnectionGrant::owner());
            let mut guest = place.guest(&[ASKS])?;
            let answer = guest.apply(&runs_again(&place, block)?).await?;
            let no = answer.err().ok_or("it was done")?;
            assert_eq!(why(&no), "too_long");
            assert!(no.message.contains("4096"), "{no:?}");
            assert!(no.message.contains("script file"), "{no:?}");

            let block = place.block(DISPLAY, place.ours).await?;
            let mut guest =
                place.guest(&["observe,input,?signal@global", "observe,?input@display"])?;
            let at = guest.here(block);
            for (length, waiting) in [(MOST_SHOWN + 1, 0), (MOST_SHOWN, 1)] {
                let text = Opaque::new("text/plain", "x".repeat(length));
                let ask = call(Target::Block(at), CLEAR, text);
                guest.tell(ask);
                assert_eq!(waits(&mut owner).await?.len(), waiting, "{length}");
            }
            assert_eq!(is_refused(&mut guest).await?, "too_long");
            Ok(())
        };
        LocalSet::new().run_until(test).await
    }

    #[tokio::test]
    async fn what_the_owner_cannot_read_does_not_wait() -> Tested {
        let test = async {
            let place = Place::new().await?;
            let block = place.block(DISPLAY, place.ours).await?;
            let mut owner = place.join(&ConnectionGrant::owner());
            let asks = |at| {
                let bytes = Opaque::new("image/png", &b"\x89PNG\xff"[..]);
                call(Target::Block(at), CLEAR, bytes)
            };
            let mut guest =
                place.guest(&["observe,input,?signal@global", "observe,?input@display"])?;
            guest.tell(asks(guest.here(block)));
            match guest.until(is_answer).await?.pop() {
                Some(ToClient::Failed(no)) => {
                    assert_eq!(why(&no), "unreadable");
                    assert!(no.message.contains("JSON"), "{no:?}");
                }
                other => return Err(format!("{other:?}").into()),
            }
            assert!(waits(&mut owner).await?.is_empty());

            // Whoever needs no yes sends what they like: only its creator, which
            // has no such method, says no.
            let ask = asks(owner.here(block));
            assert_eq!(reason(owner.ask(|_| ask).await?), "refused");
            Ok(())
        };
        LocalSet::new().run_until(test).await
    }

    /// Their yes to a guest is not the one that such a command needs.
    #[tokio::test]
    async fn what_only_a_person_starts_does_not_wait() -> Tested {
        let test = async {
            let place = Place::new().await?;
            place.link_line(LATE).await?;
            let block = ended(&place, LATE, "ask first").await?;
            let mut owner = place.join(&ConnectionGrant::owner());
            let mut guest = place.guest(&[ASKS])?;
            let answer = guest.apply(&runs_again(&place, block)?).await?;
            assert_eq!(reason(answer), "needs_owner");
            assert!(waits(&mut owner).await?.is_empty());
            Ok(())
        };
        LocalSet::new().run_until(test).await
    }
}
