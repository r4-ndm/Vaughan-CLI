//! Phase 3: prove an ERC-20 unshield locally and check the result before it
//! reaches the approval card.
//!
//! Order of operations (CLAUDE.md rule 4 two-step flow, see
//! `docs/decisions/railgun-go-no-go.md`):
//!
//! 1. [`circuit_size`] says which proving file is needed, so the UI can ask
//!    for download consent *before* any keys are touched.
//! 2. [`prove_unshield`] builds and proves with railgun-rust, then drops the
//!    spending keys.
//! 3. [`check_unshield_call`] decodes the exact calldata that will be signed
//!    and requires it to be one normal unshield of the requested token and
//!    amount to the requested recipient, bound to this chain and contract.
//! 4. [`check_change_outputs`] decrypts every change output in that calldata
//!    with our viewing key and requires it to hash to the on-chain commitment:
//!    the change provably pays us, in this token, the previewed amount.
//! 5. Every Merkle root the proof used is looked up in the contract's root
//!    history, so a lying RPC can't make us sign a proof the chain will reject.
//!
//! Scope for now: single-proof unshields only (1–10 notes in one tree), ERC-20
//! only. Native unwrap via RelayAdapt and multi-proof batches come later.
//! RAILGUN takes its unshield fee out of the unshielded value
//! ([`unshield_fee_bps`]); the recipient receives `amount - fee`.

use alloy::primitives::{Address, B256, U256};
use alloy::providers::Provider;
use alloy::sol;
use alloy::sol_types::SolCall;
use broadcaster_core::contracts::railgun::transactCall;
use broadcaster_core::crypto::railgun::ViewingKeyData;
use broadcaster_core::crypto::shared_key::shared_symmetric_key;
use broadcaster_core::notes::Note;
use broadcaster_core::utxo::Utxo;
use merkletree::tree::MerkleForest;
use vaughan_core::error::WalletError;
use zeroize::Zeroize;

use crate::deployment::RailgunDeployment;
use crate::proving::ProofFiles;
use crate::transact::{
    transaction_builder, unshield_request, unshield_selection_info, verify_merkle_root,
    SpendingAccount, UnshieldPreview, UnshieldTransactionProposal,
};

/// Most notes one proof can spend (largest RAILGUN transact circuit input count).
const MAX_SINGLE_PROOF_INPUTS: usize = 10;

/// `BoundParams.unshield` value for a normal unshield (`UnshieldType.NORMAL`).
const UNSHIELD_NORMAL: u8 = 1;

/// `TokenData.tokenType` for ERC-20 (`TokenType.ERC20`).
const TOKEN_ERC20: u8 = 0;

sol! {
    #[sol(rpc)]
    interface IRailgunUnshieldFee {
        function unshieldFee() external view returns (uint120);
    }
}

/// RAILGUN's current unshield fee in basis points, read from the contract.
///
/// # Errors
/// `RpcError` when the call fails; `Other` when the value is out of range.
pub async fn unshield_fee_bps<P: Provider>(
    provider: &P,
    deployment: &RailgunDeployment,
) -> Result<u16, WalletError> {
    let fee = IRailgunUnshieldFee::new(deployment.contract, provider)
        .unshieldFee()
        .call()
        .await
        .map_err(|e| WalletError::RpcError(format!("RAILGUN unshield fee: {e}")))?;
    u16::try_from(fee.to::<u128>())
        .ok()
        .filter(|bps| u64::from(*bps) < 10_000)
        .ok_or_else(|| WalletError::Other(format!("RAILGUN unshield fee out of range: {fee}")))
}

/// Proving circuit `(inputs, outputs)` for unshielding `amount` of `token`.
///
/// Uses railgun-rust's own note selection, so it names the file the prover
/// will load.
///
/// # Errors
/// `InvalidAmount` when the notes don't cover `amount`; `InvalidTransaction`
/// when the unshield would need more than one proof (not supported yet).
pub fn circuit_size(
    utxos: &[Utxo],
    token: Address,
    amount: U256,
) -> Result<(usize, usize), WalletError> {
    let info = unshield_selection_info(utxos, token, amount, false)
        .map_err(|e| WalletError::InvalidAmount(format!("note selection: {e:?}")))?;
    if info.transaction_count != 1 || info.input_count > MAX_SINGLE_PROOF_INPUTS {
        return Err(WalletError::InvalidTransaction(format!(
            "this unshield needs {} proofs ({} notes); Vaughan proves one at a time for now — \
             unshield a smaller amount",
            info.transaction_count, info.input_count
        )));
    }
    Ok((
        info.input_count,
        info.private_output_count + info.public_output_count,
    ))
}

/// What [`check_unshield_call`] found in a verified `transact` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedUnshield {
    /// Commitment tree the proof spends from.
    pub tree_number: u32,
    /// Merkle root the proof was made against (must be in the root history).
    pub merkle_root: B256,
    /// Notes spent.
    pub nullifiers: usize,
}

/// Decode `calldata` (to be sent to `to`) and require exactly one normal
/// ERC-20 unshield of `amount` of `token` to `recipient` on this deployment.
///
/// Pure: no network. The caller still checks `merkle_root` on-chain.
///
/// # Errors
/// `InvalidTransaction` naming the first mismatch.
pub fn check_unshield_call(
    deployment: &RailgunDeployment,
    to: Address,
    calldata: &[u8],
    token: Address,
    recipient: Address,
    amount: U256,
) -> Result<CheckedUnshield, WalletError> {
    let bad = |what: &str| WalletError::InvalidTransaction(format!("RAILGUN unshield: {what}"));
    if to != deployment.contract {
        return Err(bad("call isn't to the RAILGUN contract"));
    }
    let call = transactCall::abi_decode(calldata).map_err(|_| bad("calldata isn't `transact`"))?;
    let [tx] = call._transactions.as_slice() else {
        return Err(bad("expected exactly one proof"));
    };
    let bound = &tx.boundParams;
    if bound.chainID != deployment.chain_id {
        return Err(bad("proof is bound to another chain"));
    }
    if bound.adaptContract != Address::ZERO {
        return Err(bad("proof is bound to an adapt contract"));
    }
    if bound.unshield != UNSHIELD_NORMAL {
        return Err(bad("not a normal unshield"));
    }
    let pre = &tx.unshieldPreimage;
    if pre.token.tokenType != TOKEN_ERC20
        || pre.token.tokenAddress != token
        || !pre.token.tokenSubID.is_zero()
    {
        return Err(bad("token differs from the request"));
    }
    // A normal unshield's npk is the recipient address, left-padded.
    if pre.npk != recipient.into_word() {
        return Err(bad("recipient differs from the request"));
    }
    if U256::from(pre.value) != amount {
        return Err(bad("amount differs from the request"));
    }
    // The unshield is the last commitment; everything before it is change.
    if tx.commitments.is_empty() || tx.nullifiers.is_empty() {
        return Err(bad("proof has no inputs or outputs"));
    }
    if bound.commitmentCiphertext.len() + 1 != tx.commitments.len() {
        return Err(bad("change outputs don't match their ciphertexts"));
    }
    Ok(CheckedUnshield {
        tree_number: u32::from(bound.treeNumber),
        merkle_root: tx.merkleRoot,
        nullifiers: tx.nullifiers.len(),
    })
}

/// Require every change output in a `transact` call to pay the wallet with
/// `viewing` keys, in `token`, adding up to exactly `change`.
///
/// Follows railgun-rust's own scanner: derive the shared key from the
/// output's blinded sender key, decrypt, then accept only if the note's
/// commitment equals the commitment the proof puts on-chain. Decryption alone
/// proves nothing (the recipient key is computed from *our* master key); the
/// hash match is what shows the note was built for us. Pure: no network.
///
/// # Errors
/// `InvalidTransaction` when an output isn't ours, is another token, or the
/// total differs from `change`; also on calldata [`check_unshield_call`] would
/// refuse.
pub fn check_change_outputs(
    viewing: &ViewingKeyData,
    calldata: &[u8],
    token: Address,
    change: U256,
) -> Result<(), WalletError> {
    let bad = |what: &str| WalletError::InvalidTransaction(format!("RAILGUN change: {what}"));
    let call = transactCall::abi_decode(calldata).map_err(|_| bad("calldata isn't `transact`"))?;
    let [tx] = call._transactions.as_slice() else {
        return Err(bad("expected exactly one proof"));
    };
    let outputs = &tx.boundParams.commitmentCiphertext;
    // The unshield is the last commitment; the ones before it are change.
    let Some((_unshield, change_commitments)) = tx.commitments.split_last() else {
        return Err(bad("proof has no outputs"));
    };
    if change_commitments.len() != outputs.len() {
        return Err(bad("change outputs don't match their ciphertexts"));
    }
    let token_hash = U256::from_be_slice(token.as_slice());
    let mut total = U256::ZERO;
    for (commitment, out) in change_commitments.iter().zip(outputs) {
        let not_ours = || bad("an output doesn't pay this wallet");
        let mut shared =
            shared_symmetric_key(&viewing.viewing_private_key, &out.blindedSenderViewingKey.0)
                .map_err(|_| not_ours())?;
        let decrypted = Note::decrypt_v2(
            &out.ciphertext,
            &out.memo,
            &shared,
            viewing.master_public_key,
        );
        shared.zeroize();
        let mut note = decrypted.map_err(|_| not_ours())?;
        let ours = B256::from(note.commitment().to_be_bytes()) == *commitment;
        let (note_token, value) = (note.token_hash, note.value);
        note.random.zeroize();
        if !ours {
            return Err(not_ours());
        }
        if note_token != token_hash {
            return Err(bad("an output is another token"));
        }
        total = total
            .checked_add(value)
            .ok_or_else(|| bad("value overflow"))?;
    }
    if total != change {
        return Err(bad("amount differs from the preview"));
    }
    Ok(())
}

/// Build and prove the unshield in `preview`, check it, and confirm its
/// Merkle root on-chain.
///
/// `spender` is consumed and dropped (zeroized) as soon as the proof exists.
/// `files` downloads a missing circuit only if the user consented
/// ([`ProofFiles::with_download_consent`]); call [`circuit_size`] +
/// [`ProofFiles::has`] first to ask.
///
/// # Errors
/// Native unwraps (not supported yet), proving failures, any
/// [`check_unshield_call`] mismatch, or a Merkle root the contract never
/// recorded.
pub async fn prove_unshield<P: Provider>(
    provider: &P,
    deployment: &RailgunDeployment,
    spender: SpendingAccount,
    forest: &MerkleForest,
    utxos: &[Utxo],
    preview: UnshieldPreview,
    files: &ProofFiles,
) -> Result<UnshieldTransactionProposal, WalletError> {
    let (proposal, checked) =
        prove_and_check(deployment, spender, forest, utxos, preview, files).await?;
    if !verify_merkle_root(
        provider,
        deployment,
        checked.tree_number,
        checked.merkle_root.0,
    )
    .await?
    {
        return Err(WalletError::InvalidTransaction(format!(
            "RAILGUN tree {}: the proof's Merkle root isn't in the contract's root history; \
             rescan (r), or try another RPC",
            checked.tree_number
        )));
    }
    Ok(proposal)
}

/// Everything in [`prove_unshield`] except the on-chain root lookup.
async fn prove_and_check(
    deployment: &RailgunDeployment,
    spender: SpendingAccount,
    forest: &MerkleForest,
    utxos: &[Utxo],
    preview: UnshieldPreview,
    files: &ProofFiles,
) -> Result<(UnshieldTransactionProposal, CheckedUnshield), WalletError> {
    if preview.is_unwrap_base {
        return Err(WalletError::InvalidTransaction(
            "unshielding to native ETH isn't supported yet; unshield WETH by its address".into(),
        ));
    }
    circuit_size(utxos, preview.token, preview.amount)?;

    let request = unshield_request(preview.token, preview.recipient, preview.amount, false);
    let plan = transaction_builder(deployment)
        .build_unshield_plan(
            spender.wallet_keys(),
            forest,
            utxos,
            request,
            &files.prover(),
        )
        .await;
    // Checks run while the viewing key is still at hand; all keys drop after.
    let checked = plan
        .map_err(|e| WalletError::Other(format!("RAILGUN proof: {e}")))
        .and_then(|plan| {
            let checked = check_unshield_call(
                deployment,
                plan.call.to,
                &plan.call.data,
                preview.token,
                preview.recipient,
                preview.amount,
            )?;
            check_change_outputs(
                &spender.wallet_keys().viewing,
                &plan.call.data,
                preview.token,
                preview.change_amount,
            )?;
            Ok((plan, checked))
        });
    drop(spender);
    let (plan, checked) = checked?;
    Ok((
        UnshieldTransactionProposal::from_plan(&plan, preview),
        checked,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy::primitives::{address, Bytes, Uint};
    use broadcaster_core::contracts::railgun::{
        BoundParams, CommitmentCiphertext, CommitmentPreimage, G1Point, G2Point, SnarkProof,
        TokenData, Transaction,
    };
    use broadcaster_core::notes::Note;
    use broadcaster_core::utxo::{UtxoCommitmentKind, UtxoSource};

    use crate::deployment::{for_chain, SEPOLIA_CHAIN_ID};

    const TOKEN: Address = address!("0x1111111111111111111111111111111111111111");
    const TO: Address = address!("0x2222222222222222222222222222222222222222");

    fn sepolia() -> RailgunDeployment {
        for_chain(SEPOLIA_CHAIN_ID).unwrap()
    }

    fn g1() -> G1Point {
        G1Point {
            x: U256::ZERO,
            y: U256::ZERO,
        }
    }

    /// A well-formed single unshield of 500 TOKEN to TO, with one change note.
    fn tx() -> Transaction {
        Transaction {
            proof: SnarkProof {
                a: g1(),
                b: G2Point {
                    x: [U256::ZERO; 2],
                    y: [U256::ZERO; 2],
                },
                c: g1(),
            },
            merkleRoot: B256::repeat_byte(7),
            nullifiers: vec![B256::repeat_byte(1)],
            commitments: vec![B256::repeat_byte(2), B256::repeat_byte(3)],
            boundParams: BoundParams {
                treeNumber: 0,
                minGasPrice: Uint::ZERO,
                unshield: UNSHIELD_NORMAL,
                chainID: SEPOLIA_CHAIN_ID,
                adaptContract: Address::ZERO,
                adaptParams: B256::ZERO,
                commitmentCiphertext: vec![CommitmentCiphertext {
                    ciphertext: [B256::ZERO; 4],
                    blindedSenderViewingKey: B256::ZERO,
                    blindedReceiverViewingKey: B256::ZERO,
                    annotationData: Bytes::new(),
                    memo: Bytes::new(),
                }],
            },
            unshieldPreimage: CommitmentPreimage {
                npk: TO.into_word(),
                token: TokenData {
                    tokenType: TOKEN_ERC20,
                    tokenAddress: TOKEN,
                    tokenSubID: U256::ZERO,
                },
                value: Uint::from(500u64),
            },
        }
    }

    fn data(txs: Vec<Transaction>) -> Vec<u8> {
        transactCall { _transactions: txs }.abi_encode()
    }

    fn check(to: Address, txs: Vec<Transaction>) -> Result<CheckedUnshield, WalletError> {
        check_unshield_call(&sepolia(), to, &data(txs), TOKEN, TO, U256::from(500u64))
    }

    fn err(r: Result<CheckedUnshield, WalletError>) -> String {
        r.unwrap_err().to_string()
    }

    #[test]
    fn accepts_the_requested_unshield() {
        let c = check(sepolia().contract, vec![tx()]).unwrap();
        assert_eq!(
            c,
            CheckedUnshield {
                tree_number: 0,
                merkle_root: B256::repeat_byte(7),
                nullifiers: 1,
            }
        );
    }

    #[test]
    fn rejects_every_mismatch() {
        let dep = sepolia();
        assert!(err(check(TO, vec![tx()])).contains("RAILGUN contract"));
        assert!(err(check(dep.contract, vec![])).contains("exactly one"));
        assert!(err(check(dep.contract, vec![tx(), tx()])).contains("exactly one"));
        assert!(err(check_unshield_call(
            &dep,
            dep.contract,
            &[0xde, 0xad],
            TOKEN,
            TO,
            U256::from(500u64)
        ))
        .contains("isn't `transact`"));

        type Mutation = (fn(&mut Transaction), &'static str);
        let cases: Vec<Mutation> = vec![
            (|t| t.boundParams.chainID = 1, "another chain"),
            (|t| t.boundParams.adaptContract = TOKEN, "adapt contract"),
            (|t| t.boundParams.unshield = 0, "normal unshield"),
            (|t| t.boundParams.unshield = 2, "normal unshield"),
            (|t| t.unshieldPreimage.token.tokenType = 1, "token"),
            (|t| t.unshieldPreimage.token.tokenAddress = TO, "token"),
            (
                |t| t.unshieldPreimage.token.tokenSubID = U256::from(1u8),
                "token",
            ),
            (|t| t.unshieldPreimage.npk = TOKEN.into_word(), "recipient"),
            (|t| t.unshieldPreimage.value = Uint::from(501u64), "amount"),
            (|t| t.nullifiers.clear(), "no inputs"),
            (|t| t.commitments.push(B256::ZERO), "ciphertexts"),
        ];
        for (mutate, expected) in cases {
            let mut t = tx();
            mutate(&mut t);
            let e = err(check(dep.contract, vec![t]));
            assert!(e.contains(expected), "{expected}: {e}");
        }
    }

    fn viewing(seed: u8) -> SpendingAccount {
        SpendingAccount::from_seed(&[seed; 64], 0).unwrap()
    }

    fn change(txs: Vec<Transaction>, amount: u64) -> String {
        let keys = viewing(42);
        match check_change_outputs(
            &keys.wallet_keys().viewing,
            &data(txs),
            TOKEN,
            U256::from(amount),
        ) {
            Ok(()) => "ok".into(),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn change_check_offline_cases() {
        // A ciphertext that isn't ours (here: all zeros) is refused.
        assert!(change(vec![tx()], 500).contains("doesn't pay this wallet"));
        // Exact spend: only the unshield commitment, no change.
        let mut exact = tx();
        exact.commitments.truncate(1);
        exact.boundParams.commitmentCiphertext.clear();
        assert_eq!(change(vec![exact.clone()], 0), "ok");
        // ...but a promised change that isn't there is refused.
        assert!(change(vec![exact], 1).contains("amount differs"));
        // Outputs and ciphertexts must pair up.
        let mut extra = tx();
        extra.commitments.push(B256::ZERO);
        assert!(change(vec![extra], 0).contains("don't match"));
        assert!(change(vec![tx(), tx()], 0).contains("exactly one"));
    }

    fn utxo(amount: u64, position: u64) -> Utxo {
        let note = Note {
            token_hash: U256::from_be_slice(TOKEN.as_slice()),
            value: U256::from(amount),
            random: [7u8; 16],
            npk: U256::from(position + 1),
        };
        let source = UtxoSource {
            tx_hash: B256::ZERO,
            block_number: 0,
            block_timestamp: 0,
        };
        Utxo::new(note, 0, position, source, UtxoCommitmentKind::Transact)
    }

    #[test]
    fn circuit_size_counts_inputs_and_change() {
        let one = [utxo(1000, 0)];
        assert_eq!(
            circuit_size(&one, TOKEN, U256::from(1000u64)).unwrap(),
            (1, 1)
        );
        assert_eq!(
            circuit_size(&one, TOKEN, U256::from(400u64)).unwrap(),
            (1, 2)
        );
        let two = [utxo(300, 0), utxo(300, 1)];
        assert_eq!(
            circuit_size(&two, TOKEN, U256::from(500u64)).unwrap(),
            (2, 2)
        );
        assert!(circuit_size(&two, TOKEN, U256::from(700u64)).is_err());
    }

    /// Live: a real proof from the real prover passes [`check_unshield_call`].
    /// Spends one owned note (1x2 circuit, with change) from a local forest.
    #[tokio::test]
    #[ignore = "network: downloads the 1x2 circuit from IPFS gateways (~5 MB)"]
    async fn live_real_proof_passes_the_check() {
        use merkletree::tree::MerkleTreeUpdate;

        let spender = SpendingAccount::from_seed(&[42u8; 64], 0).unwrap();
        let mpk = spender.wallet_keys().viewing.master_public_key;
        let random = [9u8; 16];
        let note = Note {
            token_hash: U256::from_be_slice(TOKEN.as_slice()),
            value: U256::from(1_000u64),
            random,
            npk: Note::npk_for(mpk, random),
        };
        let source = UtxoSource {
            tx_hash: B256::ZERO,
            block_number: 1,
            block_timestamp: 1,
        };
        let owned = Utxo::new(note, 0, 0, source, UtxoCommitmentKind::Transact);
        let mut forest = MerkleForest::new();
        forest
            .insert_leaf(MerkleTreeUpdate {
                tree_number: 0,
                tree_position: 0,
                hash: owned.note.commitment(),
            })
            .unwrap();
        forest.compute_roots();
        let root = forest.computed_roots()[&0];

        let dir = tempfile::tempdir().unwrap();
        let files = ProofFiles::offline(dir.path())
            .unwrap()
            .with_download_consent();
        let utxos = [owned];
        let preview =
            crate::transact::preview_unshield(&utxos, TOKEN, TO, U256::from(400u64), false, 25)
                .unwrap();
        let (proposal, checked) =
            prove_and_check(&sepolia(), spender, &forest, &utxos, preview, &files)
                .await
                .unwrap();
        assert!(proposal.has_proof);
        assert_eq!(proposal.to, sepolia().contract);
        assert_eq!(checked.tree_number, 0);
        assert_eq!(checked.merkle_root, B256::from(root.to_be_bytes()));
        assert_eq!(checked.nullifiers, 1);
        assert!(files.has(1, 2));

        // prove_and_check already accepted the real change output (600 of
        // 1000). Independently: our keys and the exact change pass; another
        // wallet's keys, or a change 1 unit off, are refused.
        let ours = viewing(42);
        let other = viewing(43);
        let check = |keys: &SpendingAccount, change: u64| {
            check_change_outputs(
                &keys.wallet_keys().viewing,
                &proposal.calldata,
                TOKEN,
                U256::from(change),
            )
        };
        check(&ours, 600).unwrap();
        let e = check(&other, 600).unwrap_err().to_string();
        assert!(e.contains("doesn't pay this wallet"), "{e}");
        let e = check(&ours, 601).unwrap_err().to_string();
        assert!(e.contains("amount differs"), "{e}");

        // Same valid ciphertext, but the on-chain commitment it's paired with
        // differs: decryption succeeds, so only the hash match can refuse it.
        let mut call = transactCall::abi_decode(&proposal.calldata).unwrap();
        call._transactions[0].commitments[0] = B256::repeat_byte(0x55);
        let e = check_change_outputs(
            &ours.wallet_keys().viewing,
            &call.abi_encode(),
            TOKEN,
            U256::from(600u64),
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("doesn't pay this wallet"), "{e}");
    }
}
