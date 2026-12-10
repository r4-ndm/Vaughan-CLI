# Vaughan-CLI — Tasks

Checkbox tasks, ordered by phase. Requirement IDs reference `REQUIREMENTS.md`.

## Security debt (closed)

- [x] **npm publish credential was a bypass-2FA granular token with write on all packages.**
      Retired 2026-11-13. Trusted Publishing is live: `vaughan-mcp` → Settings → Trusted Publisher →
      GitHub Actions (`r4-ndm/Vaughan-CLI`, `release.yml`, empty environment, direct publish allowed),
      repo variable `NPM_TRUSTED_PUBLISH=true`, and `publish-npm` published `v0.2.3` over OIDC with a
      sigstore provenance statement. The token `vaughan-publish-2` was deleted and the `_authToken`
      line removed from `~/.npmrc` (`npm whoami` now returns 401, which is the desired state).
      Package access is set to "require two-factor authentication and disallow bypass 2fa tokens".
      Note for the next person: npm account 2FA is WebAuthn-only (no TOTP), so configuring the package
      needs a real passkey/security key — the token could publish but could never change settings.
      Owner: r4ndm.

- [ ] **Dependency advisories — 15 → 2 after the lockfile triage; both accepted, both blocked upstream.**
      Cleared by targeted `cargo update -p`: tokio RUSTSEC-2026-0386 (unsound), rustls
      RUSTSEC-2026-0346..0349, rustls-webpki -0382, chacha20 (yanked), crypto-bigint 0.7.5
      (yanked), ctutils -0385, quinn-proto -0338..0342, webpki-root-certs -0383, pin-utils.
      Remaining, with reasons in `.cargo/audit.toml`:
      - **RUSTSEC-2026-0387 `crypto-bigint 0.5.5`** (timing variability) — DEFAULT build via
        `k256`/`alloy-signer`; no fixed 0.5.x and alloy still pins `k256 ^0.13`. Unblocks on an
        alloy release using k256 ^0.14. Owner: unassigned — this is the one to watch.
      - **RUSTSEC-2026-0344 `ruzstd 0.5.0`** (decompression bomb) — RAILGUN/wasmer only, not
        compiled without `--features railgun`. Unblocks on a newer `railgun-rust` rev or wasmer 7.x.
      Unmaintained notices (paste, pin-utils, derivative, proc-macro-error2, memmap2) are warnings,
      not failures; re-check them whenever alloy or the RAILGUN rev moves.
      - [x] **RUSTSEC-2026-0664 `ark-crypto-primitives` 0.6.0** (high, 7.5: Merkle multi-proofs with
        only the first opening valid) — RAILGUN only, via `ark-circom` / `ark-groth16` at the
        `f5b1821` pin. Cleared 2026-12-10 by a lockfile-only bump to 0.6.1 (version + checksum;
        `cargo update -p` also re-resolved unrelated `itertools` / `windows-sys` / `getrandom`
        edges, so it was not used). 0.6.0 → 0.6.1 only hardens `Path::verify` /
        `MultiPath::verify`; dependencies identical. Rev pin unchanged.
        `scripts/audit.sh` also matched only "vulnerabilities found", so a single advisory
        ("1 vulnerability found!") was reported as "advisory DB unreachable"; now matches both.

## Phase 1 — EOA wallet on PulseChain

### vaughan-core
- [x] `chains/mod.rs` + `chains/evm/mod.rs` module wiring (FR-1.7)
- [x] Multi-chain contract: `ChainAdapter` trait + `ChainRegistry` + tagged `ChainTransaction`/`Fee`/`ChainInfo` (Bitcoin/Polkadot reserved)
- [x] `security/hd_wallet.rs` — BIP-39 generate/validate + BIP-32/44 derivation (FR-1.1, FR-1.2, FR-1.6)
- [x] `security/encryption.rs` — Argon2id + AES-256-GCM encrypt/decrypt + password policy (FR-1.3, FR-1.4)
- [x] `core/persistence.rs` — `PersistedState` + `StateManager` (save/load vault, active network) (FR-1.3, FR-1.11)
- [x] `core/account.rs` — `Account`/`AccountManager` (derive, list, active account, unlock) (FR-1.6)
- [x] `core/network.rs` — `NetworkService` (built-in networks, active selection) (FR-1.7)
- [x] Built-in EthereumPoW (10001) — official RPC + OKLink explorer (FR-1.7)
- [x] `core/wallet.rs` — `WalletState` (lock/unlock, active account/network, balance, send) (FR-1.5, FR-1.8, FR-1.9)
- [x] `core/transaction.rs` — `TransactionService` (build native tx, estimate, sign, broadcast) (FR-1.9)
- [x] Unit tests: encryption roundtrip, HD derivation, password policy, networks, persistence, accounts, transactions, wallet lifecycle

### vaughan-tui
- [x] App shell + event loop (ratatui + crossterm) (NFR-4)
- [x] Onboarding: create wallet (show mnemonic) / restore (FR-1.1, FR-1.2)
- [x] Unlock / lock screen (FR-1.5)
- [x] Dashboard: address + native balance (FR-1.8)
- [x] Send: recipient + amount -> fee -> confirm -> broadcast -> tx hash (FR-1.9)
- [x] Receive: display address (FR-1.10)
- [x] Settings: switch active network (FR-1.11)

### Quality gate
- [x] `cargo build --workspace` passes
- [x] `cargo test --workspace` passes
- [x] `cargo fmt --check` clean
- [x] `cargo clippy --workspace -- -D warnings` clean

## Phase 2 — Native provider bridge (Freedom Browser — **parked**)

> **Parked** until upstream [PR #195](https://github.com/solardev-xyz/freedom-browser/pull/195)
> merges. Vaughan-side bridge is done; no active Freedom work until then.
> Status: [docs/roadmap/freedom-browser-status.md](docs/roadmap/freedom-browser-status.md)
> Integration research: [docs/roadmap/freedom-browser-integration.md](docs/roadmap/freedom-browser-integration.md)

- [x] `vaughan-provider` crate: local EIP-1193 WebSocket server (loopback) (FR-2.1)
- [x] Implement provider methods: accounts, chainId, sendTransaction, sign, signTypedData_v4, switchEthereumChain + `vaughan_signTransaction` (FR-2.2)
- [x] TUI approval flow: approve/deny prompts for sign/send (FR-2.3). `ProviderHost` (a `WalletHandle` impl) forwards every provider request to the UI thread over an MPSC channel; sign/send requests surface as a full-screen approve/deny prompt, and the provider server auto-starts on app launch. Core gained `personal_sign` (EIP-191), `eth_signTypedData_v4` (EIP-712), `vaughan_signTransaction` (raw signed tx), and general `send_transaction`. Approval details now include fee before user consent (from explicit gas/fee fields when present, otherwise pre-estimated over RPC).
- [x] Trusted-host allowlist (borrow `vaughan-trusted-hosts`) (FR-2.4). `ProviderServer::with_trusted_origins` now enforces a canonicalized `Origin` allowlist (missing/untrusted origins are rejected at connection time); Vaughan always merges Freedom's Origin `https://freedom.browser`, plus optional `VAUGHAN_PROVIDER_TRUSTED_ORIGINS` and persisted dApp origins.
- [x] Trusted-host startup validation path: TUI tests now cover env-derived origin parsing and startup-time server wiring with allowlist enforcement (missing-origin clients are rejected; trusted-origin clients are served).
- [x] Account/chain change event push to clients (`EventBus` → JSON-RPC notifications) (FR-2.2)
- [x] Freedom Browser signer backend PR (out-of-repo) (FR-2.5) — **open, parked**: https://github.com/solardev-xyz/freedom-browser/pull/195 (`feat/vaughan-signer-backend`; Vaughan `freedom_bridge_smoke` green; **no further Freedom integration until merge**)

## Phase 3 — Privacy + smart accounts

- [ ] Harden kohaku-rs: add stealth test vectors + `kohaku-core` tests (FR-3.1) — **deferred by decision**: upstream RAILGUN key-derivation bug (BIP-32 vs babyjubjub seed tree) makes keys incompatible/unrecoverable; see `docs/decisions/kohaku-go-no-go.md`
- [ ] Fix kohaku-rs railgun build (git dep / submodule instead of sync script) (FR-3.1) — deferred with FR-3.1
- [ ] Publish `kohaku-core` + `kohaku-stealth` to crates.io (FR-3.1) — deferred with FR-3.1
- [x] ERC-5564 scheme-1 crypto in `vaughan-core` (spec-first, no Kohaku) (FR-3.2)
- [x] CREATE2-deploy canonical announcer on PulseChain testnet 943 (FR-3.2) — live at `0x55649E01B5Df198D18D95b5cc5051630cfD45564` (tx `0x1df79490a33e146b4915a0cab2e293f2b711c07f08a966b3a3795d6ad070ce98`, block 25174175)
- [x] Live 943 send → announce → scan → sweep E2E (`vaughan-core/tests/stealth_943.rs`, ignored by default)
- [x] Anvil stealth tests: core send/scan/sweep, Alice→Bob isolation, dust stipend, scan after later blocks, TUI `st:` send/scan/sweep
- [x] TUI: stealth receive URI, send `st:`, scan, sweep (FR-3.2)
- [ ] CREATE2-deploy announcer on PulseChain 369 after 943 E2E (FR-3.2) — codesize still `0` on `https://rpc.pulsechain.com`; ready via `RPC_URL=https://rpc.pulsechain.com PRIVATE_KEY=0x… ./scripts/deploy-erc5564-announcer.sh` (needs funded PLS key; not run from this session)
- [ ] Ambire smart accounts in Rust — see `docs/architecture/ambire-aa.md` (FR-3.3)
  - [x] Create the `vaughan-aa` workspace crate and document the AGPL-3.0/GPL → MIT/Apache reimplementation boundary
  - [x] Define the smart-account ABI (`sol!`) + `scw_transaction`/`SignatureMode` types from the on-chain `AmbireAccount` contract (Vaughan-Dioxus as guide only)
  - [x] Digest = `keccak256(abi.encode(account, chainId, nonce, txns))`; sign raw hash (`sign_hash`, mode `0`) or EIP-191 (`personal_sign`, mode `1`), append the mode byte. Core gained `security::signing::sign_hash`; the digest is verified byte-for-byte against a hand-built ABI-spec vector.
  - [x] Encode the inner `Transaction[]` batch calldata (`execute` selector + `abi.encode`, round-trip tested). *(Fixture byte-equality is covered by the differential harness below — still pending fixtures.)*
  - [x] Sign a `scw_transaction` and recover/verify the 66-byte `r‖s‖v‖mode` signature (raw-hash + EIP-191)
  - [x] EIP-7702 assembly (`build.rs`): sign the `Authorization` delegating the account EOA to the Ambire implementation and build the `TxEip7702` carrying `execute(txns, signature)` (self-pay, testnet-first). Authority/chain-id are validated against the batch before assembling.
  - [ ] ERC-4337 `UserOperation` / `getUserOpHash` assembly (`build.rs`) — **deferred by decision**: 7702 is implemented and proven against a Prague fork, but blocked on 369/943; 4337 only buys gas sponsorship + EntryPoint interop. See `docs/architecture/ambire-aa.md` §7.
  - [x] Broadcast via `EvmAdapter` (`adapter.rs`): the **self-pay** path is wired — fetch the account's *pending* nonce (uncached), derive EIP-1559 fees through the adapter's existing heuristic (pinned gas limit, since `eth_estimateGas` can't price a pre-delegation 7702 call), sign the 7702 envelope (auth nonce = account nonce + 1 per EIP-7702's "after the sender's nonce is incremented"), and submit via the adapter's primary + fallback broadcast. Relayer / bundler routes still TBD.
  - [x] Differential test harness: fixtures captured from the **EVM reference** (self-contained forge test in `vaughan-aa/.fixtures-capture/`, gitignored — Solidity's own encoder is the canonical independent implementation); `tests/differential.rs` asserts Rust matches byte-for-byte on preimage + digest + `execute` calldata across 5 cases (single zero-value, native transfer, multi-txn batch, empty batch revert, ERC-20 transfer). See `tests/fixtures/README.md`.
  - [x] Live E2E on a forked testnet (`vaughan-aa/tests/self_pay_e2e.rs`): forks PulseChain testnet (943, where the real `AmbireAccount` impl lives at `0x2A2b…684EF`), bootstraps the account key privilege via a self-call `setAddrPrivilege(account, bytes32(1))` 7702 tx (a fresh EOA otherwise reverts `INSUFFICIENT_PRIVILEGE`), then `submit_self_pay` signs + broadcasts the batch — the recipient receives exactly the value, and the delegation persists as `0xef0100 || impl` per the final EIP-7702 (delegations are permanent; the transient variant was dropped in the spec).
  - [x] TUI integration: AA batched-send view (`vaughan-tui/src/views/aa_send.rs`, dashboard `b` shortcut). Compose N native transfers (ctrl+a/d rows, ↑↓/tab navigation), confirm shows the per-row list + estimated fee + a one-time delegation note when the account isn't yet delegated, and Enter broadcasts through the 7702 self-pay path. New `vaughan-aa` adapter helpers: `AMBIRE_IMPLEMENTATION` const, `is_delegated` (eth_getCode), `get_account_nonce` (eth_call `nonce()`), `bootstrap_delegation` (delegate + self-call `setAddrPrivilege`), and `submit_batch` (one-shot bootstrap + sign + submit). `WalletState` gained `active_signer`/`active_rpc_url` for flows that compose outside the built-in send path. Tested end-to-end in `vaughan-tui/tests/aa_send_view.rs` against a *forked* testnet (the real AmbireAccount impl): a 2-transfer batch lands both payments on-chain and the account ends permanently delegated.
- [ ] Railgun / privacy pools (FR-3.4) — deferred with FR-3.1 (derivation incompatibility)

## Phase 4 — Contract browser & DEX engine (`wiz4rd-engine`)

> Full scope: `docs/architecture/browser-engine.md` and `wiz4rd-swap/docs/other-dexes-scope.md` (rev 5). **Pure Rust, no cast subprocess** — alloy is the battle-tested core (it's the library Foundry itself is built on). Engine is generic wallet tooling (browses/calls *any* contract, not just DEXes). Read-only on other DEXes in v0.1; money-moving flows only through Vaughan's existing alloy signer layer.

### vaughan-core — browser engine (`wiz4rd-engine`, generic, no DEX knowledge)
- [x] `browser/abi.rs`: Explorer `getabi` fetch (`api.scan.pulsechain.com`) + persistent disk cache (FR-4.1)
- [x] `browser/probe.rs`: Selector-probe capability library (ERC20 / V2 factory+pair / V3 factory+pool / WETH / Multicall3) → protocol fingerprint (FR-4.2)
- [x] `browser/selectors.rs`: PUSH4 opcode parse over bytecode from `eth_getCode` (~30 lines, unit-tested) (FR-4.3)
- [x] `browser/sigdb.rs`: Signature lookup via 4byte.directory HTTP API (reqwest) with hex fallback (FR-4.4)
- [x] `browser/call.rs`: Generic read-only call encode/decode via `alloy-dyn-abi` (FR-4.5)
- [x] `browser/events.rs`: Event-scan discovery: `pairs <factory>` via `PairCreated`/`PoolCreated` logs (no init hashes needed) (FR-4.6)
- [x] Unit tests & fixtures: probe fingerprints against known contracts, PUSH4 parser, ABI cache roundtrips, offline signature resolution


### vaughan-tui — browser REPL view
- [x] `views/browser.rs`: input line + scrolling output pane, reusing existing `input.rs` (ratatui + crossterm) (FR-4.7)
- [x] Stateful context: `browse 0x…` sets current contract; `pairs`, `call …`, `callraw …`, `info`, `probe` operate on it (FR-4.7)
- [x] History + scrolling + `help` command, dashboard `c` shortcut, Tab screen cycle (FR-4.7)
- [x] Non-interactive CLI batch mode: `vaughan browse <address> [--call "fn(args)"] [--call-raw 0x...]` (FR-4.7)
- [x] Headless ratatui TestBackend integration tests (`tests/browser_view.rs`) & Anvil E2E tests (`vaughan-cli/tests/deploy.rs`)



### DEX views — from wiz4rd-sdk (integrated into workspace)
- [x] Protocol views by capability: V2 price (`getReserves` ratio), V3 pool state (`slot0` + wiz4rd-math tick math), token metadata probes
- [ ] Deferred: write calls on other DEXes, cross-DEX routing
- [x] Piteas aggregator client scaffold (`vaughan-core::core::piteas`): quote API, optional encrypted partner key vault, `docs/architecture/piteas.md` — Ag uses public beta (no key)
- [x] Ag screen (`g`): SquirrelSwap Brain primary (no key); also PulseSwap + Piteas; catalog of other aggs (`docs/architecture/aggregator.md`)

### Custom tokens + dApp whitelist (added 2026-08-20)
- [x] Import custom ERC-20s (meme coins) into Assets (`i`); persist in vault JSON; show even at zero balance
- [x] ERC-20 send from Assets (↑↓ select, Enter → Send with token transfer)
- [x] Trusted dApp whitelist TUI (`w` / Settings): add/remove URLs, Enter opens Freedom (or system browser); origins merge into provider allowlist on launch
- [x] Freedom bridge smooth path: always allowlist `https://freedom.browser`; Web (`w`) shows bridge listen status; unlock-before-connect copy; Freedom PR #195 rebased onto main (OpenLV coexistence). Manual Connect Vaughan smoke still recommended when testing a local Freedom checkout.
- [ ] Freedom auto-connect on launch — **blocked on PR #195 merge**; primary web path is **VB** + Browserless Pulse

### Known facts (verified 2026-08-18)
- PulseX Router `0x165C…552d9` → Factory `0x29eA…C523`, PLSX `0x95B3…90ab`, 186,244 pairs
- `getabi` endpoint works on `api.scan.pulsechain.com` (tested on Multicall3)

## Deploy CLI (`vaughan-cli`, added 2026-08-18) — done

> Non-interactive wallet commands for testnet contract deploys (and wiz4rd-swap Phase 3).

- [x] `vaughan-cli` workspace crate → `vaughan` binary
- [x] `vaughan send <to> --data <hex> [--value N] [--network id]` — builds an arbitrary contract call, estimates fee, signs via vault, broadcasts; prints tx hash. The deploy path: pass contract creation bytecode or calldata
- [x] `vaughan balance [--network id]` — active account native balance
- [x] `vaughan networks` — list built-in networks (pulsechain 369, pulsechain-testnet-v4 943, …)
- [x] `vaughan create` / `vaughan restore` — vault bootstrap (mnemonic printed once)
- [x] Password via `--password-env NAME` (automation) or interactive `rpassword` prompt
- [x] Core: `TransactionService::build_contract_call` (validates calldata hex, keeps value/data)
- [x] ⚠️ Fixed HTTPS RPC: added `reqwest-default-tls` to workspace alloy (hyper transport was HTTP-only; balance/send failed on all HTTPS RPCs)
- [x] 137 tests green workspace-wide; clippy clean; verified live: create → balance on mainnet (PLS) + testnet (tPLS)

### Bomb-proofing — Anvil integration tests (`vaughan-cli/tests/deploy.rs`, added 2026-08-18) — done

> Each test spawns its own `anvil --chain-id 943` (matches the built-in testnet network) and exercises the real `vaughan` binary. Run: `cargo test -p vaughan-cli --test deploy`.

- [x] `--rpc-url` override on `send`/`balance` (+ `WalletState::set_rpc_override`, never persisted) — points any command at a dev node
- [x] ⚠️ Core fix: adapter now emits `TxKind::Create` when `to` is the zero address and `--data` is non-empty — **contract creation was previously impossible** (always `TxKind::Call`)
- [x] Test: deploy contract, read `contractAddress` from the receipt, assert deployed code matches
- [x] Test: native transfer moves the exact wei to the recipient
- [x] Test: balance reports the funded account (anvil dev mnemonic == vault derivation, `m/44'/60'/0'/0`)
- [x] Test: insufficient funds fails with a clear error
- [x] Test: wrong password fails with a clear error
- [x] 142 tests green workspace-wide (incl. 5 anvil integration tests); clippy clean

### Provider approval flow — anvil integration tests (`vaughan-tui/tests/provider_approval.rs`, added 2026-08-18) — done

> Each test spawns its own anvil + the real `ProviderServer` + `Eip1193Handler` over WebSocket, with a simulated UI thread draining `HostRequest`s (mirroring the TUI's `poll_provider`). Run: `cargo test -p vaughan-tui --test provider_approval`.

- [x] `vaughan-tui` split into lib + bin so integration tests can drive the provider stack
- [x] Test: dApp `eth_sendTransaction` → approval prompt shown → approve → tx lands on anvil (recipient balance + sender nonce increment)
- [x] Test: dApp `eth_sendTransaction` with explicit EIP-1559 fees → on-chain maxFeePerGas/tip match; malformed `maxFeePerGas` → `-32602`, no prompt, no broadcast
- [x] Test: deny returns EIP-1193 **4001** and nothing broadcasts (nonce untouched)
- [x] Test: **locked wallet** — reads (`eth_accounts`) answer `[]`, `eth_sendTransaction` rejects with **4100** and never shows a prompt
- [x] ⚠️ Behavior fix: locked wallet no longer prompts — `execute_approval` (shared by TUI + tests) rejects early with `Unauthorized`; the app loop skips the prompt entirely (previously a locked wallet showed a prompt that would fail at execution)
- [x] `execute_approval` is now truly async (shared by the TUI's sync wrapper and async callers)
- [x] 145 tests green workspace-wide (incl. 8 anvil integration tests); no new clippy warnings
- [x] Fee editor in the dApp approval prompt (added 2026-08-26): transaction prompts (send / sign-only) now carry the Send view's speed presets — `1`–`5` Slow/Normal/Fast/Ape/Custom (↑↓ cycle, Tab focuses the custom gwei input) — with the `Fee:` line updating live. On approve, `apply_fee_override` pins the adjusted gas fields onto the tx (legacy `gasPrice` shape preserved; EIP-1559 max/tip otherwise) so what was shown is what gets signed. Custom input validates on Enter and blocks approval while invalid/focused. Anvil test: legacy-priced dApp tx + prompt override → on-chain `gasPrice` matches the override.
- [x] Persistent site grants (added 2026-08-26): `eth_requestAccounts` grants survive TUI restarts via `site-grants.json` (origins only, `0o600` beside the vault; new `core::site_grants` mirroring `ProviderSessionToken`). Explicit wallet lock still clears all grants; per-request sign/send approval is unchanged. Fixes dApps throwing 4100 after every TUI restart.
- [x] Manual validation (2026-08-26, Freedom Browser + PulseX on PulseChain testnet v4): dApp swap → TUI prompt → custom gwei override (network suggestion was ~6 tPLS vs a 4 tPLS balance) → broadcast + confirmed. Also flushed out and fixed a decision-key trap: `y`/`n` now always work while the custom gwei input is focused (approve validates first).

### Sign + switch methods — anvil integration tests (added 2026-08-18) — done

- [x] `personal_sign`: approval prompt shown; signature is 65-byte `r‖s‖v` and **recovers to the active account** via foundry's `cast wallet verify`
- [x] `eth_signTypedData_v4`: approval prompt shown; signature **matches `cast wallet sign --data` byte-for-byte** for the same key + EIP-712 payload (exact reference cross-check)
- [x] `wallet_switchEthereumChain`: switch to built-in networks (testnet↔mainnet) reflects in `eth_chainId`; unknown chain rejects with EIP-1193 **4902**
- [x] Test consumer now mirrors the real app: chain id read from the wallet, switch actually switches (was hardcoded/stubbed)
- [x] 148 tests green workspace-wide (incl. 11 anvil integration tests); no new clippy warnings

### `vaughan_signTransaction` (sign-only) — anvil integration tests (added 2026-08-18) — done

- [x] Approve: returns a raw signed tx (nothing broadcast yet); anvil **accepts it via `eth_sendRawTransaction`** and mines it — proving signature recovery, nonce and chain id — and the recipient receives the exact value
- [x] Deny: EIP-1193 **4001**, no raw tx, nothing on chain, nonce untouched
- [x] 150 tests green workspace-wide (incl. 13 anvil integration tests); no new clippy warnings

### TUI native send view — anvil integration tests (`vaughan-tui/tests/send_view.rs`, added 2026-08-18) — done

> Drives the real `SendView` state machine (Input → Confirm → Done) with real key events, renders it headlessly via ratatui's `TestBackend`, and verifies broadcasts on-chain. Run: `cargo test -p vaughan-tui --test send_view`.

- [x] Happy path: recipient + amount → confirm screen shows fee + recipient → Enter broadcasts; rendered done-stage shows the tx hash, `eth_getTransactionByHash` matches the form input (to/value), receipt status `0x1`, funds moved, nonce advanced
- [x] Gas speed presets: confirm lists Slow/Normal/Fast/Ape; digit keys change selection; Ape broadcast lands with scaled `maxFeePerGas` via `send_with_fee`
- [x] Insufficient funds: fails cleanly, nothing lands, nonce untouched, view returns to the form
- [x] Invalid amount: never leaves the input stage, nothing lands
- [x] Esc on confirm: cancels, back to the form, nothing broadcast
- [x] Shared anvil/`funded_wallet` helpers extracted to `tests/common/mod.rs` (both test binaries consume it)
- [x] 154 tests green workspace-wide (incl. 17 anvil integration tests); no new clippy warnings

### Receive + settings views — anvil/TestBackend tests (`receive_view.rs`, `settings_view.rs`, added 2026-08-18) — done

- [x] Receive: renders the active address + network; locked wallet shows `(locked)` (no address leak); live network switch reflected in the render; Esc → dashboard
- [x] Settings: lists all built-in networks with chain ids and marks the active one with `*`; Enter switches (wallet state + marker move + `Switched to …` status); the `chainChanged` event fires with the new chain id; arrow keys move the highlight; Esc → dashboard
- [x] Headless render helper (`render_frame`) moved to `tests/common/mod.rs`; all three view test binaries share it
- [x] 162 tests green workspace-wide (incl. 25 anvil integration tests); no new clippy warnings

### Onboarding + unlock views — TestBackend tests (`onboarding_view.rs`, `unlock_view.rs`, added 2026-08-18) — done

- [x] Onboarding create flow: `c` generates and renders a 12-word mnemonic; password + confirmation create a persisted, unlocked wallet and navigate to the dashboard
- [x] Onboarding failure paths: mismatched confirmation → "Passwords do not match." back to the password stage; weak password rejected by policy; invalid restore phrase stays on phrase entry — wallet never created
- [x] Onboarding restore flow: valid phrase → password → confirmation creates the wallet; active address matches foundry's canonical derivation of the phrase
- [x] Unlock: correct password unlocks, navigates to the dashboard, and fires `accountsChanged` with the live address; wrong password keeps the wallet locked, shows "wrong password", never navigates or fires the event
- [x] `fresh_wallet` helper added to `tests/common/mod.rs` (onboarding creates its own wallet; no anvil needed — fully offline)
- [x] 169 tests green workspace-wide (incl. 32 anvil/TestBackend integration tests); no new clippy warnings

### Dashboard view — anvil/TestBackend tests (`dashboard_view.rs`, added 2026-08-18) — done

- [x] Renders the active address, network with the `(testnet)` marker, the live balance (`formatted + symbol`), and the shortcut bar
- [x] `r` refresh: fresh dashboard shows `—`, pressing `r` fetches the balance from anvil and renders it
- [x] `l` lock: wallet locks, navigates to Unlock, and publishes `accountsChanged` with an **empty** account list (dApps see the lock)
- [x] `s`/`v`/`n` navigate to Send/Receive/Settings; locked wallet renders `(locked)` instead of the address
- [x] 174 tests green workspace-wide (incl. 37 integration tests); no new clippy warnings

## Phase 5 — AI Agent Integration & Multi-Mode Security Sandbox

> **Embedded LLM UI/CLI retired (2026-08-23); superseded by Phase 6 MCP.** In-TUI chat,
> provider setup, mode picker, `vaughan agent`, and `vaughan policy` are removed.
> `vaughan-agent` remains as a slim library (proposals, tools, circuit breakers) consumed
> by `vaughan mcp`. Setup: `docs/architecture/mcp.md`. Historical spec: `docs/architecture/AI-AGENT-ARCHITECTURE.md`.

### Step 1: 3-Tier Operating Mode & Profile Isolation (Done)
- [x] `OperatingMode` enum: `HumanOnly`, `AiAssisted`, `SentientTrader` (FR-5.1)
- [x] Session-level immutability: mode is selected at startup/welcome screen and locked permanently for that process (FR-5.1)
- [x] Profile Directory Isolation: Sentient mode runs in isolated directory `~/.vaughan/profiles/sentient/` with separate keys/vault (FR-5.2)
- [x] Dynamic dashboard badge rendering and CLI `--profile <name>` / `--mode <human|assist|sentient>` flags
- [x] Unit & integration tests in `vaughan-core` and `vaughan-tui` passing (FR-5.1, FR-5.2)
- [x] Unlock-screen profile picker: mode follows profile (`default` adviser / `sentient` auto-exec); TUI honors `--profile`; F1 `· Sentient` strip; live policy bounds shown pre-unlock (FR-5.1, 2026-08-29)

### Step 2: `vaughan-agent` Workspace Crate & Provider Adapters (Done)
- [x] New `vaughan-agent` crate added to workspace
- [x] LLM Provider trait: `LlmClient` with completion & function calling
- [x] Local Ollama / `llama.cpp` provider (`http://127.0.0.1:11434`) (FR-5.7)
- [x] Cloud providers (Google Gemini API & OpenAI) with SecretString key handling (FR-5.7)
- [x] Unit test suite verifying message format and client instantiation passing (FR-5.7)

### Step 3: Structured Tool Registry & Sensory Layer (Done)
- [x] Tool trait & JSON schema generation (`Tool`, `ToolContext`, `ToolRegistry`) (FR-5.4)
- [x] Read-only tools wrapping `wiz4rd-engine`: `inspect_contract`, `get_balance`, `get_dex_reserves`, `search_pairs` (FR-5.4)
- [x] Pre-flight simulation tool: `simulate_call` via `eth_call` (FR-5.4)
- [x] Deterministic Anvil test suite for tool registry and bytecode execution passing (FR-5.4)

### Step 4: Propose-Only Write Tools (Assist Mode) (Done)
- [x] `TxProposal` struct (typed target, calldata, value, fee estimate, simulation result) (FR-5.5)
- [x] Proposal tools: `propose_transfer`, `propose_swap`, `propose_batch_7702`, `propose_contract_call` (FR-5.5)
- [x] Pre-flight simulation verification and deterministic Anvil proposal integration test suite (FR-5.5)

### Step 5: Sentient Mode Autonomous Trader & Circuit Breakers (Done)
- [x] Autonomous execution loop with isolated burner wallet signer (`SentientTrader`) (FR-5.6)
- [x] Circuit breaker: position sizing limit (max % of balance per trade) (FR-5.6)
- [x] Circuit breaker: gas burn ceiling & consecutive error tripwire (FR-5.6)
- [x] Circuit breaker: hard slippage limit (max 1.0%) (FR-5.6)
- [x] Multi-RPC quorum validation to defeat rogue/compromised or stale RPCs (FR-5.6)
- [x] Emergency stop (kill-switch via **Ctrl+K**, trips the session breaker) (FR-5.6)
- [x] Deterministic Anvil autonomous trader test suite passing (FR-5.6)

### Step 6: TUI Agent View & CLI Non-Interactive Execution (Done)
- [x] `vaughan-tui/src/views/agent.rs`: Interactive chat REPL with tool status, cold-storage human-only barrier, and confirmation cards (FR-5.8)
- [x] Welcome screen 3-way mode selector UI & dashboard operating badges (FR-5.1)
- [x] Welcome AI provider + API key setup after Assist/Sentient selection (Ollama / Gemini / OpenAI-compatible; key encrypted with vault password into `agent.key.json`)
- [x] Agent skills folder (`vaughan-agent/skills/`): mandatory rules + mode guides injected into the system prompt; user overrides via `<profile>/skills/*/SKILL.md`
- [x] `vaughan agent "<prompt>"` non-interactive CLI subcommand with sensory & proposal tool invocation (FR-5.8)
- [x] Token streaming: OpenAI/Ollama SSE via `LlmClient::stream`, Gemini falls back to `complete`; Assist chat turns (`run_assist_turn`) + TUI live deltas + Esc cancel; CLI free-form streams to stdout (FR-5.8)
- [x] Unlock → AI setup screen when Assist/Sentient lacks `agent.toml` or cloud API key
- [x] Agent status chrome: `provider/model · skills: N must`
- [x] In-chat `/model` picker (OpenCode-style UX) + `/provider` from Agent REPL; persists model to `agent.toml`
- [x] LLM I/O via `genai` multi-provider client (plug Ollama / Gemini / OpenAI-compatible)
- [x] Sentient dry-run: `VAUGHAN_SENTIENT_DRY_RUN` / `SentientTrader::with_dry_run` (validate + simulate, no broadcast)
- [x] Assist guard: refuse `propose_*` unless a sensory tool already succeeded in the same turn

### Step 7: Bomb-Proofing & Anvil Integration Tests (Done)
- [x] `vaughan-agent/tests/agent_anvil.rs`: End-to-end tests driving the agent against local Anvil node (FR-5.9)
- [x] Test: Agent correctly inspects Anvil-deployed token and executes read tools (FR-5.9)
- [x] Test: Agent proposes transfer -> Human approves -> Tx confirms on Anvil (FR-5.9)
- [x] Test: Sentient mode circuit breaker triggers and halts on excessive gas or high slippage (FR-5.9)
- [x] Extra Anvil AI-mode suite (`ai_modes_anvil.rs`): Assist sense→propose→broadcast, propose guard (refuse / failed-sensory), `propose_swap` + `search_pairs`, Sentient dry-run→live, position size, sim-revert tripwire, gas ceiling, emergency stop, multi-RPC quorum agree/diverge

### Extra local Anvil coverage (added 2026-08-19)
- [x] `vaughan-core/tests/wallet_anvil.rs`: native send + nonce, sequential sends, fee estimate, sign-then-broadcast, HD account #1 send, planted WPLS `token_balance`/`assets`, Transfer-log discovery, Slow/Normal/Fast/Ape `send_with_fee` on-chain maxFeePerGas, plain `send()` re-estimate vs stale UI fee, tip>max clamp
- [x] CLI: `vaughan assets` lists tPLS; `send <contract> --data` call (not create) receipts `0x1`
- [x] Browser engine: `scan_pair_created_logs` after a planted factory emits `PairCreated`
- [x] TUI browser: `callraw` against a planted `RETURN 0x2a` runtime
- [x] Provider: `eth_sendTransaction` with calldata to a planted contract

### TUI keys + async chrome (added 2026-08-20)
- [x] Key import/export UI (`Keys` screen): export recovery phrase / active private key / import hex key — password re-check, reveal cleared on leave, vault JSON stores optional imports (`VaultSecrets`)
- [x] Async TUI jobs: balance / assets / fee estimate / send no longer `block_on` on the UI thread (`jobs` module + worker thread); pending braille spinners on dashboard/assets/send
- [x] Chrome polish: ASCII Vaughan wordmark in the title area (pure ratatui, no new graphics crates)

## Browserless Pulse (active product thesis)

> **Pitch:** “The wallet that doesn’t need Chrome.” Approve calldata, not websites.
> Primary path = Dashboard → Ag / Dex / Contract browser / MCP. **Freedom is
> parked** until [PR #195](https://github.com/solardev-xyz/freedom-browser/pull/195)
> merges ([docs/roadmap/freedom-browser-status.md](docs/roadmap/freedom-browser-status.md)).
> **VB** is the active optional web side door.
>
> Exit demo (no browser window): unlock → Ag swap → contract probe → MCP propose
> → stealth receive.
>
> Related: `docs/architecture/browserless-pulse.md`, `docs/roadmap/dapp-browser-strategy.md`,
> `docs/architecture/aggregator.md`, `docs/architecture/mcp.md`, Phase 4 Dex/Ag scaffolds, Phase 6 MCP,
> Phase 7 optional Chromium agent browser.

### Sentient session policy (guardrails the user owns)

> Burner/`sentient` profile only. Agent may **explain** `/policy` commands; only the
> human writes `sentient-policy.toml`. Ctrl+K emergency-stop always works.

- [x] `AgentSessionPolicy` + `sentient-policy.toml` load/save (`vaughan-agent::sentient::policy`)
- [x] Enforcement modes: `enforced` | `warn-only` | `disabled` (disabled needs `acknowledge_unsafe` / `/policy confirm-unsafe`)
- [x] Wire policy into `CircuitBreakerConfig` + session `SentientTrader` construction
- [x] Agent `/policy` show · reload · set · confirm-unsafe (hot-reload live breaker)
- [x] Skills: core-rules + sentient-trader updated (assist config; never silent disable)
- [x] Approval card: `propose_policy` tool → `[a]` apply / `[d]` deny (Sentient Agent)
- [x] CLI: `vaughan [--profile sentient] policy show|set|confirm-unsafe|reload`

### P0 — Finish in-TUI trade (kills PulseX-in-Chrome)
- [x] DexScreener research tools + e*/p* origin catalog (`docs/architecture/dexscreener.md`) — Advisor discovery; Sentient foundation
- [x] HEX stake reads + TUI Hex view (`u`) + `propose_hex_stake_*` + MCP proposal review/safety hints (`docs/architecture/hex-stake.md`)
- [x] Ag Anvil: SquirrelSwap `/swap` fixture → mock router → native + approve/swap broadcast (`vaughan-tui/tests/ag_view.rs`)
- [x] Ag end-to-end polish: SquirrelSwap quote → route preview → ERC-20 approve (if needed) → swap confirm → broadcast (explicit approval only)
- [x] Piteas Ag venue via public `sdk.piteas.io` (`LiveNoKey`; partner key optional for higher limits — see `docs/architecture/piteas.md`)
- [x] Ag parallel compare-all (Squirrel / PulseSwap / Piteas / Empseal) with pick screen; single-venue default via ↑/↓
- [x] PulseSwap advanced quotes: send `extra` pricing + validate inner `data.success`
- [x] Dex (`d`) write path for curated V2/V3 routers (Pulse-first); reuse Send approval card + fee estimate
- [x] wiz4rd V3 on Pulse testnet 943: addresses + Dex venue **Wiz4rd** + MCP `get_network.wiz4rd` (`docs/architecture/wiz4rd-addresses.md`)
- [x] wiz4rd MCP Phase B+C: `get_v3_pool`, `quote_v3_swap`, `propose_v3_swap` (`docs/agents/pulse-defi-skills.md`)
- [x] wiz4rd MCP Phase D: `propose_v3_mint` + `list_v3_positions`
- [x] LP Brews Phase 1: `lp_brew.rs` + `lp_deploy.rs` orchestrator, `propose_v3_lp_deploy`, `discover_v3_pool_fee`, TUI auto-advance on `LpDeployStep`, `vaughan lp plan|deploy`, token-agnostic `vaughan-brews` skill + `brew.example.json`
- [x] LP Brews Phase 2: `build_lp_deploy_batch_calls` + `propose_v3_lp_deploy { mode: batch }` → single `Batch7702` confirm
- [ ] Manual Advisor+Cursor 943 Brew walkthrough (user-chosen pair; smoke example in `docs/examples/`)
- [x] wiz4rd MCP Phase E: `propose_v3_increase` / `_decrease` / `_collect`
- [x] MCP wrap / unwrap / revoke / approve / list_allowances
- [x] MCP bridge: `quote_bridge` / `propose_bridge` (LibertySwap)
- [x] MCP history + token: `list_transfers`, `resolve_token`, `import_token`
- [x] MCP stealth send propose (`propose_stealth_send`); scan/sweep MCP tools shipped
- [x] MCP `watch_balance` for sentient threshold loops
- [x] Token discovery without a site: `resolve_token` + `import_token`; Home Send F5 Coin paste (`0x` resolve, F2 sync unless overridden)

### P1 — Agent is the URL bar
- [x] EmpX / EmpSeal Alloy client (on-chain path-find + swap calldata; PulseChain 369)
- [x] Agent tools: `quote_swap` / `propose_agg_swap` (+ existing `propose_swap`) with ground-truth approval cards (Assist never auto-broadcasts)
- [x] Intent macros: `/swap …`, `/inspect 0x…`, `/revoke …`, `/stealth receive` in Browser REPL → existing surfaces (`vaughan-tui/src/intent.rs`)
- [x] Pulse DeFi skill pack aligned with Ag/Dex (inspect / quote / route / trade) — MCP tools `quote_swap` + `propose_agg_swap`
- [x] **DeFi agent parity** — must-have verbs in [`docs/roadmap/defi-agent-parity.md`](docs/roadmap/defi-agent-parity.md); EmpX + 7702 AA exec + stealth scan/sweep MCP shipped
- [x] **MCP sentient mode** — `vaughan-sentient` / `--profile sentient` auto-exec when TUI unlocked (re-sim + policy; no approval card); `default` / `vaughan` stays **adviser**. See [`docs/agents/agent-roles.md`](docs/agents/agent-roles.md)
- [x] **Sentient re-enabled (Track B)** — `sentient_mode_enabled() = true`; unlock role picker restored; gate sizes approve/unwrap + allowlisted agg routers; raw zero-value `contract_call` still refused; `default` never auto-signs ([`docs/agents/sentient-ops.md`](docs/agents/sentient-ops.md))
- [x] **Sentient skill presets** — premade packs (`high-risk-gambler`, `balanced`, `quant-risk-reward`, `cautious`) + docs; human copies into profile / customizes ([`docs/agents/sentient-presets.md`](docs/agents/sentient-presets.md), `vaughan-agent/presets/`)
- [x] **`vaughan preset apply <id>`** — copy a bundled preset into the active profile (skills + `sentient-policy.toml`)
- [x] **`vaughan serve`** — headless unlock + MCP control plane (`--password-env`); see `docs/architecture/mcp.md`

### P2 — Replace explorer & settings tabs people open constantly
- [x] Activity / History screen (`m`): ERC-20 Transfer logs (sent/received) over recent window; reload; native-only without token log still needs explorer later
- [x] Anvil: ERC-20 approve → revoke (`approve(spender,0)`) clears allowance (`browserless_anvil.rs` + `build_revoke_tx`)
- [x] Approvals manager (`j`): list ERC-20 allowances vs known Ag/Dex/Bridge spenders; one-shot revoke via confirm card
- [x] Anvil: WPLS wrap (`deposit`) / unwrap (`withdraw`) against MockWeth (`browserless_anvil.rs` + `build_wrap_tx` / `build_unwrap_tx`)
- [x] Bridge (`f`): LibertySwap USDC cross-chain quote → approve → source broadcast (`docs/architecture/bridge.md`; not official Omnibridge)
- [ ] Official Pulse Omnibridge / PulseRamp client (lock-and-mint ETH ↔ Pulse) — **deferred** (polish first; LibertySwap remains Bridge)
- [x] Wrap / unwrap WPLS as a first-class tiny flow (`e`)
- [x] Contract browser gated writes: `write` / `writeraw` from REPL → fee confirm → broadcast (same path as Send)

### P3 — Earn / advanced (only when real)
- [x] **Browserless DEX parity (no web):** TUI LP screen (mint / collect / list on wiz4rd 943) — `LpView`, `dex_lp`, Anvil tests (`vaughan-tui/tests/lp_view.rs`)
- [x] Dex swap polish: multi-hop V3 quote (local chained math on 943; exact-out still open)
- [x] Dex swap UX polish (2026-08-30): direct-pool routing on 943, allowance wait after approve, skip approve when router allowance covers amount, confirm/done symbol labels, fee tier `% (bps)` copy, **auto pool fee discovery** (best-liquidity tier; no manual ←/→ on wiz4rd 943)
- [x] 9mm V3 NPM + QuoterV2 on Pulse mainnet 369 (catalog + Quoter quotes; PulseX V3 is hybrid router — no CL NPM)
- [x] LP Phase 1: venue picker + catalog NPM (`wiz4rd` 943, `9mm` 369) — `v3_lp_sdk_config`, `lp_v3_venues`
- [x] MCP/agent V3 LP venue parity — optional `venue` on `list_v3_positions` / `propose_v3_*`; shared `vaughan-agent::tools::v3_lp`
- [x] Token launch v1 — testnet fixed-supply ERC-20 (name/ticker/supply); `TokenLaunchView`, `vaughan-core::token_launch`
- [x] 9inch V3 factory + NPM on 369 — catalog + `propose_v3_create_pool` / `propose_v3_initialize_pool` + TUI Create tab
- [ ] PulseX / other mainnet V3 NPM when addresses verified
- [x] LP dual stack — wiz4rd V3 full lifecycle TUI on 943; 9inch V3 on 369 (Create/Mint/…); 9inch V2 via MCP `propose_v2_*`; core `v2_lp` + pool deploy
- [x] LP smoke matrix — `core/lp_smoke` catalog (943 pairs), headless TUI tests (`smoke_tests`), live RPC `cargo test -p vaughan-core --test lp_smoke_943 -- --ignored`
- [x] LP Tier 1 bomb-proof (2026-08-31): Anvil full pipeline (`lp_pipeline_anvil`), deploy-wait polls (`lp_workflow_anvil`), live smoke in `.github/workflows/live-smoke.yml`
- [ ] LP manual 943 walkthrough (runbook below) — one human pass after material LP changes
- [x] Bridge (`f`): LibertySwap convenience wrapper (source broadcast; dest async) — see above
- [ ] Official Omnibridge UI *or* keep documenting “use LibertySwap Bridge / Ag / Dex for in-chain” — keep documenting Liberty until Omnibridge is un-deferred
- [x] Local EIP-712: paste/load typed-data JSON → Approve view — `vaughan sign-typed-data`, browser `sign-typed`
- [x] Watch mode (MCP): `watch_balance` + `watch_quote` threshold snapshots; agent owns poll loop
- [x] Sentient always-on: `vaughan serve` + example systemd unit + `get_control_plane_status` ([`docs/agents/sentient-ops.md`](docs/agents/sentient-ops.md))
- [x] TUI-hosted DCA (FR-5.9): `vaughan-agent::dca` store/engine + DcaView (`o`) + MCP propose/list/cancel; route **agg ↔ DEX** + named venue pickers; Sentient tick fires slices; indicator Phase 2 documented in [`docs/architecture/dca.md`](docs/architecture/dca.md)
- [x] Batch7702 fee-spike: stamp via `estimate_self_pay_fee`, check at approve (same as other MCP writes)

#### LP manual 943 walkthrough (operator runbook)

Rebuild TUI (`cargo run -p vaughan-cli`), unlock on **pulsechain-testnet-v4**, open **LP** (`p`). Use small tPLS amounts.

| Step | Pair | Pass criteria |
|------|------|----------------|
| 1 | **JIM/JANE** Add LP | Fee auto-switches 0.05% → 0.01%; pool quote loads; Enable → Confirm gas sane (~single-digit tPLS, not 100+) |
| 2 | **WZRD/WPLS** Add LP | Default 0.05% fee; full-range mint succeeds |
| 3 | Cancel mid-pipeline | After first approve broadcast, Esc — view resets cleanly (no stuck “Loading”) |
| 4 | Collect | Existing position → Collect tab → fees land in wallet |
| 5 | Increase | Focus NFT → Increase → Tab edit amounts (real decimals) → Enable if prompted → mint add |
| 6 | Decrease → Collect | Partial remove (25%) → Confirm → Collect owed (human amounts) |
| 7 | Transfer | Focus NFT → Transfer (`s`) → recipient → Confirm (entire NFT); list reloads without it |

Automated gates (CI / local):

```sh
cargo test -p vaughan-tui --test lp_pipeline_anvil --test lp_workflow_anvil --test lp_view \
  --test lp_deploy_mcp_anvil --test lp_deploy_batch_fork -- --nocapture
cargo test -p vaughan-core --test lp_smoke_943 -- --ignored --nocapture   # live 943 RPC
```

#### Advisor + Cursor LP Brew walkthrough (943)

1. Unlock Vaughan TUI on **pulsechain-testnet-v4** in **Human → Advisor** mode.
2. Copy [`docs/examples/lp-brew-smoke-943.example.json`](docs/examples/lp-brew-smoke-943.example.json) to `~/.local/share/vaughan-cli/brews/` and edit token addresses / amounts (or pass MCP args directly).
3. In Cursor with Vaughan MCP connected: ask agent to run `discover_v3_pool_fee` then **`propose_v3_lp_deploy`** once with your pair, price, deposit, and fee.
4. Approve each step in the TUI approval card (~5–6 confirms for a new pool; later steps auto-enqueue after each broadcast).
5. Verify with MCP `list_v3_positions`.
6. Optional Phase 2: repeat with `mode: "batch"` for a single EIP-7702 confirm (shows step list + delegation note on the batch card).

Pass: NFT minted on 943; no agent re-prompt between steps; `cargo test -p vaughan-tui --test lp_deploy_mcp_anvil` green locally.

### Positioning (UX + docs)
- [x] Demote Dapps screen: relabel to “Optional web / VB” (`w` Web); chrome emphasizes Ag / Dex / Browse / MCP
- [x] README + CONTRIBUTING blurb: browserless Pulse thesis; Freedom parked pending PR #195 (`docs/roadmap/freedom-browser-status.md`)
- [x] One recorded demo reel matching the exit demo above (no Chrome/Freedom in frame) — operator script: [`docs/ops/browserless-pulse-demo.md`](docs/ops/browserless-pulse-demo.md)

### Explicitly out of scope for this thesis
- Making a webview the **default** wallet identity (Browserless Pulse stays primary)
- Open-internet general browsing / Chrome replacement / extensions
- WalletConnect-as-default identity (keeps users married to websites)
- 1:1 clones of every Pulse website — prefer verbs: swap, inspect, revoke, send, stealth
- Hosted multi-tenant / cloud fire-and-forget signing (see [`docs/agents/sentient-ops.md`](docs/agents/sentient-ops.md))
- Full `rmcp` MCP rewrite — **not needed now**; deferred until revisit triggers in [`docs/architecture/mcp-transport.md`](docs/architecture/mcp-transport.md) (prefer smallest hand-rolled fix first)
- CEF / Chromium linked into `vaughan-core` (optional browser is a separate binary — see Phase 7)

## Phase 7 — Optional Chromium dApp browser + agent control

> Strategy: [`docs/roadmap/dapp-browser-strategy.md`](docs/roadmap/dapp-browser-strategy.md).
> Modular Tauri+CEF side door; multi-chain EVM; CDP agents; never auto-sign.
> **VB** (system Chromium today) is the active web side door; Freedom **parked**
> until [PR #195](https://github.com/solardev-xyz/freedom-browser/pull/195) merges.

### Phase 0 — Docs
- [x] `docs/roadmap/dapp-browser-strategy.md` (CEF, modularity, multi-chain, CDP, kill-switch)
- [x] `docs/architecture/browserless-pulse.md` + REQUIREMENTS FR-7.* + this TASKS section

### Phase 0.5 — CEF spike (gate)
- [x] crates.io survey: `cef` published; `tauri-runtime-cef` not on crates.io (git/wrymium required)
- [x] Localhost CDP interactive refs smoke (`docs/spikes/cef-tauri` `cdp_ax_smoke`) — agent path proven
- [x] Confirm default `cargo build -p vaughan-cli` still does not fetch CEF
- [ ] Linux: Tauri + `tauri-runtime-cef` from git (or wrymium) loads allowlisted HTTPS — **moved to Phase 1** (runtime git-only)

### Phase 1 — Modular shell + wallet (FR-7.1–7.4)
- [x] Workspace member `vaughan-dapp-browser` (Chromium/CDP deps only here — CEF embed still deferred)
- [x] Soft-launch from `w` when binary on PATH/config; Freedom fallback when missing
- [x] Host allowlist + EIP-1193 page inject → `vaughan-provider` → TUI approve
- [x] CDP export only with `--cdp-port` / `VAUGHAN_DAPP_BROWSER_CDP_PORT` (default off)
- [x] Anvil smoke: dApp page Origin + extension Origin → connect + send + multi-chain switch (`vaughan-tui/tests/dapp_browser_bridge_smoke.rs`)
- [x] Manual smoke: Pulse / 9inch / Squirrel / Liberty headed Chromium (CSP-safe extension; PulseX via IPFS mirror)
- [x] Navigation allowlist enforcement after first load — extension MV3 + MCP `browser_navigate` checks `vb.session` suffixes
- [ ] Tauri + CEF embed (replace system Chromium) — still gated on git `tauri-runtime-cef`

### Phase 2 — MCP B1 (FR-7.5)

- [x] `browser_open` / `browser_navigate` / `browser_status` (allowlisted; CDP via `vb.session`)
- [x] Structured unavailable when binary/child absent; document in `docs/architecture/mcp.md`

### Phase 3 — MCP B2 (FR-7.5)
- [x] `browser_snapshot` / `browser_click` / `browser_type` / `browser_press` / `browser_wait` via CDP evaluate + Input (refs e0..e49)
- [x] Settings toggle default off; never auto-sign; kill-switch path documented (FR-7.6) — [`docs/ops/vb-kill-switch.md`](docs/ops/vb-kill-switch.md); Settings **`p`**; `vaughan config agent-browser`
- [x] Hardening: `vb_cdp` split into modules + `js/*.js` snippets; VB spawn via `setsid` + `vb.log`; picker search-box flow (long-tail tokens); quote `token_out` inference + Swap-details auto-expand + labeled outputs

### MCP + VB agent-control security audit (2026-08-29, all findings fixed)

> Full audit of the MCP surface, proposal queue/IPC, sentient auto-exec gate, and
> VB CDP agent control. Controls matrix: [`docs/risk/mcp-threat-model.md`](docs/risk/mcp-threat-model.md).

- [x] Sentient gate: `Batch7702` per-leg sizing (native + ERC-20 `execute(txns)` decode; unsizeable raw calls refused for auto-exec)
- [x] Sentient gate: fresh quote + slippage floor, audited router allowlist (propose-time + gate-time), fresh fee estimate (fail-closed) + pre-broadcast gas-budget check, mainnet re-check, mode-keyed gate
- [x] Policy file: `sentient-policy.toml` written 0600, `deny_unknown_fields`, loud warning when enforcement ≠ `enforced`; kill-switch key = **Ctrl+K**
- [x] Proposal queue: file-queue proposals answerable in TUI (no softlock), HMAC covers `source`, token `Debug` redaction, queue dir 0700 / history 0600, size-capped reads, random id suffix
- [x] Provider bridge: token rotates on lock/unlock, `provider.session` only exists while unlocked, bind-before-token-publish + backoff + connection caps/timeouts, profile-switch rebind
- [x] VB CDP: random loopback port per spawn, PID-bound `vb.session` (`/proc` verify), pinned tab target (`vb.target`), allowlist re-check before mutating tools, `data:`/`blob:` nav rejected, snapshot input-value masking, IPFS-gateway auto-connect refused, XPath literal quoting, `vb.log`/`vb.target` 0600, nav gate fail-closed, `cdp_open_url` percent-encoding
- [x] Origin attestation: per-launch extension secret; AES-256-GCM `vaughan_origin_seal` verified by provider (`vaughan-provider::seal`)
- [x] MCP server: 1 MiB stdio line cap, `get_network` RPC URL redaction, `import_token` requires unlocked session, `watch_balance` malformed-arg rejection, profile-name validation (path traversal), control-plane status reachability fix, circuit-breaker `saturating_add` gas totals

### Gemini security-only Pass A (2026-09-11) — fee-gate P1s

> Adversarial security-only review (Gemini). Zero P0. Three P1 fee/approval gaps fixed below.

- [x] Live MCP Approve: pass `adjusted_fee` into `execute_approval_with_fee` (parity with queued MCP; provider path already applied overrides)
- [x] Ag + HEX: estimate and show network fee on confirm before `SendEvmWithFee` (Invariant 3)
- [x] MCP `LpDeployStep`: enforce 10% fee-spike at approve (same as other MCP writes); threat-model note updated
- [x] P2: VB session dir uses 128-bit random id under `$XDG_RUNTIME_DIR`/`TMP` (not enumerable port paths)
- [x] P2: vault Argon2 key in `Zeroizing` so early encrypt/decrypt errors still wipe key material
- [x] P2: Trezor PIN matrix buffer zeroized on drop/submit

### Parked — Fable 5 comprehensive audit (before release tag)

> Prompt ready: [`docs/fable-5-audit-prompt.md`](docs/fable-5-audit-prompt.md). Run after Phase 7
> browser MCP tools stabilize or before mainnet-facing release. Not a CI gate.

### Parked — Blunt.cash payments (Browserless Pulse)

> **Parked** 2026-08-27. Full plan: [`docs/roadmap/blunt-integration-plan.md`](docs/roadmap/blunt-integration-plan.md).
> Prototype: `/home/r4/Desktop/Blunt-vaughan`. Official API:
> [blunt.cash/merchant/docs/reference/api](https://blunt.cash/merchant/docs/reference/api).
> **v1 = direct wallet pay only; no VaughanPaymentRouter / protocol fees.**
> Resume when Blunt merchant API key is obtained (Phase 0 below).

#### Phase 0 — Prerequisites (human, before code)

- [ ] Sign up at [blunt.cash/merchant/auth](https://blunt.cash/merchant/auth); save Secret Key + PIN
- [ ] Dashboard → **Wallets** → register PulseChain (`pls`) payout address
- [ ] Dashboard → **API Keys** → copy secret key (never commit)
- [ ] Smoke-test `merchant-create-payment` + `get-payment` via curl
- [ ] Record redacted sample JSON in `docs/blunt.md` (create when resuming)

#### Phase 1 — `vaughan-core::core::blunt`

- [ ] `client.rs` — official endpoints (`blunt.cash/functions/v1/*`), not Desktop `api.blunt.cash/v1`
- [ ] `types.rs` + `chain_map.rs` (`pls` ↔ pulsechain mainnet; PLS native only)
- [ ] `config.rs` — encrypted API key (Piteas pattern); env `BLUNT_API_KEY`
- [ ] `resolve_payment_for_pay()` helper for existing send path
- [ ] Mock HTTP unit tests (CI without live key)

#### Phase 2 — Pay flow

- [ ] Orchestrator: get-payment → validate pending → direct native transfer → poll confirmed
- [ ] Standard TUI approve gate / CLI confirm (no auto-sign)

#### Phase 3 — CLI

- [ ] `vaughan blunt configure | invoice | pay | status` with `--json`

#### Phase 4 — TUI

- [ ] Send sub-mode: pay invoice by `payment_id`
- [ ] Receive sub-mode: create invoice (merchant)
- [ ] Settings: Blunt API key setup

#### Phase 5 — Docs + requirements

- [ ] `docs/blunt.md` (operator guide)
- [ ] FR-8.* in REQUIREMENTS.md
- [ ] Browserless Pulse demo step in `docs/architecture/browserless-pulse.md`

#### Explicitly deferred (post-v1)

- [ ] `VaughanPaymentRouter.sol` deploy + fee split
- [ ] MCP `blunt_create_invoice` / `blunt_pay_invoice`
- [ ] Pay-with-any-token (DEX swap before pay)
- [ ] ASCII QR terminal (`qrcode` crate — not on allowlist yet)

### Ideas borrowed from ZKX Wallet — approval-gate hardening (in progress)

> Full plan: [`docs/roadmap/zkx-borrowed-ideas-plan.md`](docs/roadmap/zkx-borrowed-ideas-plan.md).
> ZKX / Ambire are idea references only — written fresh (CLAUDE.md rule 5).
> Scope for this round: the realistic near-term wins that harden the existing
> approval gate. RAILGUN is **parked** (see below).

#### 1 — Transaction humanizer (core shipped 2026-10-02)

- [x] `core/humanizer/` with `HumanizerModule` trait + `labels.rs` from existing catalogs (token_origin + dex_routers)
- [x] Modules: erc20 (+ setApprovalForAll), weth, permit (2612 + Permit2), uniswap_v2 router, hex_stake
- [x] Typed `Warning` enum (unlimited approval, unknown spender, recipient ≠ sender, setApprovalForAll, far-future permit deadline, denied address, unrecognized calldata, `Advisory` notes) with `is_critical()`
- [x] Wired into `proposal_review.rs` (MCP card) and provider `describe_tx` (dApp send/sign) — ground-truth summary + warnings
- [x] `proposal_review.rs` ported onto the humanizer (single decode pass; old ad-hoc `sol!` decoders removed); `review_mcp_proposal_with` takes signer + user deny-list
- [x] Unit tests per module (humanizer + proposal_review green)
- [ ] Modules: v3 router, piteas, erc721 transfer, ambire_batch recursion
- [ ] `errors.rs` — revert + common RPC error humanizing; wire into `WalletError::user_message`
- [ ] Surfaces: Send / Ag / Dex / Wrap confirm, Approvals view (currently MCP + provider only)
- [ ] MCP read tool `humanize_tx`
- [x] Anvil e2e for approval cards (`vaughan-tui/tests/approval_hardening_anvil.rs`): dApp unlimited approve, swap recipient ≠ / = sender, MCP proposal warnings
- [ ] `TestBackend` rendered-card snapshots

#### 6 — Phishing / malicious-address deny-list (core shipped 2026-10-02)

- [x] `core/denylist.rs` — `is_denied` / `deny_reason` over bundled ∪ user entries (no network fetch)
- [x] Bundled list is **intentionally empty** until entries can be sourced from a verified primary source (bar documented in the module)
- [x] User-added entries persisted (`PersistedState::denylist`)
- [x] Checks wired: provider tx `to`, typed-data `verifyingContract`, MCP proposal target — all consult user entries
- [x] Unit tests (5 green)
- [ ] Curate bundled entries (PulseChain / ETH drainer contracts with public evidence)
- [x] `WalletState::add_denied_address` / `remove_denied_address` (persisted, idempotent)
- [x] Anvil tests: user entry flags a send, survives reload, clears on remove; denied typed-data `verifyingContract`
- [ ] Settings UI to add/remove user entries (core methods ready)
- [ ] Extra explicit confirm step on critical (denied) warnings in the approve view

#### 5 — Stealth sweep linkage warning (shipped 2026-10-02)

- [x] `stealth_sweep_linkage_warning` + Receive-view note when sweeping to the active public wallet
- [x] Same warning on the MCP `StealthSweep` approval card
- [x] Anvil test: fund note → scan → card names active wallet → sweep credits that exact wallet
- [ ] Evaluate relayer-paid stealth sweep (7702 batch or permit) to break the link

#### 2 — Balance-change preview (next)

- [ ] Spike (gate): which PulseChain / ETH RPCs support `eth_simulateV1`; record in plan doc
- [ ] `core/simulate_diff.rs` — `eth_simulateV1` diff → labelled quote fallback (revert already covered by FR-6.4 re-sim)
- [ ] Quote-vs-simulation mismatch warning; re-run at approve time

#### 3 — Gasless swaps (blocked on Phase 0)

- [ ] Phase 0: official relayer API docs, 943 support, data-handling disclosure
- [ ] `core/gasless/` client, typed data (2612 / DAI / 3009 / SwapParams), opt-in config
- [ ] Guards: no unlimited permit, deadline ≤ 1h, verifyingContract allowlist, amounts = quote
- [ ] Ag toggle, `vaughan swap --gasless`, MCP `propose_gasless_swap`
- [ ] Mock relayer + EIP-712 vectors + Anvil permit acceptance test
- Note: EIP-712 signing already done (software / Ledger / Trezor) — this is mostly the relayer client

### RAILGUN via railgun-rust (FR-3.4)

> Un-parked 2026-10-02: upstream `triamazikamno/railgun-rust` (MIT) matches the
> official engine's derivation, so no from-scratch rewrite is needed. Pinned
> git dependency, opt-in `railgun` feature, only in `vaughan-railgun`. Sepolia
> first; PulseChain view-only (forked Ethereum copy). Full record: `docs/decisions/railgun-go-no-go.md`.
> **Release blocker:** `wasmer-compiler-singlepass` is BUSL-1.1 (see doc).

#### RAILGUN strategy — best wallet for whichever pool wins (agreed 2026-12-08)

> Not deploying our own pool (official contracts `UNLICENSED`, empty anonymity
> set, relayer = custodial + legal exposure). Not competing with Liberty Swap;
> making Vaughan work with whatever pool wins. Findings: go/no-go doc → "PulseChain (forked copy)".

- [ ] 1. Finish Phase 3 (private send / unshield) on chains with real users (Ethereum, Arbitrum, …) — see Phase 3 below
- [ ] 2. Liberty Swap Private Mode works from a Vaughan Ethereum RAILGUN balance (private transfer to their routing address) — confirm end to end once Phase 3 sends
- [ ] 3. PulseChain view-only (branch `railgun/pulsechain-readonly`)
  - [x] 369 deployment entry (forked Ethereum proxy, pre-fork RelayAdapt, no 7702); humanizer labels; TUI note (no Railway pointer); tests
  - [x] Live full scan of 369 (`live_pulsechain_full_scan`, ignored test; 2026-12-08: deployment → head in ~23 s release build via `rpc.pulsechain.com`, newest RAILGUN log 17 232 677, i.e. none after the fork)
  - [ ] Opt-in quick-sync for 369 from Ethereum's indexer, capped at the fork block (pre-fork history is identical), RPC tail after
  - [ ] Before any 369 shield: governance audit (forked RAIL upgrade power), no-anonymity-set warning, ABI check vs 2023 contracts on an Anvil fork, label `0xC02a…` as wrapped PLS
  - [ ] Watch for a native PulseChain RAILGUN launch (Liberty Swap roadmap: "in development", no date)
    - [x] Found a RAILGUN-style deployment `0xed2d1863…2567` (2026-12-08): created 2026-10-01, unverified, official verification keys, 50 bp fees, one EOA owns upgrades + keys + treasury, one test shield/unshield only; operator unknown. Not integrated: go/no-go doc → "PulseChain: new RAILGUN-style deployment" lists the four checks first
    - [ ] Re-check for new RAILGUN events on 369 (explorer `getLogs` by `topic0`; free RPCs refuse address-less log queries) and for an operator announcement with verified source
  - [ ] `rpc.pulsechain.com` served an expired TLS certificate on 2026-12-08: check Vaughan falls back to the next 369 RPC cleanly and shows a readable error
- [ ] 4. Liberty Swap integration (quotes / routes in the TUI) — normal API client, after 1–2

#### Phase 0 — groundwork (branch `railgun/phase-0`)

- [x] Pin `railgun-wallet` / `broadcaster-core` @ `b61fca7e2476dc3e5f89463fcef97f53661890e6` (workspace deps)
- [x] Re-pin `railgun-wallet` / `broadcaster-core` / `merkletree`: `b61fca7e2476dc3e5f89463fcef97f53661890e6` -> `95e05b0cc06bb6ee6d0d44d5112540b26da947c3` (2026-11-09, roadmap S1)
  - Privacy fix: merges upstream PR #2 (`MEMO_SENDER_RANDOM_NULL` replaced with random `sender_random` in note ciphertexts, eliminating sender master public key leak).
  - Built-in Sepolia chain config (`RailgunDeployment::for_chain(11_155_111)`).
  - Optional `relay_adapt_contract: Option<Address>` upstream handling.
  - Patch compatibility against `95e05b0`:
    - `01-optional-singlepass.patch`: applies cleanly (not upstream).
    - `02-zeroize-spending-key.patch`: applies cleanly (not upstream).
    - `03-license-metadata.patch`: applies cleanly (not upstream).
    - `07-shield-npk-check.patch`: applies cleanly (not upstream).
- [x] Re-pin `railgun-wallet` / `broadcaster-core` / `merkletree`: `95e05b0` -> `f5b18218b59f040b611ff6fe7bc14fd34423c412` (upstream `main`, 2026-12-08; 64 commits)
  - Reviewed per the bump procedure (keys, crypto, notes, scan, prover, module cache, artifacts, deps). Notable: shield notes with a foreign `npk` rejected upstream (`e9a0e74`, supersedes our patch 07); compiled-module cache authenticated with a caller-supplied HMAC key, none passed means no cache (`a439b33`); note `annotationData` now matches the engine byte for byte (`9e18300`); out-of-range log fields rejected; `ViewingKeyData` / `WalletKeys` debug output redacted. `WalletKeys` still not zeroized (patch 02 still needed)
  - Pulls `alloy` 2.4.1 -> 2.8.0 workspace-wide (upstream needs >= 2.6.1; sub-crates resolve to 2.8.0 either way), `coins-ledger` 0.13.2 -> 0.14.1 (Ledger HID path), `coins-bip32` / `coins-core` 0.13.3. All 27 new or bumped crates MIT OR Apache-2.0
  - `scripts/railgun-parity.sh`: 188 passed, 0 failed, 11 ignored; `audit.sh --with-tests`: 0 failed (`cargo audit` clean); `railgun` feature tests 423 passed. One Vaughan test changed: `drops_shield_note_with_foreign_npk` asserted upstream *accepts* the forged note; it now asserts upstream rejects it and re-injects the note to keep testing our own filter (mutation-checked)
  - Gap: `audit.sh --with-tests` doesn't run the `railgun` feature tests (only CI's `railgun` job does)
  - Ledger: live device smoke after this bump is still owed (mock tests pass)
  - Patches vs `f5b1821`: 01 rebased (sent as upstream #5); 02 / 03 need rebasing; 07 superseded
- [x] `vaughan-railgun` stub crate; railgun-rust optional behind `enabled`; `railgun` feature in `vaughan-tui` / `vaughan-cli`
- [x] Default `--workspace` build compiles no railgun-rust (`cargo tree` check, also in CI)
- [x] Upstream parity + suites under Vaughan's lockfile: 148 passed (`scripts/railgun-parity.sh`)
- [x] `cargo audit` + licence scan + transitive git deps (`rs-poseidon`) recorded
- [x] Sepolia proxy / implementation / RelayAdapt verified on-chain; scan start block 5784774
- [x] CI job `railgun` (leak check, clippy, tests, parity)
- [x] `docs/decisions/railgun-go-no-go.md`; `kohaku-go-no-go.md` + FR-3.4 updated
- [x] **Gate 0 (user):** CLAUDE.md allowlist rows for `railgun-wallet` / `broadcaster-core` approved 2026-10-02
- [x] Upstream contributions drafted and tested: 3 patches + 3 issue texts in `docs/railgun-upstream/`
- [ ] Send upstream PRs / issues (user posts them; Singlepass is the release blocker)
- [ ] After the Singlepass PR lands (or via fork): bump the pin and set `default-features = false` on `railgun-wallet`

#### Phase 1 — read-only (after Gate 0)

- [x] `AccountManager::with_hd_seed` zeroizing closure (HD-only) + tests
- [x] `keys` module: all-chains 0zk address, zeroize newtype; official-engine parity vectors in `test-vectors/railgun/`
- [x] `deployment` table (Sepolia + mainnets, `is_supported`, `receive_enabled`)
- [x] `eth_getLogs` scanner + timestamps + checkpoint; balances; RPC history probe + fallback
- [x] Encrypted cache (Argon2id over the viewing key + AES-256-GCM, see go/no-go doc)
- [x] TUI: Receive → `0` read-only Private panel (no POI calls); 0zk receive on Sepolia only; hidden on unsupported chains
- [x] Tests: offline shield + nullifier round trip; mock-RPC scanner tests; ignored live Sepolia in `live-smoke.yml`
- [x] Quick-sync (squid) opt-in for mainnet-sized scans: `f` in the Private panel runs one indexer sync (Ethereum, BNB, Polygon, Arbitrum; none for Sepolia), then an RPC tail scan; off by default, never automatic
- [x] Gate 1 manual TUI run (2026-10-02, test mnemonic profile): `0zk1qy4v02p5…6e9mp` + 0.648375 WETH on Sepolia, matching the official-engine vector and the independent scan
- [x] Railway cross-check (2026-10-02, Railway 5.24.21, test mnemonic): same `0zk1qy4v02p5…6e9mp` address. Railway derives with the same paths (`m/44'/1984'/0'/0'/N'`, `m/420'/1984'/0'/0'/N'`) and no BIP-39 passphrase. A hand-pasted phrase can silently derive another wallet, so check the public `0x9858EfFD…Eda94` first.
- [x] **Gate 1 (user):** approved 2026-10-02

#### Later phases (re-plan at each gate)

- [ ] Phase 2: Sepolia-only shield (`RAILGUN_SHIELD` sig on card, protocol fee shown); POI-on-Sepolia check — Gate 2
  - [x] Humanizer `railgun.rs` (2026-10-02): shield (token, amount, encrypted recipient, fee note) and transact (unshield amount + public recipient, wrong-chain proof, self-broadcast linkage note); RAILGUN contracts labelled/known; checked against railgun-rust calldata and deployment table
  - [x] Card row "Recipient: your RAILGUN wallet (verified)" by recomputing the npk in `vaughan-railgun` (2026-10-03): `verify` module decrypts each shield note with the active wallet's viewing key and recomputes `npk`; dApp card and MCP proposal card (TUI, `railgun` feature); forged-npk / foreign / mixed-batch tests
  - [x] Scanner: drop shield notes whose `npk` doesn't recompute (2026-10-03): `ScanState::apply` filter (RPC + quick-sync), cache format v2 forces one rescan; upstream patch `docs/railgun-upstream/07-shield-npk-check.patch` (tested at the pin)
  - [x] ERC-20 shield, Sepolia only (2026-10-03): `vaughan-railgun::shield` (shield key = keccak of the wallet's `RAILGUN_SHIELD` signature, matches upstream; `shieldFee()` read, 25 bp; plan with exact-amount approve, self-verified recipient); TUI Private panel `s`: form → `RAILGUN_SHIELD` card → approve card (only if allowance short) → shield card (fee, net, verified recipient, gas); offline card walk-through test + live fee read
  - [x] Native ETH shield (wrap-and-shield via RelayAdapt) (2026-11-04): atomic multicall `wrapBase` + `shield` to RelayAdapt (`0x7e3d…`), `is_shield_call` & recipient npk verification inside multicall calldata, humanizer card, TUI shield form accepts "ETH" / native and skips token approval; unit tests
  - [ ] Manual Sepolia run: shield test WETH → confirm → `r` rescan shows the new note (Gate 2 evidence)
  - [ ] POI aggregator serves Sepolia (Gate 2)
- [ ] Phase 3: Merkle-root verification, prover (private module cache dir), POI, two-step send/unshield, linkage warning — Gate 3 (+ licence blocker cleared) before mainnet
  - [ ] **Gate 3 blocker (2026-12-10): RAILGUN must migrate off BN254 first.** BN254 is now considered breakable (one-time ~68-bit precomputation, then ~$48k per forged Groth16 proof; see `docs/decisions/railgun-go-no-go.md` → Threat model). No mainnet shield/unshield until RAILGUN governance has upgraded its circuits and verifiers to a safe curve. Also watch: malicious governance proposal 33 (upgrade to an unverified drainer; unsponsored as of 2026-12-07, per ETHBEAT).
  - [x] Foundations (2026-11-04): on-chain Merkle root history verification (`verify_merkle_root`), owner-only prover cache dir (`0700`), proofless UTXO selection and preview (`preview_unshield`), ephemeral `SpendingAccount` (zeroized on drop), proposal generation (`create_unshield_proposal`), two-step unshield flow in TUI (`UnshieldFlow`, `u` key in Private panel) adhering strictly to CLAUDE.md Rule 5; unit tests
  - [x] Measure Cranelift compile time / memory for the 13×13 POI witness (2026-12-08): 0.37 s / 280 MB on 16 cores, 2.4 s on 1 core; no worse than the transact 13x01 witness already on Cranelift, module cached → Cranelift is fine (go/no-go doc → Licences)
  - [x] Rebase Singlepass patch 01 onto upstream `main` `f5b1821` (2026-12-08): 123 tests pass with and without default features
  - [x] Send patch 01 upstream: [triamazikamno/railgun-rust#5](https://github.com/triamazikamno/railgun-rust/pull/5) (2026-12-08, from fork `r4-ndm/railgun-rust` branch `optional-singlepass`)
  - [ ] After #5 merges (or via the fork): bump the pin and set `default-features = false` on `railgun-wallet`
  - [x] Rebase patches 02 / 03 onto upstream `main` and send: [railgun-rust#6](https://github.com/triamazikamno/railgun-rust/pull/6) (2026-12-08; 07 superseded upstream by `e9a0e74`)
  - Unshield plan (2026-12-08): self-sent unshield needs no POI (the contract's `transact(Transaction[])` takes none; POI is checked off-chain by broadcasters / official wallets). Caveat: Railway may flag the change note "POI missing" after a restore until it generates one
  - [x] A. Commitment Merkle forest (2026-12-08): `ScanState` keeps every commitment from the same logs (RPC: upstream `apply_commitment_updates_from_logs`; quick-sync: page rows via upstream preimage hashes); cache format v3 stores it (v2 forces a rescan); `verify_forest_root` checks the scanned root against the contract's root history. Tests: other wallets' leaves kept, quick-sync forest == RPC forest, cache round trip, v2 refused. Live: Sepolia tree 0 (13 720 leaves) and PulseChain forked tree 0 (10 883 leaves, = its `merkleRoot()`) roots verified on-chain
  - [ ] Forest is stored per wallet cache (duplicated across HD wallets): share one per chain before mainnet-sized trees
  - [x] B. Proving files + prover (2026-12-08): `vaughan-railgun::proving::ProofFiles`. User chose the "middle ground": ask before any download (no consent = no gateways handed to the prover, so it can't reach the network), optional prefetch of `PREFETCH_SIZES` (unshields of 1–3 notes, with/without change, ~30 MB), larger sizes on demand behind the same confirm; files + prover DB under `prover_cache_dir`, never upstream's cwd-relative `db/` defaults; no module-cache key. Live: consented prefetch downloaded and hash-checked all 6 in 27 s. Own-gateway setting deferred to Phase 4
  - [x] B2. TUI consent + prefetch (2026-12-08): `p` in the Private panel (Sepolia only) opens `views/proving_files.rs`: shows how many of the 6 common sizes are on disk, names the gateways and what they see, and downloads only on Enter (consent per download, never remembered). Progress runs on a background thread; Esc leaves it running and `p` shows it again. Interrupted downloads leave nothing half-written (upstream hash-checks, then writes atomically)
  - [x] C. Proven ERC-20 unshield (code, 2026-12-08): `vaughan-railgun::unshield` (`circuit_size`, `check_unshield_call`, `prove_unshield`, `unshield_fee_bps`) + `UiJob::ProveUnshield` + reworked `UnshieldFlow` (preview with fee/received/linkage → consent if file missing → prove job → gas → approve). Single proof, ERC-20 only (form prefills WETH); RelayAdapt native unwrap and multi-proof refused for now. Real proof passes the calldata check (ignored live test). Details: decision doc → "Phase 3: proven unshield"
    - [x] Second live run (2026-12-08) with the change check on: unshield 0.002 of 0.004975 WETH (`0x0db6e895…a235`, block 12297339): 0.001995 to the wallet, 0.000005 fee, rescan showed the 0.002975 change; Private panel now prints it without trailing zeros
    - [x] Change outputs checked before signing (2026-12-08): `check_change_outputs` decrypts each with our viewing key and requires commitment == on-chain hash, same token, total == previewed change
    - [ ] Later: RelayAdapt native unwrap; multi-proof unshields
  - [x] D. Live Sepolia run with the user (2026-12-08), wallet `0x3c3d…51f3`: shield 0.01 ETH via RelayAdapt (`0x95bb0e2b…67df`, block 12297045) → rescan showed 0.009975 WETH private → prefetch 6/6 → unshield 0.005 WETH to self (`0x0418ad19…5f85`, block 12297132): 0.0049875 WETH to the wallet, 0.0000125 to RAILGUN's treasury, Nullified/Unshield/Transact events → rescan showed the 0.004975 change note (decrypted with our viewing key, so the change paid us). Gas ≈ 0.00000007 ETH
    - [x] Bug found and fixed: RAILGUN stages other than the panel and shield allowed footer shortcuts, and the app checks that *after* the key, so `p` also opened LP and `u` would have opened HEX (typing a recipient would have navigated too). All four RAILGUN stages now keep their letters; test follows the app's order
    - [x] Humanizer false "not the RAILGUN contract" warning on every native shield (fixed 2026-12-08): a `multicall` is expected at RelayAdapt (direct `shield`/`transact` still must hit the proxy). The multicall card now also warns about what it used to skip silently: inner calls to another contract, inner calls carrying ETH, calls other than `wrapBase`/`shield`, and ETH sent but not all wrapped (left in RelayAdapt)
    - [x] Confirmations spinner + auto-rescan (2026-12-08, user chose auto-rescan): leaving a shield/unshield "sent" screen makes the Private panel wait for the tx (`vaughan-railgun::confirm::check`: pending → n of 6 → ready, tested on anvil), showing a spinner and count, then rescan by itself. `x` stops; gives up after 10 min
    - [x] Live check (2026-12-08): shield 0.001 ETH (`0x553e4501…2eb5`, block 12297531) counted up and rescanned by itself to exactly that block; private WETH 0.002975 → 0.0039725. The spinner line was easy to miss, so the wait is now bold with a filling bar and hides the old scan lines
    - [ ] Proving-files screen: "on disk" count updates only when the whole download ends
    - [ ] Approve cards: a non-zero fee below display precision shows "0 ETH"; show "< 0.000001"
    - [ ] Humanizer RAILGUN rows show raw token units (e.g. `5000000000000000 0xfff9…`); use known decimals/symbol
- [ ] Phase 4: Waku broadcasters — separate go/no-go

## Later — DeFi AI king / Coinbase compete (deferred)

> Narrative + phased roadmap: local notes under `private/` (gitignored).
> Do **not** start until Pulse quote/swap is demo-stable or we explicitly want MCP.
>
> Session policy foundation shipped under **Browserless Pulse → Sentient session policy**.

- [x] P0: `AgentSessionPolicy` + wire Sentient breakers + Agent `/policy` (see Browserless Pulse)
- [x] P1: Vaughan MCP server for Claude/Codex/Gemini (no key exposure; Assist approve / Sentient under policy) — `vaughan mcp`, hybrid IPC, `docs/architecture/mcp.md`
- [x] P2: Pulse DeFi skill pack (inspect / quote / route / trade; Earn only when real) — `quote_swap`, `propose_agg_swap`, `propose_swap`
- [ ] P3: x402 client (opportunistic — only with real counterparties)
- [ ] P4: gas tank, optional hardware signer, local deny lists (never hosted TEE / KYT telemetry)
  - Plan: [`docs/architecture/hardware-wallets.md`](docs/architecture/hardware-wallets.md) (Ledger + Trezor; Phase 0 abstraction first, no HID crates until approved)
  - [x] HW readiness check (2026-08-25): Phase 0 = Go-with-fixes; see readiness section in plan doc
  - [x] HW Phase 0: modular `security/hardware/` + family-agnostic `SignerBackend` + EVM profile + vault `hardware[]` (no new deps; multichain-ready seams)
  - [x] HW Phase 1: Ledger EOA (`alloy-signer-ledger`, Keys Add Ledger, mock Anvil); live 943 device smoke still optional
  - [x] HW Phase 2: Trezor EOA (`trezor-client`, Keys Add Trezor, Trezor One PIN matrix, personal + tx sign)
    - **Device testing status (2026-09-28): only Trezor One has been tested on real hardware** (Arbitrum mainnet: dApp txs via VB, CoW EIP-712 permit + order, WETH unwrap, host PIN + passphrase). Model T / Safe 3 / Safe 5 paths (on-device PIN, EIP-1559 tx, EIP-712 field streaming) are unit-tested only — treat as untested until the smoke below passes.
    - Passphrase session reuse (one prompt per wallet per session, cleared on lock / wallet switch / unplug) is in code but not yet re-verified on device.
    - [x] dApp (VB) `eth_sendTransaction` / `eth_signTransaction` on HW sign with the wallet mutex released (`DetachedSignContext`), so the Trezor One PIN matrix paints; mock Anvil test
    - [x] Trezor EIP-712 for dApps via `EthereumSignTypedHash` (Trezor One mode): approve card shows decoded fields plus the domain/message hashes to match on device; spec Mail-vector tests
    - [x] Trezor EIP-712 live smoke on Trezor One (CoW permit + order, Arbitrum)
    - [x] Model T / Safe EIP-712: `EthereumSignTypedData` field streaming (`trezor/eip712.rs`, trezorlib protocol, metamask_v4_compat); One keeps hash mode; old firmware → "update in Suite" — **code + unit tests only, no device test yet**
    - [ ] Model T / Safe live smoke (EIP-712 permit, EIP-1559 tx, on-device PIN, passphrase)
    - [ ] Live 943 smoke: VB swap with Trezor (approve tx + swap tx)
  - [ ] HW Phase 3: hardening (re-verify, blind-sign policy); AA/stealth on HW stay out of scope

## Later — non-EVM families (deferred, no FR yet)

- [ ] `chains/bitcoin/` adapter (UTXO model, coin selection, `bdk`)
- [ ] `chains/polkadot/` adapter (Substrate, SS58 addresses, weight-based fees, `subxt`)

- [ ] Family-aware derivation schemes (BIP-44 per coin type; Substrate `//`-path secret URIs)

## Codebase organization (agent navigability, scoped 2026-11-20)

> Goal: tighten existing governance (audit gate, size-budget ratchet) rather than add
> process, and clear the backlog it has been holding frozen. Plan:
> `docs/audit-playbook.md` stays the audit source of truth; `.claude/skills/audit/` just
> makes it discoverable.

- [x] `.claude/skills/audit/SKILL.md` — thin pointer to `docs/audit-playbook.md` +
      `scripts/audit.sh`, so `/audit` and the Skill tool surface the existing procedure
- [x] Installed `mattpocock-skills@claude-plugins-official` (Claude Code plugin, not a
      Rust dependency) for `/improve-codebase-architecture` on future file-split passes
- [x] `//!` module docs added to the files that were missing them and had headroom under
      `scripts/size-budget.txt` (`vaughan-agent/src/sentient/trader.rs`,
      `vaughan-tui/src/views/lp/{deploy,jobs,tests,types}.rs`)
- [ ] `//!` module docs still missing on `vaughan-tui/src/views/lp/{confirm,helpers,input,render,state}.rs`
      — adding one today would grow an already-frozen `size-budget.txt` entry (not
      allowed per the ratchet). These are LP-view files, a separate split from the
      `app.rs`/`tui.rs` work below; pick up once that LP view group gets its own split.
- [x] `docs/` reorganized from 50 flat files into `architecture/ agents/ decisions/ risk/
      roadmap/ ops/` + a `docs/README.md` index; `audit-playbook.md`, `audit-findings.md`,
      `fable-5-audit-prompt.md` stay at `docs/` root (load-bearing, pointed to directly by
      `AGENTS.md`/`CLAUDE.md`). Every cross-reference repo-wide (`.md`/`.rs`/`.sh`/`.toml`)
      updated in the same change, including relative links between moved docs.
- [x] Removed vestigial tracked `vaughan-hl/Cargo.lock` (it's a real `[workspace]` member;
      only the root lockfile is load-bearing — verified `cargo build -p vaughan-hl --locked`
      still works from the root lock before deleting)
- [x] Split `vaughan-tui/src/app.rs`'s `spawn_job` (5113-line file, 802-line fn
      dispatching every `UiJob` variant) into `vaughan-tui/src/jobs/{refresh,send,dex,dca,mcp}.rs`
      (`dca` and `lp` are `pub`, used by `vaughan-tui/tests/sentient_v3_swap_anvil.rs`; the
      rest are `pub(crate)`). `app.rs` is now 4303 lines, `spawn_job` 296 — mostly the
      already-thin `jobs::lp` delegators. Verified: `cargo build/clippy/test --workspace`
      green, `size_budget.py --update` run to lock in the new baseline.
- [x] Split `vaughan-hl/src/tui.rs` (5012 lines) into `tui/mod.rs` (3182 lines: state,
      key handling, the main `draw` dispatcher) + `tui/render.rs` (1842 lines: the six
      `draw_*` screen-rendering methods, a second `impl HlTuiApp` block — `HlTuiApp`'s
      fields are all `pub` so no visibility changes were needed beyond `pub(super)` on
      the moved methods). Move-only: the six `draw_*` fns are unchanged in length (still
      individually over the 150-line fn budget — splitting the *file* didn't shrink
      those functions, that's a separate future cut if wanted).
- [x] Verified both splits are genuinely move-only, mechanically rather than by eye —
      `scripts/split-proof-hl-tui.py` (5383 normalised lines conserved 1-to-1) and
      `scripts/split-proof-app-jobs.py` (33 bodies: 29 token-identical, 4 differing only
      in brace/comma style; all 30 delegating call sites forward every pattern-bound field
      in the right order — the check that matters, since several callees take 3-6
      consecutive `String`s where a transposition would compile and misroute funds).
      Details in `docs/audit-findings.md` §8. Both proofs were negative-tested (a
      transposed `to`/`amount` argument makes the app-jobs proof fail), so green is not
      vacuous. Caveat: both scripts live in gitignored `private/`, so they are local-only
      — promote to `scripts/` if the remaining split candidates below should be gated by
      the same proof.
- [x] **Enforce the wallet-mutex invariant** `vaughan-tui/src/app.rs` states for `spawn_job`
      ("never hold the wallet mutex across RPC / signing awaits — that freezes the TUI").
      It was prose, and nothing noticed that it was being broken. `scripts/lock_discipline.py`
      now detects both shapes (`A` = guard held across `block_on`, invisible to clippy;
      `B` = lock taken inside an `async` block that awaits, which is what
      `clippy::await_holding_lock` sees; plus `C` = a *temporary* guard whose statement,
      incl. a whole `match`/`if let`, reaches `block_on`, added 2026-12-05 with built-in
      self-test fixtures that run on every invocation), freezes the existing sites in
      `scripts/lock-budget.txt`, and fails on any new one. Wired into `scripts/audit.sh`
      beside the size-budget ratchet. Negative-tested: injecting a held-lock site makes it
      exit 1.
- [x] **Write up and guard the custom-RPC leak and the flaky-test causes** (2026-12-06) —
      `docs/audit-findings.md` §10. New guards, both negative-tested:
      `scripts/anvil_ports.py` in `scripts/audit.sh` (every test anvil goes through
      `test-support/anvil.rs`, no `--port`), and
      `user_chosen_rpc_is_exclusive_on_every_builtin_network` in `networks.rs`.
- [ ] **P1 (pre-existing): MCP fee-spike check is a dead end on noisy fee estimates**
      (2026-12-06, 943 LP Brew) — the approve path refuses when a fresh estimate is >10%
      over the proposal's stamped fee. On 943 estimates swing 0.1–6.25 gwei on an idle
      chain, so LP Brew steps (stamped by the wallet itself) failed 1–2 times each; the
      error says "ask the agent to re-propose" but there is no agent for auto-enqueued
      steps, and the card returns with the same stale stamp. Fix: on a rise, re-show the
      card with the fresh fee for a fresh approval (rule 4) instead of refusing.
      Also: the card truncates "Deposit ALPHA" to "Deposit ALP…".
- [x] **LP Brew step 1 queued by `vaughan lp deploy` could never be approved** (2026-12-06,
      943) — pre-existing: the CLI queued it with `estimated_fee_wei: None`, and the
      approve-time fee check treats an unverified fee as a spike, so it always refused
      ("network fee is unverified or increased"). The CLI now stamps the network fee the
      way `lp_deploy_advance_after_broadcast` does for later steps, and fails early if
      it can't price the step.
- [ ] **Small terminal windows hide parts of screens** (user request, 2026-12-06) — hit three
      times in the 943 check (Send Custom fee row/box, approve card twice incl. the fee).
      Next small PR after the testnet work: (A) below a minimum size, show one clear
      "Window too small — make it bigger or press Ctrl − " screen instead of a clipped one;
      (B, targeted) on approval cards keep Network / Gas / Fee visible first. Per-screen
      scrolling for the rest later.
      (C, user idea) a show/hide key for the shortcut chips at the bottom, hidden by
      default, so every screen gets those lines back for content.
- [ ] **Approve card clips its detail lines on a short terminal** (2026-12-06, 943) — the LP
      createPool card cut off Network, Gas and Fee but still showed the footer, so the user
      could approve without seeing the fee and with no hint that lines were hidden
      (rule 4). Keep Network/Gas/Fee always visible (or scroll with a "more" marker).
- [x] **MCP token launch ran twice on one approval** (2026-12-06, 943 testnet check) —
      pre-existing: the token-launch approve path never marked the proposal executing,
      and the card clears the in-flight mark when it opens, so while `DeployToken` ran the
      file-queue poller re-showed the still-pending card; a second `y` deployed ALPHA
      twice. Before the lock-free approve the UI froze through the deploy, which hid it.
      It was 5 deploys, not 2: four in the same second from repeated `y` presses, and the
      queue history recorded only 2 (each approve overwrote the pending launch).
      Fixed in `app/mcp_inflight.rs` (executing on approve, decided at the end, and a
      second approve while a launch runs is refused); contract
      test `approved_proposal_is_not_resurfaced_while_it_runs`.
- [ ] **P2 (latent, pre-existing): 0 held-lock sites left** (was 8; see
      `scripts/lock-budget.txt`). Pattern used for every fix: copy what the call needs
      under the lock into an owned type in `vaughan-core`, drop the guard, then await;
      the `WalletState` method delegates to the same type so there is one implementation.
      - [x] `jobs/dex.rs::dex_swap_estimate_after_approve` — `network_rpc_snapshot()`.
      - [x] `jobs/refresh.rs::{refresh_activity,refresh_allowances}` —
            `account_read_context()` → `ChromeRpcSnapshot::{activity,list_allowances}`
            (`core/wallet/reads.rs`).
      - [x] `app.rs::poll_jobs` (UI thread) — `vaughan-tui/src/ui_rpc.rs`: LP Brew
            flash via `LpBrewReadCtx`; swap token-out import via
            `fetch_custom_token` + `add_custom_token`.
      - [x] `serve.rs::stealth_scan` — `StealthScanContext` (owns the zeroizing stealth
            keys; not `Clone`/`Debug`).
      - [x] **Money paths** `jobs/refresh.rs::replace_broadcast`, `jobs/send.rs::send_stealth`
            — `ReplacementPlan` (`core/wallet/replace.rs`) and `StealthSendPlan`, both
            wrapping `DetachedSignContext` (now `broadcast(&self)` so one open signer sends
            pay + announce in sequence). Anvil-tested (incl. a guard that a bad amount
            sends nothing); **testnet 943 verified 2026-12-06** (stealth pay/scan/sweep,
            speed-up, cancel, Trezor stealth pay).
      - [x] `jobs/mcp.rs::mcp_queued_approve` — `vaughan-tui/src/mcp_execute.rs`:
            `McpExecutionPlan::new` (under the lock, no I/O) + `execute` (unlocked: re-sim,
            fee-spike check, sign+broadcast via `DetachedSignContext`, receipt wait, LP Brew
            advance on a `NetworkRpcSnapshot`). Pins wallet + network at approve time; UI
            returns at once with a progress line on every screen, a red failure flash until
            Enter, and Send-family jobs wait until the approval has broadcast (nonce
            safety). Anvil: `mcp_approve_runs_without_the_wallet_lock_and_reports_progress`;
            **testnet 943 verified 2026-12-06** (transfer, failing transfer, Trezor transfer
            and ✗ cancel, token launches, full 5-step LP Brew).
      - [ ] **Checker blind spot:** functions taking `&WalletState` from a caller that
            already holds the lock and then `block_on` an RPC are invisible to
            `lock_discipline.py` — e.g. `views/assets.rs` import key, `views/receive.rs` and
            `app.rs` stealth scans, `provider.rs::mcp_proposal_verify_table`.
- [ ] Second pass candidates: `vaughan-core/src/core/wallet/mod.rs` (~2230 lines),
      `vaughan-tui/src/provider.rs` (~1760 lines), `vaughan-tui/src/views/dex.rs` (1980
      lines), `vaughan-core/src/core/dex_lp.rs` (1896 lines), the `views/lp/*` module-doc
      gap above, and the six still-oversized `tui/render.rs` draw fns if someone wants to
      break those up by sub-widget next.
- [ ] Full Pass A (funds/signing diff read) of `docs/audit-playbook.md` on current `main`
      — this session only ran the mechanical gate (`scripts/audit.sh --with-tests
      --binary`) plus spot-checks of the seven P0 invariants (all held: no `siphon`
      module, `vaughan-hl` has no `vaughan-core` dep, `ensure_local_signing_allowed`
      still refuses `sentient`/`degen`, default build still excludes RAILGUN). A full
      line-by-line Pass A across `vaughan-core`'s 41k lines needs its own session.

## Robustness (fund-safety + ops, not new product)

> Order: CI/Anvil → vault durability → post-broadcast receipt → RPC clarity →
> stealth mainnet. Omnibridge / LP / non-EVM stay deferred.

- [x] CI installs Foundry/Anvil so bomb-proof suites actually run (green ≠ skipped)
- [x] CI toolchain pin gets rustfmt/clippy (`rust-toolchain.toml` components) — CI had been red since the pin
- [ ] Anvil tests wait for receipts after sends, then unpin CI Foundry (`version: v1.2.1` in `ci.yml`). Anvil ≥ 1.8 replies to `eth_sendTransaction` before mining; send-then-read tests race (fixed: `test_anvil_scan_pair_created_logs`; still racy on 1.8: `stealth_anvil` alice→bob, `send_view_alice_pays_bob`, `pulse_dapp_inject_connect_and_send_on_anvil`, and siblings that pass by luck)
- [x] Vault durability: keep `wallet.json.bak` of last good write; load falls back on corrupt primary
- [x] Post-broadcast: poll receipt after Send Done (Pending / Confirmed / Failed); `r` re-check
- [x] RPC user messages: distinguish “all endpoints failed” / fallback exhausted
- [x] Dex builders: no `unwrap` after validate (map parse errors to `Result`)
- [x] Session recent-broadcast list on History; cancel / speed-up pending (EIP-1559); live smoke cron
- [ ] Stealth announcer CREATE2 on Pulse 369 (ops; needs funded PLS — see Phase 3)
- [x] **Speed-up / cancel floor their fees to the current market** (2026-12-06, #31
      testnet check) — a +25%/+50% bump of the stuck tx's own fee can't clear a tx stuck
      *under* the base fee (943: 1 wei → 2 wei under 7). Now `max(bumped, market)`.
      Anvil: `speed_up_rescues_a_tx_stuck_under_the_base_fee`.
- [x] **History `x`: find and cancel a stuck tx History can't list** (2026-12-06) — History
      is session-only, so after a restart a stuck nonce was unreachable. Compares the
      node's latest vs pending nonce and offers a 0-value self-send cancel at the market fee,
      showing nonce, network and fee first. Anvil: `forgotten_stuck_tx_is_found_and_cancelled`.
- [ ] **Small UX bugs found in the 943 testnet check (2026-12-06)**
      - Receive shows "(unlock to show stealth URI)" when the active wallet is a hardware
        wallet; the real reason is that stealth needs a seed-phrase wallet.
      - Receive sweep: the swept note stays in the list, so a second Enter re-sweeps and
        fails with "Could not estimate the fee"; scan and sweep also run on the UI thread
        (brief freeze).
      - Send fee: moving onto Custom already focuses the gwei box pre-filled with the
        normal fee, so Enter sends at that fee; on a short terminal the Custom row and box
        are clipped below the panel with no scroll.
      - History cancel/speed-up confirm card shows no fee amount (rule 4: show the fee).
      - History: a replaced tx stays "pend" after `r` forever (the node no longer knows
        its hash, read as Pending). When one tx of a nonce lands, mark the others replaced.
      - The stuck-cancel card's first wording read like instructions to the user (fixed).
- [ ] **P1 (pre-existing): stealth send ignores the fee the user picked** (2026-12-06, 943)
      — Trezor stealth pay with "Ape" signed 2.55 gwei, the same as Normal:
      `stealth_send_plan` takes no fee, so `DetachedSignContext` fills its own estimate.
      Rule 4: sign with the fee shown. Thread the chosen `Fee` into the plan.
- [ ] **Trezor UX found in the 943 check (2026-12-06)**
      - A USB drop mid-sign returned to Send with the reason only on the status line;
        the user couldn't tell it failed. Make the failure as visible as the MCP red flash.
      - After "No such device" the signer still retries as a legacy tx (pointless; log:
        "Trezor EIP-1559 sign failed; falling back to legacy tx").
      - Esc on the confirm-on-device overlay does nothing visible: the abort flag is only
        read between USB messages, and the host Cancel no-ops while the signer holds the
        device. Say "press ✗ on your Trezor to cancel" on the overlay and on Esc.
- [x] **MCP approve card doesn't show the From wallet** (2026-12-06, 943) — it signs with the
      active wallet; show which (rule 4). Done 2026-12-10 with the item below.
- [x] **Hidden-wallet passphrase loop on Hyperliquid Enable Trading** (2026-12-10) — an F3
      wallet previewed but not Entered isn't active, yet the strip kept showing it beside the
      sign card, so the user typed the passphrase for the previewed wallet; the device opened
      that wallet, the sign was refused, and the dApp only saw "internal error" and asked again.
      - Opening any approval card abandons an uncommitted F1–F3 preview (as Esc does).
      - F1–F3 are disabled on the approval card (no changing the signer after review).
      - Every signing card (dApp tx / message / typed data, MCP) opens with
        `Wallet:  <label> (<address>)`.
      - Device/wallet mismatch is a typed `WalletError::HardwareWalletMismatch` (Trezor +
        Ledger); the TUI names both wallets ("opened X but Y is selected").
      - Hardware sign failures (dApp + console) use the red flash that stays until Enter;
        a device reject stays a brief notice. (The old ~1 s flash was unreadable.)
      - [x] Live check on the Trezor One, two hidden wallets, console `sign-typed`
        (2026-12-10): Wallet line, F3 locked on the card, wrong passphrase → red box
        naming both wallets, right passphrase signs. Not live-tested: a *site* request
        abandoning an un-Entered F3 preview (Hyperliquid had nothing left to sign).
      - [x] Site request live check (2026-12-10, MetaMask test dapp `personal_sign`): F3
        preview of T1-PX-ETHW dropped when the card opened; card said `Wallet:
        perp-Px-hyper`; signature recovers to that wallet (`cast wallet verify`). A committed
        F3 switch also reached the page (`accountsChanged`) without a reload.
- [x] **dApp sign request timed out during Trezor PIN + passphrase** (2026-12-10) — the page
      script gave every request 120 s from the click, covering card reading *and* the device's
      PIN / passphrase / confirm, so the site got "Vaughan provider timeout" and a signature
      made after that was dropped. (The TUI's 60 s auto-deny only runs while the card is
      unanswered and was not the cause.) Approval requests now get a 10 min backstop (reads
      keep 120 s), and the extension fails in-flight requests as soon as the wallet's socket
      closes, so the long backstop never leaves a request hanging.
- [ ] **One-off SIGSEGV in `vaughan-core` lib tests** (2026-12-10, watch) — during
      `audit.sh --with-tests` the test binary died with signal 11 after ~33 of 417 tests;
      3 immediate re-runs passed (404 ok). Core dump: the crashing test thread's PC was inside
      a neighbouring thread's stack (memory corruption — not reachable from safe Rust, and
      `unsafe` is forbidden), while many tests were building `reqwest` clients and loading
      native TLS certs (`browser::abi::tests::cache_roundtrip` among them). If it recurs, grab
      `coredumpctl debug` + `info threads` and look at C-backed deps or the host (RAM/kernel).
- [ ] **`personal_sign` card shows the message as hex** (2026-12-10) — `0x4578…6765` instead
      of "Example `personal_sign` message". Show UTF-8 text when the bytes decode cleanly
      (MetaMask does), hex otherwise.
- [x] **Saved dApp trusted its whole parent domain** (2026-12-10) — every trusted dApp (and
      each `extra_hosts` entry) also trusted `<last two labels>`, so a user-added
      `metamask.github.io` let any `*.github.io` page load in the dApp browser and auto-connect
      in Operator mode (signing still needed the card). Now only built-in vetted dApps get
      their parent (`core/dapp_hosts.rs`); user sites and `extra_hosts` are exact; the dApp
      browser no longer re-expands hosts it is given. Built-in `pulsex.mypinata.cloud` no
      longer opens all of `mypinata.cloud`. MetaMask's test dapp is seeded into new wallets
      (exact host only) for future live checks.
- [ ] **MCP `browser_open` allowlist check always passes** (found 2026-12-10, not fixed) —
      `allow_suffixes_for_profile` adds the requested URL's own host before
      `check_url_allowed` runs, so an agent can open any https site in VB. Decide whether
      that is intended (agent browsing) or should require a trusted dApp.

## Distribution — npm as a human install path (scoped 2026-11-13, not started)

> Current state: `vaughan-mcp` on npm is an **agent** wrapper (5 kB, downloads the GitHub release at
> run time, verifies `SHA256SUMS`, execs `vaughan mcp`). It is not a human CLI: it forces the `mcp`
> subcommand (`npx vaughan-mcp --version` fails), needs network on first run, and reads as unfinished.
> GitHub Releases + `scripts/install.sh` remain the documented path for anyone holding funds.

- [x] Publish a `vaughan` launcher package with the binary as **platform packages**
      (`vaughan-linux-x64`, `vaughan-linux-arm64`, `vaughan-darwin-arm64`) listed as
      `optionalDependencies`, esbuild/biome style: npm's integrity metadata pins the artifact, one-step
      install, no post-install or first-run download. No Windows and no darwin-x64 — print a clear
      `UNSUPPORTED_PLATFORM` with the tarball URL.
- [x] Two bins in the launcher: `vaughan` (TUI/CLI, args passed straight through) and `vaughan-mcp`
      (stdio server). `--version` must work on both.
- [x] Extend the release workflow (`publish-npm`) to publish the platform packages + launcher from the
      same tag, after the tarballs exist, keeping OIDC trusted publishing and provenance. Fail closed on
      a missing platform artifact rather than publishing a launcher that cannot install.
- [x] Keep GitHub Releases canonical: docs say "checksum-verified tarball" first, npm as convenience,
      and never as the recommended install for a funded wallet. Also keep the npm version ↔ tag ↔
      `vaughan --version` guard that already exists.
- [ ] Reserve the `vaughan` and `vaughan-cli` names (both currently 404 on the registry) so the identity
      is ours before someone squats it; publish nothing until the real package is ready.

Not a substitute for signer work: S3 (historical: initial password step-up, superseded by S3b/S3c root-approved policy updates + hardening) and the DCA replay proof come first.

### Keeping an install current (2026-11-18)

> Found while answering "does `vaughan` load the latest build?" — it did not. The
> installed binary was a release download six hours older than the branch it was
> being compared against, and nothing in the product could ever have said so:
> there was no update path at all, and `--version` printed the same `0.2.11` for
> both.

- [x] One install directory. `scripts/install-vaughan.sh` wrote to `~/.cargo/bin`
      while `scripts/install.sh` wrote to `~/.local/bin`, which usually wins PATH —
      a dev install reported success without changing what `vaughan` ran. Both now
      use `$VAUGHAN_INSTALL_DIR` and fail loudly when shadowed.
- [x] `audit.sh --binary` checks what `vaughan` resolves to, not a hardcoded path,
      and now requires the DEFAULT command to be free of the private panel
      (RAILGUN belongs in `vaughan-p`, which BUSL limits to dev/testing).
- [x] `vaughan --version` carries the git revision (`vaughan-cli/build.rs`), so a
      local build and a release of the same version are distinguishable.
- [x] `vaughan update` / `--check`: classify the install (npm / cargo / tarball /
      dev build) and refresh through that channel; dev builds are refused, not
      overwritten.
- [x] Periodic check is **opt-in, default off** (`vaughan config update-check`),
      state in its own file rather than `wallet.json`. Rationale in
      `vaughan-cli/src/update_check.rs`: a wallet that beacons on launch hands
      GitHub a standing IP ↔ version correlation next to stealth/RAILGUN.
- [x] Second pass on the above, after auditing what was actually unverified
      (2026-11-18). Five fixes, two of them live defects:
      - the startup notice was set as a chrome flash, which `views/unlock.rs`
        explicitly does not render — so an opted-in user saw nothing and it
        expired during password entry. Now routed through
        `App::surface_message`, the same path profile-switch errors use.
      - the launch check had no deadline (`reqwest` sets no default timeout), so
        a blackholed host meant the TUI never opened. Now a 3s
        `LAUNCH_CHECK_DEADLINE` at the call site plus a 30s client timeout —
        and `notice()` persists the attempt BEFORE awaiting, since the await can
        now be cancelled and a later save would never run.
      - `install_tarball` was untestable and untested; split into
        `expected_sha256` / `verify_sha256` / `extract_and_replace` with 8 tests,
        including a real tarball round trip that swaps a stand-in binary.
      - `build.rs` used `../.git/...`, which does not exist in a linked
        worktree; now `git rev-parse --git-path` plus the branch ref file. The
        residual `-dirty` staleness is documented rather than implied away.
      - `ScratchDir` keyed its directory on the pid alone, so two in one process
        collided and `new()` wiped the other's contents (found by the new tests).
- [x] The tarball download → install leg had never actually run end to end
      (2026-11-18). Rather than wait for a release newer than the running
      binary, gave `install_tarball` a `VAUGHAN_UPDATE_BASE_URL` override (same
      pattern as `update_check`'s `VAUGHAN_UPDATE_STATE`) and pointed it at a
      minimal local HTTP server in a test — no new dependency, `tokio::net` was
      already in the workspace. The test builds a real tarball with `tar`,
      serves it plus a matching `SHA256SUMS` over a real socket, and asserts the
      stand-in "running binary" ends up holding the fixture's bytes with the
      executable bit set. This is the strongest evidence the flow works short
      of a real release.
- [x] Audited the `reqwest` / `sha2` / `dirs` additions to `vaughan-cli` against
      "never add a dependency without approval": all three were already
      workspace-approved for other crates, so documented the new use in the
      CLAUDE.md allowlist table rather than treating it as a new dependency.
- [ ] Sign releases with a pinned key and verify the signature in
      `vaughan update`. Today the tarball path verifies `SHA256SUMS` from the same
      host that served the archive, which proves integrity, not authenticity —
      stated in the module doc so it is not mistaken for more than it is. Needs
      a decision on signing tool and private-key custody before it can start;
      not attempted without that.
- [ ] Teach the npm launcher the same `update --check` courtesy, or document that
      npm installs update via `npm i -g vaughan@latest` only.
