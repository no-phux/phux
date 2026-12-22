//! How a resource starts, as stored: in its record, and in the receipts of
//! the operations that set it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LaunchSpec {
    Terminal(TerminalLaunch),
    Agent(AgentLaunch),
    Tree(TreeLaunch),
    Surface(SurfaceLaunch),
    Document(DocumentLaunch),
    Process(ProcessLaunch),
    /// A launch this format has no name for. Never written or read: a commit
    /// that holds one fails and stores nothing.
    #[serde(skip)]
    Unstored,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TerminalLaunch {
    #[serde(default)]
    pub(crate) argv: Vec<String>,
    #[serde(default)]
    pub(crate) cwd: Option<PathBuf>,
    #[serde(default)]
    pub(crate) env: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) restore: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resume: Option<ResumeToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notify: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pane_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) parent: Option<u32>,
    /// Read as it is; one that is not valid is dropped on conversion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) program_resume: Option<Box<ProgramResume>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) size: Option<(u16, u16)>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ResumeToken {
    pub(crate) app: String,
    pub(crate) token: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ProgramResume {
    pub(crate) argv: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) pid: u32,
    pub(crate) started: u64,
    pub(crate) uid: u32,
    pub(crate) time: u64,
    #[serde(default)]
    pub(crate) tried: bool,
    pub(crate) trusted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) env: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct AgentLaunch {
    pub(crate) provider: String,
    #[serde(default)]
    pub(crate) native_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TreeLaunch {
    pub(crate) target: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SurfaceLaunch {
    pub(crate) target: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct DocumentLaunch {
    pub(crate) content_type: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ProcessLaunch {
    pub(crate) argv: Vec<String>,
    #[serde(default)]
    pub(crate) cwd: Option<PathBuf>,
    #[serde(default)]
    pub(crate) env: Vec<(String, String)>,
}
