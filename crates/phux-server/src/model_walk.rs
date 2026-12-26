//! Does every step of a model in `blood/model` to the real thing, and holds
//! what can be seen after each against what the model says.
//!
//! A line of the graph is a state, counted from 0: what can be seen of it,
//! then every step from it as LETTER[NUMBER]:STATE, a small letter if the real
//! thing refuses.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt::Write as _;

pub(crate) struct Step {
    pub act: char,
    pub at: usize,
    is_done: bool,
    to: usize,
}

struct State<'a> {
    seen: &'a str,
    steps: Vec<Step>,
}

/// The real thing, driven by the steps of a model.
pub(crate) trait Real {
    /// Go back to where the model begins.
    fn start(&mut self) -> Result<(), Box<dyn Error>>;

    /// Do a step, and say whether it was let.
    async fn act(&mut self, step: &Step) -> Result<bool, Box<dyn Error>>;

    /// In the words that the model uses.
    fn seen(&mut self) -> Result<String, Box<dyn Error>>;
}

fn step(word: &str) -> Option<Step> {
    let (name, to) = word.split_once(':')?;
    let act = name.chars().next()?;
    Some(Step {
        act: act.to_ascii_uppercase(),
        at: name[1..].parse().unwrap_or_default(),
        is_done: act.is_ascii_uppercase(),
        to: to.parse().ok()?,
    })
}

fn state(line: &str) -> Option<State<'_>> {
    let mut words = line.split(' ');
    let seen = words.next()?;
    let steps = words.map(step).collect::<Option<_>>()?;
    Some(State { seen, steps })
}

/// The shortest way to every state, as the step that leads to it.
fn ways(graph: &[State<'_>]) -> Vec<Option<(usize, usize)>> {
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

pub(crate) async fn walk_all(real: &mut impl Real, graph: &str) -> Result<(), Box<dyn Error>> {
    let lines = graph.lines().filter(|line| !line.starts_with('#'));
    let graph: Option<Vec<_>> = lines.map(state).collect();
    let graph = graph.ok_or("no graph of a model")?;
    let ways = ways(&graph);
    let mut left: Vec<usize> = graph.iter().map(|state| state.steps.len()).collect();
    for start in 0..graph.len() {
        while left[start] > 0 {
            let mut path = Vec::new();
            let mut at = start;
            while let Some((from, step)) = ways[at] {
                path.push(step);
                at = from;
            }
            walk(real, &graph, path, &mut left).await?;
        }
    }
    Ok(())
}

/// Go along `path`, last first, and on from there as long as there is a step
/// nobody did.
async fn walk(
    real: &mut impl Real,
    graph: &[State<'_>],
    mut path: Vec<usize>,
    left: &mut [usize],
) -> Result<(), Box<dyn Error>> {
    real.start()?;
    let mut tale = String::new();
    let mut at = 0;
    loop {
        let next = match path.pop() {
            Some(step) => step,
            None if left[at] == 0 => return Ok(()),
            None => {
                left[at] -= 1;
                left[at]
            }
        };
        let step = &graph[at].steps[next];
        write!(tale, " {}{}", step.act, step.at)?;
        let is_done = real.act(step).await;
        let is_done = is_done.map_err(|error| format!("after{tale}: {error}"))?;
        assert_eq!(is_done, step.is_done, "after{tale}");
        at = step.to;
        assert_eq!(real.seen()?, graph[at].seen, "after{tale}");
    }
}
