//! RAILGUN background jobs (opt-in `railgun` feature): local unshield proving.
//!
//! Runs on the job thread, off the UI. The wallet mutex is held only for
//! short reads, never across the proof. Spending keys are derived last and
//! dropped (zeroized) inside `prove_unshield` as soon as the proof exists.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use alloy::primitives::Address;
use tokio::runtime::Handle;
use vaughan_core::chains::evm::utils::parse_address;
use vaughan_core::core::WalletState;
use vaughan_core::error::WalletError;
use vaughan_railgun::cache::{self, CacheKey};
use vaughan_railgun::deployment;
use vaughan_railgun::keys::RailgunAccount;
use vaughan_railgun::proving::ProofFiles;
use vaughan_railgun::scan;
use vaughan_railgun::transact::{SpendingAccount, UnshieldPreview, UnshieldTransactionProposal};
use vaughan_railgun::unshield::{self, circuit_size};

use super::UiJobResult;

/// What [`super::UiJob::ProveUnshield`] proves. Public data only; the job
/// derives and drops the spending keys itself.
#[derive(Debug, Clone)]
pub struct ProveUnshield {
    /// Public wallet the preview was made for; the job refuses if it changed.
    pub owner: Address,
    /// Network the preview was made for; the job refuses if it changed.
    pub chain_id: u64,
    pub preview: UnshieldPreview,
    /// The user confirmed downloading a missing proving file.
    pub download: bool,
}

/// Run [`super::UiJob::ProveUnshield`].
pub(crate) fn prove(
    wallet: &Arc<Mutex<WalletState>>,
    handle: &Handle,
    job: ProveUnshield,
) -> UiJobResult {
    UiJobResult::UnshieldProof(run(wallet, handle, job))
}

fn run(
    wallet: &Arc<Mutex<WalletState>>,
    handle: &Handle,
    job: ProveUnshield,
) -> Result<UnshieldTransactionProposal, WalletError> {
    let ProveUnshield {
        owner,
        chain_id,
        preview,
        download,
    } = job;
    let (dep, account, profile_dir, urls) = {
        let w = wallet.lock().unwrap_or_else(|e| e.into_inner());
        ensure_unchanged(&w, owner, chain_id)?;
        let dep = deployment::for_chain(chain_id)
            .filter(|_| deployment::shield_enabled(chain_id))
            .ok_or_else(|| {
                WalletError::NetworkError("RAILGUN unshield is Sepolia-only for now".into())
            })?;
        let account = w.with_hd_seed(RailgunAccount::from_seed)??;
        let profile_dir = w
            .path()
            .parent()
            .map(PathBuf::from)
            .ok_or_else(|| WalletError::Other("missing profile directory".into()))?;
        (dep, account, profile_dir, w.active_rpc_url_list()?)
    };

    let key = CacheKey::derive(&account)?;
    let path = cache::cache_path(&profile_dir, chain_id, account.hd_index());
    let state = cache::load(&path, &key, &dep, account.hd_index())?.ok_or_else(|| {
        WalletError::Other("No scanned notes in cache. Press 'r' in the Private panel.".into())
    })?;
    let utxos: Vec<_> = state
        .utxos()
        .iter()
        .filter(|w| !w.is_spent())
        .map(|w| w.utxo.clone())
        .collect();

    let mut files = ProofFiles::offline(&profile_dir)?;
    if download {
        files = files.with_download_consent();
    }
    let (inputs, outputs) = circuit_size(&utxos, preview.token, preview.amount)?;
    if !files.has(inputs, outputs) && !files.can_download() {
        return Err(WalletError::Other(format!(
            "proving file {inputs}x{outputs} isn't on disk and no download was confirmed"
        )));
    }

    let url = urls
        .first()
        .ok_or_else(|| WalletError::NetworkError("no RPC configured".into()))?;
    let provider = scan::connect(url)?;

    // Spending keys last, for the shortest life.
    let spender = {
        let w = wallet.lock().unwrap_or_else(|e| e.into_inner());
        ensure_unchanged(&w, owner, chain_id)?;
        w.with_hd_seed(SpendingAccount::from_seed)??
    };
    handle.block_on(unshield::prove_unshield(
        &provider,
        &dep,
        spender,
        state.forest(),
        &utxos,
        preview,
        &files,
    ))
}

/// The preview was made for `owner` on `chain_id`; refuse if either changed.
fn ensure_unchanged(w: &WalletState, owner: Address, chain_id: u64) -> Result<(), WalletError> {
    let active = parse_address(w.active_address()?)?;
    if active != owner || w.networks().active().chain_id != chain_id {
        return Err(WalletError::InvalidTransaction(
            "the active wallet or network changed since the preview; start the unshield again"
                .into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlocked_wallet() -> (tempfile::TempDir, WalletState) {
        let dir = tempfile::tempdir().unwrap();
        let mut w = WalletState::load(dir.path().join("w.json")).unwrap();
        let mnemonic = vaughan_core::security::hd_wallet::validate_mnemonic(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let password = secrecy::SecretString::from("CorrectHorse9!BatteryStaple".to_string());
        w.create(&password, mnemonic).unwrap();
        w.set_active_network("sepolia").unwrap();
        (dir, w)
    }

    #[test]
    fn refuses_when_wallet_or_network_changed() {
        let (_d, mut w) = unlocked_wallet();
        let owner = parse_address(w.active_address().unwrap()).unwrap();
        let sepolia = deployment::SEPOLIA_CHAIN_ID;
        assert!(ensure_unchanged(&w, owner, sepolia).is_ok());
        assert!(ensure_unchanged(&w, Address::repeat_byte(9), sepolia).is_err());
        w.set_active_network("pulsechain").unwrap();
        let e = ensure_unchanged(&w, owner, sepolia).unwrap_err();
        assert!(e.to_string().contains("changed since the preview"), "{e}");
    }
}
