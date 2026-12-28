//! `phux mission import`: the tasks of phux 1.x, each once.

use std::process::ExitCode;

use phux_resource::now_unix_ms;
use phux_work::OldTask;

use super::super::{Done, EXIT_FAILURE, Refusal, Server, codes};
use super::record::{Finished, Mission, Task};

/// The old store stays as it is.
pub(super) async fn import(mut server: Server, mut mission: Mission, repo: Option<&str>) -> Done {
    let store = phux_work::store_path(&phux_config::instance::state_dir());
    let old = phux_work::old_tasks(&store).map_err(|why| {
        let message = format!("the tasks of phux 1.x could not be read: {why}");
        let remedy = format!("they are in {}, which was not changed", store.display());
        Refusal::new(codes::MISSION_STORE, message, remedy, EXIT_FAILURE)
    })?;
    let mut meant: Vec<_> = old
        .iter()
        .filter(|one| repo.is_none_or(|repo| one.repo == repo))
        .collect();
    // What is left to do comes first, should there be no room for all.
    meant.sort_by_key(|one| one.archived || one.state == "done");
    let mut came = 0_usize;
    for one in &meant {
        match server.bring_task(&mut mission, &brought(one)).await {
            Ok(is_new) => came += usize::from(is_new),
            Err(mut why) => {
                let all = meant.len();
                why.err.message = format!(
                    "{came} of {all} tasks came now, then: {}. The next import goes on there",
                    why.err.message
                );
                return Err(why);
            }
        }
    }
    if server.json {
        return super::show::show(&mut server, Some(mission.at)).await;
    }
    match came {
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
        let at = now_unix_ms();
        task.done = Some(Finished {
            at,
            note,
            by: None,
            principal: None,
            proof: None,
        });
    }
    task
}
