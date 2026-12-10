//! Native Lua request intake, with fresh owner/scope admission before queuing.
use super::*;

impl super::super::SessionLoop {
    pub(in crate::attach::driver::loop_state) fn retire_lua(&mut self) {
        self.lua.owner.retire();
        self.lua.clear_requests();
        self.overlays.dismiss_expired();
    }

    pub(super) fn validate_lua_scope(&self, scope: &phux_lua::Scope) -> Result<(), ApiError> {
        let session = self
            .peers
            .sessions
            .iter()
            .find(|session| Some(session.id) == self.peers.focused_session);
        admission::validate(
            scope,
            &self.lua.owner,
            self.settings.catalog.generation,
            session,
            |pane| self.mirror.members.contains(pane) || self.mirror.panes.contains_key(pane),
        )
    }

    pub(super) fn accept_lua_request(
        &mut self,
        request: Request,
        notices: &mut Vec<Notice>,
    ) -> bool {
        match request {
            Request::Loaded(loaded) => {
                notices.extend(loaded.error.into_iter().map(lua_notice));
                notices.extend(
                    loaded
                        .diagnostics
                        .iter()
                        .filter(|diagnostic| diagnostic.level == Level::Error)
                        .map(|diagnostic| lua_notice(diagnostic.to_string())),
                );
            }
            Request::Log(Level::Error | Level::Warn, line) => notices.push(lua_notice(line)),
            Request::Log(_, line) => tracing::info!("lua: {line}"),
            Request::Done {
                name,
                result: Err(error),
            } => notices.push(lua_notice(format!("{name}: {error}"))),
            Request::Done { .. } => {}
            Request::Client { op, scope, reply } => self.queue_lua_client(op, scope, reply),
            Request::Prompt {
                prompt,
                scope,
                reply,
            } => return self.queue_lua_prompt(prompt, scope, reply),
        }
        false
    }

    fn queue_lua_client(
        &mut self,
        op: ClientOp,
        scope: phux_lua::Scope,
        reply: Sender<Result<Value, ApiError>>,
    ) {
        if let Err(error) = self.validate_lua_scope(&scope) {
            let _ = reply.send(Err(error));
            return;
        }
        let kind = match &op {
            ClientOp::Move(direction) => Ok(LuaOpKind::Move(*direction)),
            ClientOp::NewLayer(args) => Ok(LuaOpKind::Float(popup(
                args,
                phux_lua::shim::install().as_deref(),
            ))),
            ClientOp::CloseLayer(id) => placement::parse_layer(id).map(LuaOpKind::CloseLayer),
            _ => self.lua_actions(&op).map(LuaOpKind::Actions),
        };
        match kind {
            Ok(kind) => self.lua.ops.push(LuaOp { kind, scope, reply }),
            Err(error)
                if error.code == "not_found"
                    && let ClientOp::FocusBlock(block) = op =>
            {
                self.lua.focus = Some(PendingFocus {
                    block,
                    scope,
                    reply,
                    until: Instant::now() + FOCUS_WAIT,
                });
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    fn queue_lua_prompt(
        &mut self,
        prompt: Prompt,
        scope: phux_lua::Scope,
        reply: Sender<Answer>,
    ) -> bool {
        if self.validate_lua_scope(&scope).is_err() {
            let _ = reply.send(Answer::none("stale"));
            return false;
        }
        let wait = Duration::try_from_secs_f64(prompt_timeout(&prompt))
            .unwrap_or(Duration::from_secs(3600));
        self.lua.held.push_back(HeldQuestion {
            prompt,
            scope,
            reply,
            until: Instant::now() + wait,
        });
        self.raise_lua_question()
    }
}
