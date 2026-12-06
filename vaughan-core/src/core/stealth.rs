//! Wallet-level ERC-5564 send / scan / sweep used by the TUI.

use std::str::FromStr;

use alloy::primitives::{Address, U256};
use alloy::providers::Provider;
use alloy::rpc::types::Filter;
use alloy::signers::local::PrivateKeySigner;
use alloy::signers::Signer;

use crate::chains::evm::adapter::EvmAdapter;
use crate::chains::{ChainAdapter, ChainTransaction, EvmTransaction, Fee, FeeDetails, TxHash};
use crate::core::transaction::TransactionService;
use crate::core::wallet::{DetachedSignContext, NetworkRpcSnapshot, WalletState};
use crate::error::WalletError;
use crate::security::stealth::{
    announcement_topic0, check_stealth_address, compute_stealth_key, encode_announce_calldata,
    generate_stealth_address, native_announce_metadata, stealth_announcement_from_log,
    stealth_signer, StealthAnnouncement, StealthMetaAddress, StealthMetaKeys, ERC5564_ANNOUNCER,
};

/// First PulseChain testnet v4 block that contains the canonical announcer.
const ANNOUNCER_FROM_BLOCK_943: u64 = 25_174_175;

/// Result of paying a stealth meta-address (native transfer + announce).
#[derive(Debug, Clone)]
pub struct StealthSendResult {
    pub stealth_address: Address,
    pub pay_tx: TxHash,
    pub announce_tx: TxHash,
}

/// A scanned announcement that belongs to this wallet, plus on-chain balance.
#[derive(Debug, Clone)]
pub struct StealthNote {
    pub announcement: StealthAnnouncement,
    pub balance_wei: U256,
    pub balance_formatted: String,
}

impl WalletState {
    /// `st:<short>:0x…` meta-address for the unlocked vault on the active chain.
    pub fn stealth_uri(&self) -> Result<String, WalletError> {
        let keys = self.unlocked_accounts()?.stealth_keys()?;
        let short = self.networks().active().eip3770_short_name();
        Ok(keys.meta_address().to_uri(short))
    }

    /// Prepare a one-time stealth destination from a recipient meta-address URI.
    pub fn prepare_stealth_payment(
        &self,
        recipient_uri: &str,
    ) -> Result<StealthAnnouncement, WalletError> {
        let _ = self.unlocked_accounts()?;
        let meta = StealthMetaAddress::parse(recipient_uri)?;
        generate_stealth_address(&meta, None)
    }

    /// Native transfer to the stealth address plus `announce()` on the canonical
    /// announcer. Fails if the announcer has no code on this chain.
    ///
    /// Callers holding the wallet behind a mutex should take
    /// [`Self::stealth_send_plan`] under the guard and execute it after releasing it.
    pub async fn send_stealth(
        &self,
        announcement: &StealthAnnouncement,
        value_wei: &str,
    ) -> Result<StealthSendResult, WalletError> {
        self.stealth_send_plan(announcement, value_wei)?
            .execute()
            .await
    }

    /// Build both transactions of a stealth payment and capture the signer, with no
    /// network I/O. Every input check (amount, recipient, unlock) happens here, before
    /// anything is sent.
    pub fn stealth_send_plan(
        &self,
        announcement: &StealthAnnouncement,
        value_wei: &str,
    ) -> Result<StealthSendPlan, WalletError> {
        let value = U256::from_str(value_wei)
            .map_err(|_| WalletError::InvalidAmount(format!("invalid amount: {value_wei}")))?;
        let pay_tx =
            self.build_native_transfer(&format!("{:#x}", announcement.stealth_address), value_wei)?;
        let metadata = native_announce_metadata(announcement.view_tag, value);
        let data = encode_announce_calldata(announcement, &metadata);
        let from = self.unlocked_accounts()?.active_address();
        let net = self.networks().active();
        let ChainTransaction::Evm(announce_tx) = TransactionService::new().build_contract_call(
            from,
            format!("{ERC5564_ANNOUNCER:#x}"),
            &data.to_string(),
            "0",
            net.chain_id,
        )?
        else {
            return Err(WalletError::InvalidTransaction(
                "expected an EVM transaction".into(),
            ));
        };
        Ok(StealthSendPlan {
            signer: self.detached_sign_context()?,
            stealth_address: announcement.stealth_address,
            pay_tx,
            announce_tx,
        })
    }

    /// Scan announcer logs for notes owned by this vault that can still be swept.
    ///
    /// Leftover gas dust after a sweep is omitted: a note must cover sweep gas.
    /// Callers holding the wallet behind a mutex should take
    /// [`Self::stealth_scan_context`] under the guard and scan after releasing it.
    pub async fn scan_stealth_notes(&self) -> Result<Vec<StealthNote>, WalletError> {
        self.stealth_scan_context()?.scan().await
    }

    /// Everything a stealth scan needs, detached from [`WalletState`] so no wallet
    /// lock is held across its RPCs. Holds the vault's stealth keys (zeroized on drop).
    pub fn stealth_scan_context(&self) -> Result<StealthScanContext, WalletError> {
        let accounts = self.unlocked_accounts()?;
        let keys = accounts.stealth_keys()?;
        let owner = accounts.active_address().to_string();
        let net = self.networks().active();
        let (rpc_url, fallback_rpc_urls) = self.rpc_endpoints_for(net);
        Ok(StealthScanContext {
            keys,
            owner,
            rpc: NetworkRpcSnapshot {
                rpc_url,
                fallback_rpc_urls,
                chain_id: net.chain_id,
                network_name: net.name.clone(),
            },
        })
    }

    /// Sweep a scanned note back to the active public account.
    pub async fn sweep_stealth_note(&self, note: &StealthNote) -> Result<TxHash, WalletError> {
        let keys = self.unlocked_accounts()?.stealth_keys()?;
        let dest = self.unlocked_accounts()?.active_address().to_string();
        let sk = compute_stealth_key(&keys, &note.announcement)?;
        let signer: PrivateKeySigner =
            stealth_signer(sk).with_chain_id(Some(self.networks().active().chain_id));
        let net = self.networks().active();
        let (primary, fallbacks) = self.rpc_endpoints_for(net);
        let adapter =
            EvmAdapter::with_signer(&primary, net.chain_id, &net.name, signer, &fallbacks).await?;
        let from = format!("{:#x}", note.announcement.stealth_address);
        let mut tx = TransactionService::new().build_native_transfer(
            &from,
            &dest,
            note.balance_wei.to_string(),
            net.chain_id,
        )?;
        let fee = adapter.estimate_fee(&tx).await?;
        let gas_cost = stealth_gas_cost_wei(&fee)?;
        if note.balance_wei <= gas_cost {
            return Err(WalletError::InvalidAmount(
                "stealth note is too small to cover sweep gas (sender stipend too low)".into(),
            ));
        }
        let send_wei = note.balance_wei - gas_cost;
        let ChainTransaction::Evm(ref mut evm) = tx else {
            return Err(WalletError::InvalidTransaction(
                "expected an EVM transaction".into(),
            ));
        };
        evm.value = send_wei.to_string();
        TransactionService::new().apply_fee(&mut tx, &fee)?;
        adapter.send_transaction(tx).await
    }

    /// Privacy warning shown before any stealth sweep.
    ///
    /// A sweep pays gas from the stealth note's own balance, so it does not
    /// reveal an external funder — but it sends the remainder to the active
    /// public account, creating an on-chain link between the stealth address
    /// and that public address. `None` when the wallet is locked.
    pub fn stealth_sweep_linkage_warning(&self) -> Option<String> {
        let dest = self.unlocked_accounts().ok()?.active_address().to_string();
        Some(format!(
            "Sweeping links this stealth address to your public wallet {dest} on-chain. \
             Anyone watching the stealth address can see the funds move there."
        ))
    }
}

/// A ready-to-send stealth payment from [`WalletState::stealth_send_plan`]: the
/// native transfer, the `announce()` call, and the active signer. Not `Clone`/`Debug`:
/// it holds the signer.
pub struct StealthSendPlan {
    signer: DetachedSignContext,
    stealth_address: Address,
    pay_tx: EvmTransaction,
    announce_tx: EvmTransaction,
}

impl StealthSendPlan {
    /// Check the announcer exists, then pay and announce (in that order, one signer).
    pub async fn execute(self) -> Result<StealthSendResult, WalletError> {
        let adapter = self.signer.rpc().adapter().await?;
        require_announcer_on(&adapter).await?;
        let pay = self.signer.broadcast(self.pay_tx, "Send").await?;
        let announce = self.signer.broadcast(self.announce_tx, "tx").await?;
        Ok(StealthSendResult {
            stealth_address: self.stealth_address,
            pay_tx: TxHash(pay.hash),
            announce_tx: TxHash(announce.hash),
        })
    }
}

/// Detached stealth-scan inputs from [`WalletState::stealth_scan_context`]: the
/// vault's stealth keys, the active public address, and the active network's RPC.
/// Deliberately not `Clone`/`Debug` — it carries the viewing and spending keys.
pub struct StealthScanContext {
    keys: StealthMetaKeys,
    owner: String,
    rpc: NetworkRpcSnapshot,
}

impl StealthScanContext {
    /// See [`WalletState::scan_stealth_notes`].
    pub async fn scan(&self) -> Result<Vec<StealthNote>, WalletError> {
        let keys = &self.keys;
        let adapter = self.rpc.adapter().await?;
        require_announcer_on(&adapter).await?;
        let min_sweep = min_sweep_wei(&adapter, &self.owner, self.rpc.chain_id).await?;
        let latest = adapter
            .with_provider(|provider| async move {
                provider
                    .get_block_number()
                    .await
                    .map_err(|e| WalletError::RpcError(e.to_string()))
            })
            .await?;
        let from = announcer_from_block(self.rpc.chain_id, latest);
        let filter = Filter::new()
            .address(ERC5564_ANNOUNCER)
            .event_signature(announcement_topic0())
            .from_block(from)
            .to_block(latest);
        let logs = adapter
            .with_provider(|provider| {
                let filter = filter.clone();
                async move {
                    provider
                        .get_logs(&filter)
                        .await
                        .map_err(|e| WalletError::RpcError(e.to_string()))
                }
            })
            .await?;
        let spend_pk = keys.meta_address().spending_pubkey;
        let mut notes = Vec::new();
        for log in logs {
            let Ok(announcement) = stealth_announcement_from_log(&log) else {
                continue;
            };
            if !check_stealth_address(keys.viewing_key(), &spend_pk, &announcement)? {
                continue;
            }
            let addr = announcement.stealth_address;
            let balance = adapter.get_balance(&format!("{addr:#x}")).await?;
            let raw = U256::from_str(&balance.raw).unwrap_or(U256::ZERO);
            if raw <= min_sweep {
                continue;
            }
            notes.push(StealthNote {
                announcement,
                balance_wei: raw,
                balance_formatted: format!("{} {}", balance.formatted, balance.token.symbol),
            });
        }
        Ok(notes)
    }
}

/// Conservative sweep cost (`gas_limit * max_fee`) used to hide leftover dust.
async fn min_sweep_wei(
    adapter: &EvmAdapter,
    from: &str,
    chain_id: u64,
) -> Result<U256, WalletError> {
    let dummy = TransactionService::new().build_native_transfer(from, from, "1", chain_id)?;
    let fee = adapter.estimate_fee(&dummy).await?;
    stealth_gas_cost_wei(&fee)
}

async fn require_announcer_on(adapter: &EvmAdapter) -> Result<(), WalletError> {
    let code = adapter
        .with_provider(|provider| async move {
            provider
                .get_code_at(ERC5564_ANNOUNCER)
                .await
                .map_err(|e| WalletError::RpcError(e.to_string()))
        })
        .await?;
    if code.is_empty() {
        return Err(WalletError::Other(
            "stealth announcer is not deployed on this network (PulseChain testnet 943 for now)"
                .into(),
        ));
    }
    Ok(())
}

fn announcer_from_block(chain_id: u64, latest: u64) -> u64 {
    match chain_id {
        // Live 943: skip pre-deploy history. Local anvil reuses chain id 943
        // with a tiny head, so `min(deploy, latest)` would equal `latest` and
        // miss notes once later blocks are mined.
        943 if latest < ANNOUNCER_FROM_BLOCK_943 => 0,
        943 => ANNOUNCER_FROM_BLOCK_943,
        _ => latest.saturating_sub(50_000),
    }
}

fn stealth_gas_cost_wei(fee: &Fee) -> Result<U256, WalletError> {
    match &fee.details {
        FeeDetails::Evm {
            gas_limit,
            max_fee_per_gas,
            ..
        } => {
            let max_fee = max_fee_per_gas
                .as_deref()
                .ok_or_else(|| WalletError::GasEstimationFailed("missing max fee".into()))?;
            let parsed = U256::from_str(max_fee)
                .map_err(|_| WalletError::InvalidAmount(format!("invalid max fee: {max_fee}")))?;
            Ok(U256::from(*gas_limit) * parsed)
        }
        _ => Err(WalletError::GasEstimationFailed(
            "expected EVM fee details".into(),
        )),
    }
}

/// Re-export for TUI matching of recipient fields.
pub fn looks_like_stealth_uri(s: &str) -> bool {
    StealthMetaAddress::looks_like_uri(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn announcer_from_block_uses_genesis_on_anvil_sized_heads() {
        assert_eq!(announcer_from_block(943, 0), 0);
        assert_eq!(announcer_from_block(943, 12), 0);
        assert_eq!(announcer_from_block(943, 25_174_174), 0);
        assert_eq!(announcer_from_block(943, 25_174_175), 25_174_175);
        assert_eq!(announcer_from_block(943, 30_000_000), 25_174_175);
    }
}
