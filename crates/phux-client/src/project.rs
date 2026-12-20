//! The document `phux project inspect --json` prints and the
//! `phux_project_inspect` MCP tool returns. Its JSON Schema is that tool's
//! published output schema, so the two cannot drift.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Serialize;

use crate::agent::document::V1;

/// `phux project inspect --json` and `phux_project_inspect`: a repository
/// and its checked-out worktrees.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectInspectDocument {
    /// Document version.
    pub schema_version: V1,
    /// The worktree the path is in.
    pub repo: ProjectRepo,
    /// Every worktree, the primary checkout first.
    pub worktrees: Vec<ProjectWorktree>,
}

/// The worktree a path is in.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectRepo {
    /// Its root.
    pub path: PathBuf,
    /// The commit checked out.
    pub head: Option<String>,
    /// The branch checked out; null when detached.
    pub branch: Option<String>,
    /// Whether `HEAD` is detached.
    pub detached: bool,
}

/// One checked-out worktree.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectWorktree {
    /// Its root.
    pub path: PathBuf,
    /// The commit checked out.
    pub head: Option<String>,
    /// The branch checked out; null when detached.
    pub branch: Option<String>,
    /// Whether `HEAD` is detached.
    pub detached: bool,
    /// Whether it is the worktree the path is in.
    pub current: bool,
}
