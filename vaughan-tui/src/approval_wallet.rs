//! Which wallet signs: naming it on the approval card, and explaining when the
//! hardware device opened a different one.
//!
//! On a hardware wallet with passphrases (hidden wallets), the passphrase decides
//! which wallet the device opens — and several hidden wallets share one device and
//! one derivation path. Users enter the passphrase for the wallet they *think* is
//! signing, so the card must say which wallet that is (rule 4: show the full
//! request), and a mismatch must say which wallet the device opened instead.
//! Before this, a mismatch reached the dApp as a bare "internal error" and the
//! site asked to connect again, which looked like a USB fault (2026-12-10).
//!
//! Split out of `provider.rs`, which is at its size budget.

use std::sync::{Arc, Mutex};

use tokio::runtime::Handle;
use vaughan_core::core::WalletState;
use vaughan_core::error::WalletError;
use vaughan_provider::ProviderError;

use crate::provider::{
    describe_approval_with_fee, map_wallet_error, ApprovalKind, ApprovalPreview,
};

/// Approval preview for `kind`, opening with a `Wallet:` line when it signs.
///
/// Every kind that signs with the active (F3) wallet gets
/// `Wallet:  <label> (<address>)` as its first detail line.
pub fn describe_signing(
    kind: &ApprovalKind,
    wallet: &WalletState,
    handle: &Handle,
) -> Result<ApprovalPreview, ProviderError> {
    let mut preview = describe_approval_with_fee(kind, wallet, handle)?;
    if signs_with_active_wallet(kind) {
        if let Some(line) = signing_wallet_line(wallet) {
            preview.details.insert(0, line);
        }
    }
    Ok(preview)
}

/// True for approval kinds whose signature comes from the active (F3) wallet.
fn signs_with_active_wallet(kind: &ApprovalKind) -> bool {
    match kind {
        ApprovalKind::SendTransaction(_)
        | ApprovalKind::SignTransaction(_)
        | ApprovalKind::SignMessage { .. }
        | ApprovalKind::SignTypedData { .. }
        | ApprovalKind::McpProposal { .. } => true,
        // Connect/switch do not sign; a stealth sweep signs with stealth keys.
        ApprovalKind::Connect { .. }
        | ApprovalKind::SwitchChain { .. }
        | ApprovalKind::StealthSweep { .. } => false,
    }
}

/// `Wallet:  <label> (<address>)` for the active wallet, or `None` if locked.
fn signing_wallet_line(wallet: &WalletState) -> Option<String> {
    let address = wallet.active_address().ok()?;
    let label = wallet.active_account_label().ok()?;
    Some(format!("Wallet:  {label} ({address})"))
}

/// Error mapper for a hardware sign: like [`map_wallet_error`], but a
/// device/wallet mismatch names both wallets.
///
/// The mapper locks `wallet` briefly, so use it only after device I/O has
/// finished (it runs inside `map_err`, after the sign returned).
pub(crate) fn hw_err(
    wallet: &Arc<Mutex<WalletState>>,
) -> impl Fn(WalletError) -> ProviderError + '_ {
    move |e| match &e {
        WalletError::HardwareWalletMismatch { device, expected } => {
            let w = wallet.lock().unwrap_or_else(|p| p.into_inner());
            ProviderError::Internal(mismatch_message(device, expected, |a| label_for(&w, a)))
        }
        _ => map_wallet_error(e),
    }
}

/// What the TUI shows after a hardware sign: `Ok` = brief notice, `Err` = a
/// failure that stays until Enter (a one-second flash was unreadable).
///
/// A device reject is the user's own choice, so it stays brief. The dApp only
/// receives a sanitized code; the real reason is shown here.
pub(crate) fn hw_sign_notice(
    result: &Result<String, ProviderError>,
    success: Option<String>,
) -> Option<Result<String, String>> {
    match result {
        Ok(_) => success.map(Ok),
        Err(ProviderError::UserRejected) => Some(Ok("Signing rejected on the device".into())),
        Err(ProviderError::Internal(detail)) => Some(Err(detail.clone())),
        Err(other) => Some(Err(other.to_string())),
    }
}

/// Label of the saved wallet at `address` (case-insensitive), if any.
fn label_for(wallet: &WalletState, address: &str) -> Option<String> {
    wallet
        .account_choices()
        .ok()?
        .into_iter()
        .find_map(|(index, label)| {
            let a = wallet.account_address(index).ok()?;
            a.eq_ignore_ascii_case(address).then_some(label)
        })
}

/// Explain a device/wallet mismatch in wallet labels the user recognises.
///
/// Naming the wallet the device *did* open tells the user whether to re-enter
/// the passphrase or switch wallets.
fn mismatch_message(
    device: &str,
    expected: &str,
    label_for: impl Fn(&str) -> Option<String>,
) -> String {
    let selected = label_for(expected).unwrap_or_else(|| "the selected wallet".into());
    let (dev, exp) = (short_address(device), short_address(expected));
    match label_for(device) {
        Some(opened) => format!(
            "The device opened \"{opened}\" ({dev}) but \"{selected}\" ({exp}) is selected. \
             Enter {selected}'s passphrase, or select {opened} (F3, Enter) and reload the site."
        ),
        None => format!(
            "The device opened {dev}, not \"{selected}\" ({exp}) or any saved wallet. \
             Check the passphrase and try again."
        ),
    }
}

/// `0x1234…abcd` — enough to tell wallets apart in a one-line flash.
fn short_address(address: &str) -> String {
    match (
        address.get(..6),
        address.get(address.len().saturating_sub(4)..),
    ) {
        (Some(head), Some(tail)) if address.len() > 12 => format!("{head}…{tail}"),
        _ => address.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Unlocked wallet from the public BIP-39 test vector (test-only, no funds).
    fn unlocked_test_wallet() -> (tempfile::TempDir, WalletState) {
        let dir = tempfile::tempdir().unwrap();
        let mut w = WalletState::load(dir.path().join("w.json")).unwrap();
        let mnemonic = vaughan_core::security::hd_wallet::validate_mnemonic(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let password = secrecy::SecretString::from("CorrectHorse9!BatteryStaple".to_string());
        w.create(&password, mnemonic).unwrap();
        (dir, w)
    }

    #[test]
    fn signing_approvals_open_with_the_signing_wallet() {
        let (_dir, wallet) = unlocked_test_wallet();
        let address = wallet.active_address().unwrap().to_string();
        let label = wallet.active_account_label().unwrap().to_string();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let handle = rt.handle().clone();
        let typed = ApprovalKind::SignTypedData {
            address: address.clone(),
            typed_data: json!({"types": {}, "primaryType": "X", "domain": {}, "message": {}}),
        };
        let message = ApprovalKind::SignMessage {
            address: address.clone(),
            message: "hello".into(),
        };
        for kind in [typed, message] {
            let preview = describe_signing(&kind, &wallet, &handle).unwrap();
            assert_eq!(preview.details[0], format!("Wallet:  {label} ({address})"));
        }
        // Non-signing kinds get no wallet line.
        let switch = ApprovalKind::SwitchChain {
            chain_id: "0x1".into(),
            label: "Ethereum".into(),
        };
        let preview = describe_signing(&switch, &wallet, &handle).unwrap();
        assert!(!preview.details.iter().any(|l| l.starts_with("Wallet:")));
    }

    #[test]
    fn mismatch_names_the_wallet_the_device_opened() {
        let selected = "0x2222222222222222222222222222222222222222";
        let opened = "0x1111111111111111111111111111111111111111";
        let labels = |a: &str| match a {
            a if a.eq_ignore_ascii_case(selected) => Some("Main".to_string()),
            a if a.eq_ignore_ascii_case(opened) => Some("Hidden".to_string()),
            _ => None,
        };
        let msg = mismatch_message(opened, selected, labels);
        assert!(msg.contains("opened \"Hidden\" (0x1111…1111)"), "{msg}");
        assert!(msg.contains("\"Main\" (0x2222…2222) is selected"), "{msg}");
        assert!(msg.contains("F3"));

        // Unknown device wallet: say so instead of guessing a label.
        let unknown = "0x3333333333333333333333333333333333333333";
        let msg = mismatch_message(unknown, selected, labels);
        assert!(msg.contains("not \"Main\""), "{msg}");
        assert!(msg.contains("any saved wallet"), "{msg}");
    }

    #[test]
    fn hw_mismatch_names_the_active_wallet_and_is_not_a_user_reject() {
        let (_dir, wallet) = unlocked_test_wallet();
        let active = wallet.active_address().unwrap().to_string();
        let label = wallet.active_account_label().unwrap().to_string();
        let wallet = Arc::new(Mutex::new(wallet));
        let err = hw_err(&wallet)(WalletError::HardwareWalletMismatch {
            device: "0x1111111111111111111111111111111111111111".into(),
            expected: active,
        });
        match err {
            ProviderError::Internal(msg) => {
                assert!(msg.contains(&format!("not \"{label}\"")), "{msg}")
            }
            other => panic!("expected Internal, got {other:?}"),
        }
        // Other errors keep the usual mapping.
        let other = hw_err(&wallet)(WalletError::SigningFailed("rejected on Trezor".into()));
        assert!(matches!(other, ProviderError::UserRejected));
    }

    #[test]
    fn hw_sign_notice_keeps_failures_and_softens_rejects() {
        let failed = Err(ProviderError::Internal(
            "Trezor not ready — check USB".into(),
        ));
        assert_eq!(
            hw_sign_notice(&failed, None),
            Some(Err("Trezor not ready — check USB".into()))
        );
        let rejected = Err(ProviderError::UserRejected);
        assert!(matches!(hw_sign_notice(&rejected, None), Some(Ok(_))));
        let ok = Ok("0xsig".to_string());
        assert_eq!(hw_sign_notice(&ok, None), None);
        assert_eq!(
            hw_sign_notice(&ok, Some("signed".into())),
            Some(Ok("signed".into()))
        );
    }

    #[test]
    fn short_address_keeps_short_input() {
        assert_eq!(short_address("0xabc"), "0xabc");
        assert_eq!(
            short_address("0x1234567890abcdef1234567890abcdef12345678"),
            "0x1234…5678"
        );
    }
}
