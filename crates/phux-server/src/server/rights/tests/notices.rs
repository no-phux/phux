//! Who may silence a block.

use phux_core::block::Notices;

use super::guest::same;
use super::*;

/// It is silent for everybody, so whoever was given that block alone may not
/// decide it, nor take back what the owner decided.
#[tokio::test(start_paused = true)]
async fn a_block_is_silenced_by_who_arranges_its_session() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let off = Request::notices(block, Notices::Off);
        let mut owner = place.join(&ConnectionGrant::owner());
        let done = owner.apply(&off).await?.map_err(|no| no.message)?;
        let back = Request::undo(same(&done.operation)?);
        let alone = format!("*@resource:{block}");
        let on = Request::notices(block, Notices::On);
        let mut guest = place.guest(&[&alone])?;
        for request in [&on, &back] {
            assert_eq!(reason(guest.apply(request).await?), "not_allowed");
        }
        let named = Request::rename_block(block, Some("mine".to_owned()));
        assert_eq!(reason(guest.apply(&named).await?), "done");
        let looks = format!("observe@session:{}", place.ours);
        let mut guest = place.guest(&[&looks])?;
        assert_eq!(reason(guest.apply(&on).await?), "not_allowed");
        let arranges = format!("observe,organize@session:{}", place.ours);
        let mut guest = place.guest(&[&arranges])?;
        assert_eq!(reason(guest.apply(&on).await?), "done");
        Ok(())
    };
    LocalSet::new().run_until(test).await
}
