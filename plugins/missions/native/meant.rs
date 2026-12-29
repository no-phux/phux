//! Which mission and which task is meant when nobody names it.

use phux_client::blocks::{LinkError, same};

use super::super::{EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use super::record::{Mission, Task, no_task};
use crate::output::quoted;

pub(super) fn found(mission: &Mission, number: u32) -> Result<&Task, Refusal> {
    let mut tasks = mission.tasks.iter();
    let task = tasks.find(|(one, _)| *one == number);
    task.map(|(_, task)| task).ok_or_else(|| no_task(number))
}

impl Server {
    /// `@7`, when this is typed in a block.
    pub(super) async fn own_at(&mut self) -> Result<Option<String>, Refusal> {
        let own = self.own_block().await?;
        Ok(own.map(|own| format!("@{}", own.alias.0)))
    }

    /// All missions of this computer that this one may read.
    pub(super) async fn missions(&mut self) -> Result<Vec<Mission>, Refusal> {
        let host = self.host().await?;
        let mut missions = Vec::new();
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            let session = &line.session;
            match self.mission_at(session.key, &session.name).await {
                Ok(mission) => missions.extend(mission),
                // One may see that a session is there and no more.
                Err(why) if why.err.code == codes::PERMISSION_DENIED => {}
                Err(why) => return Err(why),
            }
        }
        Ok(missions)
    }

    /// The mission that is meant: of the named session, else of the one that
    /// this is typed in, else the one whose task this block does, else the
    /// only one.
    pub(super) async fn mission(&mut self, named: Option<&str>) -> Result<Mission, Refusal> {
        if let Some(name) = named {
            let session = self.known_session(name).await?.session.key;
            let mission = self.mission_at(session, name).await?;
            return mission.ok_or_else(|| {
                let message = format!("the session {} has no mission", quoted(name));
                let remedy = "`phux mission new GOAL -s SESSION` gives it one";
                Refusal::new(codes::MISSION_NOT_FOUND, message, remedy, EXIT_FAILURE)
            });
        }
        let own = self.own_block().await?;
        let mut missions = self.missions().await?;
        if let Some(own) = &own {
            let does = |mission: &Mission| {
                let mut tasks = mission.tasks.iter();
                tasks.any(|(_, task)| task.is_open() && task.block == Some(own.block))
            };
            let here = missions.iter().position(|one| one.at == own.session);
            if let Some(at) = here.or_else(|| missions.iter().position(does)) {
                return Ok(missions.swap_remove(at));
            }
        }
        match missions.len() {
            1 => Ok(missions.swap_remove(0)),
            0 => Err(Refusal::new(
                codes::MISSION_NOT_FOUND,
                "there is no mission yet",
                "`phux mission new GOAL` gives a session a goal",
                EXIT_FAILURE,
            )),
            _ => {
                let each = missions.iter().map(|one| quoted(&one.session));
                let all = each.collect::<Vec<_>>().join(", ");
                let message = format!("there are several missions: {all}");
                let remedy = "say which with `-s SESSION`";
                let code = codes::AMBIGUOUS_TARGET;
                Err(Refusal::new(code, message, remedy, EXIT_USAGE))
            }
        }
    }

    /// The task that is meant: the one with this number, else the one that
    /// this block does.
    pub(super) async fn task(
        &mut self,
        mission: &Mission,
        number: Option<u32>,
    ) -> Result<u32, Refusal> {
        if let Some(number) = number {
            return found(mission, number).map(|_| number);
        }
        let own = self.own_block().await?.map(|own| own.block);
        if own.is_none() {
            return Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                "this is typed in no block, so say which task you mean",
                "`phux mission` lists them; `show N` or `-t N` names one",
                EXIT_USAGE,
            ));
        }
        let mut mine = mission
            .tasks
            .iter()
            .filter(|(_, task)| task.is_open() && task.block == own);
        match (mine.next(), mine.next()) {
            (Some((number, _)), None) => Ok(*number),
            (None, _) => Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                "no open task is done by this block, so say which you mean",
                "`show N` or `-t N` names one; `phux mission take N` gives it to this block",
                EXIT_USAGE,
            )),
            (Some((one, _)), Some((other, _))) => Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                format!("this block does the tasks {one} and {other}, and maybe more"),
                "`show N` or `-t N` names one",
                EXIT_USAGE,
            )),
        }
    }

    /// What killing a session takes with it besides its blocks: its open
    /// tasks, by number and title.
    pub(in crate::commands::verbs) async fn open_tasks(
        &mut self,
        session: phux_core::SessionKey,
    ) -> Result<Vec<String>, Refusal> {
        let at = same(&session).map_err(LinkError::from)?;
        let mission = self.mission_at(at, "").await?;
        let tasks = mission.into_iter().flat_map(|mission| mission.tasks);
        let open = tasks.filter(|(_, task)| task.is_open());
        Ok(open
            .map(|(number, task)| format!("{number} {}", quoted(&task.title)))
            .collect())
    }
}
