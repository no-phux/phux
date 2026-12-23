//! Sizes and input reach the actor by different ways, and the program must see
//! them in the order they were asked for.

use super::*;
use crate::actor::INPUT_CREDITS;
use crate::actor::run_loop::ResyncDebounce;
use phux_terminal_api::actor::Turn;

type Failed = Box<dyn std::error::Error>;

/// An actor that does not run yet, so everything waits for it.
struct Waiting {
    bundle: Box<TerminalActorBundle>,
    master: SharedMaster,
}

impl Waiting {
    fn new() -> Result<Self, Failed> {
        let cmd = CommandBuilder::new("/bin/cat");
        let bundle = Box::new(TerminalActor::new_with_command(cmd, 80, 24)?);
        let master =
            std::sync::Arc::clone(&bundle.actor.process.pty.as_ref().ok_or("a pty")?.master);
        Ok(Self { bundle, master })
    }

    fn types(&self) -> Result<(), Failed> {
        let input = &self.bundle.handle.terminal()?.ordered_input;
        let credit = input.credits().try_take().ok_or("a credit")?;
        let request = EncodedInputRequest::legacy(b"typed\n".to_vec()).with_credit(credit);
        input.submit(request)?;
        Ok(())
    }

    /// What the actor does when it wakes up to input, before anything else:
    /// input comes first in its loop.
    fn wakes(&mut self) -> Result<bool, Failed> {
        let mut resync = ResyncDebounce::idle();
        let mut deadline = std::pin::pin!(tokio::time::sleep(std::time::Duration::ZERO));
        let actor = &mut self.bundle.actor;
        let request = actor.process.encoded_input_rx.try_recv()?;
        actor.service_encoded_input_batch(request, &mut resync, deadline.as_mut());
        Ok(resync.is_owed())
    }

    fn size(&self) -> (u16, u16) {
        let (cols, rows, ..) = winsize(&self.master);
        (cols, rows)
    }

    async fn stops(self) {
        let token = self.bundle.token.clone();
        let join = tokio::task::spawn_local(self.bundle.actor.run());
        stop(&token, join).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_size_is_there_before_the_keys_that_came_after_it() -> Result<(), Failed> {
    on_local!(async {
        let mut actor = Waiting::new()?;
        resize(&actor.bundle.handle, grid_resize(100, 40)).await;
        actor.types()?;
        // What a new size owes everyone who looks is owed all the same.
        assert!(actor.wakes()?);
        assert_eq!(actor.size(), (100, 40));
        actor.stops().await;
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn keys_that_came_first_see_the_old_size() -> Result<(), Failed> {
    on_local!(async {
        let mut actor = Waiting::new()?;
        actor.types()?;
        resize(&actor.bundle.handle, grid_resize(100, 40)).await;
        assert!(!actor.wakes()?);
        assert_eq!(actor.size(), (80, 24));
        // The size is next, and needs no more keys.
        let master = std::sync::Arc::clone(&actor.master);
        let token = actor.bundle.token.clone();
        let join = tokio::task::spawn_local(actor.bundle.actor.run());
        let (cell_w, cell_h) = DEFAULT_CELL_PX;
        wait_for_winsize(&master, (100, 40, 100 * cell_w, 40 * cell_h)).await;
        stop(&token, join).await;
        Ok(())
    })
    .await
}

/// Someone drags the edge of a window. All that waits is the newest size, so
/// a key waits for one reflow and no more.
#[tokio::test(flavor = "current_thread")]
async fn many_sizes_do_not_hold_up_a_key() -> Result<(), Failed> {
    on_local!(async {
        let mut actor = Waiting::new()?;
        for cols in 81..=1080 {
            resize(&actor.bundle.handle, grid_resize(cols, 40)).await;
        }
        actor.types()?;
        assert!(actor.wakes()?);
        assert_eq!(actor.size(), (1080, 40));
        assert!(
            actor
                .bundle
                .actor
                .resize_rx
                .take_geometry_before(Turn::now())
                .is_none()
        );
        actor.stops().await;
        Ok(())
    })
    .await
}

/// Input comes first in the loop, and as much of it as a pane takes is
/// waiting. The size does not wait for its end.
#[tokio::test(flavor = "current_thread")]
async fn many_keys_do_not_hold_up_a_size() -> Result<(), Failed> {
    on_local!(async {
        let mut actor = Waiting::new()?;
        actor.types()?;
        resize(&actor.bundle.handle, grid_resize(100, 40)).await;
        for _ in 1..INPUT_CREDITS {
            actor.types()?;
        }
        actor.wakes()?;
        assert_eq!(actor.size(), (100, 40));
        assert!(!actor.bundle.actor.process.encoded_input_rx.is_empty());
        actor.stops().await;
        Ok(())
    })
    .await
}
