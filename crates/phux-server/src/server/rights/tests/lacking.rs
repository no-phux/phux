//! A refusal says which permission is missing (`docs/security.md`).

use super::*;

const TO_LOOK: &str = "you may not look at screen here: that takes observe@display";
const GRANT: &str =
    ". On that computer: phux workload grant ID observe@display, then connect again";

/// Why it may not look at that and, with `types`, not type into it.
async fn refusal(guest: &mut guest::Guest, block: BlockKey, types: bool) -> Tested<String> {
    let answer = if types {
        let at = guest.here(block);
        guest.ask(|request| send(at, request)).await?.err()
    } else {
        guest.view(block).await?.err()
    };
    let no = answer.ok_or("it was done")?;
    assert_eq!(why(&no), "not_allowed");
    Ok(no.message)
}

#[tokio::test(start_paused = true)]
async fn a_refusal_names_the_permission_for_a_class() -> Tested {
    let named = async {
        let place = Place::new().await?;
        let block = place.block(DISPLAY, place.ours).await?;
        let all = parse_scopes(&["*@global"]);

        // A paired phone, whose record the owner can add to.
        let mut record = crate::auth::tailnet_owner_test_credential("phone");
        record.id = "sha256:phone".to_owned();
        let phone = scoped_grant(&all, Some(&record))?;
        let mut phone = place.join(&phone.with_kind(PrincipalKind::Human));
        let look = refusal(&mut phone, block, false).await?;
        assert_eq!(look, format!("{TO_LOOK}{GRANT}"));
        let typed = refusal(&mut phone, block, true).await?;
        assert!(typed.contains("grant ID input@display"), "{typed}");

        // No such command helps who has no record.
        let mut guest = place.join(&scoped_grant(&all, None)?);
        assert_eq!(refusal(&mut guest, block, false).await?, TO_LOOK);

        // The computer in between has to give it.
        let mut far = place.passed_on(&["*@global"]);
        let look = refusal(&mut far, block, false).await?;
        assert!(
            look.contains("observe@display:HOST on the computer in between"),
            "{look}"
        );

        // It only looks because it said so, and no grant changes that.
        let mut looks = place.join_as(&ConnectionGrant::owner(), true);
        let typed = refusal(&mut looks, block, true).await?;
        assert_eq!(typed, "you may not type into it");
        Ok(())
    };
    LocalSet::new().run_until(named).await
}
