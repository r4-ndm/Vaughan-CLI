//! Account reads that run on a detached [`ChromeRpcSnapshot`], not on [`WalletState`].
//!
//! The TUI's rule (`spawn_job`) is that the wallet mutex is never held across an RPC.
//! A method on `&WalletState` that awaits an RPC returns a future borrowing the guard,
//! so a caller cannot release the lock first. These bodies therefore live on the
//! snapshot, which owns everything they need. `WalletState::{activity,
//! list_allowances}` delegate here through [`WalletState::account_read_context`], so
//! there is one implementation and the lock-free path is the only path.
//!
//! [`WalletState`]: super::WalletState
//! [`WalletState::account_read_context`]: super::WalletState::account_read_context

use std::str::FromStr;

use alloy::primitives::{Address, U256};

use super::ChromeRpcSnapshot;
use crate::chains::{AllowanceEntry, ChainAdapter, TxRecord};
use crate::core::aggregator::OFFICIAL_AGG_ROUTERS;
use crate::core::bridge::OFFICIAL_ROUTERS;
use crate::core::dex_routers_labeled;
use crate::core::persistence::CustomToken;
use crate::error::WalletError;

impl ChromeRpcSnapshot {
    /// Recent ERC-20 Transfer activity for the snapshotted account (newest first).
    pub async fn activity(&self, limit: u32) -> Result<Vec<TxRecord>, WalletError> {
        let adapter = self.adapter().await?;
        adapter.get_transaction_history(&self.address, limit).await
    }

    /// Non-zero allowances of held ERC-20s (native + curated + `extras`, the user's
    /// custom tokens for this chain) against known Ag / Dex / Bridge spenders.
    pub async fn list_allowances(
        &self,
        extras: &[String],
    ) -> Result<Vec<AllowanceEntry>, WalletError> {
        let owner = Address::from_str(&self.address).map_err(|_| {
            WalletError::InvalidTransaction(format!("active address: {}", self.address))
        })?;
        let adapter = self.adapter().await?;
        let assets = adapter.get_assets(&self.address, extras).await?;

        let mut spenders: Vec<(Address, &'static str)> = dex_routers_labeled(self.chain_id);
        for s in OFFICIAL_AGG_ROUTERS {
            if let Ok(a) = Address::from_str(s) {
                spenders.push((a, "Ag"));
            }
        }
        if self.chain_id == 369 || self.chain_id == 943 {
            for s in OFFICIAL_ROUTERS {
                if let Ok(a) = Address::from_str(s) {
                    spenders.push((a, "Bridge"));
                }
            }
        }
        // Dedup spenders
        spenders.sort_by_key(|(a, _)| *a);
        spenders.dedup_by_key(|(a, _)| *a);

        let mut out = Vec::new();
        for bal in &assets {
            let Some(ref ca) = bal.token.contract_address else {
                continue;
            };
            let Ok(token) = Address::from_str(ca) else {
                continue;
            };
            for (spender, label) in &spenders {
                match adapter.get_erc20_allowance(token, owner, *spender).await {
                    Ok(amount) if amount > U256::ZERO => {
                        out.push(AllowanceEntry {
                            token: format!("{token:#x}"),
                            token_symbol: bal.token.symbol.clone(),
                            token_decimals: bal.token.decimals,
                            spender: format!("{spender:#x}"),
                            spender_label: (*label).to_string(),
                            amount: amount.to_string(),
                        });
                    }
                    _ => {}
                }
            }
        }
        Ok(out)
    }

    /// Validate an ERC-20 (it answers `balanceOf` for this account and has metadata)
    /// and resolve it to a checksummed [`CustomToken`] for this chain. Read-only; pair
    /// with `WalletState::add_custom_token` to persist.
    pub async fn fetch_custom_token(
        &self,
        token_address: &str,
    ) -> Result<CustomToken, WalletError> {
        let adapter = self.adapter().await?;
        let _ = adapter
            .get_token_balance(token_address, &self.address)
            .await?;
        let (symbol, name, decimals) = adapter.get_token_metadata(token_address).await?;
        let address = Address::from_str(token_address.trim())
            .map(|a| format!("{a:#x}"))
            .map_err(|_| WalletError::InvalidTransaction("invalid token address".into()))?;
        Ok(CustomToken {
            chain_id: self.chain_id,
            address,
            symbol,
            name,
            decimals,
        })
    }
}
