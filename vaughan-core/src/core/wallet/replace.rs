//! Cancel / speed-up of a pending broadcast, split so no wallet lock is held while sending.
//!
//! [`WalletState::replacement_plan`] does every check and builds the replacement tx
//! with no I/O, then captures a [`DetachedSignContext`]. [`ReplacementPlan::execute`]
//! signs and broadcasts without touching [`WalletState`], so a TUI job can take the
//! plan under the mutex and send after releasing it. `replace_broadcast` is the two
//! composed — one implementation for every caller.

use super::{DetachedSignContext, WalletState};
use crate::chains::{ChainAdapter, ChainTransaction, EvmTransaction, Fee, FeeDetails};
use crate::core::broadcasts::{
    floor_fees_to_market, BroadcastEntry, BroadcastReceipt, ReplaceKind,
};
use crate::error::WalletError;

/// A validated, ready-to-sign replacement (same nonce, bumped fees). Not `Clone`/`Debug`:
/// it holds the active signer.
pub struct ReplacementPlan {
    signer: DetachedSignContext,
    tx: EvmTransaction,
    label: &'static str,
    replaces: String,
}

impl WalletState {
    /// Cancel or speed-up a pending [`BroadcastEntry`] (same nonce, bumped fees).
    pub async fn replace_broadcast(
        &self,
        entry: &BroadcastEntry,
        kind: ReplaceKind,
    ) -> Result<BroadcastReceipt, WalletError> {
        self.replacement_plan(entry, kind)?.execute().await
    }

    /// Validate `entry` (still pending, on the active chain) and build its replacement.
    /// No network I/O; errors here mean nothing was signed or sent.
    pub fn replacement_plan(
        &self,
        entry: &BroadcastEntry,
        kind: ReplaceKind,
    ) -> Result<ReplacementPlan, WalletError> {
        if !entry.is_replaceable() {
            return Err(WalletError::InvalidTransaction(
                "transaction is not pending — cannot replace".into(),
            ));
        }
        let net = self.networks.active();
        if entry.chain_id != net.chain_id {
            return Err(WalletError::InvalidTransaction(format!(
                "broadcast is on chain {} but wallet is on {}",
                entry.chain_id, net.chain_id
            )));
        }
        let tx = entry.replacement_tx(kind)?;
        Ok(ReplacementPlan {
            signer: self.detached_sign_context()?,
            tx,
            label: kind.label(),
            replaces: entry.hash.clone(),
        })
    }
}

impl ReplacementPlan {
    /// Raise the fees to the current market if the bump alone falls short, then sign and
    /// broadcast. The receipt's entry records what it replaces.
    pub async fn execute(mut self) -> Result<BroadcastReceipt, WalletError> {
        self.floor_to_market().await;
        let mut receipt = self.signer.broadcast(self.tx, self.label).await?;
        receipt.entry.replaces = Some(self.replaces);
        Ok(receipt)
    }

    /// A stuck tx whose fee is under the base fee can't be rescued by a percentage bump
    /// of that same fee ([`floor_fees_to_market`]). Reads the network's current fee (no
    /// gas estimate: the limit is already set). If the read fails, the bumped fee is kept
    /// and the node decides, as before this floor existed.
    async fn floor_to_market(&mut self) {
        let market = match self.signer.rpc().adapter().await {
            Ok(adapter) => adapter
                .estimate_fee(&ChainTransaction::Evm(self.tx.clone()))
                .await
                .ok(),
            Err(_) => None,
        };
        if let Some(Fee {
            details:
                FeeDetails::Evm {
                    max_fee_per_gas,
                    max_priority_fee_per_gas,
                    ..
                },
            ..
        }) = market
        {
            floor_fees_to_market(
                &mut self.tx,
                max_fee_per_gas.as_deref(),
                max_priority_fee_per_gas.as_deref(),
            );
        } else {
            tracing::warn!("replacement: market fee unavailable, sending the bumped fee");
        }
    }
}
