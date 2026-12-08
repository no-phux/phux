//! A page a finger can swipe away, bound to where the finger has it, and
//! the scrim that lifts with it.

use rune::El;

use crate::desk::Desk;
use crate::ui::tokens::Tokens;

/// `page`, while it is the page a swipe would take ([`Desk::swipe_away`]),
/// bound to where the finger has it: it follows one to one without a
/// rebuild or a layout, and a let-go short of leaving springs it home on
/// the drawer spring. A drawer or a level fades as it goes; a sheet slides
/// whole, as a system sheet does, so a glass sheet never blurs inside a
/// fading layer. Never a page under the top one.
pub(in crate::ui) fn swipeable(
    desk: &Desk,
    page: El,
    away: crate::desk::phone::dismiss::Away,
    p: &Tokens,
) -> El {
    use crate::desk::phone::dismiss::Way;
    let Some(phone) = desk.phone.as_ref().filter(|_| desk.swipes(away)) else {
        return page;
    };
    let spring = p.motion.drawer.enter;
    let page = page.live_offset(phone.dismiss.shift.smooth(spring));
    match away.way() {
        Way::Down => page,
        Way::Left | Way::Back => page.live_opacity(phone.dismiss.shown.smooth(spring)),
    }
}

/// `e` (a sheet's scrim), fading out as a swipe takes the page `away`
/// and back as a let-go short springs it home, on the same live value the
/// page follows ([`swipeable`]): the dim lifts with the sheet rather than
/// staying whole until it has gone.
pub(in crate::ui) fn lifts_with_swipe(
    desk: &Desk,
    e: El,
    away: crate::desk::phone::dismiss::Away,
    p: &Tokens,
) -> El {
    match desk.phone.as_ref().filter(|_| desk.swipes(away)) {
        Some(phone) => e.live_opacity(phone.dismiss.shown.smooth(p.motion.drawer.enter)),
        None => e,
    }
}
