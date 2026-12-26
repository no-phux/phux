//! What this client shows, which nobody else sees: the tab, the block with
//! the keyboard, and whether it is all there is.

use super::acts::To;
use super::face::Face;

/// The place `by` further of `len`, round the end.
pub(super) fn round(at: usize, by: isize, len: usize) -> Option<usize> {
    let len = isize::try_from(len).ok().filter(|len| *len > 0)?;
    let to = isize::try_from(at).ok()?.checked_add(by)?.rem_euclid(len);
    usize::try_from(to).ok()
}

impl Face {
    /// Look at something else, if it is there.
    pub(super) fn look(&mut self, to: To) {
        let Some(view) = self.link.mirror().view() else {
            return;
        };
        let own = &mut self.own;
        let (block, tab) = match to {
            To::Side(side) => (own.look(view, side), None),
            To::LastBlock => (own.last_block(view), None),
            To::LastTab => (None, own.last_tab(view)),
            To::TabOrBack(at) => {
                let tab = view.tabs().nth(at).map(|tab| tab.key);
                let shown = own.screen(view).and_then(|screen| screen.tab);
                let back = || own.last_tab(view);
                (None, if tab == shown { back() } else { tab })
            }
            To::TabAt(at) => (None, view.tabs().nth(at).map(|tab| tab.key)),
            To::Tab(by) => {
                let tabs: Vec<_> = view.tabs().map(|tab| tab.key).collect();
                let shown = own.screen(view).and_then(|screen| screen.tab);
                let at = tabs.iter().position(|tab| Some(*tab) == shown);
                let to = at.and_then(|at| round(at, by, tabs.len()));
                (None, to.map(|to| tabs[to]))
            }
            To::Block(by) => {
                own.zoom(view, false);
                let screen = own.screen(view);
                let blocks: Vec<_> = screen.iter().flat_map(|s| s.layout.leaves()).collect();
                let has = |block| blocks.iter().position(|spot| spot.drawn == block);
                let at = screen.as_ref().and_then(|screen| has(screen.focus));
                let to = at.and_then(|at| round(at, by, blocks.len()));
                (to.map(|to| blocks[to].drawn), None)
            }
            To::Zoom => {
                let Some(screen) = own.screen(view) else {
                    return;
                };
                let drawn = screen.tab.and_then(|tab| view.drawn(tab));
                let is_split = drawn.is_some_and(|layout| layout.leaves().len() > 1);
                own.zoom(view, is_split && !screen.zoomed);
                return;
            }
        };
        if let Some(block) = block {
            own.focus(view, block);
        }
        if let Some(tab) = tab {
            own.show_tab(view, tab);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::round;

    #[test]
    fn it_goes_round_the_end() {
        assert_eq!(round(0, 1, 3), Some(1));
        assert_eq!(round(2, 1, 3), Some(0));
        assert_eq!(round(0, -1, 3), Some(2));
        assert_eq!(round(0, 1, 0), None);
    }
}
