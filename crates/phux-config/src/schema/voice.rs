//! `[voice]`: the server-side transcriber behind `TRANSCRIBE`.

use serde::{Deserialize, Serialize};

/// `[voice]`: the server-side transcriber behind `TRANSCRIBE`. The server
/// runs the configured command rather than embedding a model.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct VoiceCfg {
    /// Transcriber argv. `{path}` is replaced by the clip's path (appended
    /// when absent); trimmed stdout is the transcript.
    pub transcriber: Option<Vec<String>>,
    /// Seconds before the transcriber is killed. Unset means 30.
    pub timeout_secs: Option<u64>,
}

impl VoiceCfg {
    /// Default transcriber deadline when `timeout-secs` is unset.
    pub const DEFAULT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

    /// The configured deadline, or [`Self::DEFAULT_TIMEOUT`].
    #[must_use]
    pub fn timeout(&self) -> std::time::Duration {
        self.timeout_secs
            .map_or(Self::DEFAULT_TIMEOUT, std::time::Duration::from_secs)
    }

    /// Is a transcriber configured at all?
    #[must_use]
    pub fn is_configured(&self) -> bool {
        self.transcriber
            .as_ref()
            .is_some_and(|argv| !argv.is_empty())
    }

    /// The transcriber argv with `{path}` resolved to `clip`, or `None` when
    /// nothing is configured.
    #[must_use]
    pub fn transcriber_argv(&self, clip: &std::path::Path) -> Option<Vec<String>> {
        let argv = self.transcriber.as_ref().filter(|argv| !argv.is_empty())?;
        let clip = clip.to_string_lossy();
        let mut resolved: Vec<String> = argv
            .iter()
            .map(|arg| arg.replace("{path}", &clip))
            .collect();
        if !argv.iter().any(|arg| arg.contains("{path}")) {
            resolved.push(clip.into_owned());
        }
        Some(resolved)
    }
}

#[cfg(test)]
mod tests {
    use super::VoiceCfg;

    #[test]
    fn path_token_is_substituted_or_appended() {
        let cfg = VoiceCfg {
            transcriber: Some(vec!["curl".into(), "-F".into(), "file=@{path}".into()]),
            timeout_secs: None,
        };
        let argv = cfg
            .transcriber_argv(std::path::Path::new("/tmp/clip.wav"))
            .unwrap_or_default();
        assert_eq!(argv, vec!["curl", "-F", "file=@/tmp/clip.wav"]);
        let cfg = VoiceCfg {
            transcriber: Some(vec!["transcribe".into()]),
            timeout_secs: Some(5),
        };
        let argv = cfg
            .transcriber_argv(std::path::Path::new("/tmp/clip.wav"))
            .unwrap_or_default();
        assert_eq!(argv, vec!["transcribe", "/tmp/clip.wav"]);
        assert_eq!(cfg.timeout(), std::time::Duration::from_secs(5));
    }
}
