//! What a guest hears of who can make blocks.

use super::*;

/// The creators, with how many blocks each has, and who has a flavor.
async fn hears(guest: &mut guest::Guest) -> Tested<(Vec<String>, Vec<String>)> {
    let creators = guest.ask(|request_id| {
        let read = ask::CreatorsRead {
            request_id,
            caller: None,
            asked_by: None,
        };
        read.into()
    });
    let Ok(ToClient::Creators(creators)) = creators.await? else {
        return Err("no creators".into());
    };
    let flavors = guest.ask(|request_id| {
        let read = ask::FlavorsRead {
            request_id,
            caller: None,
            name: None,
            creator: None,
            host: None,
            asked_by: None,
        };
        read.into()
    });
    let Ok(ToClient::Flavors(flavors)) = flavors.await? else {
        return Err("no flavors".into());
    };
    let creators = creators.list.creators.iter();
    let flavors = flavors.matches.flavors.iter();
    Ok((
        creators
            .map(|one| format!("{} {}", one.name, one.blocks))
            .collect(),
        flavors.map(|one| one.made_by.creator.to_string()).collect(),
    ))
}

#[tokio::test(start_paused = true)]
async fn who_makes_blocks_is_told_to_who_sees_or_opens_one() -> Tested {
    let hears_of = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        place.block(LINE, place.theirs).await?;
        place.block(DISPLAY, place.theirs).await?;

        let mut owner = place.join(&ConnectionGrant::owner());
        let (creators, flavors) = hears(&mut owner).await?;
        assert_eq!(creators, [format!("{DISPLAY} 1"), format!("{LINE} 2")]);
        assert_eq!(flavors, [DISPLAY, LINE]);

        // A link to one block, one that only looks around, and one who may open
        // a line but no display.
        let (link, looks) = (format!("observe@resource:{block}"), "observe@global");
        let opens = format!("create@session:{}", place.ours);
        for (scope, one, creators, flavors) in [
            (&*link, "1", &[LINE][..], &[LINE][..]),
            (&*opens, "0", &[LINE], &[LINE]),
            ("signal@global", "", &[], &[]),
        ] {
            let mut guest = place.guest(&[scope])?;
            let creators: Vec<_> = creators
                .iter()
                .map(|name| format!("{name} {one}"))
                .collect();
            let heard = hears(&mut guest).await?;
            assert_eq!(heard.0, creators, "{scope}");
            assert_eq!(heard.1, flavors, "{scope}");
        }
        let mut guest = place.guest(&[looks])?;
        assert_eq!(hears(&mut guest).await?, hears(&mut owner).await?);
        Ok(())
    };
    LocalSet::new().run_until(hears_of).await
}
