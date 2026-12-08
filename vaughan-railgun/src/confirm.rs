//! When a just-sent shield or unshield will show up in a scan.
//!
//! The scan stays [`ScanOptions::confirmations`] blocks behind the head so a
//! shallow reorg can't leave it holding notes that vanished. A transaction
//! mined in block `b` is therefore scanned once the head reaches
//! `b + confirmations`. The Private panel uses this to show a countdown and
//! rescan by itself instead of asking the user to guess when to press `r`.

use alloy::primitives::B256;
use alloy::providers::Provider;
use vaughan_core::error::WalletError;

use crate::scan::ScanOptions;

/// Confirmations a scan waits for (same setting the scan itself uses).
#[must_use]
pub fn needed() -> u64 {
    ScanOptions::default().confirmations
}

/// Confirmations so far for a transaction mined in `block`, capped at
/// [`needed`]: blocks on top of it, as the scan counts them.
#[must_use]
pub fn so_far(block: u64, head: u64) -> u64 {
    head.saturating_sub(block).min(needed())
}

/// True once a scan to `head` includes `block`.
#[must_use]
pub fn scan_includes(block: u64, head: u64) -> bool {
    head >= block.saturating_add(needed())
}

/// Where a sent transaction is relative to the scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Not mined yet.
    Pending,
    /// Mined in `block`, with `so_far` of [`needed`] confirmations.
    Confirming { block: u64, so_far: u64 },
    /// A scan now includes it.
    Ready,
}

/// One check of `tx` against the current head.
///
/// # Errors
/// `RpcError` when the receipt or head lookup fails.
pub async fn check<P: Provider>(provider: &P, tx: B256) -> Result<Wait, WalletError> {
    let Some(block) = mined_block(provider, tx).await? else {
        return Ok(Wait::Pending);
    };
    let head = provider
        .get_block_number()
        .await
        .map_err(|e| WalletError::RpcError(format!("block number: {e}")))?;
    Ok(if scan_includes(block, head) {
        Wait::Ready
    } else {
        Wait::Confirming {
            block,
            so_far: so_far(block, head),
        }
    })
}

/// Block the transaction was mined in, or `None` while it's still pending.
///
/// # Errors
/// `RpcError` when the receipt lookup fails.
pub async fn mined_block<P: Provider>(provider: &P, tx: B256) -> Result<Option<u64>, WalletError> {
    let receipt = provider
        .get_transaction_receipt(tx)
        .await
        .map_err(|e| WalletError::RpcError(format!("transaction receipt: {e}")))?;
    Ok(receipt.and_then(|r| r.block_number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_scan_target() {
        // The scan reads up to head - needed(); a tx in `block` is included
        // exactly when that reaches it.
        let block = 12_297_339;
        for head in block..block + 10 {
            let scan_target = head - needed();
            assert_eq!(scan_includes(block, head), scan_target >= block, "{head}");
        }
        assert_eq!(needed(), 6);
    }

    #[test]
    fn counts_up_to_needed() {
        assert_eq!(so_far(100, 99), 0); // head behind (another RPC node)
        assert_eq!(so_far(100, 100), 0);
        assert_eq!(so_far(100, 103), 3);
        assert_eq!(so_far(100, 106), 6);
        assert_eq!(so_far(100, 500), 6);
    }
}
