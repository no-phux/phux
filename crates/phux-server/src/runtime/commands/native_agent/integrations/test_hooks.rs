//! Bounded `#[cfg(test)]` resolver hooks for deterministic wire-loop tests of
//! `ListIntegrations` and `LaunchIntegration` without mutating user config or
//! spawning provider binaries.

use super::{NativeIntegrationCatalog, SpawnNativeAgent};
use phux_protocol::wire::frame::CommandResult;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const HOOK_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(30);

type ListHook = Arc<dyn Fn() -> Result<NativeIntegrationCatalog, CommandResult> + Send + Sync>;
type LaunchHook = Arc<dyn Fn(&str, &str) -> Result<SpawnNativeAgent, CommandResult> + Send + Sync>;

static SERIAL: OnceLock<Arc<Semaphore>> = OnceLock::new();
static LIST_HOOK: OnceLock<Mutex<Option<ListHook>>> = OnceLock::new();
static LAUNCH_HOOK: OnceLock<Mutex<Option<LaunchHook>>> = OnceLock::new();

pub(in crate::runtime) struct HookGuard {
    _permit: OwnedSemaphorePermit,
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        *LIST_HOOK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *LAUNCH_HOOK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

async fn acquire_serial() -> Result<OwnedSemaphorePermit, String> {
    let semaphore = SERIAL.get_or_init(|| Arc::new(Semaphore::new(1))).clone();
    tokio::time::timeout(HOOK_ACQUIRE_TIMEOUT, semaphore.acquire_owned())
        .await
        .map_err(|elapsed| {
            format!("timed out waiting for native integration test hook lock: {elapsed}")
        })?
        .map_err(|closed| format!("test hook semaphore closed: {closed}"))
}

pub(in crate::runtime) async fn override_list(
    hook: impl Fn() -> Result<NativeIntegrationCatalog, CommandResult> + Send + Sync + 'static,
) -> Result<HookGuard, String> {
    let permit = acquire_serial().await?;
    *LIST_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(hook));
    Ok(HookGuard { _permit: permit })
}

pub(in crate::runtime) async fn override_launch(
    hook: impl Fn(&str, &str) -> Result<SpawnNativeAgent, CommandResult> + Send + Sync + 'static,
) -> Result<HookGuard, String> {
    let permit = acquire_serial().await?;
    *LAUNCH_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(hook));
    Ok(HookGuard { _permit: permit })
}

pub(super) fn run_list() -> Option<Result<NativeIntegrationCatalog, CommandResult>> {
    let hook = LIST_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    hook.map(|callback| callback())
}

pub(super) fn run_launch(
    integration: &str,
    cwd: &str,
) -> Option<Result<SpawnNativeAgent, CommandResult>> {
    let hook = LAUNCH_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    hook.map(|callback| callback(integration, cwd))
}
