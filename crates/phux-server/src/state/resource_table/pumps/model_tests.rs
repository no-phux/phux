//! Every step of the model in `blood/model/pump.blood`, done to the real table.
//! The model says what can be seen after each; this knows no rule itself.

use std::collections::VecDeque;

use phux_core::ids::ResourceId;
use tokio::task::JoinHandle;

use super::*;
use std::sync::atomic::Ordering;

const CLIENT: ClientId = ClientId(1);

struct Step {
    act: char,
    source: usize,
    /// Whether the table does it.
    done: bool,
    to: usize,
}

struct State {
    seen: String,
    steps: Vec<Step>,
}

fn graph() -> Vec<State> {
    let lines = include_str!("../pumps.graph").lines();
    let lines = lines.filter(|line| !line.starts_with('#'));
    lines
        .map(|line| {
            let mut words = line.split(' ');
            let seen = words.next().unwrap().to_owned();
            State {
                seen,
                steps: words.map(step).collect(),
            }
        })
        .collect()
}

fn step(word: &str) -> Step {
    let (name, to) = word.split_once(':').unwrap();
    let act = name.chars().next().unwrap();
    Step {
        act: act.to_ascii_uppercase(),
        source: name[1..].parse().unwrap_or_default(),
        done: act.is_ascii_uppercase(),
        to: to.parse().unwrap(),
    }
}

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

impl Play {
    fn new() -> Self {
        Self {
            table: ResourceTable::default(),
            terminal: ResourceId::default(),
            sources: Vec::new(),
        }
    }

    /// Do a step, and say whether the table let it.
    fn act(&mut self, step: &Step) -> bool {
        let terminal = self.terminal;
        match step.act {
            'A' => self.admit(),
            'C' => self.table.cancel_pump(CLIENT, terminal),
            'D' => return !self.table.begin_output_drain(terminal).is_empty(),
            'F' => drop(self.table.forget_resource(terminal)),
            'L' => self.table.cancel_pumps_for_client(CLIENT),
            // It only looks, and what it sees is compared after every step.
            'B' => {}
            'S' => return self.spawn(step.source),
            'P' => return self.publish(step.source),
            'E' => {
                let source = &self.sources[step.source];
                source.task.as_ref().unwrap().1.cancel();
                source.source_done.cancel();
            }
            'G' => {
                let source = &self.sources[step.source];
                let prior = source.prior.as_ref();
                let prior = prior.map(|(id, seq)| (*id, seq.load(Ordering::Acquire)));
                self.table
                    .withdraw_pump(CLIENT, terminal, &source.fence, prior);
            }
            other => panic!("no step is called {other}"),
        }
        true
    }

    fn admit(&mut self) {
        let id = self.table.next_bootstrap_id(CLIENT).unwrap();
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

    /// In the words of `seen` in `blood/model/pump_graph.blood`.
    fn seen(&mut self) -> String {
        let mut out = self.slot();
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
        out
    }

    fn slot(&self) -> String {
        let Some(holder) = self.table.pumps.get(&(CLIENT, self.terminal)) else {
            return "-".to_owned();
        };
        let at = self
            .sources
            .iter()
            .position(|source| source.id == holder.bootstrap_id);
        let at = at.unwrap();
        let fence = &self.sources[at].fence;
        if self.table.pump_matches(CLIENT, self.terminal, fence) {
            at.to_string()
        } else {
            format!("r{at}")
        }
    }
}

/// The shortest way to every state, as the step that leads to it.
fn ways(graph: &[State]) -> Vec<Option<(usize, usize)>> {
    let mut ways = vec![None; graph.len()];
    let mut next = VecDeque::from([0]);
    while let Some(from) = next.pop_front() {
        for (at, step) in graph[from].steps.iter().enumerate() {
            if step.to != 0 && ways[step.to].is_none() {
                ways[step.to] = Some((from, at));
                next.push_back(step.to);
            }
        }
    }
    ways
}

#[tokio::test]
async fn the_table_does_every_step_as_the_model_says() {
    let graph = graph();
    let ways = ways(&graph);
    let mut left: Vec<usize> = graph.iter().map(|state| state.steps.len()).collect();
    for start in 0..graph.len() {
        while left[start] > 0 {
            let mut path = Vec::new();
            let mut at = start;
            while let Some((from, step)) = ways[at] {
                path.push((from, step));
                at = from;
            }
            path.reverse();
            walk(&graph, path, &mut left).await;
        }
    }
}

/// Go along `path`, and on from there as long as there is a step nobody did.
async fn walk(graph: &[State], path: Vec<(usize, usize)>, left: &mut [usize]) {
    let mut play = Play::new();
    let mut tale = String::new();
    let mut path = path.into_iter();
    let mut at = 0;
    loop {
        let next = if let Some((_, step)) = path.next() {
            step
        } else if left[at] > 0 {
            left[at] -= 1;
            left[at]
        } else {
            return;
        };
        let step = &graph[at].steps[next];
        let done = play.act(step);
        // What was told to end gets to do it.
        tokio::task::yield_now().await;
        tale.push_str(&format!(" {}{}", step.act, step.source));
        assert_eq!(done, step.done, "after{tale}");
        at = step.to;
        assert_eq!(play.seen(), graph[at].seen, "after{tale}");
    }
}
