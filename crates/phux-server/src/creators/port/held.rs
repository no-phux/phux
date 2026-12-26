//! The runs a linked creator holds.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use phux_core::block::{BlockKey, CreatorGeneration, RunId};
use phux_resource::creator::{BlockIo, RunAt, Start, Started, Tag};

/// One run the creator holds.
#[derive(Debug)]
pub(super) struct Held {
    /// The registration it was given to. What names another was overtaken on
    /// its way.
    generation: CreatorGeneration,
    pub(super) started: Started,
    /// How it was started. Nothing it announced has that.
    pub(super) start: Option<Start>,
}

#[derive(Debug, Default)]
pub(super) struct Runs {
    held: RefCell<BTreeMap<(BlockKey, RunId), Held>>,
    /// Who looks at a run that is still being taken back. It is said once, so
    /// it may not be lost.
    early: RefCell<Vec<(RunAt, Tag, bool)>>,
}

impl Runs {
    pub(super) fn io(&self, at: RunAt) -> Option<Arc<dyn BlockIo>> {
        let runs = self.held.borrow();
        let held = runs.get(&(at.block, at.run));
        let held = held.filter(|held| held.generation == at.generation);
        held.map(|held| held.started.io.clone())
    }

    pub(super) fn hold(&self, at: RunAt, started: Started, start: Option<Start>) {
        let io = started.io.clone();
        let held = Held {
            generation: at.generation,
            started,
            start,
        };
        // A block has a new run only once the one before is over.
        let mut runs = self.held.borrow_mut();
        runs.retain(|(block, run), _| *block != at.block || *run >= at.run);
        runs.insert((at.block, at.run), held);
        drop(runs);
        let of_block = |(of, ..): &mut (RunAt, Tag, bool)| of.block == at.block;
        let early: Vec<_> = self.early.borrow_mut().extract_if(.., of_block).collect();
        for (_, output, watched) in early.iter().filter(|(of, ..)| *of == at) {
            io.watched(output, *watched);
        }
    }

    pub(super) fn watched(&self, at: RunAt, output: Tag, watched: bool) {
        match self.io(at) {
            Some(io) => io.watched(&output, watched),
            None => self.early.borrow_mut().push((at, output, watched)),
        }
    }

    pub(super) fn remove(&self, block: BlockKey, run: RunId) -> Option<Held> {
        self.early.borrow_mut().retain(|(of, ..)| of.block != block);
        self.held.borrow_mut().remove(&(block, run))
    }

    pub(super) fn let_go(&self, block: BlockKey) {
        self.early.borrow_mut().retain(|(of, ..)| of.block != block);
        self.held.borrow_mut().retain(|(of, _), _| *of != block);
    }

    pub(super) fn take(&self) -> BTreeMap<(BlockKey, RunId), Held> {
        self.held.take()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use phux_core::block::Opaque;
    use phux_resource::creator::{
        Answer, AnswerVerdict, Call, CallFailed, Gone, Input, InputVerdict, Local, OpenView,
        Refused, Size, Stop, ViewFailed, ViewStart,
    };

    use super::*;

    #[derive(Debug, Default)]
    struct Told(std::sync::Mutex<Vec<(String, bool)>>);

    impl BlockIo for Told {
        fn watched(&self, output: &Tag, watched: bool) {
            if let Ok(mut told) = self.0.lock() {
                told.push((output.to_string(), watched));
            }
        }

        fn input(&self, _: Input) -> Option<InputVerdict> {
            None
        }

        fn resize(&self, _: Size) -> Result<(), Refused> {
            Ok(())
        }

        fn stop(&self, _: Stop) {}

        fn closed(&self, _: Gone) {}

        fn call(&self, _: Call) -> Local<Result<Opaque, CallFailed>> {
            Box::pin(std::future::pending())
        }

        fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
            Box::pin(std::future::pending())
        }

        fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
            Box::pin(std::future::pending())
        }

        fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
            Box::pin(std::future::pending())
        }
    }

    /// Without this, who looks while a run is taken back sees nothing.
    #[test]
    fn a_run_that_is_still_taken_back_hears_who_looks() -> Result<(), Box<dyn Error>> {
        let at = RunAt {
            block: BlockKey::from_bytes([1; 16]),
            run: RunId(1),
            generation: CreatorGeneration(1),
        };
        let elsewhere = RunAt {
            block: BlockKey::from_bytes([2; 16]),
            ..at
        };
        let screen = Tag::new("screen")?;
        let (runs, told) = (Runs::default(), Arc::new(Told::default()));
        runs.watched(elsewhere, screen.clone(), true);
        runs.watched(at, screen.clone(), false);
        runs.watched(at, screen.clone(), true);
        let started = Started {
            io: told.clone(),
            fast: None,
            proc: None,
        };
        runs.hold(at, started, None);
        runs.watched(at, screen, false);
        let told = std::mem::take(&mut *told.0.lock().map_err(|_| "a panic")?);
        let told: Vec<_> = told.iter().map(|(name, on)| (name.as_str(), *on)).collect();
        assert_eq!(
            told,
            [("screen", false), ("screen", true), ("screen", false)]
        );
        Ok(())
    }
}
