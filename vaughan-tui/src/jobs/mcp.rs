//! Body for the [`crate::jobs::UiJob::McpQueuedApprove`] job: run an approved MCP
//! agent proposal off the UI thread.
//!
//! Lock discipline: the wallet mutex is held only to build the
//! [`McpExecutionPlan`] (no I/O). Simulation, signing, broadcast, the wait for the
//! receipt and LP Brew's next step all run after it is released, so the TUI keeps
//! drawing and the user can leave the approve screen. Before the split this job
//! held the lock until the transaction was mined (`docs/audit-findings.md` §8–9).
//!
//! Progress: the job publishes its [`McpApproveStage`] to a shared atomic, which
//! the chrome progress line reads every frame. The stage resets to idle when the
//! job ends, however it ends.

use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;
use vaughan_core::chains::Fee;
use vaughan_core::core::{proposal::TxProposal, WalletState};
use vaughan_core::error::WalletError;

use crate::mcp_execute::{McpApproveStage, McpExecutionPlan};

use super::UiJobResult;

/// One approved MCP proposal to execute.
pub struct McpApproveJob {
    pub proposal_id: String,
    pub proposal: TxProposal,
    /// Fee the user adjusted on the approve card, if any.
    pub fee_override: Option<Fee>,
    /// Where the job publishes its progress (shared with the UI).
    pub stage: Arc<AtomicU8>,
}

/// Puts the stage back to idle when the job returns or unwinds, so a failed job
/// can never leave other sends waiting on [`wait_for_mcp_broadcast`].
struct ResetStage<'a>(&'a AtomicU8);

impl Drop for ResetStage<'_> {
    fn drop(&mut self) {
        McpApproveStage::Idle.store(self.0);
    }
}

pub(crate) fn mcp_queued_approve(
    wallet: &Arc<Mutex<WalletState>>,
    handle: &Handle,
    job: McpApproveJob,
) -> UiJobResult {
    let McpApproveJob {
        proposal_id,
        proposal,
        fee_override,
        stage,
    } = job;
    let _reset = ResetStage(&stage);
    McpApproveStage::Checking.store(&stage);
    let plan = {
        let w = wallet.lock().unwrap_or_else(|e| e.into_inner());
        McpExecutionPlan::new(&w, &proposal_id, &proposal, fee_override.as_ref())
    };
    let result = match plan {
        Ok(plan) => handle.block_on(plan.execute(&|s| s.store(&stage))),
        Err(e) => Err(e),
    }
    .map_err(|e| WalletError::Other(e.to_string()));
    UiJobResult::McpQueuedApprove {
        result,
        proposal,
        proposal_id,
    }
}

/// Block a send job's thread until a running MCP approval has broadcast.
///
/// Until then the MCP transaction holds no nonce on the network, so a send that
/// started now could take the same nonce and, with a higher fee, silently replace
/// it. After broadcast the pending nonce already counts it. Runs on the job
/// thread, never the UI thread, so the screen keeps drawing while it waits.
pub(crate) fn wait_for_mcp_broadcast(stage: &AtomicU8) {
    while McpApproveStage::load(stage).before_broadcast() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn send_gate_releases_once_the_approval_broadcasts() {
        let stage = Arc::new(AtomicU8::new(0));
        McpApproveStage::Signing.store(&stage);
        let s = stage.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            McpApproveStage::Confirming.store(&s);
        });
        let start = Instant::now();
        wait_for_mcp_broadcast(&stage);
        assert!(
            start.elapsed() >= Duration::from_millis(200),
            "gate did not wait"
        );
        t.join().unwrap();
    }

    #[test]
    fn send_gate_is_open_when_nothing_is_in_flight() {
        let stage = AtomicU8::new(0);
        let start = Instant::now();
        wait_for_mcp_broadcast(&stage);
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn stage_resets_to_idle_even_when_the_job_unwinds() {
        let stage = AtomicU8::new(0);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _reset = ResetStage(&stage);
            McpApproveStage::Signing.store(&stage);
            panic!("job failed mid-sign");
        }));
        assert!(r.is_err());
        assert_eq!(McpApproveStage::load(&stage), McpApproveStage::Idle);
    }
}
