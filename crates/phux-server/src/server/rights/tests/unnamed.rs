//! The session of a guest who names none, when the config names one.

use phux_client_core::blocks::Request;
use phux_core::SessionLifetime;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::ToClient;
use tokio::task::LocalSet;

use super::super::super::host::Server;
use super::guest::{Place, Tested, same};

/// They neither hear of one that they may not see nor get it in the place of
/// one of their own.
#[tokio::test(start_paused = true)]
async fn a_guest_is_sent_to_no_session_that_is_hidden_from_them() -> Tested {
    let begins = async {
        let place = Place::new().await?;
        let set = |name: &str| {
            place.host.with(|server, _| {
                let mut settings = server.settings.now();
                settings.first.always = Some(name.to_owned());
                server.settings.take(settings);
            });
        };
        let sees_ours = format!("*@session:{}", place.ours);
        let mut guest = place.guest(&[&sees_ours, "create@global"])?;
        for (name, hears) in [("theirs", None), ("ours", Some("ours"))] {
            set(name);
            let read = |request_id| {
                let read = ask::HostRead {
                    request_id,
                    caller: None,
                    asked_by: None,
                };
                read.into()
            };
            let ToClient::HostViewed(host) = guest.ask(read).await?.map_err(|no| no.message)?
            else {
                return Err("no list".into());
            };
            assert_eq!(host.view.opens.as_deref(), hears);
        }

        let sessions = || {
            let count = |server: &Server| server.known.sessions().count();
            place.host.with(|server, _| count(server))
        };
        let before = sessions();
        let life = SessionLifetime::Persistent;
        let nothing = same(&serde_json::json!({}))?;
        let unnamed = Request::ensure_session(String::new(), life, nothing, &[]);
        for (name, more) in [("ours", 0), ("theirs", 1)] {
            set(name);
            guest.apply(&unnamed).await?.map_err(|no| no.message)?;
            assert_eq!(sessions(), before + more, "{name}");
        }
        Ok(())
    };
    LocalSet::new().run_until(begins).await
}
