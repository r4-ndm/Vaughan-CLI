//! Cancel / speed-up of a pending broadcast, split so no wallet lock is held while sending.
//!
//! [`WalletState::replacement_plan`] does every check and builds the replacement tx
//! with no I/O, then captures a [`DetachedSignContext`]. [`ReplacementPlan::execute`]
//! signs and broadcasts without touching [`WalletState`], so a TUI job can take the
//! plan under the mutex and send after releasing it. `replace_broadcast` is the two
//! composed — one implementation for every caller.

use super::{DetachedSignContext, WalletState};
use crate::chains::EvmTransaction;
use crate::core::broadcasts::{BroadcastEntry, BroadcastReceipt, ReplaceKind};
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
    /// Sign and broadcast the replacement; the receipt's entry records what it replaces.
    pub async fn execute(self) -> Result<BroadcastReceipt, WalletError> {
        let mut receipt = self.signer.broadcast(self.tx, self.label).await?;
        receipt.entry.replaces = Some(self.replaces);
        Ok(receipt)
    }
}
