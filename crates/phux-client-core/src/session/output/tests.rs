use phux_protocol::wire::frame::TombstoneReason;
use phux_protocol::{BootstrapProfile, BootstrapStreamProfile};

use crate::engine::{
    BootstrapProgress, CanonicalGeometry, EngineAdapter, EngineEffect, EngineEffectBuffer,
    EngineStatus, HistoryApplyOutcome,
};
use crate::session::test_rig::{Rig, gen_of};
use crate::session::{KernelEffect, KernelError, KernelStatus, SessionKernel, TombstoneRecord};

#[derive(Debug, thiserror::Error)]
#[error("history budget setter failed")]
struct BudgetError;

struct BudgetAdapter {
    fail_setter: bool,
}

impl EngineAdapter for BudgetAdapter {
    type Replica = Vec<u8>;
    type Error = BudgetError;

    fn start_replica(
        &mut self,
        _: BootstrapStreamProfile,
        _: CanonicalGeometry,
    ) -> Result<Self::Replica, Self::Error> {
        Ok(Vec::new())
    }

    fn apply_bootstrap_chunk(
        &mut self,
        replica: &mut Self::Replica,
        payload: &[u8],
        _: &mut EngineEffectBuffer,
    ) -> Result<BootstrapProgress, Self::Error> {
        replica.extend_from_slice(payload);
        Ok(BootstrapProgress::Pending)
    }

    fn finish_bootstrap(
        &mut self,
        _: &mut Self::Replica,
        effects: &mut EngineEffectBuffer,
    ) -> Result<BootstrapProgress, Self::Error> {
        effects.push(EngineEffect::Status(EngineStatus::Bell));
        Ok(BootstrapProgress::Finished)
    }

    fn configure_history_budget(
        &mut self,
        _: &mut Self::Replica,
        _: usize,
        _: usize,
    ) -> Result<(), Self::Error> {
        if self.fail_setter {
            return Err(BudgetError);
        }
        Ok(())
    }

    fn apply_history_page(
        &mut self,
        _: &mut Self::Replica,
        _: &[u8],
        _: u32,
        _: &mut EngineEffectBuffer,
    ) -> Result<HistoryApplyOutcome, Self::Error> {
        unreachable!("the synthesized replica never receives history")
    }

    fn apply_output(
        &mut self,
        replica: &mut Self::Replica,
        payload: &[u8],
        _: &mut EngineEffectBuffer,
    ) -> Result<(), Self::Error> {
        replica.extend_from_slice(payload);
        Ok(())
    }
}

#[test]
fn history_budget_error_retires_staging_and_preserves_live_replica() {
    let mut rig = Rig::of(SessionKernel::new(
        BudgetAdapter { fail_setter: false },
        BootstrapProfile::SynthesizedVtRaw,
    ));
    let live = gen_of(1, 1, 1);
    rig.ok(live.begin(5));
    rig.ok(live.ready(None));
    rig.ok(live.output(6, b"before"));

    let replacement = live.with_bootstrap(2);
    rig.ok(replacement.begin(10));
    rig.k.adapter_mut().fail_setter = true;
    assert!(matches!(
        rig.up(replacement.ready(None)),
        Err(KernelError::Engine(BudgetError))
    ));
    assert!(rig.k.staging(&live.id).is_none());
    assert_eq!(
        rig.tomb(&replacement),
        Some(TombstoneRecord {
            reason: TombstoneReason::CodecFailure,
            last_valid_seq: 10,
        })
    );
    assert!(rig.tomb(&live).is_none());
    assert_eq!(
        rig.fx.as_slice(),
        &[KernelEffect::Status(KernelStatus::ResyncRequired {
            terminal_id: replacement.id.clone(),
            stream_id: replacement.s,
            bootstrap_id: replacement.b,
            reason: TombstoneReason::CodecFailure,
        })]
    );
    assert!(matches!(
        rig.up(replacement.ready(None)),
        Err(KernelError::RetiredGeneration { .. })
    ));

    rig.ok(live.output(7, b"-after"));
    let published = rig.k.published(&live.id).expect("original live replica");
    assert_eq!(published.key().bootstrap_id, live.b);
    assert_eq!(published.last_seq(), 7);
    assert_eq!(published.engine().as_slice(), b"before-after");
}
