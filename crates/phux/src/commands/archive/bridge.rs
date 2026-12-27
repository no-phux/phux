//! Bridge a pane's live `AgentSession` into its archived resume record.
//!
//! `phux launch` stamps `phux.agent-session/v1` on the Terminal it spawns.
//! An agent started inside an existing shell (Claude Code through
//! the hook shim, pi, omp, `OpenCode`) carries no such record; it opens an
//! `AgentSession` child with `--provider` and `--native-id` instead.
//! Save turns that child into the same inert record when one enabled
//! integration claims the provider as its `[agent_identity] kind` and declares
//! native resume. Only the owner ids and the opaque native id are archived;
//! restore still rebuilds argv from the current integration.

/// The enabled integration that owns resume for one provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResumeOwner {
    pub(crate) plugin_id: String,
    pub(crate) integration_id: String,
}

/// Resolve `provider` as a detection kind to the enabled integration that
/// claims it (the `phux agent start --kind` rule), and require that it
/// declares provider-native resume.
pub(crate) fn resolve_resume_owner(provider: &str) -> Result<ResumeOwner, String> {
    // Only ownership and policy are read; the launch cwd is never used.
    let resolved = phux_plugin::resolve_launch_for_kind(
        &phux_config::loader::config_path(),
        None,
        provider,
        &[],
        std::path::Path::new("/"),
        phux_plugin::LaunchMode::Terminal,
    )
    .map_err(|err| err.to_string())?;
    let resumable = resolved
        .session_identity
        .as_ref()
        .is_some_and(phux_config::integration::IntegrationSessionIdentity::supports_native_restore);
    if !resumable {
        return Err(format!(
            "integration {} declares no provider-native resume",
            crate::output::quoted(&resolved.integration_id)
        ));
    }
    Ok(ResumeOwner {
        plugin_id: resolved.plugin_id,
        integration_id: resolved.integration_id,
    })
}

#[cfg(test)]
mod tests {
    
    

    

}
