//! Doing what a key or a chosen command does.

use phux_protocol::input::InputEvent;

use super::Left;
use super::acts::{Called, Does};
use super::face::{Face, Fault};
use super::pane::Pane;
use crate::attach::input_dispatch::args::scroll_lines;

impl Face {
    /// Do what `event` or a command chosen with it does.
    pub(super) async fn run(
        &mut self,
        does: Does,
        event: InputEvent,
    ) -> Result<Option<Left>, Fault> {
        match (does, self.focus) {
            (Does::Nothing, _) | (_, None) => {}
            (Does::Detach, _) if self.away.is_some() => return Ok(Some(Left::Away)),
            (Does::Detach, _) => return Ok(Some(Left::Detached)),
            (Does::Type, Some(focus)) => self.type_in(focus, event).await?,
            (Does::Scroll(how), Some(focus)) => {
                let seen = self.panes.get(&focus).and_then(Pane::seen);
                let rows = seen.map_or(1, |seen| seen.extent().1);
                self.scroll(focus, scroll_lines(&how, rows)).await?;
            }
            (Does::Copy, Some(focus)) => self.copy_with_keys(focus),
            (Does::Commands, Some(_)) => self.show_commands(),
            (Does::Go(to), Some(_)) => self.go(to).await?,
            (Does::Split(side), Some(_)) => self.split(side).await?,
            (Does::NewTab, Some(_)) => self.new_tab().await?,
            (Does::Resize(side, cells), Some(_)) => {
                self.resize(side, cells).await?;
                self.settle().await?;
            }
            (Does::MoveTab(to), Some(_)) => self.move_tab(to).await?,
            (Does::Close(what), Some(_)) => self.ask_to_close(what),
            (Does::Rename(Called::Tab, name), Some(_)) => self.rename_tab(name).await?,
            (Does::Rename(Called::Session, name), Some(_)) => self.rename_session(name).await?,
            (Does::NotYet(what), Some(_)) => {
                self.say(format!("This terminal UI has no {what} yet."));
            }
            (Does::Look(to), Some(_)) => {
                self.look(to);
                if !self.settle().await? {
                    return Ok(Some(Left::Empty));
                }
            }
        }
        Ok(None)
    }
}
