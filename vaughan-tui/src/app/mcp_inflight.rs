//! The TUI side of a running MCP queued approval: start it, show its progress on
//! every screen, hold other sends until it has broadcast, and report how it ended.
//!
//! Split out of `app.rs` (which is at its size budget) when the approval stopped
//! holding the wallet lock. Because the screen no longer freezes, the user can
//! leave the approve card while the job runs, so its progress and outcome must be
//! visible from anywhere: a spinner line in the chrome while it runs, a success
//! flash when it lands, and a red failure flash that stays until Enter.
//!
//! Token launches take their own path (a `DeployToken` job), but follow the same
//! rule as every queued approval: mark the proposal executing on approve, decided
//! when it ends. Without that the file-queue poller re-showed the still-pending card
//! while the deploy ran, and a second `y` deployed the token twice (943, 2026-12-06).

use std::sync::atomic::AtomicU8;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use tokio::sync::oneshot;
use vaughan_core::core::proposal::{ProposalQueue, TxProposal};
use vaughan_core::core::token_launch::TokenLaunchOutcome;
use vaughan_core::core::McpSessionToken;
use vaughan_core::error::WalletError;
use vaughan_provider::ProviderError;

use super::{App, PendingMcpTokenLaunch};
use crate::jobs::mcp::McpApproveJob;
use crate::jobs::UiJob;
use crate::mcp_execute::McpApproveStage;
use crate::views::TokenLaunchView;

/// UI-thread state for the (at most one) MCP approval in flight.
#[derive(Default)]
pub(crate) struct McpApproveTracker {
    inflight: bool,
    /// Shared with the job, which publishes its stage here.
    stage: Arc<AtomicU8>,
}

impl McpApproveTracker {
    /// True from approve until the job's result is handled.
    pub(crate) fn inflight(&self) -> bool {
        self.inflight
    }

    /// Progress text for the chrome line, while a job runs.
    pub(crate) fn progress_line(&self) -> Option<String> {
        if !self.inflight {
            return None;
        }
        let stage = McpApproveStage::load(&self.stage)
            .label()
            .unwrap_or("finishing…");
        Some(format!("Agent transaction: {stage}"))
    }

    /// The stage cell a send job must wait on, if an approval is in flight.
    pub(crate) fn send_gate(&self, job: &UiJob) -> Option<Arc<AtomicU8>> {
        (self.inflight && App::job_may_need_trezor_pin(job)).then(|| self.stage.clone())
    }
}

impl App {
    /// Approve key pressed while an MCP approval runs: refuse with a reason
    /// instead of ignoring the key. Other keys (deny, navigation) still work.
    /// Returns true when the key was consumed.
    pub(super) fn mcp_approve_blocks_key(&mut self, key: &KeyEvent) -> bool {
        let approve = matches!(
            key.code,
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter
        );
        if self.mcp_approve.inflight && approve {
            self.set_flash(
                "An agent transaction is still running — approve this after it finishes",
            );
            return true;
        }
        false
    }

    /// Start executing an approved MCP proposal, then return the user to where
    /// they were: the job runs without the wallet lock, so nothing needs to wait.
    pub(super) fn start_mcp_queued_approve(&mut self, proposal_id: String, proposal: TxProposal) {
        self.mcp.mark_proposal_executing(&proposal_id);
        let fee_override = match &self.view {
            super::View::Approve(view) => view.adjusted_fee(),
            _ => None,
        };
        self.mcp_approve.inflight = true;
        McpApproveStage::Checking.store(&self.mcp_approve.stage);
        self.spawn_job(UiJob::McpQueuedApprove(McpApproveJob {
            proposal_id,
            proposal,
            fee_override,
            stage: self.mcp_approve.stage.clone(),
        }));
        let back = Self::normalize_approve_return(self.approve_return);
        self.navigate(back);
    }

    /// Job finished: success flash (LP Brew summary when there is one), or a red
    /// failure flash that stays until Enter so it can't be missed on another screen.
    pub(super) fn finish_mcp_queued_approve(
        &mut self,
        result: Result<String, WalletError>,
        proposal: TxProposal,
        proposal_id: String,
    ) {
        self.mcp_approve.inflight = false;
        match result {
            Ok(hash) => {
                self.mcp.mark_proposal_decided(&proposal_id);
                let ctx = crate::ui_rpc::LpBrewReadCtx::capture(
                    &self.wallet.lock().unwrap_or_else(|e| e.into_inner()),
                );
                let flash =
                    ctx.and_then(|c| self.handle.block_on(c.mint_success_flash(&proposal, &hash)));
                if let Some((title, rows)) = flash {
                    self.set_success_flash(title, rows);
                } else {
                    self.set_flash(format!("Agent transaction confirmed: {hash}"));
                }
            }
            Err(e) => {
                self.mcp.clear_inflight_proposal(&proposal_id);
                self.set_error_flash(
                    "Agent transaction failed",
                    vec![("Reason".into(), e.user_message())],
                );
            }
        }
    }

    /// Progress text for the chrome line while an approval runs (any screen).
    pub(crate) fn mcp_progress_line(&self) -> Option<String> {
        self.mcp_approve.progress_line()
    }

    /// Failure summary under the address, in red, until Enter.
    pub(super) fn set_error_flash(&mut self, title: &str, rows: Vec<(String, String)>) {
        self.set_success_flash(title, rows);
        self.chrome.flash_error = true;
    }

    /// Approved token launch: deploy it, and keep the queue from re-showing the card.
    pub(super) fn begin_mcp_token_launch_deploy(
        &mut self,
        proposal_id: String,
        reply: Option<oneshot::Sender<Result<String, ProviderError>>>,
        name: String,
        symbol: String,
        supply: String,
    ) {
        // Second guard: one deploy at a time. A new approval while one runs would
        // overwrite `pending_mcp_token_launch`, losing the first one's queue record.
        if self.pending_mcp_token_launch.is_some() {
            self.set_flash("A token launch is still running — approve this after it finishes");
            return;
        }
        // The card cleared the in-flight mark when it opened; restore it until the
        // deploy ends, or the poller surfaces the same proposal again.
        self.mcp.mark_proposal_executing(&proposal_id);
        self.pending_mcp_token_launch = Some(PendingMcpTokenLaunch { proposal_id, reply });
        let chain_id = self.wallet().networks().active().chain_id;
        let mut view = TokenLaunchView::for_chain(chain_id);
        view.begin_deploying(name.clone(), symbol.clone(), supply.clone());
        self.view = super::View::TokenLaunch(view);
        self.spawn_job(crate::jobs::UiJob::DeployToken {
            name,
            symbol,
            supply,
        });
    }

    /// Deploy finished: record the outcome in the queue and retire the proposal.
    pub(super) fn finalize_mcp_token_launch(
        &mut self,
        result: &Result<TokenLaunchOutcome, WalletError>,
    ) {
        let Some(pending) = self.pending_mcp_token_launch.take() else {
            return;
        };
        self.mcp.mark_proposal_decided(&pending.proposal_id);
        let parent = self.wallet().path().parent().map(|p| p.to_path_buf());
        match result {
            Ok(outcome) => {
                if let Some(dir) = parent.as_deref() {
                    if let Ok(Some(token)) = McpSessionToken::read(dir) {
                        let queue = ProposalQueue::new(dir);
                        let _ = queue.mark_approved(
                            &pending.proposal_id,
                            &outcome.tx_hash,
                            token.as_bytes(),
                        );
                    }
                }
                if let Some(reply) = pending.reply {
                    let _ = reply.send(Ok(outcome.tx_hash.clone()));
                }
                let flash = format!(
                    "Launched {} at {}",
                    outcome.token.symbol, outcome.token.address
                );
                self.set_flash(flash);
            }
            Err(e) => {
                let msg = e.user_message();
                self.reject_queued_proposal(&pending.proposal_id, &msg);
                if let Some(reply) = pending.reply {
                    let _ = reply.send(Err(ProviderError::Internal(msg)));
                }
            }
        }
    }
}
