# Post-quantum readiness — findings and holding plan

> Recorded 2026-12-10. **Status: WATCH, no code yet.** Every EIP below is still a
> Draft. The final Hegotá scope is due at ACDE on **2026-12-17**, so re-check every
> fact in "What's proposed" before acting on it.

## TL;DR

- Nothing in Vaughan breaks today. Accounts that don't migrate keep working
  with ECDSA.
- Ethereum's Hegotá upgrade (targeted for Q1 2027) adds **opt-in** post-quantum (PQ)
  accounts. Each account migrates through a **one-way** step that turns off its
  ECDSA key.
- The biggest risk for a wallet is telling a user they're **"quantum-safe" when the
  old key can still sign `permit` messages** (see Risk 1). The next biggest is
  locking funds forever during migration (see Risk 2).
- We can't build PQ signing yet. No PQ signature crate is on the allowlist, the
  leanSPHINCS spec isn't frozen, and Alloy's EIP-8141 support is still in progress.
- PulseChain has **no public PQ plan** that we could find.

## What's proposed (as of 2026-12-10)

| EIP | What it does | Status |
|---|---|---|
| [EIP-8141](https://eips.ethereum.org/EIPS/eip-8141) Frame transaction | New transaction type `0x06`. Validation, gas payment and execution are split into "frames". Verifiers are pluggable: secp256k1, P-256, and **leanSPHINCS** (hash-based PQ). Plain EOAs can still use it with ECDSA. | Draft. Hegotá headliner, in devnets. |
| [EIP-7851](https://eips.ethereum.org/EIPS/eip-7851) Code-controlled EOA delegation | Adds the `0xef0101` "ECDSA-disabled" delegation and the `SETSELFDELEGATE` opcode. Once ECDSA is disabled, *"it can never be restored"*. The delegate can still change, but a broken delegate locks the account. | Draft. Back in devnet scope after being declined for Hegotá in September. |
| [EIP-8151](https://eips.ethereum.org/EIPS/eip-8151) Account-code-restricted ecRecover | Network-wide change: `ecrecover` returns empty for an address whose code is anything other than a plain EIP-7702 delegation (`0xef0100`), unless the account's code vouches for that exact signature. | Draft. In devnet scope, but at ACDE #250 some argued for delaying it because it **could lock funds**. |
| EIP-8298 SETCODEFROM | Lets a contract adopt other code. Replaced by 7851 in devnet scope. | Out for now |

**Timeline.** The EF (Dec 8) favours Hegotá mainnet in **Q1 2027**. Developers discussed
a minimal fork for **March–April**. This covers the execution layer only; there is no
date yet for PQ on the consensus layer (validators). Glamsterdam comes first:
Hoodi testnet fork on 2026-12-15, mainnet penciled in for 2027-01-26.

**leanSPHINCS facts (from EIP-8141):**
- At most **2³⁰ signatures per key**. Each signature slightly weakens the key, so
  the wallet must count signatures and rotate keys before the limit.
- **Stateless:** it's safe to restore from backup and to sign from several devices.
  The signature count still needs to be shared between those devices.
- The public key is committed as a 32-byte word. Verification costs about 13,200 gas.
  Full signature size is not in the EIP text we read.
- The spec isn't frozen yet; cryptographers promised an update around mid-December 2026.

**Migration flow (EIP-8141, Example 1c).** It all happens in one atomic transaction:
1. An ECDSA proof from the old key.
2. A leanSPHINCS proof from the new key.
3. Delegate to wallet code with ECDSA disabled.
4. The wallet code checks and stores the new key.

If step 4 fails, the whole transaction reverts and ECDSA stays on.

**Ecosystem:**
- **Alloy:** The `alloy-eip8141` crate already has the frame-transaction types.
  Integration into the main repo is in progress (PR #4067 is WIP; #4280 and #4283
  add helpers).
- **PulseChain:** No public PQ or bridge plan found. A `0x06` transaction is invalid
  there unless PulseChain adopts the fork.
- **Hardware wallets:** No Ledger or Trezor PQ news found.
- **Base:** A news summary reported Base aiming for PQ in H1 2027. Unconfirmed.

## Risks to our users

### Risk 1: a "migrated" account that is not actually safe (`permit`)

EIP-7851 stops the old key from sending **transactions**. It does **not** stop the
old key from signing **messages**, and contracts that check those messages with
`ecrecover` will still accept them. That includes ERC-2612 `permit`, Permit2 and
other signature-based approvals.

Only EIP-8151 closes that gap. If Hegotá ships 7851 without 8151, whoever obtains the
old key can sign a permit and drain the user's tokens. That could be a quantum
attacker, or simply someone who steals an old seed backup. A user who was told
"you're safe now" stops guarding that key, which makes this worse than not
migrating at all.

### Risk 2: locking funds permanently

Disabling ECDSA is irreversible. If the delegate code is buggy or can't verify the
new PQ key, nobody can ever move the funds again.

### Risk 3: different rules on different chains

The same address can be migrated on Ethereum and still plain ECDSA on PulseChain.
That has three consequences:
- **Bridges** may end up with each side using a different signature scheme.
- **Chain-id-0 authorizations:** an EIP-7702 authorization signed with chain id 0
  applies on every chain at once.
- **Status:** the wallet must track each account's state per chain.

### Risk 4: privacy that can be undone later (ERC-5564 stealth)

Stealth addresses rely on secp256k1 key exchange. A future quantum computer could
link past stealth payments back to their owner. This is not a signing problem, but
the exposure can't be undone after the fact.

## Where Vaughan depends on ECDSA today

| Area | Location | Notes |
|---|---|---|
| Key derivation | `vaughan-core/src/security/hd_wallet.rs` | BIP-32/44 produce secp256k1 keys. The BIP-39 mnemonic itself is fine. |
| Signing | `vaughan-core/src/security/signing.rs`, EVM adapter | 65-byte `r‖s‖v` signatures are hard-coded. |
| dApp provider | `vaughan-provider/src/methods.rs` | `personal_sign` and `eth_signTypedData_v4` assume dApps verify with `ecrecover`. Migrated accounts need ERC-1271 instead. |
| Hardware | `vaughan-core/src/security/hardware/` | Depends on vendor firmware. |
| Ambire / EIP-7702 | `vaughan-aa/src/sign.rs`, `scw.rs` | **Unaffected by EIP-8151**, because a plain `0xef0100` delegation still passes `ecrecover`. A PQ path would need a PQ-verifying delegate. |
| Stealth | `vaughan-core/src/security/stealth.rs` | secp256k1 key exchange (see Risk 4). |
| RAILGUN | `vaughan-railgun` | Uses BabyJubJub and Groth16, which are not PQ. Upstream problem. |
| Hyperliquid, agents | `vaughan-hl`, `vaughan-agent` | ECDSA, tied to outside services. |
| **Vault at rest** | Argon2id + AES-256-GCM | **Fine.** AES-256 keeps about 128-bit strength against Grover. No change needed. |

## Principles we commit to now

These are binding on any future PQ work.

1. **Migration is always a separate, explicit user action.** The wallet never
   migrates an account automatically or as a side effect of something else.
2. **Simulate before disabling ECDSA.** Before signing a 7851 / `0xef0101` step,
   simulate it against the target delegate and prove that the new PQ key actually
   authorizes a transaction. The confirmation is typed, not a single keypress.
3. **Only claim "quantum-safe" when it is true on that chain.** If a chain has
   7851 without the 8151 `ecrecover` restriction, say plainly that the old key can
   still sign permits and must stay secret.
4. **Show status per chain**, for example: "Ethereum: PQ · PulseChain: ECDSA".
5. **Never sign a chain-id-0 EIP-7702 authorization** without a loud warning that
   it applies on every chain.
6. **Stay on the allowlist.** Use Alloy for EIP-8141. Any PQ signature crate needs
   explicit approval first, and we don't write our own leanSPHINCS.

## Holding plan

Nothing in this plan is scheduled. Each step waits for the trigger listed with it.

| # | Step | Trigger | Size |
|---|---|---|---|
| 0 | Re-check this doc against the final Hegotá scope (is 8151 in or out?) | ACDE 2026-12-17 | Docs |
| 1 | Hide the signature format behind a type in `signing.rs` so a larger PQ signature can slot in later | Any time; optional | Small refactor |
| 2 | Read-only: detect and show each account's delegation state per chain (`0xef0100` vs `0xef0101`) | 7851 confirmed for Hegotá | Small |
| 3 | Warn on chain-id-0 7702 authorizations (Principle 5) | Any time | Small |
| 4 | Build and decode `0x06` frame transactions through Alloy, ECDSA only (no PQ yet) | Alloy merges EIP-8141 | Medium |
| 5 | Choose a PQ signer crate and get approval | leanSPHINCS spec frozen and a vetted Rust implementation exists | Decision |
| 6 | PQ key derivation from the vault seed: a defined, backup-restorable path | Step 5, plus a published derivation standard | Design + review |
| 7 | Migration flow with simulation, typed confirm and per-chain status (Principles 1–4) | Steps 4–6, and Hegotá on a testnet | Large |
| 8 | Hardware wallet PQ support | Ledger or Trezor ships PQ firmware | Unknown |
| 9 | PulseChain support | PulseChain announces a PQ fork | Unknown |

## Watch list

- Hegotá final scope (ACDE 2026-12-17) and the fate of EIP-8151
- leanSPHINCS / leanXMSS parameter freeze
- Alloy EIP-8141 PRs (#4067, #4280, #4283) and the `alloy-eip8141` crate
- PulseChain fork announcements, and the plan for the PulseChain bridge
- Ledger and Trezor firmware
- ERC-1271 / ERC-4337 PQ smart-account work, and whether permit/Permit2
  contracts adopt anything

## Sources

- EIP-8141, EIP-7851, EIP-8151 on eips.ethereum.org (read 2026-12-10)
- ACDE #250 notes, 2026-12-03: https://ethereum-magicians.org/t/all-core-devs-execution-acde-250-december-3-2026/30463/2
- EF Q1 2027 target (reported 2026-12-09): https://blockchainreporter.net/ethereum-quantum-target-q1-2027-execution-only/
- Hegotá scope cut: https://www.cryptotimes.io/2026/12/10/ethereum-devs-cut-upgrade-scope-to-fast-track-quantum-security/
- Forkcast PQAI tracker: https://forkcast.org/pqai/
- alloy-eip8141: https://docs.rs/alloy-eip8141/latest/alloy_eip8141/
