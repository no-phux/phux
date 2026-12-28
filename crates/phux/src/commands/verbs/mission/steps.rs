//! What becomes of a task, the same whether it is typed or pressed on the board.

use phux_protocol::v2 as wire;
use phux_resource::now_unix_ms;
use sha2::{Digest as _, Sha256};

use super::super::{EXIT_FAILURE, Refusal, codes};
use super::record::{Finished, Person, Taken, Task};

/// Refuse a task that nobody can begin.
pub(super) fn is_to_do(number: u32, task: &Task) -> Result<(), Refusal> {
    if task.is_open() {
        return Ok(());
    }
    let was = if task.done.is_some() {
        "done"
    } else {
        "dropped"
    };
    let message = format!("task {number} is {was}");
    let remedy = format!("`phux mission reopen {number}` opens it again");
    let code = codes::MISSION_NOT_STARTABLE;
    Err(Refusal::new(code, message, remedy, EXIT_FAILURE))
}

impl Task {
    /// Names the words that its agent is told to follow.
    pub(super) fn print(&self) -> String {
        let title = Sha256::digest(&self.title);
        let brief = Sha256::digest(&self.brief);
        hex::encode(Sha256::digest([title, brief].concat()))
    }

    /// This block does it from now on.
    pub(super) fn is_done_by(&mut self, block: Option<wire::BlockRef>) {
        self.block = block;
        self.starting = None;
        self.taken = None;
    }

    /// A person does it from now on, in no block.
    pub(super) fn is_taken_by(&mut self, person: Person) {
        self.is_done_by(None);
        self.taken = Some(Taken {
            at: now_unix_ms(),
            by: person,
        });
    }

    pub(super) fn finish(&mut self, number: u32, done: Finished) -> Result<(), Refusal> {
        is_to_do(number, self)?;
        self.done = Some(done);
        Ok(())
    }

    /// Open it again. What was proved once stays to be read.
    pub(super) fn reopen(&mut self, by: Option<String>) {
        self.dropped = None;
        if let Some(done) = self.done.take() {
            // Finishing ended the person's claim. Reopening must not renew it.
            self.taken = None;
            self.say(by, format!("opened again; was done: {}", done.words()));
        }
    }
}
