//! Which chains have RAILGUN, and where its contracts live.
//!
//! Mainnets and Ethereum Sepolia come from railgun-rust's built-in table.
//!
//! PulseChain (369) isn't in that table: it has no deployment of its own, but
//! it copied Ethereum's state at its May 2023 fork (block 17 233 000), so
//! Ethereum's RAILGUN proxy exists there frozen at its pre-fork implementation.
//! Vaughan adds that copy here, read-only. See `docs/decisions/railgun-go-no-go.md`
//! → "PulseChain (forked copy)" for the on-chain checks and the risks.

use alloy::primitives::{address, Address};
pub use broadcaster_core::deployment::RailgunDeployment;

/// PulseChain mainnet chain id.
pub const PULSECHAIN_CHAIN_ID: u64 = 369;

/// Ethereum `RelayAdapt` contracts that existed before PulseChain's fork, so
/// also exist on PulseChain (oldest first). Later Ethereum ones don't.
const PULSECHAIN_RELAY_ADAPT_HISTORY: &[Address] = &[
    address!("0x22af4EDBeA3De885dDa8f0a0653E6209e44e5B84"),
    address!("0xc3f2C8F9d5F0705De706b1302B7a039e1e11aC88"),
    address!("0x4025ee6512DBbda97049Bcf5AA5D38C54aF6bE8a"),
];

/// The forked copy of Ethereum's RAILGUN on PulseChain.
///
/// Same proxy address and pre-fork block numbers as Ethereum (PulseChain
/// serves Ethereum's history before the fork). The newest pre-fork `RelayAdapt`
/// is the only one; there is no `RelayAdapt7702` (it postdates the fork), so
/// that field is the zero address and must never be used on this chain.
const PULSECHAIN: RailgunDeployment = RailgunDeployment {
    chain_id: PULSECHAIN_CHAIN_ID,
    contract: address!("0xfa7093cdd9ee6932b4eb2c9e1cde7ce00b1fa4b9"),
    relay_adapt_contract: Some(address!("0x4025ee6512DBbda97049Bcf5AA5D38C54aF6bE8a")),
    relay_adapt_7702_contract: Address::ZERO,
    relay_adapt_7702_delegates: &[],
    relay_adapt_history: PULSECHAIN_RELAY_ADAPT_HISTORY,
    deployment_block: 14_737_691,
    v2_start_block: 16_076_750,
    legacy_shield_block: 16_790_263,
};

/// Ethereum Sepolia chain id.
pub const SEPOLIA_CHAIN_ID: u64 = 11_155_111;

/// Sepolia WETH address (wrapped base token).
pub const SEPOLIA_WETH: Address = address!("0xfff9976782d46cc05630d1f6ebab18b2324d6b14");

/// RAILGUN deployment for `chain_id`, if there is one.
#[must_use]
pub const fn for_chain(chain_id: u64) -> Option<RailgunDeployment> {
    match chain_id {
        PULSECHAIN_CHAIN_ID => Some(PULSECHAIN),
        _ => RailgunDeployment::for_chain(chain_id),
    }
}

/// Wrapped base token address (e.g. WETH, WBNB, WMATIC) for `chain_id` if supported.
///
/// `None` on PulseChain for now: the forked `RelayAdapt` wraps into the forked
/// WETH9 contract (`0xC02a…`), not WPLS, which shield must label correctly
/// before it is enabled there.
#[must_use]
pub const fn wrapped_base_token(chain_id: u64) -> Option<Address> {
    match chain_id {
        SEPOLIA_CHAIN_ID => Some(SEPOLIA_WETH),
        1 => Some(address!("0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2")),
        42_161 => Some(address!("0x82aF49447D8a07e3bd95BD0d56f35241523fBab1")),
        56 => Some(address!("0xbb4CdB9CBd36B01bD1cBaEBF2De08d9173bc095c")),
        137 => Some(address!("0x0d500B1d8E8eF31E21C99d1Db9A6444d3ADf1270")),
        8453 => Some(address!("0x4200000000000000000000000000000000000006")),
        _ => None,
    }
}

/// True when RAILGUN is deployed on `chain_id`.
#[must_use]
pub const fn is_supported(chain_id: u64) -> bool {
    for_chain(chain_id).is_some()
}

/// True when Vaughan shows the 0zk receive address on `chain_id`.
///
/// Sepolia only until Gate 3: Vaughan can't spend shielded funds yet, so it
/// doesn't invite real deposits on mainnets.
#[must_use]
pub const fn receive_enabled(chain_id: u64) -> bool {
    chain_id == SEPOLIA_CHAIN_ID
}

/// True when Vaughan offers shielding on `chain_id` (Sepolia only until
/// Gate 3, for the same reason as [`receive_enabled`]).
#[must_use]
pub const fn shield_enabled(chain_id: u64) -> bool {
    chain_id == SEPOLIA_CHAIN_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_chains() {
        for id in [1, 56, 137, 42_161, 8453, SEPOLIA_CHAIN_ID] {
            assert!(is_supported(id), "chain {id}");
            assert!(wrapped_base_token(id).is_some(), "wrapped base {id}");
        }
        assert!(is_supported(PULSECHAIN_CHAIN_ID));
        assert!(wrapped_base_token(PULSECHAIN_CHAIN_ID).is_none());
        for id in [943, 31_337, 10] {
            assert!(!is_supported(id), "chain {id}");
            assert!(wrapped_base_token(id).is_none(), "wrapped base {id}");
        }
    }

    #[test]
    fn receive_and_shield_are_sepolia_only() {
        assert!(receive_enabled(SEPOLIA_CHAIN_ID));
        assert!(!receive_enabled(1));
        assert!(shield_enabled(SEPOLIA_CHAIN_ID));
        for id in [1, 56, 137, 42_161, 8453, 369] {
            assert!(!shield_enabled(id), "chain {id}");
        }
    }

    /// PulseChain is Ethereum's pre-fork copy: same proxy and history blocks,
    /// only RelayAdapts that existed before the fork, no 7702 delegate.
    #[test]
    fn pulsechain_is_ethereum_pre_fork_copy() {
        const FORK_BLOCK: u64 = 17_233_000;
        let pulse = for_chain(PULSECHAIN_CHAIN_ID).unwrap();
        let eth = for_chain(1).unwrap();
        assert_eq!(pulse.chain_id, PULSECHAIN_CHAIN_ID);
        assert_eq!(pulse.contract, eth.contract);
        assert_eq!(pulse.deployment_block, eth.deployment_block);
        assert_eq!(pulse.v2_start_block, eth.v2_start_block);
        assert_eq!(pulse.legacy_shield_block, eth.legacy_shield_block);
        assert!(pulse.legacy_shield_block < FORK_BLOCK);
        assert!(eth
            .relay_adapt_history
            .starts_with(pulse.relay_adapt_history));
        assert_eq!(
            pulse.relay_adapt_contract,
            pulse.relay_adapt_history.last().copied()
        );
        assert!(pulse.relay_adapt_7702_delegates.is_empty());
        assert!(!receive_enabled(PULSECHAIN_CHAIN_ID));
        assert!(!shield_enabled(PULSECHAIN_CHAIN_ID));
    }

    #[test]
    fn sepolia_scans_from_proxy_creation() {
        let d = for_chain(SEPOLIA_CHAIN_ID).unwrap();
        assert_eq!(d.deployment_block, 5_784_774);
    }

    /// The approval-card humanizer in vaughan-core keeps its own address table.
    #[test]
    fn humanizer_contract_table_matches() {
        for id in [1, 56, 137, 42_161, PULSECHAIN_CHAIN_ID, SEPOLIA_CHAIN_ID] {
            let d = for_chain(id).unwrap();
            assert_eq!(
                vaughan_core::core::humanizer::railgun_contracts(id),
                Some((d.contract, d.relay_adapt_contract.expect("relay adapt"))),
                "chain {id}"
            );
        }
    }
}
