//! `phux mission import`: the tasks of phux 1.x, each once.

use std::process::ExitCode;

use phux_resource::now_unix_ms;
use phux_work::OldTask;

use super::super::{Done, EXIT_FAILURE, Refusal, Two, codes};
use super::record::{Finished, Mission, Task};

/// The old store stays as it is.
pub(super) async fn import(mut two: Two, mission: Mission, repo: Option<&str>) -> Done {
    let store = phux_work::store_path(&phux_config::instance::state_dir());
    let old = phux_work::old_tasks(&store).map_err(|why| {
        let message = format!("the tasks of phux 1.x could not be read: {why}");
        let remedy = format!("they are in {}, which was not changed", store.display());
        Refusal::new(codes::MISSION_STORE, message, remedy, EXIT_FAILURE)
    })?;
    let is_here = |one: &OldTask| {
        let mut tasks = mission.tasks.iter();
        tasks.any(|(_, task)| task.old.as_ref() == Some(&one.alias))
    };
    let is_meant = |one: &&OldTask| repo.is_none_or(|repo| one.repo == repo) && !is_here(one);
    let mut numbers = Vec::new();
    for one in old.iter().filter(is_meant) {
        numbers.push(two.add_task(&mission, &brought(one)).await?);
    }
    if two.json {
        return super::show(&mut two, Some(mission.at)).await;
    }
    match numbers.len() {
        0 => outln!("No task of phux 1.x is left to bring."),
        1 => outln!("Brought 1 task of phux 1.x."),
        many => outln!("Brought {many} tasks of phux 1.x."),
    }
    Ok(ExitCode::SUCCESS)
}

fn brought(old: &OldTask) -> Task {
    let mut task = Task {
        title: old.title.clone(),
        brief: old.description.clone(),
        old: Some(old.alias.clone()),
        dropped: old.archived.then(now_unix_ms),
        ..Task::default()
    };
    let (alias, state, at) = (&old.alias, &old.state, &old.updated_at);
    task.say(
        None,
        format!("was {alias} in phux 1.x: {state}, last changed {at}"),
    );
    if old.state == "done" {
        let note = Some("done in phux 1.x".to_owned());
        let (at, proof) = (now_unix_ms(), None);
        task.done = Some(Finished { at, note, proof });
    }
    task
}
