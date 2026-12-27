use super::*;
use crate::org_store::SqliteOrgStore;
use phux_core::{Actor, ExecState, ExitOutcome, ExitPolicy, Op, SessionLifetime, TerminalLaunch};

const REJECT_REPORT: &str = "CREATE TRIGGER reject_report BEFORE UPDATE ON resources \
     WHEN NEW.exec_state <> 'starting' BEGIN SELECT RAISE(FAIL, 'test report refusal'); END;";

fn paused<T>(body: impl FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = T>>>) -> T {
    let runtime = Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let local = LocalSet::new();
    runtime.block_on(local.run_until(body()))
}
