//! Find this wallet's shielded notes by scanning RAILGUN contract logs.
//!
//! Fetches the RAILGUN events over plain `eth_getLogs` (chunked, resumable
//! from a checkpoint), decrypts them locally with railgun-rust, and marks a
//! note spent when its nullifier shows up. The RPC sees which block ranges are
//! requested, never which notes are ours.
//!
//! Trust: the result reflects what the RPC returned. An RPC can't forge notes
//! to us, but it could hide some; that's acceptable for a read-only display.
//! Spends (Phase 3) must verify Merkle roots on-chain first.

use std::collections::{BTreeSet, HashMap};
use std::ops::ControlFlow;

use alloy::primitives::{B256, U256};
use alloy::providers::{Provider, ProviderBuilder};
use alloy::rpc::client::ClientBuilder;
use alloy::rpc::types::{Filter, Log};
use alloy::sol_types::SolEvent;
use alloy::transports::layers::RetryBackoffLayer;
use broadcaster_core::contracts::railgun::{
    CommitmentBatch, GeneratedCommitmentBatch, Nullified, Nullifiers, RailgunLegacyShieldEvents,
    Shield, Transact,
};
use broadcaster_core::deployment::RailgunDeployment;
use broadcaster_core::notes::Note;
use broadcaster_core::utxo::WalletUtxo;
use merkletree::tree::MerkleForest;
use railgun_wallet::scan::{parse_wallet_delta_from_logs, WalletLogDelta};
use vaughan_core::error::WalletError;

use crate::keys::{RailgunAccount, ViewingKeys};

/// Every event railgun-rust's log parser understands.
fn event_topics() -> Vec<B256> {
    vec![
        Transact::SIGNATURE_HASH,
        Shield::SIGNATURE_HASH,
        RailgunLegacyShieldEvents::Shield::SIGNATURE_HASH,
        Nullifiers::SIGNATURE_HASH,
        Nullified::SIGNATURE_HASH,
        CommitmentBatch::SIGNATURE_HASH,
        GeneratedCommitmentBatch::SIGNATURE_HASH,
    ]
}

/// HTTP provider for scanning, with backoff on rate-limit replies (a full
/// scan makes hundreds of `eth_getLogs` calls; free RPCs throttle them).
pub fn connect(rpc_url: &str) -> Result<impl Provider + Clone + use<>, WalletError> {
    let url = rpc_url
        .parse()
        .map_err(|e| WalletError::NetworkError(format!("invalid RPC URL: {e}")))?;
    let client = ClientBuilder::default()
        .layer(RetryBackoffLayer::new(10, 1_000, 330))
        .http(url);
    Ok(ProviderBuilder::new().connect_client(client))
}

/// Scanner tuning.
#[derive(Debug, Clone, Copy)]
pub struct ScanOptions {
    /// Blocks per `eth_getLogs` call. An RPC error halves it (down to
    /// `min_chunk`) for the rest of the scan, so range-capped RPCs settle on
    /// their limit instead of failing every call.
    pub chunk: u64,
    /// Smallest chunk before an RPC error is reported.
    pub min_chunk: u64,
    /// Stay this many blocks behind the head so shallow reorgs don't stick.
    pub confirmations: u64,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            chunk: 250_000,
            min_chunk: 50,
            confirmations: 6,
        }
    }
}

/// Where a scan is, for progress display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress {
    /// First block of the whole scan (the deployment block).
    pub start: u64,
    /// Last block scanned so far.
    pub scanned_to: u64,
    /// Block the current run is scanning up to.
    pub target: u64,
}

/// Notes found so far for one account on one chain, plus the checkpoint.
#[derive(Clone)]
pub struct ScanState {
    pub(crate) chain_id: u64,
    pub(crate) start_block: u64,
    pub(crate) next_block: u64,
    pub(crate) utxos: Vec<WalletUtxo>,
    /// Newest block known to hold RAILGUN events (any wallet's). A resumed
    /// scan checks the RPC serves logs there instead of at deployment.
    pub(crate) last_log_block: Option<u64>,
    /// Every commitment the contract has inserted, from the same logs. Spends
    /// need Merkle proofs for our notes, which need the whole tree, not just
    /// our leaves. Its root is checked on-chain before any proof is built.
    pub(crate) forest: MerkleForest,
}

impl ScanState {
    /// Fresh state that scans from the deployment block.
    #[must_use]
    pub fn new(deployment: &RailgunDeployment) -> Self {
        Self {
            chain_id: deployment.chain_id,
            start_block: deployment.deployment_block,
            next_block: deployment.deployment_block,
            utxos: Vec::new(),
            last_log_block: None,
            forest: MerkleForest::new(),
        }
    }

    /// Chain this state belongs to.
    #[must_use]
    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }

    /// Next block to scan.
    #[must_use]
    pub fn next_block(&self) -> u64 {
        self.next_block
    }

    /// All notes found (spent ones included).
    #[must_use]
    pub fn utxos(&self) -> &[WalletUtxo] {
        &self.utxos
    }

    /// The contract's commitment trees as scanned so far.
    #[must_use]
    pub fn forest(&self) -> &MerkleForest {
        &self.forest
    }

    /// Remember `block` as the newest block known to hold RAILGUN events.
    pub(crate) fn note_log_block(&mut self, block: Option<u64>) {
        if let Some(b) = block {
            self.last_log_block = Some(self.last_log_block.map_or(b, |prev| prev.max(b)));
        }
    }

    /// Merge one decoded log batch: add new notes, then mark spends.
    ///
    /// Drops notes whose `npk` isn't `poseidon(our mpk, random)`. Otherwise a
    /// shield could encrypt a random to us with someone else's `npk` and show
    /// up as a balance we can't spend. Upstream rejects these too since
    /// `e9a0e74`; this stays as defence in depth against a regression there.
    /// Transact notes already carry our `npk`, so they pass.
    pub(crate) fn apply(&mut self, delta: WalletLogDelta, viewing: &ViewingKeys) {
        let master_public_key = viewing.scan_keys().master_public_key;
        let nullifying_key = viewing.nullifying_key();
        for utxo in delta.utxos {
            if Note::npk_for(master_public_key, utxo.note.random) != utxo.note.npk {
                continue;
            }
            let known = self
                .utxos
                .iter()
                .any(|w| w.utxo.tree == utxo.tree && w.utxo.position == utxo.position);
            if !known {
                self.utxos.push(WalletUtxo::new(utxo));
            }
        }
        if delta.nullifiers.is_empty() {
            return;
        }
        let ours: HashMap<(u32, U256), usize> = self
            .utxos
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.is_spent())
            .map(|(i, w)| ((w.utxo.tree, w.utxo.nullifier(nullifying_key)), i))
            .collect();
        for spent in delta.nullifiers {
            if let Some(&i) = ours.get(&(spent.tree, spent.nullifier)) {
                self.utxos[i].spent = Some(spent.source);
            }
        }
    }
}

/// Scan from `state.next_block()` to the confirmed head, updating `state`.
///
/// `on_chunk` runs after every chunk with the updated state, so callers can
/// show progress and checkpoint; returning `ControlFlow::Break` stops the
/// scan. `state` stays consistent up to the last finished chunk.
pub async fn scan<P: Provider>(
    provider: &P,
    deployment: &RailgunDeployment,
    account: &RailgunAccount,
    state: &mut ScanState,
    options: ScanOptions,
    mut on_chunk: impl FnMut(&ScanState, ScanProgress) -> ControlFlow<()>,
) -> Result<(), WalletError> {
    if state.chain_id != deployment.chain_id {
        return Err(WalletError::Other(
            "RAILGUN scan state is for a different chain".into(),
        ));
    }
    let head = provider
        .get_block_number()
        .await
        .map_err(|e| WalletError::RpcError(format!("block number: {e}")))?;
    check_history(provider, deployment, state.last_log_block).await?;
    let target = head.saturating_sub(options.confirmations);
    let topics = event_topics();
    let min_chunk = options.min_chunk.max(1);
    let mut chunk = options.chunk.max(min_chunk);

    while state.next_block <= target {
        let from = state.next_block;
        let to = from.saturating_add(chunk - 1).min(target);
        let filter = Filter::new()
            .address(deployment.contract)
            .event_signature(topics.clone())
            .from_block(from)
            .to_block(to);
        let logs = match provider.get_logs(&filter).await {
            Ok(logs) => logs,
            Err(_) if chunk > min_chunk => {
                chunk = (chunk / 2).max(min_chunk);
                continue;
            }
            Err(e) => {
                return Err(WalletError::RpcError(format!(
                    "RAILGUN logs {from}..={to}: {e}"
                )))
            }
        };
        if !logs.is_empty() {
            state
                .forest
                .apply_commitment_updates_from_logs(&logs)
                .map_err(|e| WalletError::Other(format!("RAILGUN commitment tree: {e}")))?;
            let delta = decode_with_timestamps(provider, &logs, account).await?;
            state.apply(delta, account.viewing());
            state.note_log_block(logs.iter().filter_map(|l| l.block_number).max());
        }
        state.next_block = to + 1;
        let progress = ScanProgress {
            start: state.start_block,
            scanned_to: to,
            target,
        };
        if on_chunk(state, progress).is_break() {
            break;
        }
    }
    Ok(())
}

/// Blocks after deployment that must contain the proxy's setup events.
const HISTORY_PROBE_BLOCKS: u64 = 50;

/// Fail unless the RPC serves logs as far back as this scan needs.
///
/// Some public RPCs (e.g. PublicNode) answer old `eth_getLogs` ranges with an
/// empty list instead of an error, which would read as a zero balance. Probes
/// `known_log_block` (a block that held RAILGUN events, at or before where
/// the scan resumes) or else the deployment's first blocks, which always hold
/// the proxy's setup events. Pruning RPCs keep a recent window, so serving the
/// probe block means serving everything after it.
pub async fn check_history<P: Provider>(
    provider: &P,
    deployment: &RailgunDeployment,
    known_log_block: Option<u64>,
) -> Result<(), WalletError> {
    let (from, to) = match known_log_block {
        Some(block) => (block, block),
        None => (
            deployment.deployment_block,
            deployment.deployment_block + HISTORY_PROBE_BLOCKS - 1,
        ),
    };
    let filter = Filter::new()
        .address(deployment.contract)
        .from_block(from)
        .to_block(to);
    let logs = provider
        .get_logs(&filter)
        .await
        .map_err(|e| WalletError::RpcError(format!("RAILGUN history check: {e}")))?;
    if logs.is_empty() {
        return Err(WalletError::RpcError(
            "this RPC doesn't serve old logs (RAILGUN history missing) — use a full-history RPC"
                .into(),
        ));
    }
    Ok(())
}

/// Decode `logs`, fetching block timestamps only for blocks that touch our
/// notes (the parser needs one per log; most logs aren't ours).
pub(crate) async fn decode_with_timestamps<P: Provider>(
    provider: &P,
    logs: &[Log],
    account: &RailgunAccount,
) -> Result<WalletLogDelta, WalletError> {
    let placeholder: HashMap<u64, u64> = logs
        .iter()
        .filter_map(|l| Some((l.block_number?, l.block_timestamp.unwrap_or(0))))
        .collect();
    let mut delta = decode(logs, &placeholder, account)?;

    // Nullifiers aren't filtered to ours, so their timestamps stay as given.
    let missing: BTreeSet<u64> = delta
        .utxos
        .iter()
        .map(|u| &u.source)
        .filter(|s| s.block_timestamp == 0)
        .map(|s| s.block_number)
        .collect();
    let mut fetched = HashMap::with_capacity(missing.len());
    for block in missing {
        let header = provider
            .get_block_by_number(block.into())
            .await
            .map_err(|e| WalletError::RpcError(format!("block {block}: {e}")))?
            .ok_or_else(|| WalletError::RpcError(format!("block {block} not found")))?;
        fetched.insert(block, header.header.timestamp);
    }
    for utxo in &mut delta.utxos {
        if let Some(&ts) = fetched.get(&utxo.source.block_number) {
            utxo.source.block_timestamp = ts;
        }
    }
    Ok(delta)
}

/// Smallest batch worth a thread of its own (trial decryption is the cost).
const MIN_LOGS_PER_THREAD: usize = 256;

/// Decode `logs` across all cores. Each log decodes independently, and the
/// parts are merged in log order, so the result matches a single pass.
fn decode(
    logs: &[Log],
    timestamps: &HashMap<u64, u64>,
    account: &RailgunAccount,
) -> Result<WalletLogDelta, WalletError> {
    let keys = account.viewing().scan_keys();
    let parse = |part: &[Log]| {
        parse_wallet_delta_from_logs(part, timestamps, keys)
            .map_err(|e| WalletError::Other(format!("RAILGUN log decode: {e}")))
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let per_thread = logs.len().div_ceil(threads).max(MIN_LOGS_PER_THREAD);
    if logs.len() <= per_thread {
        return parse(logs);
    }
    let parts = std::thread::scope(|s| {
        let handles: Vec<_> = logs
            .chunks(per_thread)
            .map(|part| s.spawn(move || parse(part)))
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join().unwrap_or_else(|_| {
                    Err(WalletError::Other(
                        "RAILGUN log decode thread panicked".into(),
                    ))
                })
            })
            .collect::<Vec<_>>()
    });
    let mut parts = parts.into_iter();
    let mut merged = parts.next().expect("at least two parts")?;
    for part in parts {
        let part = part?;
        merged.utxos.extend(part.utxos);
        merged.nullifiers.extend(part.nullifiers);
        merged
            .commitment_observations
            .extend(part.commitment_observations);
        merged.sender_scan_outputs.extend(part.sender_scan_outputs);
    }
    Ok(merged)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alloy::primitives::{aliases::U120, Address, FixedBytes, LogData};
    use alloy::transports::mock::Asserter;
    use broadcaster_core::contracts::railgun::TokenData;
    use broadcaster_core::contracts::shield::build_shield_request;
    use vaughan_core::security::hd_wallet::validate_mnemonic;

    use crate::balance::balances;
    use crate::deployment::{for_chain, SEPOLIA_CHAIN_ID};

    const MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    pub(crate) const TOKEN: Address = Address::repeat_byte(0x7a);

    pub(crate) fn account(index: u32) -> RailgunAccount {
        let seed = validate_mnemonic(MNEMONIC).unwrap().to_seed("");
        RailgunAccount::from_seed(&seed, index).unwrap()
    }

    pub(crate) fn rpc_log(data: LogData, block: u64) -> Log {
        Log {
            inner: alloy::primitives::Log {
                address: for_chain(SEPOLIA_CHAIN_ID).unwrap().contract,
                data,
            },
            block_hash: Some(B256::repeat_byte(0xbb)),
            block_number: Some(block),
            block_timestamp: Some(1_700_000_000 + block),
            transaction_hash: Some(B256::repeat_byte(0xcc)),
            transaction_index: Some(0),
            log_index: Some(0),
            removed: false,
        }
    }

    /// A real `Shield` log paying `value` of [`TOKEN`] to `to`, at tree 0 `position`.
    pub(crate) fn shield_log(to: &RailgunAccount, value: u64, position: u64, block: u64) -> Log {
        let keys = to.viewing().scan_keys();
        let request = build_shield_request(
            keys.master_public_key,
            &keys.viewing_public_key,
            TokenData::erc20(TOKEN),
            U120::from(value),
            &[7u8; 32],
        )
        .unwrap();
        let event = Shield {
            treeNumber: U256::ZERO,
            startPosition: U256::from(position),
            commitments: vec![request.preimage],
            shieldCiphertext: vec![request.ciphertext],
            fees: vec![U256::ZERO],
        };
        rpc_log(event.encode_log_data(), block)
    }

    fn nullified_log(nullifier: U256, block: u64) -> Log {
        let event = Nullified {
            treeNumber: 0,
            nullifier: vec![FixedBytes::from(nullifier.to_be_bytes::<32>())],
        };
        rpc_log(event.encode_log_data(), block)
    }

    fn sepolia_state() -> ScanState {
        ScanState::new(&for_chain(SEPOLIA_CHAIN_ID).unwrap())
    }

    #[test]
    fn shield_then_nullify_round_trip() {
        let me = account(0);
        let mut state = sepolia_state();
        let shield = shield_log(&me, 1_000, 5, 5_800_000);
        let delta = decode(
            std::slice::from_ref(&shield),
            &HashMap::from([(5_800_000, 1)]),
            &me,
        )
        .unwrap();
        state.apply(delta, me.viewing());

        let b = balances(&state);
        assert_eq!(b.tokens.len(), 1);
        assert_eq!(b.tokens[0].token, TOKEN);
        assert_eq!(b.tokens[0].amount, U256::from(1_000));

        // Replaying the same log doesn't double count.
        let again = decode(&[shield], &HashMap::from([(5_800_000, 1)]), &me).unwrap();
        state.apply(again, me.viewing());
        assert_eq!(balances(&state).tokens[0].amount, U256::from(1_000));

        let nullifier = state.utxos()[0]
            .utxo
            .nullifier(me.viewing().nullifying_key());
        let spend = decode(
            &[nullified_log(nullifier, 5_800_010)],
            &HashMap::from([(5_800_010, 2)]),
            &me,
        )
        .unwrap();
        state.apply(spend, me.viewing());
        assert!(state.utxos()[0].is_spent());
        assert!(balances(&state).tokens.is_empty());
    }

    #[test]
    fn ignores_notes_for_other_accounts() {
        let me = account(0);
        let other = account(1);
        let mut state = sepolia_state();
        let delta = decode(
            &[shield_log(&other, 500, 0, 5_800_000)],
            &HashMap::from([(5_800_000, 1)]),
            &me,
        )
        .unwrap();
        state.apply(delta, me.viewing());
        assert!(state.utxos().is_empty());
    }

    /// Random encrypted to us, `npk` from another wallet. Upstream rejects it
    /// since `e9a0e74` (pin `f5b1821`); `apply` must also drop it on its own,
    /// so a future upstream regression can't put it back in the balance.
    #[test]
    fn drops_shield_note_with_foreign_npk() {
        let me = account(0);
        let other = account(1);
        let mine = |value| {
            let keys = me.viewing().scan_keys();
            build_shield_request(
                keys.master_public_key,
                &keys.viewing_public_key,
                TokenData::erc20(TOKEN),
                U120::from(value),
                &[7u8; 32],
            )
            .unwrap()
        };
        let mut forged = mine(900);
        let foreign = other.viewing().scan_keys();
        let foreign_npk = build_shield_request(
            foreign.master_public_key,
            &foreign.viewing_public_key,
            TokenData::erc20(TOKEN),
            U120::from(900u64),
            &[7u8; 32],
        )
        .unwrap()
        .preimage
        .npk;
        forged.preimage.npk = foreign_npk;
        let real = mine(10);
        let event = Shield {
            treeNumber: U256::ZERO,
            startPosition: U256::ZERO,
            commitments: vec![forged.preimage, real.preimage],
            shieldCiphertext: vec![forged.ciphertext, real.ciphertext],
            fees: vec![U256::ZERO; 2],
        };
        let log = rpc_log(event.encode_log_data(), 5_800_000);
        let mut delta = decode(&[log], &HashMap::from([(5_800_000, 1)]), &me).unwrap();
        assert_eq!(delta.utxos.len(), 1, "upstream rejects the forged note");

        // Re-inject the forged note as an older upstream would have decoded it.
        let mut injected = delta.utxos[0].clone();
        injected.position += 1;
        injected.note.npk = foreign_npk.into();
        delta.utxos.push(injected);

        let mut state = sepolia_state();
        state.apply(delta, me.viewing());
        assert_eq!(state.utxos().len(), 1);
        assert_eq!(balances(&state).tokens[0].amount, U256::from(10));
    }

    #[test]
    fn foreign_nullifier_leaves_note_unspent() {
        let me = account(0);
        let mut state = sepolia_state();
        let delta = decode(
            &[
                shield_log(&me, 42, 3, 5_800_000),
                nullified_log(U256::from(12_345), 5_800_000),
            ],
            &HashMap::from([(5_800_000, 1)]),
            &me,
        )
        .unwrap();
        state.apply(delta, me.viewing());
        assert_eq!(balances(&state).tokens[0].amount, U256::from(42));
    }

    #[tokio::test]
    async fn scan_checkpoints_and_retries_smaller_chunks() {
        let me = account(0);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let start = deployment.deployment_block;
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter.clone());

        // Head leaves 200 confirmed blocks; chunk 200 fails once, then 100 + 100.
        asserter.push_success(&format!("{:#x}", start + 199 + 6));
        asserter.push_success(&vec![nullified_log(U256::from(1), start + 2)]);
        asserter.push_failure_msg("range too large");
        asserter.push_success(&vec![shield_log(&me, 9, 0, start + 10)]);
        asserter.push_success(&Vec::<Log>::new());

        let mut state = ScanState::new(&deployment);
        let mut seen = Vec::new();
        let options = ScanOptions {
            chunk: 200,
            min_chunk: 50,
            confirmations: 6,
        };
        scan(&provider, &deployment, &me, &mut state, options, |_, p| {
            seen.push(p.scanned_to);
            ControlFlow::Continue(())
        })
        .await
        .unwrap();

        assert_eq!(seen, vec![start + 99, start + 199]);
        assert_eq!(state.next_block(), start + 200);
        assert_eq!(state.last_log_block, Some(start + 10));
        assert_eq!(balances(&state).tokens[0].amount, U256::from(9));
        assert_eq!(
            state.utxos()[0].utxo.source.block_timestamp,
            1_700_000_000 + start + 10
        );
    }

    /// The forest holds every commitment, other wallets' included (Merkle
    /// proofs for our notes need the whole tree), and matches upstream's own
    /// forest built from the same logs.
    #[tokio::test]
    async fn forest_holds_every_commitment() {
        let me = account(0);
        let other = account(1);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let start = deployment.deployment_block;
        let logs = vec![
            shield_log(&me, 9, 0, start + 10),
            shield_log(&other, 5, 1, start + 11),
        ];
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter.clone());
        asserter.push_success(&format!("{:#x}", start + 99));
        // History probe, then the one chunk.
        asserter.push_success(&vec![nullified_log(U256::from(1), start + 2)]);
        asserter.push_success(&logs);

        let mut state = ScanState::new(&deployment);
        let options = ScanOptions {
            chunk: 100,
            min_chunk: 50,
            confirmations: 0,
        };
        scan(&provider, &deployment, &me, &mut state, options, |_, _| {
            ControlFlow::Continue(())
        })
        .await
        .unwrap();

        assert_eq!(state.utxos().len(), 1, "only our note is a UTXO");
        assert_eq!(
            state.forest().leaf_count(),
            2,
            "both commitments are leaves"
        );
        let mut expected = MerkleForest::new();
        expected.apply_commitment_updates_from_logs(&logs).unwrap();
        assert_eq!(state.forest().computed_roots(), expected.computed_roots());
    }

    /// vaughan-core's approval-card ABI decodes railgun-rust's own calldata.
    #[test]
    fn humanizer_reads_railgun_rust_calldata() {
        use alloy::sol_types::SolCall;
        use broadcaster_core::contracts::railgun::{
            shieldCall, transactCall, BoundParams, CommitmentPreimage, G1Point, G2Point,
            SnarkProof, Transaction,
        };
        use vaughan_core::core::{humanize, HumanizeContext};

        let me = account(0);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let ctx = HumanizeContext {
            chain_id: SEPOLIA_CHAIN_ID,
            from: Some(Address::repeat_byte(0xaa)),
            native_symbol: "ETH",
            native_decimals: 18,
        };
        let keys = me.viewing().scan_keys();
        let request = build_shield_request(
            keys.master_public_key,
            &keys.viewing_public_key,
            TokenData::erc20(TOKEN),
            U120::from(1_000u64),
            &[7u8; 32],
        )
        .unwrap();
        let data = shieldCall {
            _shieldRequests: vec![request],
        }
        .abi_encode();
        let h = humanize(&ctx, deployment.contract, U256::ZERO, &data);
        assert!(h.summary.starts_with("Shield 1000 "), "{}", h.summary);

        let point = || G1Point {
            x: U256::ZERO,
            y: U256::ZERO,
        };
        let tx = Transaction {
            proof: SnarkProof {
                a: point(),
                b: G2Point {
                    x: [U256::ZERO; 2],
                    y: [U256::ZERO; 2],
                },
                c: point(),
            },
            merkleRoot: FixedBytes::ZERO,
            nullifiers: vec![FixedBytes::ZERO],
            commitments: vec![FixedBytes::ZERO],
            boundParams: BoundParams {
                treeNumber: 0,
                minGasPrice: Default::default(),
                unshield: 1,
                chainID: SEPOLIA_CHAIN_ID,
                adaptContract: Address::ZERO,
                adaptParams: FixedBytes::ZERO,
                commitmentCiphertext: Vec::new(),
            },
            unshieldPreimage: CommitmentPreimage {
                npk: Address::repeat_byte(0xaa).into_word(),
                token: TokenData::erc20(TOKEN),
                value: U120::from(250u64),
            },
        };
        let data = transactCall {
            _transactions: vec![tx],
        }
        .abi_encode();
        let h = humanize(&ctx, deployment.contract, U256::ZERO, &data);
        assert!(h.summary.starts_with("Unshield 250 "), "{}", h.summary);
        assert!(h
            .rows
            .iter()
            .any(|r| r.label == "To" && r.value == format!("{:#x}", Address::repeat_byte(0xaa))));
    }

    #[test]
    fn parallel_decode_matches_a_single_pass() {
        let me = account(0);
        let other = account(1);
        let logs: Vec<Log> = (0..(MIN_LOGS_PER_THREAD as u64 * 2 + 1))
            .map(|i| match i % 97 {
                0 => shield_log(&me, i + 1, i, 5_800_000 + i),
                1 => nullified_log(U256::from(i), 5_800_000 + i),
                _ => shield_log(&other, 1, i, 5_800_000 + i),
            })
            .collect();
        let timestamps: HashMap<u64, u64> =
            logs.iter().map(|l| (l.block_number.unwrap(), 1)).collect();

        let parallel = decode(&logs, &timestamps, &me).unwrap();
        let single =
            parse_wallet_delta_from_logs(&logs, &timestamps, me.viewing().scan_keys()).unwrap();
        let key = |d: &WalletLogDelta| {
            (
                d.utxos
                    .iter()
                    .map(|u| (u.tree, u.position))
                    .collect::<Vec<_>>(),
                d.nullifiers
                    .iter()
                    .map(|n| n.nullifier)
                    .collect::<BTreeSet<_>>(),
            )
        };
        assert_eq!(key(&parallel), key(&single));
        assert_eq!(parallel.utxos.len(), 6);
    }

    #[tokio::test]
    async fn chunk_stays_halved_after_an_rpc_error() {
        let me = account(0);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let start = deployment.deployment_block;
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter.clone());
        asserter.push_success(&format!("{:#x}", start + 299));
        asserter.push_success(&vec![nullified_log(U256::from(1), start)]);
        asserter.push_failure_msg("range too large");
        for _ in 0..3 {
            asserter.push_success(&Vec::<Log>::new());
        }

        let mut state = ScanState::new(&deployment);
        let mut seen = Vec::new();
        let options = ScanOptions {
            chunk: 200,
            min_chunk: 50,
            confirmations: 0,
        };
        scan(&provider, &deployment, &me, &mut state, options, |_, p| {
            seen.push(p.scanned_to);
            ControlFlow::Continue(())
        })
        .await
        .unwrap();
        assert_eq!(seen, vec![start + 99, start + 199, start + 299]);
    }

    #[tokio::test]
    async fn scan_reports_error_at_min_chunk() {
        let me = account(0);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter.clone());
        asserter.push_success(&format!("{:#x}", deployment.deployment_block + 1_000));
        asserter.push_success(&vec![nullified_log(
            U256::from(1),
            deployment.deployment_block,
        )]);
        asserter.push_failure_msg("down");
        let mut state = ScanState::new(&deployment);
        let options = ScanOptions {
            chunk: 50,
            min_chunk: 50,
            confirmations: 0,
        };
        let err = scan(&provider, &deployment, &me, &mut state, options, |_, _| {
            ControlFlow::Continue(())
        })
        .await
        .unwrap_err();
        assert!(matches!(err, WalletError::RpcError(_)));
        assert_eq!(state.next_block(), deployment.deployment_block);
    }

    /// Live: real Sepolia RAILGUN logs decode cleanly and the scanner runs.
    /// RPC from `RAILGUN_SEPOLIA_RPC` (default Tenderly; PublicNode drops old logs).
    #[tokio::test]
    #[ignore = "network: Sepolia RPC"]
    async fn live_sepolia_logs_decode() {
        let url = std::env::var("RAILGUN_SEPOLIA_RPC")
            .unwrap_or_else(|_| "https://sepolia.gateway.tenderly.co".into());
        let provider = connect(&url).unwrap();
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let me = account(0);

        // Busy window (Blockscout: ~400 Shield/Transact/Nullified events).
        let mut logs = Vec::new();
        for from in [9_080_000, 9_085_000] {
            let filter = Filter::new()
                .address(deployment.contract)
                .event_signature(event_topics())
                .from_block(from)
                .to_block(from + 4_999);
            logs.extend(provider.get_logs(&filter).await.unwrap());
        }
        assert!(logs.len() >= 100, "only {} RAILGUN logs", logs.len());
        let delta = decode_with_timestamps(&provider, &logs, &me).await.unwrap();
        println!(
            "{} logs decoded: {} of ours, {} nullifiers",
            logs.len(),
            delta.utxos.len(),
            delta.nullifiers.len()
        );
        check_history(&provider, &deployment, None).await.unwrap();

        let mut state = ScanState::new(&deployment);
        let head = provider.get_block_number().await.unwrap();
        state.next_block = head.saturating_sub(20_000);
        scan(
            &provider,
            &deployment,
            &me,
            &mut state,
            ScanOptions::default(),
            |_, _| ControlFlow::Continue(()),
        )
        .await
        .unwrap();
        assert!(state.next_block() > head.saturating_sub(10));
    }

    /// Live, slow: full Sepolia scan from the deployment block, timed.
    #[tokio::test]
    #[ignore = "network: Sepolia RPC, several minutes"]
    async fn live_sepolia_full_scan() {
        let url = std::env::var("RAILGUN_SEPOLIA_RPC")
            .unwrap_or_else(|_| "https://sepolia.gateway.tenderly.co".into());
        let provider = connect(&url).unwrap();
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let mut state = ScanState::new(&deployment);
        let started = std::time::Instant::now();
        scan(
            &provider,
            &deployment,
            &account(0),
            &mut state,
            ScanOptions::default(),
            |_, p| {
                println!(
                    "{} / {} after {:?}",
                    p.scanned_to,
                    p.target,
                    started.elapsed()
                );
                ControlFlow::Continue(())
            },
        )
        .await
        .unwrap();
        let spent = state.utxos().iter().filter(|u| u.is_spent()).count();
        println!(
            "full scan to {} in {:?}: {} notes ({spent} spent)",
            state.next_block(),
            started.elapsed(),
            state.utxos().len()
        );
        for t in balances(&state).tokens {
            println!("  {:#x}: {} raw in {} note(s)", t.token, t.amount, t.notes);
        }
        assert_forest_roots_on_chain(&provider, &deployment, &state).await;
    }

    /// Every scanned tree's root must be one the contract recorded.
    async fn assert_forest_roots_on_chain<P: Provider>(
        provider: &P,
        deployment: &RailgunDeployment,
        state: &ScanState,
    ) {
        let counts = state.forest().tree_leaf_counts();
        assert!(!counts.is_empty(), "scan found no commitments");
        for (tree, leaves) in counts {
            let root =
                crate::transact::verify_forest_root(provider, deployment, state.forest(), tree)
                    .await
                    .unwrap();
            println!("  tree {tree}: {leaves} leaves, root {root:#x} is on-chain");
        }
    }

    /// Live, slow: full PulseChain scan of the forked Ethereum RAILGUN, from
    /// the pre-fork deployment block (served by PulseChain's own RPC) to head.
    #[tokio::test]
    #[ignore = "network: PulseChain RPC, several minutes"]
    async fn live_pulsechain_full_scan() {
        use crate::deployment::PULSECHAIN_CHAIN_ID;
        let url = std::env::var("RAILGUN_PULSECHAIN_RPC")
            .unwrap_or_else(|_| "https://rpc.pulsechain.com".into());
        let provider = connect(&url).unwrap();
        let deployment = for_chain(PULSECHAIN_CHAIN_ID).unwrap();
        check_history(&provider, &deployment, None).await.unwrap();
        let mut state = ScanState::new(&deployment);
        let started = std::time::Instant::now();
        scan(
            &provider,
            &deployment,
            &account(0),
            &mut state,
            ScanOptions::default(),
            |_, p| {
                println!(
                    "{} / {} after {:?}",
                    p.scanned_to,
                    p.target,
                    started.elapsed()
                );
                ControlFlow::Continue(())
            },
        )
        .await
        .unwrap();
        let head = provider.get_block_number().await.unwrap();
        assert!(state.next_block() > head.saturating_sub(10));
        println!(
            "full scan to {} in {:?}: {} notes, newest RAILGUN log block {:?}",
            state.next_block(),
            started.elapsed(),
            state.utxos().len(),
            state.last_log_block
        );
        assert_forest_roots_on_chain(&provider, &deployment, &state).await;
    }

    #[tokio::test]
    async fn callback_can_stop_the_scan() {
        let me = account(0);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let start = deployment.deployment_block;
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter.clone());
        asserter.push_success(&format!("{:#x}", start + 1_000));
        asserter.push_success(&vec![nullified_log(U256::from(1), start)]);
        asserter.push_success(&Vec::<Log>::new());
        let mut state = ScanState::new(&deployment);
        let options = ScanOptions {
            chunk: 100,
            min_chunk: 50,
            confirmations: 0,
        };
        scan(&provider, &deployment, &me, &mut state, options, |_, _| {
            ControlFlow::Break(())
        })
        .await
        .unwrap();
        assert_eq!(state.next_block(), start + 100);
    }

    #[tokio::test]
    async fn refuses_rpc_without_history() {
        let me = account(0);
        let deployment = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter.clone());
        asserter.push_success(&format!("{:#x}", deployment.deployment_block + 1_000));
        asserter.push_success(&Vec::<Log>::new());
        let mut state = ScanState::new(&deployment);
        let err = scan(
            &provider,
            &deployment,
            &me,
            &mut state,
            ScanOptions::default(),
            |_, _| ControlFlow::Continue(()),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("old logs"), "{err}");
    }

    #[tokio::test]
    async fn rejects_state_from_other_chain() {
        let me = account(0);
        let asserter = Asserter::new();
        let provider = ProviderBuilder::new().connect_mocked_client(asserter);
        let mut state = ScanState::new(&for_chain(1).unwrap());
        let sepolia = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        assert!(scan(
            &provider,
            &sepolia,
            &me,
            &mut state,
            ScanOptions::default(),
            |_, _| ControlFlow::Continue(())
        )
        .await
        .is_err());
    }
}
