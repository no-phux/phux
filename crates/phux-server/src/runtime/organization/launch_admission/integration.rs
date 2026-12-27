//! A pane `phux launch` started from an enabled integration, restored
//! through that integration's current template.
//!
//! An integration with no caller-supplied fresh id (`OpenCode`, Codex, omp)
//! records no provenance at launch: its id is known only once the agent
//! opens an `AgentSession` under the pane. That record outlives a restart,
//! so a relaunch resumes the session it names. Only the inert native id
//! comes from the store; argv always comes from the current template, the
//! rule `archive export` follows for the same sessions.
