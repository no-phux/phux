//! Every step of the model in `blood/model/pump.blood`, done to the real table.
//! The model says what can be seen after each; this knows no rule itself.

use std::error::Error;
use std::sync::atomic::Ordering;

use phux_core::ids::ResourceId;
use tokio::task::JoinHandle;

use super::*;
use crate::model_walk::{Real, Step, walk_all};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const CLIENT: ClientId = ClientId(1);

/// A source as its caller has it, with an output task that ends when told.
struct Source {
    id: BootstrapId,
    cancel: CancellationToken,
    publication: CancellationToken,
    source_done: CancellationToken,
    fence: LastValidAttachSequence,
    prior: Option<(BootstrapId, LastValidAttachSequence)>,
    task: Option<(JoinHandle<()>, CancellationToken, CancellationToken)>,
}

struct Play {
    table: ResourceTable,
    terminal: ResourceId,
    sources: Vec<Source>,
}

impl Real for Play {
    fn start() -> Tested<Self> {
        Ok(Self {
            table: ResourceTable::default(),
            terminal: ResourceId::default(),
            sources: Vec::new(),
        })
    }

    async fn act(&mut self, step: &Step) -> Tested<bool> {
        let is_done = self.does(step)?;
        // What was told to end gets to do it.
        tokio::task::yield_now().await;
        Ok(is_done)
    }

    fn seen(&mut self) -> Tested<String> {
        let mut out = self.slot()?;
        for source in &self.sources {
            let table = &mut self.table;
            let (terminal, fence) = (self.terminal, &source.fence);
            let is_current = table.pump_is_current(CLIENT, terminal, fence);
            let flags = u8::from(is_current)
                + 2 * u8::from(source.cancel.is_cancelled())
                + 4 * u8::from(source.publication.is_cancelled())
                + 8 * u8::from(table.source_has_emitter(CLIENT, terminal, fence));
            let ready = if !is_current {
                'n'
            } else if table.retiring_pump(CLIENT, terminal, fence).is_some() {
                'w'
            } else {
                'y'
            };
            let task = match &source.task {
                None => "-",
                Some((_, done, _)) if done.is_cancelled() => "e",
                Some((task, _, drain)) => match (task.is_finished(), drain.is_cancelled()) {
                    (false, false) => "r",
                    (false, true) => "rd",
                    (true, false) => "t",
                    (true, true) => "td",
                },
            };
            out.push_str(&format!(",{flags}{ready}{task}"));
        }
        Ok(out)
    }
}

impl Play {
    fn does(&mut self, step: &Step) -> Tested<bool> {
        let terminal = self.terminal;
        match step.act {
            'A' => self.admit()?,
            'C' => self.table.cancel_pump(CLIENT, terminal),
            'D' => return Ok(!self.table.begin_output_drain(terminal).is_empty()),
            'F' => drop(self.table.forget_resource(terminal)),
            'L' => self.table.cancel_pumps_for_client(CLIENT),
            // It only looks, and what it sees is compared after every step.
            'B' => {}
            'S' => return Ok(self.spawn(step.at)),
            'P' => return Ok(self.publish(step.at)),
            'E' => {
                let source = &self.sources[step.at];
                let (_, done, _) = source.task.as_ref().ok_or("no task to end")?;
                done.cancel();
                source.source_done.cancel();
            }
            'G' => {
                let source = &self.sources[step.at];
                let prior = source.prior.as_ref();
                let prior = prior.map(|(id, seq)| (*id, seq.load(Ordering::Acquire)));
                self.table
                    .withdraw_pump(CLIENT, terminal, &source.fence, prior);
            }
            other => return Err(format!("no step is called {other}").into()),
        }
        Ok(true)
    }

    fn admit(&mut self) -> Tested {
        let id = self.table.next_bootstrap_id(CLIENT).ok_or("no id left")?;
        let publication = CancellationToken::new();
        let (cancel, source_done, fence, prior) = self.table.reserve_pump(
            CLIENT,
            self.terminal,
            id,
            CancellationToken::new(),
            Some(publication.clone()),
        );
        self.sources.push(Source {
            id,
            cancel,
            publication,
            source_done,
            fence,
            prior,
            task: None,
        });
        Ok(())
    }

    fn spawn(&mut self, at: usize) -> bool {
        let source = &mut self.sources[at];
        let (done, drain) = (CancellationToken::new(), CancellationToken::new());
        let task = tokio::spawn(std::future::pending());
        let fence = &source.fence;
        let prepared = self
            .table
            .prepare_output_task(CLIENT, self.terminal, fence, Some(&drain));
        let tracked = self.table.track_reserved_output(
            CLIENT,
            self.terminal,
            fence,
            task.abort_handle(),
            done.clone(),
            Some(drain.clone()),
        );
        assert_eq!(prepared.is_some(), tracked);
        if tracked {
            source.task = Some((task, done, drain));
        }
        tracked
    }

    /// Like `StreamReservation::published`: a source without a task is done.
    fn publish(&mut self, at: usize) -> bool {
        let source = &self.sources[at];
        let (terminal, fence) = (self.terminal, &source.fence);
        let done = self.table.publish_pump(CLIENT, terminal, fence);
        if done && !self.table.source_has_emitter(CLIENT, terminal, fence) {
            source.source_done.cancel();
        }
        done
    }

    fn slot(&self) -> Tested<String> {
        let Some(holder) = self.table.pumps.get(&(CLIENT, self.terminal)) else {
            return Ok("-".to_owned());
        };
        let at = self
            .sources
            .iter()
            .position(|source| source.id == holder.bootstrap_id);
        let at = at.ok_or("a source nobody admitted")?;
        let fence = &self.sources[at].fence;
        let holds = self.table.pump_matches(CLIENT, self.terminal, fence);
        Ok(if holds {
            at.to_string()
        } else {
            format!("r{at}")
        })
    }
}

#[tokio::test]
async fn the_table_does_every_step_as_the_model_says() -> Tested {
    walk_all::<Play>(include_str!("../pumps.graph")).await
}
