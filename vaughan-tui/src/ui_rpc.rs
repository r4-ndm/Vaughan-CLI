//! UI-thread wallet RPCs that release the wallet lock before any network I/O.
//!
//! `poll_jobs` runs on the UI thread. Holding the `Arc<Mutex<WalletState>>` guard
//! across a `block_on` there also blocks every background job that needs the wallet,
//! so each helper copies what it needs under the lock (a [`ChromeRpcSnapshot`] plus
//! a few plain values), drops the guard, and only then awaits. Covers the LP Brew
//! labels / post-mint flash ([`LpBrewReadCtx`]) and the swap token-out import
//! ([`import_token`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use alloy::primitives::Address;
use tokio::runtime::Handle;
use vaughan_core::core::proposal::{ProposalType, TxProposal};
use vaughan_core::core::{ChromeRpcSnapshot, CustomToken, WalletState};
use vaughan_core::error::WalletError;

/// Wallet facts the LP Brew reads need, captured while the wallet lock is held.
pub struct LpBrewReadCtx {
    profile_dir: PathBuf,
    snap: ChromeRpcSnapshot,
    extras: Vec<String>,
    custom: Vec<CustomToken>,
}

impl LpBrewReadCtx {
    /// Capture from a locked wallet. `None` when there is no profile dir, no active
    /// account, or the wallet is locked — the cases where the reads used to fail.
    pub fn capture(wallet: &WalletState) -> Option<Self> {
        let profile_dir = wallet.path().parent()?.to_path_buf();
        let (snap, extras) = wallet.account_read_context().ok()?;
        Some(Self {
            profile_dir,
            snap,
            extras,
            custom: wallet.custom_tokens_for_active_chain(),
        })
    }

    /// Display symbols for an LP Brew job's `(token0, token1)`.
    pub async fn token_labels(&self, job_id: &str) -> Result<(String, String), WalletError> {
        let job = vaughan_core::core::lp_deploy_job_load(&self.profile_dir, job_id)?;
        let t0: Address = job
            .params
            .token0
            .parse()
            .map_err(|_| WalletError::InvalidTransaction("token0".into()))?;
        let t1: Address = job
            .params
            .token1
            .parse()
            .map_err(|_| WalletError::InvalidTransaction("token1".into()))?;
        let adapter = self.snap.adapter().await?;
        let assets = adapter.get_assets(&self.snap.address, &self.extras).await?;
        let chain_id = self.snap.chain_id;
        let label = |addr: Address| {
            crate::views::lp::helpers::symbol_for_token_address(
                chain_id,
                addr,
                &assets,
                &self.custom,
            )
        };
        Ok((label(t0), label(t1)))
    }

    /// Success flash `(title, rows)` after an LP Brew "add liquidity" step lands;
    /// `None` for any other proposal (the caller shows the generic flash).
    pub async fn mint_success_flash(
        &self,
        proposal: &TxProposal,
        tx_hash: &str,
    ) -> Option<(String, Vec<(String, String)>)> {
        use vaughan_core::core::{
            lp_deploy_mint_success_rows, npm_mint_token_id_for_tx, VerifyRow,
        };

        let ProposalType::LpDeployStep { job_id, step_label } = &proposal.proposal_type else {
            return None;
        };
        if step_label != "add liquidity" {
            return None;
        }
        let (token0_label, token1_label) = self.token_labels(job_id).await.ok()?;
        let job = vaughan_core::core::lp_deploy_job_load(&self.profile_dir, job_id).ok()?;
        let params = vaughan_core::core::V3LpDeployParams::try_from(&job.params).ok()?;
        let token_id = if let Ok(adapter) = self.snap.adapter().await {
            npm_mint_token_id_for_tx(&adapter, params.venue, params.chain_id, tx_hash)
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        let rows = lp_deploy_mint_success_rows(
            &self.profile_dir,
            job_id,
            &token0_label,
            &token1_label,
            tx_hash,
            token_id,
        )
        .ok()?
        .into_iter()
        .map(|VerifyRow { label, value }| (label, value))
        .collect();
        Some(("LP Brew complete ✓".into(), rows))
    }
}

/// Import an ERC-20 into the active chain's custom tokens: snapshot under the lock,
/// validate + read metadata with it released, then re-lock only to persist.
pub fn import_token(
    wallet: &Arc<Mutex<WalletState>>,
    handle: &Handle,
    token_address: &str,
) -> Result<CustomToken, WalletError> {
    let snap = wallet
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .chrome_rpc_snapshot()?;
    let token = handle.block_on(snap.fetch_custom_token(token_address))?;
    wallet
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .add_custom_token(token)
}
