//! What goes over panes that have stopped updating, or over a picture held
//! from the last connection: what happened, and a way to act.

use rune::El;

use super::{Act, Tokens, mid_sentence, said};
use crate::desk::Desk;
use crate::desk::link::Banner;
/// Over panes that have stopped updating: what happened, and a way to act.
/// It floats, so it never resizes a terminal. On the raised tier, opaque.
pub(in crate::ui) fn banner(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let stage = &desk.link.stage;
    // A banner that went fades out as it was, its buttons dead.
    let (banner, fade, leaving) = match (desk.banner(), &stage.banner_leaving) {
        (Some(banner), _) => (banner, &stage.banner_fade, false),
        (None, Some((_, banner, fade))) => (banner.clone(), fade, true),
        (None, None) => return None,
    };
    let machine = desk.machines.label();
    let (lost, why) = match &banner {
        // Short, so a narrow window still shows the state.
        // A phone that knows why names it, and still says it's on it.
        Banner::Reconnecting(why) => desk.quiet_title().map_or_else(
            || {
                let lost = format!("Reconnecting to {}…", mid_sentence(machine));
                (lost, why.clone())
            },
            |title| (title, format!("Reconnecting… {why}")),
        ),
        Banner::Switching => (
            format!("Switching to {}…", mid_sentence(machine)),
            "This window moves there as soon as it answers.".to_owned(),
        ),
        Banner::Stuck(standing) => said(desk, standing),
    };
    let repair = match &banner {
        Banner::Stuck(standing) => super::phone::repair(desk, standing, "banner-pair"),
        _ => None,
    };
    let actions: Vec<Act> = repair
        .into_iter()
        .chain([if banner == Banner::Switching {
            Act::new("Other hosts…", "banner-machines", Desk::toggle_machines).secondary()
        } else {
            Act::new("Retry", "banner-retry", Desk::reconnect)
        }])
        .collect();
    let banner = super::phone::banner(lost, why, &actions, p);
    let banner = if leaving {
        banner.inert().a11y_hidden()
    } else {
        banner
    };
    Some(super::super::motion::connection_notice(banner, fade, t))
}
