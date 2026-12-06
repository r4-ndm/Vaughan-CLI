//! Execute an approved MCP agent proposal in two phases, so the wallet mutex is
//! held only while nothing slow happens.
//!
//! 1. [`McpExecutionPlan::new`] runs **under the lock** and does no I/O: it checks
//!    the wallet is unlocked and not a sentient profile, builds the transaction from
//!    the proposal (which rejects a network mismatch), and captures everything later
//!    steps need: a [`DetachedSignContext`] (signer + RPC endpoints + sender), the
//!    chain's default priority fee, and the profile folder.
//! 2. [`McpExecutionPlan::execute`] runs **without the lock**: re-simulate, fee-spike
//!    check, sign + broadcast, wait for the receipt, mark the proposal approved, and
//!    advance LP Brew. Same steps and order as before the split; they only stopped
//!    holding the mutex (which froze the TUI until the transaction was mined).
//!
//! The plan pins the wallet and network that were active at approve time. A later
//! wallet switch, network switch, or auto-lock does not change or cancel a
//! transaction the user already approved (rule 4: sign with the account the user
//! selected, and only what they saw).
//!
//! Token launches are not planned here: they import the new token into the wallet
//! afterwards, so they go through the TUI's `DeployToken` job (lock-scoped deploy)
//! or the locked path in [`crate::provider::execute_approval_with_fee`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

use alloy::primitives::{Address, U256};
use alloy::signers::local::PrivateKeySigner;
use vaughan_core::chains::evm::EvmAdapter;
use vaughan_core::chains::{EvmTransaction, Fee};
use vaughan_core::core::proposal::{apply_proposal, ProposalQueue, ProposalType, TxProposal};
use vaughan_core::core::{DetachedSignContext, NetworkRpcSnapshot, WalletState};
use vaughan_core::error::WalletError;
use vaughan_provider::ProviderError;

use crate::provider::{apply_estimated_fee_to_evm, map_wallet_error};

/// Where a running MCP approval is, for the on-screen progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum McpApproveStage {
    /// Nothing in flight.
    Idle = 0,
    /// Re-simulating and re-checking the fee.
    Checking = 1,
    /// Signing and broadcasting (a hardware wallet waits for the device here).
    Signing = 2,
    /// Broadcast; waiting for the transaction to be mined.
    Confirming = 3,
    /// Mined; recording the approval and queueing LP Brew's next step.
    Finishing = 4,
}

impl McpApproveStage {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Checking,
            2 => Self::Signing,
            3 => Self::Confirming,
            4 => Self::Finishing,
            _ => Self::Idle,
        }
    }

    /// Read the stage a job last stored in `cell`.
    pub fn load(cell: &AtomicU8) -> Self {
        Self::from_u8(cell.load(Ordering::Acquire))
    }

    /// Publish this stage to `cell` (read by the UI every frame).
    pub fn store(self, cell: &AtomicU8) {
        cell.store(self as u8, Ordering::Release);
    }

    /// Short user-facing text for the progress line (`None` when idle).
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Idle => None,
            Self::Checking => Some("checking…"),
            Self::Signing => Some("signing and sending…"),
            Self::Confirming => Some("sent, waiting for confirmation…"),
            Self::Finishing => Some("confirmed, finishing up…"),
        }
    }

    /// True before the transaction is broadcast. Until then it has no nonce on the
    /// network, so another send started now could take the same nonce.
    pub fn before_broadcast(self) -> bool {
        matches!(self, Self::Checking | Self::Signing)
    }
}

/// Callback for stage changes (`&|_| {}` when nobody is watching).
pub type Progress<'a> = &'a (dyn Fn(McpApproveStage) + Send + Sync);

/// What to run once the lock is released.
// One plan exists per approval and lives for one job, so boxing buys nothing.
#[allow(clippy::large_enum_variant)]
enum PlanKind {
    /// A plain transaction (swap, transfer, LP Brew step, …).
    Tx {
        evm: EvmTransaction,
        signer: DetachedSignContext,
        is_lp_deploy: bool,
    },
    /// Ambire EIP-7702 self-pay batch (software wallets only, as before).
    Batch7702 {
        txns: Vec<vaughan_aa::Transaction>,
        signer: PrivateKeySigner,
        chain_id: u64,
    },
}

/// Everything an approved MCP proposal needs after the wallet mutex is released.
///
/// Holds signer handles, so it deliberately has no `Debug`/`Clone`.
pub struct McpExecutionPlan {
    proposal_id: String,
    proposal: TxProposal,
    fee_override: Option<Fee>,
    rpc: NetworkRpcSnapshot,
    from: Address,
    default_priority_fee_wei: u64,
    profile_dir: Option<PathBuf>,
    kind: PlanKind,
}

impl McpExecutionPlan {
    /// Phase 1, under the wallet lock and with no I/O. Fails exactly where the old
    /// single-phase path failed before its first RPC call.
    pub fn new(
        wallet: &WalletState,
        proposal_id: &str,
        proposal: &TxProposal,
        fee_override: Option<&Fee>,
    ) -> Result<Self, ProviderError> {
        if !wallet.is_unlocked() {
            return Err(ProviderError::Unauthorized(
                "wallet is locked; unlock it first".to_string(),
            ));
        }
        if vaughan_core::core::is_sentient_profile(wallet.profile_name()) {
            return Err(ProviderError::Unauthorized(
                "sentient_local_signing_disabled: sentient profile must use vaughan-signerd socket"
                    .to_string(),
            ));
        }
        if matches!(proposal.proposal_type, ProposalType::TokenLaunch { .. }) {
            return Err(ProviderError::Internal(
                "token launch proposals run through the token deploy flow".into(),
            ));
        }
        let from: Address = wallet
            .active_address()
            .map_err(map_wallet_error)?
            .parse()
            .map_err(|_| ProviderError::Internal("active wallet address is invalid".into()))?;
        let kind = if matches!(proposal.proposal_type, ProposalType::Batch7702 { .. }) {
            // Integrity check = abi-decode execute(txns), then submit_batch signs fresh.
            let txns =
                vaughan_aa::decode_execute(&proposal.calldata).map_err(ProviderError::Internal)?;
            if txns.is_empty() {
                return Err(ProviderError::Internal(
                    "batch7702: decoded execute had zero calls".into(),
                ));
            }
            PlanKind::Batch7702 {
                txns,
                signer: wallet.active_signer().map_err(map_wallet_error)?,
                chain_id: wallet.networks().active().chain_id,
            }
        } else {
            PlanKind::Tx {
                evm: apply_proposal(wallet, proposal).map_err(map_wallet_error)?,
                signer: wallet.detached_sign_context().map_err(map_wallet_error)?,
                is_lp_deploy: matches!(proposal.proposal_type, ProposalType::LpDeployStep { .. }),
            }
        };
        Ok(Self {
            proposal_id: proposal_id.to_string(),
            proposal: proposal.clone(),
            fee_override: fee_override.cloned(),
            rpc: wallet.network_rpc_snapshot().map_err(map_wallet_error)?,
            from,
            default_priority_fee_wei: wallet
                .networks()
                .active()
                .default_priority_fee_wei
                .unwrap_or(10_000_000),
            profile_dir: wallet.path().parent().map(|p| p.to_path_buf()),
            kind,
        })
    }

    /// Phase 2, without the wallet lock. Returns the transaction hash.
    pub async fn execute(self, progress: Progress<'_>) -> Result<String, ProviderError> {
        progress(McpApproveStage::Checking);
        let adapter = self.rpc.adapter().await.map_err(map_wallet_error)?;
        match self.kind {
            PlanKind::Batch7702 {
                txns,
                signer,
                chain_id,
            } => {
                let account = signer.address();
                let nonce = vaughan_aa::get_account_nonce(&adapter, account)
                    .await
                    .unwrap_or(0);
                let scw = vaughan_aa::ScwTransaction {
                    account,
                    chain_id,
                    nonce,
                    txns: txns.clone(),
                };
                // Fee spike uses the same pinned-gas estimate as submit_batch.
                let placeholder = [0u8; 66];
                if let Ok((gas_limit, max_fee, _)) =
                    vaughan_aa::estimate_self_pay_fee(&adapter, &scw, &placeholder, None).await
                {
                    let fresh = U256::from(gas_limit).saturating_mul(U256::from(max_fee));
                    check_fee_spike(&self.proposal, fresh)?;
                }
                progress(McpApproveStage::Signing);
                let result = vaughan_aa::submit_batch(
                    &adapter,
                    &signer,
                    txns,
                    vaughan_aa::AMBIRE_IMPLEMENTATION,
                )
                .await
                .map_err(map_wallet_error)?;
                let hash = result.tx_hash.to_string();
                progress(McpApproveStage::Finishing);
                mark_approved(self.profile_dir.as_deref(), &self.proposal_id, &hash);
                Ok(hash)
            }
            PlanKind::Tx {
                mut evm,
                signer,
                is_lp_deploy,
            } => {
                resimulate(&adapter, self.from, &self.proposal).await?;
                let fee_override = self.fee_override.as_ref();
                let proposal = &self.proposal;
                let stamped = |evm: &mut EvmTransaction| {
                    vaughan_core::core::proposal::apply_stamped_fee_to_evm(
                        evm,
                        proposal,
                        self.default_priority_fee_wei,
                    )
                };
                if is_lp_deploy {
                    if let Ok(live) =
                        vaughan_core::core::lp_deploy_rpc_gas_limit(&self.rpc, &evm).await
                    {
                        evm.gas_limit = Some(live);
                    }
                    if let Some(fee) = fee_override {
                        apply_estimated_fee_to_evm(&mut evm, fee)?;
                    } else if let Ok(fee) =
                        vaughan_core::core::rpc_estimate_fee(&self.rpc, evm.clone()).await
                    {
                        apply_estimated_fee_to_evm(&mut evm, &fee)?;
                    } else if proposal.estimated_fee_wei.is_some() {
                        stamped(&mut evm);
                    }
                } else if let Some(fee) = fee_override {
                    apply_estimated_fee_to_evm(&mut evm, fee)?;
                } else if proposal.estimated_fee_wei.is_some() {
                    stamped(&mut evm);
                }
                if let Ok(fresh) =
                    vaughan_core::core::rpc_estimate_fee(&self.rpc, evm.clone()).await
                {
                    if let Some(fresh_wei) = fresh.total_wei_evm() {
                        check_fee_spike(proposal, fresh_wei)?;
                    }
                }
                progress(McpApproveStage::Signing);
                let receipt = signer
                    .broadcast(evm, &self.proposal_id)
                    .await
                    .map_err(map_wallet_error)?;
                progress(McpApproveStage::Confirming);
                let mined_ok = wait_for_receipt_success(&adapter, &receipt.hash, is_lp_deploy)
                    .await
                    .map_err(|e| {
                        ProviderError::Internal(format!("receipt check: {}", e.user_message()))
                    })?;
                if !mined_ok {
                    return Err(ProviderError::InvalidParams(
                        "transaction reverted on-chain — LP Brew step not applied; \
                         check gas and token balances, then re-propose"
                            .into(),
                    ));
                }
                progress(McpApproveStage::Finishing);
                let hash = receipt.hash;
                mark_approved(self.profile_dir.as_deref(), &self.proposal_id, &hash);
                if let (ProposalType::LpDeployStep { job_id, .. }, Some(dir)) =
                    (&proposal.proposal_type, self.profile_dir.as_deref())
                {
                    advance_lp_brew(dir, &self.rpc, job_id).await;
                }
                Ok(hash)
            }
        }
    }
}

/// Refuse when the fresh network fee is unverified or >10% above the proposal's.
fn check_fee_spike(proposal: &TxProposal, fresh_wei: U256) -> Result<(), ProviderError> {
    if vaughan_core::core::fee_spike_exceeds_threshold(proposal.estimated_fee_wei, fresh_wei) {
        return Err(ProviderError::InvalidParams(
            "network fee is unverified or increased more than 10% since \
             the agent proposal — deny and ask the agent to re-propose"
                .into(),
        ));
    }
    Ok(())
}

/// Record the approval in the MCP proposal queue (best effort, as before).
fn mark_approved(profile_dir: Option<&std::path::Path>, proposal_id: &str, hash: &str) {
    let Some(dir) = profile_dir else { return };
    if let Ok(Some(token)) = vaughan_core::core::McpSessionToken::read(dir) {
        let _ = ProposalQueue::new(dir).mark_approved(proposal_id, hash, token.as_bytes());
    }
}

/// Queue LP Brew's next step after a mined step; retry once after an approve fixup.
async fn advance_lp_brew(dir: &std::path::Path, rpc: &NetworkRpcSnapshot, job_id: &str) {
    let Ok(Some(token)) = vaughan_core::core::McpSessionToken::read(dir) else {
        return;
    };
    let secret = token.as_bytes();
    if let Err(e) =
        vaughan_core::core::lp_deploy_advance_after_broadcast(dir, rpc, job_id, secret, "mcp").await
    {
        tracing::warn!(
            target: "vaughan_tui::provider",
            error = %e.user_message(),
            "LP Brew auto-advance failed after broadcast — retrying after approve fixup"
        );
        if let Err(e2) =
            vaughan_core::core::lp_deploy_retry_after_approve(dir, rpc, job_id, secret, "mcp").await
        {
            tracing::warn!(
                target: "vaughan_tui::provider",
                error = %e2.user_message(),
                "LP Brew retry after approve also failed — mint may need manual re-propose"
            );
        }
    }
}

/// Poll until `hash` is mined; returns whether the receipt status is success.
async fn wait_for_receipt_success(
    adapter: &EvmAdapter,
    hash: &str,
    lp_deploy: bool,
) -> Result<bool, WalletError> {
    use alloy::primitives::B256;
    use alloy::providers::Provider;
    use std::str::FromStr;
    use std::time::{Duration, Instant};

    let timeout = if lp_deploy {
        Duration::from_secs(120)
    } else {
        Duration::from_secs(90)
    };
    let parsed = B256::from_str(hash.trim())
        .map_err(|_| WalletError::InvalidTransaction("broadcast hash is invalid".into()))?;
    let deadline = Instant::now() + timeout;
    loop {
        let receipt = adapter
            .with_provider(|provider| async move {
                provider
                    .get_transaction_receipt(parsed)
                    .await
                    .map_err(|e| WalletError::RpcError(e.to_string()))
            })
            .await?;
        if let Some(r) = receipt {
            return Ok(r.status());
        }
        if Instant::now() >= deadline {
            return Err(WalletError::NetworkError(
                "timed out waiting for transaction receipt".into(),
            ));
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

/// FR-6.4: re-run `eth_call` at approve time so stale agent simulations cannot
/// bypass a fresh on-chain check immediately before sign/broadcast.
async fn resimulate(
    adapter: &EvmAdapter,
    from: Address,
    proposal: &TxProposal,
) -> Result<(), ProviderError> {
    use alloy::providers::Provider;
    let to = proposal.to;
    let value = proposal.value_wei;
    let data = proposal.calldata.clone();
    adapter
        .with_provider(|provider| {
            let data = data.clone();
            async move {
                let tx = alloy::rpc::types::eth::TransactionRequest::default()
                    .from(from)
                    .to(to)
                    .input(data.into())
                    .value(value);
                provider
                    .call(tx)
                    .await
                    .map(|_| ())
                    .map_err(|e| WalletError::RpcError(e.to_string()))
            }
        })
        .await
        .map_err(|e| match e {
            WalletError::RpcError(msg) => {
                ProviderError::InvalidParams(format!("simulation reverted: {msg}"))
            }
            other => map_wallet_error(other),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_round_trips_through_the_atomic() {
        let cell = AtomicU8::new(0);
        for stage in [
            McpApproveStage::Idle,
            McpApproveStage::Checking,
            McpApproveStage::Signing,
            McpApproveStage::Confirming,
            McpApproveStage::Finishing,
        ] {
            stage.store(&cell);
            assert_eq!(McpApproveStage::load(&cell), stage);
        }
    }

    #[test]
    fn only_pre_broadcast_stages_hold_other_sends() {
        assert!(McpApproveStage::Checking.before_broadcast());
        assert!(McpApproveStage::Signing.before_broadcast());
        assert!(!McpApproveStage::Confirming.before_broadcast());
        assert!(!McpApproveStage::Finishing.before_broadcast());
        assert!(!McpApproveStage::Idle.before_broadcast());
        assert_eq!(McpApproveStage::Idle.label(), None);
    }
}
