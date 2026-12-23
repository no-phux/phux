//! The 1.x command for one step, on what is known now.

use phux_core::block::{BlockKey, CloseTarget, RunId};
use phux_core::{OperationId, SessionKey};
use phux_protocol::ids::{self as wire, ArrangementKey, ResourceKind, Revision};
use phux_protocol::wire::frame::{Command, LiveTarget, MoveItem, OrgFilter, TerminateMode};

use super::Compat1;
use super::answer::{no, no_block, not_found, not_here};
use super::edit::Edit;
use super::going::What;
use super::keys::{
    derived, resource_key, session_key, wire_operation, wire_revision, wire_session,
};
use super::plan::Step;
use super::tabs::{Group, Layout};
use crate::blocks::outcome::Refused;

/// The next thing to do for a request.
pub(super) enum Next {
    Send(Box<(Command, What)>),
    /// It is so already.
    Skip,
}

impl Next {
    fn send(command: Command, what: What) -> Self {
        Self::Send(Box::new((command, what)))
    }
}

impl Compat1 {
    /// The command for a step, on what is known now.
    pub(super) fn command(&self, step: &Step, id: OperationId) -> Result<Next, Box<Refused>> {
        let operation = wire_operation(id).ok_or_else(|| no("invalid", "an id of zeros"))?;
        let command = match step {
            Step::Edit(session, edit) => return self.save(*session, edit, step, id),
            Step::Read(filter) => return Ok(Next::send(list(*filter), What::Read(Some(*filter)))),
            Step::Move(blocks, to) => {
                let Some(items) = self.moving(blocks, *to)? else {
                    return Ok(Next::Skip);
                };
                Command::ResourceMoveMany {
                    operation,
                    items,
                    to: session_or_gone(*to)?,
                    to_expected: self.session_revision(*to)?,
                }
            }
            Step::Lock(tab, locked) => {
                let in_session = self.tab(*tab)?;
                let layout = self.layout(in_session).ok_or_else(not_here)?;
                let at = layout.find(*tab).ok_or_else(|| not_found("no such tab"))?;
                Command::ArrangementLock {
                    operation,
                    arrangement: self.arrangement_of(in_session)?,
                    group: layout.groups[at].id,
                    locked: *locked,
                }
            }
            Step::Undo(original) => {
                let mut kept = self.receipts.iter();
                let kept = kept.find(|receipt| receipt.operation == *original);
                let kept = kept.ok_or_else(|| {
                    no("nothing_to_undo", "this client no longer knows what it did")
                })?;
                Command::OrganizationUndo {
                    operation,
                    undo: kept.command,
                    expected: kept.revisions.clone(),
                }
            }
            Step::Create(_) | Step::Name(..) | Step::RunAgain(..) | Step::Remove(_) => {
                block_command(step, operation)?
            }
            Step::Stop(block, run, mode) => self.stop(*block, *run, *mode, operation)?,
            Step::Close(_) | Step::CloseOne(_) | Step::Hold(_) | Step::Reopen(_) => {
                self.close_command(step, operation)?
            }
            _ => session_command(step, operation)?,
        };
        Ok(Next::send(command, What::Step(step.clone())))
    }

    fn stop(
        &self,
        block: BlockKey,
        run: RunId,
        mode: TerminateMode,
        operation: wire::OperationId,
    ) -> Result<Command, Box<Refused>> {
        let old = self.resources.get(&block).ok_or_else(|| no_block(block))?;
        let stale = || no("not_the_current_run", "that run is over");
        let activation = self.activation(block, run).ok_or_else(stale)?;
        let instance = old.activation.as_ref().map(|run| run.instance);
        let instance = instance.ok_or_else(stale)?;
        Ok(if old.kind == ResourceKind::Process {
            Command::ProcessStop {
                operation,
                resource: old.key,
                activation,
                instance,
            }
        } else {
            Command::ResourceTerminate {
                operation,
                target: LiveTarget {
                    resource: old.live.clone().ok_or_else(stale)?,
                    instance,
                    activation,
                },
                mode,
            }
        })
    }

    fn close_command(
        &self,
        step: &Step,
        operation: wire::OperationId,
    ) -> Result<Command, Box<Refused>> {
        Ok(match step {
            Step::Close(panes) if self.closes_tabs() => {
                Command::CloseTabResources { ids: panes.clone() }
            }
            Step::Close(panes) => Command::KillResources {
                ids: panes.clone(),
                operation_id: self.keys_kills().then_some(operation),
            },
            Step::CloseOne(pane) => Command::KillResource {
                terminal_id: pane.clone(),
                operation_id: self.keys_kills().then_some(operation),
            },
            Step::Hold(hold) => Command::HoldClose {
                ids: hold.panes.iter().map(|(_, pane)| pane.clone()).collect(),
                grace_ms: hold.grace_ms,
                end_session: matches!(hold.target, CloseTarget::Session(_)),
            },
            Step::Reopen(None) => Command::ReopenClosed { ids: Vec::new() },
            Step::Reopen(Some(close)) => {
                let mut held = self.held.iter();
                let held = held.find(|held| held.is(*close));
                let gone = || not_found("that close landed, or was undone");
                let ids = held.ok_or_else(gone)?.panes.clone();
                Command::ReopenClosed { ids }
            }
            _ => return Err(not_here()),
        })
    }

    /// Make a change to the tabs on the arrangement as it is known now.
    fn save(
        &self,
        session: SessionKey,
        edit: &Edit,
        step: &Step,
        id: OperationId,
    ) -> Result<Next, Box<Refused>> {
        let key = self.arrangement_of(session)?;
        let Some(old) = self.arrangements.get(&key) else {
            return Ok(Next::send(get(key), What::Read(None)));
        };
        let mut layout = Layout::read(session, &old.document);
        let mut edit = edit.clone();
        if let Edit::Bring { layout, .. } = &mut edit {
            let here = layout.retain(|block| self.resources.contains_key(&block));
            *layout = here.ok_or_else(|| not_found("none of that is here any more"))?;
        }
        let group = derived("group", &[id.as_bytes()]);
        let seen = self.layout(session).ok_or_else(not_here)?;
        let shown = |group: &Group| self.seen(&seen, group).is_some();
        let made = layout.edit(&edit, group, &shown)?;
        let document = layout.write().ok_or_else(not_here)?;
        if document == old.document {
            return Ok(Next::Skip);
        }
        let server = self.server.as_ref().ok_or_else(not_here)?;
        let command = Command::replace_arrangement(
            wire_operation(id).ok_or_else(not_here)?,
            key,
            old.revision,
            document.clone(),
            server.ext,
        );
        let what = What::Saved {
            step: step.clone(),
            session,
            key,
            document,
            made,
        };
        Ok(Next::send(command, what))
    }

    fn arrangement_of(&self, session: SessionKey) -> Result<ArrangementKey, Box<Refused>> {
        let old = self.sessions.get(&session);
        let old = old.ok_or_else(|| not_found("that session is gone"))?;
        old.arrangement.ok_or_else(not_here)
    }

    fn session_revision(&self, session: SessionKey) -> Result<Revision, Box<Refused>> {
        let old = self.sessions.get(&session);
        let old = old.ok_or_else(|| not_found("that session is gone"))?;
        Ok(old.revision)
    }

    /// The blocks that are not there yet. `None`: all of them are.
    fn moving(
        &self,
        blocks: &[BlockKey],
        to: SessionKey,
    ) -> Result<Option<Vec<MoveItem>>, Box<Refused>> {
        let mut items = Vec::new();
        for block in blocks {
            // One that is gone meanwhile has nothing to move.
            let Some(old) = self.resources.get(block) else {
                continue;
            };
            let from = session_key(old.session);
            if from != to {
                items.push(MoveItem {
                    resource: old.key,
                    from: old.session,
                    from_expected: self.session_revision(from)?,
                });
            }
        }
        Ok(Some(items).filter(|items| !items.is_empty()))
    }
}

/// About a whole session.
fn session_command(step: &Step, operation: wire::OperationId) -> Result<Command, Box<Refused>> {
    let session = session_or_gone;
    Ok(match step {
        Step::Session {
            name,
            lifetime,
            attrs,
            launch,
            ensure,
        } => {
            let (name, lifetime) = (name.clone(), *lifetime);
            let (attrs, launch) = (attrs.clone(), launch.clone());
            if *ensure {
                Command::SessionEnsure {
                    operation,
                    name,
                    lifetime,
                    attrs,
                    launch,
                }
            } else {
                Command::SessionCreate {
                    operation,
                    name,
                    lifetime,
                    attrs,
                    launch,
                }
            }
        }
        Step::Rename(key, name) => Command::SessionRename {
            operation,
            session: session(*key)?,
            name: name.clone(),
        },
        Step::Lifetime(key, lifetime) => Command::SessionSetLifetime {
            operation,
            session: session(*key)?,
            lifetime: *lifetime,
        },
        Step::Project(key, project) => Command::SessionSetProject {
            operation,
            session: session(*key)?,
            project: project.clone(),
        },
        Step::Accept(key, seen) => Command::InboxResolve {
            operation,
            session: session(*key)?,
            expected: wire_revision(*seen),
        },
        Step::EndSession(key) => Command::SessionKill {
            operation,
            session: session(*key)?,
        },
        Step::DropSession(key) => Command::SessionDelete {
            operation,
            session: session(*key)?,
        },
        _ => return Err(not_here()),
    })
}

/// About one block, by its record.
fn block_command(step: &Step, operation: wire::OperationId) -> Result<Command, Box<Refused>> {
    let session = session_or_gone;
    let resource = |key| resource_key(key).ok_or_else(|| no_block(key));
    Ok(match step {
        Step::Create(new) => Command::ResourceCreate {
            operation,
            session: session(new.session)?,
            kind: new.kind,
            launch: Some(Box::new(new.launch.clone())),
            name: new.name.clone(),
            on_exit: new.on_exit,
            launch_mode: new.mode,
            placement: new.placement.clone().map(Box::new),
            retain_secs: None,
        },
        Step::Name(block, name) => Command::ResourceRename {
            operation,
            resource: resource(*block)?,
            name: name.clone(),
        },
        Step::RunAgain(block, seen) => Command::ResourceRelaunch {
            operation,
            resource: resource(*block)?,
            expected: wire_revision(*seen),
        },
        Step::Remove(block) => Command::ResourceRemove {
            operation,
            resource: resource(*block)?,
        },
        _ => return Err(not_here()),
    })
}

fn session_or_gone(key: SessionKey) -> Result<wire::SessionKey, Box<Refused>> {
    wire_session(key).ok_or_else(|| not_found("that session is gone"))
}

pub(super) const fn get(arrangement: ArrangementKey) -> Command {
    Command::ArrangementGet { arrangement }
}

pub(super) const fn list(filter: OrgFilter) -> Command {
    Command::GetOrganization {
        filter,
        page_size: 0,
        cursor: None,
    }
}
