# RAILGUN — go/no-go

> Recorded 2026-10-02 (Phases 0–1; Gates 0–1 passed). **Status: GO for Phases 0–2 on Sepolia,
> behind the opt-in `railgun` feature. User-facing release with `railgun` is
> BLOCKED** until the Wasmer Singlepass licence issue below is resolved.
> Supersedes the RAILGUN half of `docs/decisions/kohaku-go-no-go.md` (FR-3.4).

## TL;DR

- Source: upstream [`triamazikamno/railgun-rust`](https://github.com/triamazikamno/railgun-rust)
  (MIT), pinned (originally `b61fca7e…`, now `f5b18218b59f040b611ff6fe7bc14fd34423c412`, 2026-12-08) as a git
  dependency. No code is copied into Vaughan (CLAUDE.md engineering rule 5).
- Isolation: only `vaughan-railgun` depends on it, and only with its `enabled`
  feature. Frontends expose that as `railgun` (`vaughan-tui`, `vaughan-cli`).
  The default `cargo build --workspace` compiles none of it (checked in CI).
- Why it's viable now: railgun-rust derives keys the way the official engine
  does (`HMAC-SHA512("babyjubjub seed")`, `m/44'/1984'/0'/0'/i'` spend,
  `m/420'/1984'/0'/0'/i'` view) and its JS-parity fixtures pass. That
  incompatibility is what blocked Kohaku-rs.
- Supported: Ethereum 1, BNB 56, Polygon 137, Arbitrum 42161, plus Ethereum
  Sepolia 11155111 for testnet-first work. PulseChain 369 is **view-only**: no
  RAILGUN deployment of its own, but a frozen copy of Ethereum's from the
  May 2023 fork (see "PulseChain (forked copy)"). A separate RAILGUN-style
  deployment appeared on 2026-10-01 (operator unknown, single-key control);
  not integrated (see "PulseChain: new RAILGUN-style deployment").

## Phase 0 verification (2026-10-02)

| Check | Result |
|---|---|
| Default `--workspace` build excludes railgun-rust | Yes: 0 matches for `railgun-wallet` / `broadcaster-core` / `wasmer` in `cargo tree --workspace -e normal` |
| Existing dependency versions changed by adding it | None (lockfile only gained entries) |
| Upstream JS-parity fixtures (address, spending key, Poseidon sig, bound-params hash, witness inputs) | 5/5 pass |
| Full `railgun-wallet` + `broadcaster-core` suites under **Vaughan's** `Cargo.lock` (`alloy` 2.4.1; upstream tested 2.2.0) | 148 passed, 0 failed, 1 ignored (`scripts/railgun-parity.sh`) |
| `cargo audit` | No vulnerabilities. New informational warnings, all via the RAILGUN stack: `proc-macro-error2` unmaintained (RUSTSEC-2026-0173, via `dynasm` ← Wasmer Singlepass), `memmap2` 0.6.2 unsound (RUSTSEC-2026-0186, via `wasmer` ← `shared-buffer`). Pre-existing on `main`: `derivative`, `paste`, `chacha20` (yanked). |
| Crates added by `--features railgun` (vaughan-cli graph) | 242 |
| `unsafe` in railgun-rust | One block: `railgun-wallet/src/wasm_module_cache.rs:148` (`Module::deserialize` of cached compiled Wasm). See threat model. |

### Licences

All added crates are permissive (MIT / Apache-2.0 / BSD / ISC / Zlib / CC0 /
0BSD / BSL-1.0 Boost / Apache-2.0 WITH LLVM-exception), except:

- **`wasmer-compiler-singlepass` 6.1.0: Business Source License 1.1. RELEASE
  BLOCKER.** Production use requires a paid Wasmer sponsorship; each version
  converts to MPL-2.0 four years after release. railgun-rust uses Singlepass in
  exactly one place, the 13×13 POI witness store (`railgun-wallet/src/prover.rs`,
  `poi_witness_store`); everything else uses `Store::default()` (Cranelift,
  MIT). Phases 1–2 never run the prover, but the crate is still linked.
  Development and testing are non-production use and allowed. Fix: upstream PR
  to put Singlepass behind an off-by-default feature with a Cranelift fallback;
  otherwise fork (or Wasmer 5.x / native witness generation). No release build
  with `railgun` until resolved.
  **Measured 2026-12-08:** Cranelift compiles the `POI_13x13` witness in 0.37 s /
  280 MB (16 cores) and 2.4 s / 92 MB (1 core), against Singlepass's 0.07 s / 0.33 s.
  That's no worse than the transact `13x01` witness, which already uses Cranelift
  (0.38 s / 340 MB; 3.1 s on 1 core), and the compiled module is cached. So
  there's no performance reason to keep Singlepass. The patch is rebased onto upstream `main`
  (`docs/railgun-upstream/01-optional-singlepass.patch`), not yet sent.
- `dynasm` / `dynasmrt`: MPL-2.0 (file-level copyleft; fine as unmodified
  dependency). Pulled only by Singlepass, so it disappears with the fix above.
- `self_cell`: Apache-2.0 OR GPL-2.0-only; we take Apache-2.0.
- railgun-rust's own crates declare no `license` field, but the repo is MIT
  (`LICENSE`). Upstream PR: add `license = "MIT"`.
- `rs-poseidon` (transitive git dep, see below): README declares MIT OR
  Apache-2.0, but the referenced licence files are missing from the repo.
  Acceptable; ask upstream to add the files.

### Transitive git dependencies (pin-and-review like the main pin)

| Crate | Source |
|---|---|
| `railgun-wallet`, `broadcaster-core`, `local-db`, `merkletree`, `poi`, `trustless-artifacts` | `triamazikamno/railgun-rust` @ `b61fca7e…` |
| `rs-poseidon` | `codex-storage/rs-poseidon` @ `bdbb8ba2735406e6e7b747abd3bc6711d55370aa` (Poseidon hash used by `broadcaster-core::crypto::poseidon`) |

### Sepolia deployment (verified on-chain)

| Item | Value | Evidence |
|---|---|---|
| Proxy | `0xeCFCf3b4eC647c4Ca6D49108b311b7a7C9543fea` | Blockscout-verified source `PausableUpgradableProxy` (RAILGUN's proxy contract) |
| Implementation (EIP-1967 slot) | `0x16dc2574cc30e4deecfb9ba22d95e5126a2fc0b3` | Code hash `0xd9ed4f83c7592b5a366858ae7a4f6c764543373bf7465ab457b80edc3d74b016` matches the `expectedBytecodeHash` in an independent RAILGUN Sepolia wallet config |
| Proxy admin (EIP-1967 slot) | `0x3d1171ccb5ab40ba5ab887c1527a16ec39a8f1ae` | on-chain storage |
| RelayAdapt | `0x7e3d929EbD5bDC84d02Bd3205c777578f33A214D` | Blockscout-verified source `RelayAdapt`; same deployer as the proxy |
| Deployer | `0x496F4da065012Eca6d65337217DF7F1e7a6B5928` | Blockscout |
| Scan start block | **`5784774`** (proxy created via internal tx; first events at 5784776) | Blockscout internal-tx + log index |

The published `deploymentBlock` (5784866) is about 90 blocks after creation;
Vaughan scans from the creation block. Sepolia has no legacy history, so
`v2_start_block` = `legacy_shield_block` = scan start.

## Phase 1: read-only (2026-10-02)

Receive screen (`v`) → `0` opens "Private (RAILGUN)" in builds with
`--features railgun`. Shows per-token shielded balances with scan progress;
the 0zk receive address (copy with `z`) on Sepolia only. Hidden behind one
line on chains without RAILGUN.

| Item | Result |
|---|---|
| Key parity with the official engine | `test-vectors/railgun/vectors.json` from `@railgun-community/engine` 9.8.0 (dev-only generator): HD accounts 0, 1 and 7 of the test mnemonic give identical 0zk addresses, master and viewing public keys |
| Seed access | `AccountManager::with_hd_seed` / `WalletState::with_hd_seed`: active HD account only (hardware and imported refused), seed zeroized after the closure |
| Keys kept | Viewing keys only (wiped on drop, no `Debug`); the spending key is zeroed right after derivation |
| Scanner | `eth_getLogs` over the 7 RAILGUN events, 250 000-block chunks (halved for the rest of the scan on an RPC error, so range-capped RPCs settle on their limit), logs decrypted in parallel across cores, 6 confirmations, checkpoint every 15 s; timestamps fetched only for blocks holding our notes; alloy retry/backoff on rate limits |
| Full Sepolia scan (deployment → head, Tenderly) | ~13 s (release build, 16 cores) for ~6 M blocks / ~8 500 logs; was ~4 min 46 s with 5 000-block chunks. Later runs resume from the cache |
| Real data | 407 live Sepolia events decode; a full scan finds 4 unspent notes for the public test mnemonic's account 0: 0.648375 WETH (`0xfff9976782d46cc05630d1f6ebab18b2324d6b14`) at block 11 830 615. Cross-check target for Railway (public mnemonic, so anyone can spend it) |
| Cache | `<profile dir>/railgun/<chain>-<index>.cache`, AES-256-GCM, chain/index/contract bound as associated data, `0600` file in a `0700` dir, atomic writes. Key: Argon2id (vault costs) over the account's viewing key, not the seed: the viewing key already decrypts every cached note from chain data, it avoids a second seed access, and the KDF runs off the UI thread |
| RPC history | Some RPCs answer old `eth_getLogs` with `[]` instead of an error (PublicNode Sepolia), which would read as a zero balance. Every scan first checks the deployment's first 50 blocks hold proxy events and fails loudly otherwise; the panel then tries the network's next RPC. Probe verified on Sepolia, Ethereum, Polygon and Arbitrum (BNB not checked: free RPCs refuse archive queries). Tenderly added as a Sepolia fallback RPC |
| Mainnet scans | Same scanner; from deployment that's ~10 M blocks on Ethereum (much slower, resumable), and free Ethereum RPCs don't serve old logs at all |
| Quick-sync | Opt-in per scan: `f` in the Private panel pages the public RAILGUN squid indexer (railgun-rust `merkletree` client; legacy pages before the v2 start block) into the same scan state, then the RPC scan finishes the tail. Off by default, never automatic, hint shown under the keys. Falls back to RPC on any indexer error. Scans remember the newest block holding RAILGUN events (in the encrypted cache), and the history probe checks that block, so an RPC without old logs can still do the tail. Live Ethereum page verified (8 831 transact / 2 739 shield / 9 966 nullifiers) |
| POI / network calls | None besides the RPC; no telemetry |

## Phase 2: Sepolia shield (completed 2026-11-04)

Private panel → `s` (Sepolia only, `deployment::shield_enabled`). Supports both
ERC-20 and native ETH (wrap-and-shield via RelayAdapt multicall).

| Item | Result |
|---|---|
| Native ETH (RelayAdapt) | Atomic `multicall` with `wrapBase(amount)` + `shield([request])` sent to Sepolia RelayAdapt (`0x7e3d929EbD5bDC84d02Bd3205c777578f33A214D`) with `value = amount`. Skips token allowance stage. Verified in `shield::plan_native` |
| Shield key | `keccak256` of the wallet's EIP-191 signature over `RAILGUN_SHIELD`, via the normal `WalletState::sign_message` path after its own card. Matches railgun-rust `derive_shield_private_key` (test with Anvil key 0), so Railway derives the same key. Held in a zeroizing newtype, signature string zeroized |
| Calldata | railgun-rust `build_shield_calldata` for ERC-20; `IRelayAdapt` multicall for native ETH; `approve` for the exact amount (never unlimited), only when the allowance is short |
| Fee | `shieldFee()` read from the proxy each time: 25 bp on Sepolia and Ethereum (2026-10-03). Card shows fee, percentage and what the private balance receives (`RailgunLogic.getFee` rounding) |
| Recipient | Plan is rejected unless `verify::shield_recipients` recomputes every note's `npk` from this wallet's keys (including inside RelayAdapt multicall payloads); card row "your RAILGUN wallet (verified)" |
| Cards | `RAILGUN_SHIELD` message → approve (if ERC-20 and needed) → shield. Each shows wallet, network and gas; Esc at any card signs nothing. Reuses the Dex allowance / estimate / send jobs |
| Tests | Key parity, fee rounding, plan validation (zero, >uint120, fee ≥ 100%, mainnet refused); native wrap-and-shield multicall encoding and recipient verification; offline TUI walk through cards with a real signature for both ERC-20 and native ETH; live `shieldFee()` read in `live-smoke.yml` |
| Gate 2 still needs | Manual Sepolia shield → confirm → rescan shows the note; POI aggregator check on Sepolia |

## PulseChain (forked copy) — checked 2026-12-08

PulseChain copied Ethereum's state at block 17 233 000 (May 2023), after
RAILGUN's Ethereum deployment, so the contracts exist on 369 unmaintained.

| Item | Finding (on-chain, `rpc.pulsechain.com`) |
|---|---|
| Proxy `0xfa7093cd…a4b9` | Present, not paused, `shieldFee()` = 25 bp, tree 0 with 10 883 leaves (all copied from Ethereum) |
| Implementation (EIP-1967) | `0xc0bef2d373a1efade8b952f33c1370e486f209cc`: pre-fork version; Ethereum has since moved to `0xd662c4…` |
| Activity since the fork | **None**: 0 proxy events from 17 233 000 to 28 255 764 |
| RPC history | PulseChain's RPC serves Ethereum's pre-fork logs, so a full scan works from the Ethereum deployment block |
| RelayAdapt | Only pre-fork ones (`0x22af…`, `0xc3f2…`, `0x4025ee…`). The newest's `wBase()` is `0xC02a…` (forked WETH9 on PulseChain, not WPLS); `0xAc9f…` and the 7702 delegates don't exist |
| Proxy admin | `0x4f8e20…`: the forked RAILGUN governance contract, unmaintained on PulseChain |
| Testnet 943 | Also has a copy, on an older implementation (`0x321617…`), so not a faithful rehearsal of 369 |

Policy: **view-only** (balances; no 0zk receive address, no shield). Before
anything that moves funds on 369:

1. Governance audit: who can pass an upgrade of the proxy (forked RAIL voting
   power, quorum) — an upgrade could drain the pool.
2. Privacy warning: no other users, so shield/unshield timing and amounts link
   trivially.
3. ABI check of `shield` / `wrapBase` / `multicall` against the frozen 2023
   contracts (Anvil fork of 369), and `0xC02a…` labelled as wrapped PLS.
4. Phase 3 spending works (Railway doesn't support PulseChain, so it can't recover funds).

Deploying our own RAILGUN instead was ruled out (2026-12-08): the official
contracts are `UNLICENSED` (no right to redeploy), a new pool has no
anonymity set, and running relayers is a custodial, legally exposed business.
Strategy: be the best wallet for whichever pool wins (TASKS.md → "RAILGUN
strategy").

## PulseChain: new RAILGUN-style deployment (found 2026-12-08)

Separate from the forked copy above. Found by asking the PulseChain explorer
(`api.scan.pulsechain.com`, Etherscan-style `getLogs` by `topic0`) for the
current RAILGUN event signatures from **any** contract after the fork. Free
PulseChain RPCs refuse address-less `eth_getLogs` (PublicNode) or time out.

Who deployed it is **unknown**: nothing verified on-chain names an operator.
Reports say Liberty Swap plans its own contracts, and their roadmap lists "native
RAILGUN deployment on PulseChain" as in development; this fits, but is not proof.

| Item | Finding |
|---|---|
| Proxy | `0xed2d18633b2d3c3ab05a23e18c9b4387c8e32567`, created 2026-10-01 01:10 UTC (block 27 682 079, tx `0xbce86511…09ac`). Not RAILGUN's `PausableUpgradableProxy` (different bytecode); EIP-1967 admin slot set. Unverified |
| Implementation | `0x2b77fb7c9a3c65ecc752f6cf996936de8a227cab`, 23 978 bytes (Ethereum's current RAILGUN implementation: 23 981). Unverified |
| Proxy admin | `0x2e21a49db08181cf233b6ad55a9a1794cf3db209`, `owner()` = the deployer |
| Deployer = `owner()` = `treasury()` | EOA `0x771a6f6Ebe92fE647E657B8cEfc58fAAf1778a65`: ~3 000 txs on PulseChain since 2024-08, earlier test contracts (`test999`, `test2`, `test3`) |
| Verification keys | Loaded by the owner via `setVerificationKey` on 2026-10-01; `getVerificationKey(1,2)` is byte-identical to the official RAILGUN key (checked against the forked proxy) |
| Fees | `shieldFee()` = `unshieldFee()` = 50 bp (official RAILGUN: 25) |
| Activity | One test on 2026-10-01: owner wraps PLS to WPLS (`0xA1077a…`), shields (block 27 688 160); a freshly funded EOA `0xc134A61A…A102` sends `transact` with an unshield (block 27 688 486). `nextLeafIndex()` = 2. Nothing since (checked to block ~28 256 000) |

What it means for Vaughan:

- **Compatible on paper.** Same event signatures and verification keys as
  official RAILGUN, so the existing scanner and the railgun-rust prover should
  work through a new `deployment` entry. Its history starts at 27 682 079, so the
  pre-fork fields (`v2_start_block`, `legacy_shield_block`) need care: check how
  the scanner treats a deployment that has no legacy history.
- **Single-key trust.** One EOA can upgrade the implementation and replace the
  verification keys. Either power can drain the pool (new keys can accept forged
  proofs). Stronger than the forked copy's governance risk.
- **No anonymity set** (2 notes, both the deployer's test).

Not integrated. Before Vaughan adds it (even view-only):

1. Operator announced, with source verified on the explorer and matching
   official RAILGUN apart from documented changes (e.g. fees).
2. Upgrades and `setVerificationKey` behind a multisig and/or timelock, not one EOA.
3. Verification keys re-checked against official artifacts for every circuit
   Vaughan uses.
4. The card shows the 50 bp fees, and the panel warns while the pool is tiny.

## Threat model

| Risk | Mitigation |
|---|---|
| Key incompatibility with the official engine (lost funds on restore) | Parity fixtures + a Vaughan test vector + manual Railway cross-check at Gate 1; `scripts/railgun-parity.sh` on every pin bump |
| Malicious / broken upstream update | Exact `rev` pin + `Cargo.lock`; bump procedure below |
| Upstream disappears | Lockfile pin; fork fallback is a one-line `Cargo.toml` change |
| Seed / spending-key leakage | Seed only via a zeroizing `with_hd_seed` closure in `vaughan-core`; zeroize newtypes, no `Debug`; nothing persisted except an encrypted cache. **Residual:** upstream `WalletKeys` doesn't zeroize (upstream PR; fork trigger if refused) |
| Cached native code (`wasm_module_cache.rs` `unsafe` `Module::deserialize`) | Since pin `f5b1821` upstream only loads a cached module whose HMAC-SHA256 tag verifies under a caller-supplied `WasmModuleCacheKey`; without a key nothing is cached and each proof compiles in memory (≤ ~3 s, see Licences). Phase 3 default: no key. A key, if ever added, must not be stored in or derivable from the profile dir |
| Tampered proving artifacts | railgun-rust `trustless-artifacts` hash verification; pin hashes in Vaughan |
| Lying RPC | Phase 1 balance is display-only; Phase 3 verifies Merkle roots on-chain before any spend |
| RPC without history returns empty logs | Deployment-block history probe before every scan; next RPC tried |
| Cache tampering / replay onto another account | AES-GCM with chain id, account index and contract as associated data; unreadable cache → full rescan |
| Third parties (RPC, squid, POI, IPFS) see metadata | Squid opt-in per scan. The indexer sees your IP and when you sync, not which notes are yours (pages are public, decrypted locally); the RPC sees the same for the tail. No telemetry |
| Funds stuck before unshield exists | Mainnet shield and mainnet 0zk receive address hidden until Gate 3; recovery = same mnemonic in Railway wallet |
| Shield calldata (dApp / agent) pays someone else's 0zk wallet | Approval card decrypts each note with the active wallet's viewing key and recomputes `npk = poseidon(mpk, random)` (`vaughan-railgun::verify`); "your RAILGUN wallet (verified)" only on a match, warning otherwise |
| Phantom shield note: random encrypted to us, `npk` from another key | Card check above rejects it; `ScanState::apply` drops any note whose `npk` doesn't recompute (upstream `scan_shield_commitment` also rejects them since `e9a0e74`, included from pin `f5b1821`; Vaughan's own filter stays as defence in depth). Cache format v2 forces a rescan of pre-fix caches |
| Hidden protocol fee | Contract basis-points fee shown on every shield/unshield card |
| Licence (Singlepass BUSL) | Release blocked until removed (see Licences) |
| BN254 weakened (2026-12-06): RAILGUN's Groth16 proofs use BN254. EF researchers now call it insecure against classical attacks; [a follow-up estimate](https://github.com/raullenchai/open-research/tree/main/mnt4-126) puts a one-time precomputation at ~68 bits (multi-billion-dollar ASIC effort, crowdsourceable), after which forging any BN254 Groth16 proof costs ~$48k — enough to withdraw notes you don't own, i.e. drain the pool. Method validated on MNT4-126, not BN254; full paper unpublished | Mainnet (Gate 3) blocked until RAILGUN has migrated its circuits/verifiers off BN254 via governance. Sepolia work continues. Re-check on every pin bump. Funds already in RAILGUN via other wallets carry this risk; Vaughan does not add to it |

## Proving files: consent and prefetch (decided 2026-12-08)

Proofs need RAILGUN's circuit files (wasm + zkey, 93 sizes, 4–29 MB each,
~1.06 GB in total, compressed). railgun-rust fetches them lazily from public IPFS gateways
(`dweb.link`, `ipfs.io`, `ipfs.filebase.io`, `gateway.pinata.cloud`) and checks
each against hashes compiled into the pinned rev, so a gateway can't tamper
with them. A gateway does see your IP, when you fetch, and which circuit size
(roughly how many notes you spend).

Decision (user, "middle ground"):

- **Ask first.** Nothing downloads without a confirm screen naming the gateways
  and what they see. Enforced technically: without consent Vaughan hands the
  prover an `ArtifactSource` with **no gateways**, so it cannot reach the network.
- **Optional prefetch of common sizes.** One action fetches the circuits for
  unshields spending 1–3 notes (with and without change) ahead of time, so for
  most spends the download isn't tied to the moment you spend.
- Larger sizes download on demand, behind the same confirm.
- Own gateway / local IPFS node: later (Phase 4, when broadcasters remove the
  on-chain address link that currently dominates the timing leak).

Files and the prover's database live under `prover_cache_dir` (owner-only).
Never `ProverService::new` / `ArtifactSource::default()` paths: both default to
`db/…` relative to the working directory.

## How "signing requires explicit approval" applies (CLAUDE.md rule 5)

railgun-rust creates the RAILGUN EdDSA spend signature and zk proof while
**building** a send/unshield plan, before there's a final transaction to show.
So Phase 3 uses two steps:

1. **Prepare confirm:** recipient, token, amount, protocol fee and chain shown;
   on confirm, derive the spending key (inside `with_hd_seed`), build the plan
   and prove, all locally. Nothing leaves the machine; cancel discards it.
2. **Final approval:** the resulting `TransactionCall` goes through the
   existing approval gate (humanizer card, gas, linkage warning) and only then
   is the EVM transaction signed and broadcast.

The Phase 2 `RAILGUN_SHIELD` message signature gets its own card before the
approve and shield cards, and is never auto-signed or cached (signed again for
every shield).

## Phase 3: proven unshield (built 2026-12-08)

`vaughan-railgun::unshield` + `views/unshield_flow.rs`. Scope for the first
version: **one ERC-20 unshield, one proof** (1–10 notes from one tree),
self-broadcast from the public wallet. Native ETH via RelayAdapt and
multi-proof batches are refused with a clear message, not attempted.

- **Fee.** RAILGUN takes its unshield fee out of the unshielded value
  (`unshieldFee()`, 25 bps on Sepolia, read live; `RailgunLogic.getFee`
  inclusive). Both cards show the unshield amount, the fee, and what the
  recipient gets. railgun-rust doesn't model this fee.
- **Keys.** Derived in the proof job's thread (wallet mutex held only for the
  derivation), dropped right after the proof. The job carries only public data
  and refuses if the active wallet or network changed since the preview; the
  final Enter re-checks the same.
- **Checking the proof before the card.** `check_unshield_call` decodes the
  exact calldata to be signed and requires: the RAILGUN contract; exactly one
  transaction; `chainID` = this chain; no adapt contract; a normal unshield
  (type 1); ERC-20 token, sub-id 0, the requested token; `npk` = the requested
  recipient; value = the requested amount; a ciphertext per change output.
  The Merkle root is then taken from that calldata and looked up in the
  contract's `rootHistory`. Verified against a real proof from the real prover
  (ignored test `live_real_proof_passes_the_check`).
- **Proving files.** The preview says whether the needed circuit is on disk;
  if not, a consent screen (same text as prefetch) comes before the job.
- **Change pays us.** `check_change_outputs` decrypts every change output in
  the calldata with our viewing key (railgun-rust's own scanner path: shared
  key from the blinded sender key, `Note::decrypt_v2`) and requires its
  commitment to equal the on-chain commitment, its token to match, and the
  total to equal the previewed change. The hash match is the proof: decryption
  alone computes the recipient from *our* key. Shared key and `random` are
  zeroized after use. Tested on a real proof, including a valid ciphertext
  paired with a different commitment (only the hash check refuses it).
- **Not checked before signing:** that the cached notes are still unspent (a
  spent one makes gas estimation revert, so the card never appears).

## Pin-bump procedure

1. Read the upstream diff `old_rev..new_rev` (focus: `keys.rs`, `crypto/`,
   `notes`, `scan.rs`, `prover.rs`, `artifacts.rs`, `Cargo.toml` deps).
2. Update both `rev`s in the workspace `Cargo.toml`; `cargo update -p railgun-wallet -p broadcaster-core`.
3. `./scripts/railgun-parity.sh` (must be all green).
4. `cargo audit` plus a licence re-check of new crates (watch for Singlepass/BUSL).
5. `cargo clippy` / `cargo test` with `--features vaughan-cli/railgun`.
6. Record old → new rev, date and findings in `TASKS.md`.

## Upstream PRs to send (non-blocking except where noted)

Tested patches for 1, 3 and 5 plus issue texts for 2, 4 and 6 are in
`docs/railgun-upstream/` (not yet sent).

1. **Singlepass behind an off-by-default feature, Cranelift fallback.** Release
   blocker for Vaughan (licence).
2. Optional `prover` feature so read-only builds skip `wasmer` / `ark-circom`.
3. `zeroize` for `WalletKeys` / spending key on drop.
4. Sepolia `RailgunDeployment` (values above) + quick-sync entry.
5. `license = "MIT"` in workspace crate manifests.
6. (to `codex-storage/rs-poseidon`) add the `LICENSE-MIT` / `LICENSE-APACHEv2`
   files its README references.
7. Check `npk` on current shield notes after decrypting (tested patch 07).

## Phases and gates

Plan details: `TASKS.md` → "RAILGUN via railgun-rust".

- **Gate 0 (passed 2026-10-02):** allowlist approved in CLAUDE.md; audit +
  licences reviewed; Sepolia verified; default build excludes railgun-rust.
- **Phase 1:** read-only 0zk address + shielded balance (Sepolia receive
  address only; mainnet balances display-only). **Gate 1 (passed
  2026-10-02):** official-engine parity vector; Railway 5.24.21 shows the same
  0zk address for the test mnemonic; the Vaughan TUI scan shows the expected
  Sepolia balance.
- **Phase 2:** Sepolia-only shield. **Gate 2:** Sepolia shield → scan → balance;
  POI aggregator confirmed on Sepolia.
- **Phase 3:** Merkle verification, prover + POI, two-step send/unshield.
  **Gate 3:** full Sepolia lifecycle + licence blocker resolved + RAILGUN's
  proofs moved off BN254 (see Threat model) + your sign-off for mainnet.
- **Phase 4:** Waku broadcasters, separate go/no-go.
