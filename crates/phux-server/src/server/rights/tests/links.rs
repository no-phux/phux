//! Who counts as someone to ask whether a link is opened.

use super::*;
use crate::workload::PAIRED_DEVICE_SCOPE;

#[tokio::test]
async fn whoever_may_say_yes_to_a_link_is_asked() -> Tested {
    let named = async {
        let place = Place::new().await?;
        let scoped = |scopes: &str, kind| -> Tested<ConnectionGrant> {
            Ok(scoped_grant(&parse_scopes(&[scopes]), None)?.with_kind(kind))
        };
        let owner = ConnectionGrant::owner();
        let phone = scoped(PAIRED_DEVICE_SCOPE, PrincipalKind::Human)?;
        let program = scoped(PAIRED_DEVICE_SCOPE, PrincipalKind::Automation)?;
        let no_input = scoped("observe@global", PrincipalKind::Human)?;
        for (who, grant, only_looks, is_asked) in [
            ("the owner", &owner, false, true),
            ("the owner, who only looks", &owner, true, false),
            ("a device of the owner", &phone, false, true),
            ("that device, which only looks", &phone, true, false),
            ("a program with every right", &program, false, false),
            ("a person who may not type", &no_input, false, false),
        ] {
            let guest = place.join_as(grant, only_looks);
            let opens = guest.host.with(|server, _| {
                let one = server.clients.get(&guest.id);
                one.map(|one| one.features == [wire::OPEN_LINK])
            });
            assert_eq!(opens, Some(is_asked), "{who}");
        }
        Ok(())
    };
    LocalSet::new().run_until(named).await
}
