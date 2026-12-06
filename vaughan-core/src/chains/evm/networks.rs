//! Built-in EVM network configurations.
//!
//! PulseChain is the primary target; Ethereum and other common EVM chains are
//! included so the wallet is multi-chain ready out of the box.

use serde::{Deserialize, Serialize};

/// A selectable RPC endpoint (preset label + URL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcEndpoint {
    /// Human-readable label (e.g. "Official", "PublicNode").
    pub label: String,
    /// HTTPS (or dev http) JSON-RPC URL.
    pub url: String,
}

/// Resolve the primary RPC and ordered fallbacks for a network.
///
/// Precedence: `session_override` (CLI `--rpc-url`) → `persisted_primary` (Settings)
/// → built-in default. Fallbacks are every other known endpoint for the network.
///
/// A `session_override` is exclusive: it gets **no** fallbacks. `--rpc-url` names a dev
/// node or a dedicated provider, and the adapter's fallback is silent and sticky — one
/// transport error would otherwise move reads *and broadcasts* to the public endpoints
/// for the rest of the session (a tx signed for an anvil fork of chain 369 reaching
/// `rpc.pulsechain.com`; a private-relay send landing in the public mempool). An
/// unreachable override must fail loudly instead.
///
/// The same holds for a Settings primary the user **typed in** (a URL that is not one of
/// the network's known public endpoints): a hand-entered node is almost always a private
/// node or a protected relay, so it gets no public fallbacks either. Picking one of the
/// built-in public endpoints keeps the others as fallbacks — nothing private can leak
/// between public nodes, and the user keeps the resilience.
pub fn resolve_rpc_endpoints(
    net: &EvmNetworkConfig,
    persisted_primary: Option<&str>,
    session_override: Option<&str>,
) -> (String, Vec<String>) {
    if let Some(url) = session_override {
        return (url.to_string(), Vec::new());
    }
    let known = net.known_rpc_endpoints();
    if let Some(url) = persisted_primary {
        if !known.iter().any(|e| e.url == url) {
            return (url.to_string(), Vec::new());
        }
    }
    let primary = persisted_primary
        .map(str::to_string)
        .unwrap_or_else(|| net.rpc_url.clone());

    let mut fallbacks = Vec::new();
    for endpoint in known {
        if endpoint.url != primary && !fallbacks.contains(&endpoint.url) {
            fallbacks.push(endpoint.url);
        }
    }
    (primary, fallbacks)
}

/// Short label for a known RPC URL (hostname fallback for custom URLs).
pub fn rpc_endpoint_label(url: &str) -> String {
    match url {
        "https://rpc.pulsechain.com" => "Official".into(),
        "https://pulsechain-rpc.publicnode.com" => "PublicNode".into(),
        "https://rpc.pulsechainrpc.com" => "PulseChainRPC".into(),
        "https://rpc.pulsechainstats.com" => "PulseChain Stats".into(),
        "https://rpc-pulsechain.g4mm4.io" => "g4mm4".into(),
        "https://rpc.gigatheminter.com" => "GigaTheMinter".into(),
        "https://rpc.v4.testnet.pulsechain.com" => "Official testnet".into(),
        "https://rpc-testnet-v4.g4mm4.io" => "g4mm4 testnet".into(),
        "https://pulsechain-testnet-rpc.publicnode.com" => "PublicNode testnet".into(),
        "https://eth.llamarpc.com" => "LlamaRPC".into(),
        "https://ethereum-rpc.publicnode.com" => "PublicNode".into(),
        "https://rpc.ankr.com/eth" => "Ankr".into(),
        "https://ethereum-sepolia-rpc.publicnode.com" => "PublicNode".into(),
        "https://rpc.sepolia.org" => "Sepolia.org".into(),
        "https://sepolia.drpc.org" => "dRPC".into(),
        "https://sepolia.gateway.tenderly.co" => "Tenderly".into(),
        "https://polygon-bor-rpc.publicnode.com" => "PublicNode".into(),
        "https://polygon-rpc.com" => "Polygon".into(),
        "https://bsc-dataseed.binance.org" => "Binance 1".into(),
        "https://bsc-dataseed1.binance.org" => "Binance 2".into(),
        "https://bsc-dataseed2.binance.org" => "Binance 3".into(),
        "https://bsc-dataseed3.binance.org" => "Binance 4".into(),
        "https://mainnet.base.org" => "Base official".into(),
        "https://base-rpc.publicnode.com" => "PublicNode".into(),
        "https://arb1.arbitrum.io/rpc" => "Arbitrum official".into(),
        "https://arbitrum-one-rpc.publicnode.com" => "PublicNode".into(),
        "https://rpc.ankr.com/arbitrum" => "Ankr".into(),
        "https://mainnet.ethereumpow.org" => "Official".into(),
        other => url::Url::parse(other)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| "Custom".into()),
    }
}

/// EVM network configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvmNetworkConfig {
    /// Stable identifier (e.g. "ethereum", "pulsechain").
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Chain ID.
    pub chain_id: u64,
    /// Default RPC URL.
    pub rpc_url: String,
    /// Fallback RPC URLs tried (in order) when the primary fails.
    #[serde(default)]
    pub fallback_rpc_urls: Vec<String>,
    /// Block explorer base URL.
    pub explorer_url: Option<String>,
    /// Native token symbol (e.g. ETH, PLS).
    pub native_symbol: String,
    /// Native token name.
    pub native_name: String,
    /// Native token decimals (18 for most EVM chains).
    pub decimals: u8,
    /// Default EIP-1559 priority fee (tip) in wei for fee estimation.
    /// `None` falls back to the adapter's generic default (1.5 gwei).
    #[serde(default)]
    pub default_priority_fee_wei: Option<u64>,
    /// True for test networks.
    pub is_testnet: bool,
}

impl EvmNetworkConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        chain_id: u64,
        rpc_url: impl Into<String>,
        native_symbol: impl Into<String>,
        native_name: impl Into<String>,
        is_testnet: bool,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            chain_id,
            rpc_url: rpc_url.into(),
            fallback_rpc_urls: Vec::new(),
            explorer_url: None,
            native_symbol: native_symbol.into(),
            native_name: native_name.into(),
            decimals: 18,
            default_priority_fee_wei: None,
            is_testnet,
        }
    }

    pub fn with_explorer(mut self, explorer_url: impl Into<String>) -> Self {
        self.explorer_url = Some(explorer_url.into());
        self
    }

    pub fn with_fallback_rpcs(mut self, urls: &[&str]) -> Self {
        self.fallback_rpc_urls = urls.iter().map(|u| u.to_string()).collect();
        self
    }

    pub fn with_priority_fee_wei(mut self, wei: u64) -> Self {
        self.default_priority_fee_wei = Some(wei);
        self
    }

    /// ERC-3770 chain short name used in `st:<short>:` stealth URIs.
    pub fn eip3770_short_name(&self) -> &'static str {
        eip3770_short_name(self.chain_id)
    }

    /// Built-in primary plus fallbacks as selectable presets (deduped).
    pub fn known_rpc_endpoints(&self) -> Vec<RpcEndpoint> {
        let mut out = Vec::new();
        for url in std::iter::once(self.rpc_url.as_str())
            .chain(self.fallback_rpc_urls.iter().map(String::as_str))
        {
            if out.iter().any(|e: &RpcEndpoint| e.url == url) {
                continue;
            }
            out.push(RpcEndpoint {
                label: rpc_endpoint_label(url),
                url: url.to_string(),
            });
        }
        out
    }
}

/// ERC-3770 short name for a chain id (`pls`, `tpls`, `eth`, …).
pub fn eip3770_short_name(chain_id: u64) -> &'static str {
    match chain_id {
        1 => "eth",
        56 => "bnb",
        137 => "matic",
        369 => "pls",
        8453 => "base",
        42161 => "arb1",
        10_001 => "ethw",
        943 => "tpls",
        11155111 => "sep",
        _ => "eth",
    }
}

/// Visible labels to click in multi-chain dApp network pickers (Switch, 9X, …).
///
/// Ordered most-specific first; avoids generic tokens like `ETH` that collide
/// with tickers. Falls back to the built-in network name when unknown.
pub fn dapp_chain_picker_labels(chain_id: u64) -> Vec<String> {
    let static_labels: &[&str] = match chain_id {
        369 => &["PulseChain", "Pulse"],
        943 => &["PulseChain Testnet", "Testnet v4", "Testnet"],
        1 => &["Ethereum", "Mainnet"],
        8453 => &["Base"],
        56 => &["BNB Chain", "BSC", "Binance"],
        137 => &["Polygon", "MATIC"],
        42161 => &["Arbitrum", "Arbitrum One", "Arb"],
        10_001 => &["EthereumPoW", "ETHW"],
        11155111 => &["Sepolia"],
        _ => &[],
    };
    if !static_labels.is_empty() {
        return static_labels.iter().map(|s| s.to_string()).collect();
    }
    get_network_by_chain_id(chain_id)
        .map(|n| vec![n.name.clone()])
        .unwrap_or_default()
}

/// Ethereum mainnet.
pub fn ethereum_mainnet() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "ethereum",
        "Ethereum Mainnet",
        1,
        "https://eth.llamarpc.com",
        "ETH",
        "Ethereum",
        false,
    )
    .with_fallback_rpcs(&[
        "https://ethereum-rpc.publicnode.com",
        "https://rpc.ankr.com/eth",
    ])
    .with_priority_fee_wei(1_500_000_000) // 1.5 gwei
    .with_explorer("https://etherscan.io")
}

/// PulseChain mainnet (chain id 369).
///
/// Gas is typically fractions of a gwei, so the default priority fee is 0.01
/// gwei instead of Ethereum's 1.5 gwei (audit finding 4.2).
///
/// Explorer links go to Codex Scan. Its chain slug (`/pls`) is part of the base,
/// so pages resolve as `/pls/address/0x…` and `/pls/tx/0x…`. ABI fetches still
/// use PulseScan's Blockscout `getabi` API (`browser::abi`), which Codex Scan
/// does not offer.
pub fn pulsechain_mainnet() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "pulsechain",
        "PulseChain Mainnet",
        369,
        "https://rpc.pulsechain.com",
        "PLS",
        "PulseChain",
        false,
    )
    .with_fallback_rpcs(&[
        "https://pulsechain-rpc.publicnode.com",
        "https://rpc.pulsechainrpc.com",
        "https://rpc.pulsechainstats.com",
        "https://rpc-pulsechain.g4mm4.io",
        "https://rpc.gigatheminter.com",
    ])
    .with_priority_fee_wei(10_000_000) // 0.01 gwei
    .with_explorer("https://scan.codex.io/pls")
}

/// PulseChain testnet v4 (chain id 943).
pub fn pulsechain_testnet_v4() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "pulsechain-testnet-v4",
        "PulseChain Testnet V4",
        943,
        "https://rpc.v4.testnet.pulsechain.com",
        "tPLS",
        "Test PulseChain",
        true,
    )
    .with_fallback_rpcs(&[
        "https://rpc-testnet-v4.g4mm4.io",
        "https://pulsechain-testnet-rpc.publicnode.com",
    ])
    .with_priority_fee_wei(10_000_000) // 0.01 gwei
    .with_explorer("https://scan.v4.testnet.pulsechain.com")
}

/// Ethereum Sepolia testnet.
pub fn ethereum_sepolia() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "sepolia",
        "Ethereum Sepolia",
        11_155_111,
        "https://ethereum-sepolia-rpc.publicnode.com",
        "ETH",
        "Sepolia Ether",
        true,
    )
    .with_fallback_rpcs(&[
        "https://rpc.sepolia.org",
        "https://sepolia.drpc.org",
        "https://sepolia.gateway.tenderly.co",
    ])
    .with_priority_fee_wei(1_500_000_000) // 1.5 gwei
    .with_explorer("https://sepolia.etherscan.io")
}

/// EthereumPoW mainnet (chain id 10001) — the ETH PoW fork after the Merge.
///
/// `baseFee` is ~7 wei; miners still require ~`eth_gasPrice` (~100 gwei) as the
/// tip. 1.5 gwei (Ethereum PoS default) would stall. The adapter also floors
/// EIP-1559 estimates to live `eth_gasPrice`.
pub fn ethereumpow_mainnet() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "ethereumpow",
        "EthereumPoW",
        10_001,
        "https://mainnet.ethereumpow.org",
        "ETHW",
        "EthereumPoW",
        false,
    )
    .with_priority_fee_wei(100_000_000_000) // 100 gwei
    .with_explorer("https://www.oklink.com/ethereum-pow")
}

/// Polygon mainnet.
pub fn polygon_mainnet() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "polygon",
        "Polygon Mainnet",
        137,
        "https://polygon-bor-rpc.publicnode.com",
        "MATIC",
        "Polygon",
        false,
    )
    .with_fallback_rpcs(&["https://polygon-rpc.com"])
    // Polygon tips are typically tens of gwei; 1.5 gwei would under-tip.
    .with_priority_fee_wei(30_000_000_000) // 30 gwei
    .with_explorer("https://polygonscan.com")
}

/// BSC mainnet.
pub fn bsc_mainnet() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "bsc",
        "BSC Mainnet",
        56,
        "https://bsc-dataseed.binance.org",
        "BNB",
        "Binance Coin",
        false,
    )
    .with_fallback_rpcs(&[
        "https://bsc-dataseed1.binance.org",
        "https://bsc-dataseed2.binance.org",
        "https://bsc-dataseed3.binance.org",
    ])
    .with_priority_fee_wei(1_000_000_000) // 1 gwei
    .with_explorer("https://bscscan.com")
}

/// Base mainnet.
pub fn base_mainnet() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "base",
        "Base Mainnet",
        8453,
        "https://mainnet.base.org",
        "ETH",
        "Ethereum",
        false,
    )
    .with_fallback_rpcs(&["https://base-rpc.publicnode.com"])
    // L2 tips are near-zero; 1.5 gwei would overpay.
    .with_priority_fee_wei(1_000_000) // 0.001 gwei
    .with_explorer("https://basescan.org")
}

/// Arbitrum One mainnet (chain id 42161).
///
/// Primary funding/exit rail for Hyperliquid USDC deposits; also a LibertySwap
/// Pulse ↔ Arb bridge leg.
pub fn arbitrum_one() -> EvmNetworkConfig {
    EvmNetworkConfig::new(
        "arbitrum",
        "Arbitrum One",
        42_161,
        "https://arb1.arbitrum.io/rpc",
        "ETH",
        "Ethereum",
        false,
    )
    .with_fallback_rpcs(&[
        "https://arbitrum-one-rpc.publicnode.com",
        "https://rpc.ankr.com/arbitrum",
    ])
    // L2 tips are near-zero; 1.5 gwei would overpay.
    .with_priority_fee_wei(1_000_000) // 0.001 gwei
    .with_explorer("https://arbiscan.io")
}

/// All built-in EVM networks, PulseChain first.
pub fn builtin_networks() -> Vec<EvmNetworkConfig> {
    vec![
        pulsechain_mainnet(),
        pulsechain_testnet_v4(),
        ethereum_mainnet(),
        ethereum_sepolia(),
        ethereumpow_mainnet(),
        polygon_mainnet(),
        bsc_mainnet(),
        base_mainnet(),
        arbitrum_one(),
    ]
}

/// Find a built-in network by chain id.
pub fn get_network_by_chain_id(chain_id: u64) -> Option<EvmNetworkConfig> {
    builtin_networks()
        .into_iter()
        .find(|n| n.chain_id == chain_id)
}

/// Block-explorer address page (`{explorer}/address/0x…`) when the chain has one.
///
/// Pulse testnet 943 → Look Scanner / PulseScan
/// (`https://scan.v4.testnet.pulsechain.com/address/…`).
pub fn explorer_address_url(chain_id: u64, address: alloy::primitives::Address) -> Option<String> {
    let base = get_network_by_chain_id(chain_id)?
        .explorer_url?
        .trim_end_matches('/')
        .to_string();
    if base.is_empty() {
        return None;
    }
    Some(format!("{base}/address/{}", address.to_checksum(None)))
}

/// Block-explorer transaction page (`{explorer}/tx/0x…`) when the chain has one.
pub fn explorer_tx_url(chain_id: u64, tx_hash: &str) -> Option<String> {
    let base = get_network_by_chain_id(chain_id)?
        .explorer_url?
        .trim_end_matches('/')
        .to_string();
    if base.is_empty() {
        return None;
    }
    let hash = tx_hash.trim();
    if hash.is_empty() {
        return None;
    }
    Some(format!("{base}/tx/{hash}"))
}

/// Resolve `wallet_switchEthereumChain` after hex/decimal quantity parsing.
///
/// Some PulseChain dApps (Switch.win) send `chainId: "0x369"` meaning decimal
/// **369**, not the correct EIP-155 hex `0x171`. That mis-encoding becomes
/// decimal **873** after hex parsing — alias it back to PulseChain (369).
pub fn resolve_switch_chain_id(decimal_id: u64) -> Option<EvmNetworkConfig> {
    if let Some(net) = get_network_by_chain_id(decimal_id) {
        return Some(net);
    }
    if decimal_id == 873 {
        return get_network_by_chain_id(369);
    }
    None
}

/// Find a built-in network by id (case-insensitive).
pub fn get_network_by_id(id: &str) -> Option<EvmNetworkConfig> {
    let needle = id.trim().to_ascii_lowercase();
    builtin_networks()
        .into_iter()
        .find(|n| n.id.to_ascii_lowercase() == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_networks_has_pulsechain_first() {
        let nets = builtin_networks();
        assert_eq!(nets.len(), 9);
        assert_eq!(nets[0].id, "pulsechain");
        assert_eq!(get_network_by_chain_id(42_161).unwrap().id, "arbitrum");
        assert_eq!(eip3770_short_name(42_161), "arb1");
        assert!(dapp_chain_picker_labels(42_161).contains(&"Arbitrum".to_string()));
        let ethw = get_network_by_chain_id(10_001).unwrap();
        assert_eq!(ethw.id, "ethereumpow");
        assert_eq!(ethw.native_symbol, "ETHW");
        assert_eq!(ethw.rpc_url, "https://mainnet.ethereumpow.org");
        assert_eq!(
            ethw.explorer_url.as_deref(),
            Some("https://www.oklink.com/ethereum-pow")
        );
        assert_eq!(eip3770_short_name(10_001), "ethw");
        assert!(dapp_chain_picker_labels(10_001).contains(&"EthereumPoW".to_string()));
        // Miners take ~eth_gasPrice (~100 gwei); 1.5 gwei would stall.
        assert_eq!(ethw.default_priority_fee_wei, Some(100_000_000_000));
    }

    #[test]
    fn explorer_address_url_pulse_testnet_look_scanner() {
        use alloy::primitives::Address;
        use std::str::FromStr;
        let pool = Address::from_str("0x249e763770a8fa4535d54cc271594f9e0a4b8def").unwrap();
        let url = explorer_address_url(943, pool).expect("943 has Look Scanner");
        assert_eq!(
            url,
            format!(
                "https://scan.v4.testnet.pulsechain.com/address/{}",
                pool.to_checksum(None)
            )
        );
        let main = explorer_address_url(369, pool).unwrap();
        assert_eq!(
            main,
            format!(
                "https://scan.codex.io/pls/address/{}",
                pool.to_checksum(None)
            )
        );
        let tx = explorer_tx_url(
            369,
            "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        )
        .unwrap();
        assert_eq!(
            tx,
            "https://scan.codex.io/pls/tx/0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        );
    }

    #[test]
    fn explorer_tx_url_pulse_testnet() {
        let url = explorer_tx_url(
            943,
            "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        )
        .expect("943 has explorer");
        assert_eq!(
            url,
            "https://scan.v4.testnet.pulsechain.com/tx/0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        );
    }

    #[test]
    fn explorer_urls_ethereumpow_oklink() {
        use alloy::primitives::Address;
        use std::str::FromStr;
        let addr = Address::from_str("0x249e763770a8fa4535d54cc271594f9e0a4b8def").unwrap();
        let url = explorer_address_url(10_001, addr).expect("10001 has OKLink");
        assert_eq!(
            url,
            format!(
                "https://www.oklink.com/ethereum-pow/address/{}",
                addr.to_checksum(None)
            )
        );
        assert_eq!(
            explorer_tx_url(
                10_001,
                "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            )
            .unwrap(),
            "https://www.oklink.com/ethereum-pow/tx/0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        );
        assert_eq!(
            rpc_endpoint_label("https://mainnet.ethereumpow.org"),
            "Official"
        );
    }

    #[test]
    fn lookup_by_chain_id_and_id() {
        assert_eq!(
            get_network_by_chain_id(369).unwrap().name,
            "PulseChain Mainnet"
        );
        assert!(get_network_by_chain_id(943).unwrap().is_testnet);
        assert_eq!(get_network_by_id("ETHEREUM").unwrap().chain_id, 1);
        assert_eq!(get_network_by_id("ethereumpow").unwrap().chain_id, 10_001);
        assert!(get_network_by_id("does-not-exist").is_none());
    }

    #[test]
    fn dapp_chain_picker_labels_pulsechain_and_fallback() {
        assert_eq!(
            dapp_chain_picker_labels(369),
            vec!["PulseChain".to_string(), "Pulse".to_string()]
        );
        assert!(dapp_chain_picker_labels(1).contains(&"Ethereum".to_string()));
        assert_eq!(dapp_chain_picker_labels(999_999), Vec::<String>::new());
    }

    #[test]
    fn resolve_switch_chain_id_aliases_pulsechain_0x369_quirk() {
        assert_eq!(
            resolve_switch_chain_id(873).unwrap().chain_id,
            369,
            "0x369 hex mis-encoding → decimal 873 should map to PulseChain 369"
        );
        assert_eq!(resolve_switch_chain_id(369).unwrap().chain_id, 369);
        assert!(resolve_switch_chain_id(1).unwrap().chain_id == 1);
        assert!(resolve_switch_chain_id(999_999).is_none());
    }

    #[test]
    fn pulsechain_has_cheap_priority_fee_and_fallbacks() {
        let net = pulsechain_mainnet();
        // Audit 4.2: 1.5 gwei would overpay on PulseChain's sub-gwei market.
        assert_eq!(net.default_priority_fee_wei, Some(10_000_000));
        assert!(!net.fallback_rpc_urls.is_empty());
        assert!(net
            .fallback_rpc_urls
            .iter()
            .any(|u| u.contains("publicnode")));
    }

    #[test]
    fn resolve_rpc_endpoints_session_override_is_exclusive() {
        let net = pulsechain_mainnet();
        // Even with a persisted Settings primary, `--rpc-url` wins and gets no
        // public fallbacks to leak reads or broadcasts to.
        let (primary, fallbacks) = resolve_rpc_endpoints(
            &net,
            Some("https://rpc-pulsechain.g4mm4.io"),
            Some("http://127.0.0.1:8545"),
        );
        assert_eq!(primary, "http://127.0.0.1:8545");
        assert!(
            fallbacks.is_empty(),
            "override leaked fallbacks: {fallbacks:?}"
        );
    }

    #[test]
    fn resolve_rpc_endpoints_typed_in_settings_primary_is_exclusive() {
        let net = pulsechain_mainnet();
        // A hand-entered node (not a known public endpoint) gets no public fallbacks.
        let (primary, fallbacks) =
            resolve_rpc_endpoints(&net, Some("https://my-private-node.example/rpc"), None);
        assert_eq!(primary, "https://my-private-node.example/rpc");
        assert!(
            fallbacks.is_empty(),
            "typed-in RPC leaked fallbacks: {fallbacks:?}"
        );
    }

    /// The exclusivity rule must hold on every built-in network, not just the
    /// PulseChain one the targeted tests use (docs/audit-findings.md §10.1): a
    /// network added later inherits the guard without anyone remembering it.
    #[test]
    fn user_chosen_rpc_is_exclusive_on_every_builtin_network() {
        let custom = "https://my-private-node.example/rpc";
        let mut with_fallbacks = 0;
        for net in builtin_networks() {
            let name = &net.name;
            let builtin = resolve_rpc_endpoints(&net, None, None);
            if !builtin.1.is_empty() {
                with_fallbacks += 1;
            }

            let (primary, fallbacks) = resolve_rpc_endpoints(&net, None, Some(custom));
            assert_eq!(primary, custom, "{name}: --rpc-url not used");
            assert!(
                fallbacks.is_empty(),
                "{name}: --rpc-url leaked fallbacks: {fallbacks:?}"
            );

            let (primary, fallbacks) = resolve_rpc_endpoints(&net, Some(custom), None);
            assert_eq!(primary, custom, "{name}: typed-in RPC not used");
            assert!(
                fallbacks.is_empty(),
                "{name}: typed-in RPC leaked fallbacks: {fallbacks:?}"
            );

            // An override still wins over a persisted built-in pick, alone.
            if let Some(known) = net.known_rpc_endpoints().into_iter().last() {
                let (primary, fallbacks) =
                    resolve_rpc_endpoints(&net, Some(&known.url), Some(custom));
                assert_eq!(primary, custom, "{name}: override lost to Settings pick");
                assert!(
                    fallbacks.is_empty(),
                    "{name}: override leaked fallbacks: {fallbacks:?}"
                );
            }
        }
        // Without any network that *has* fallbacks, "no fallbacks" would pass
        // vacuously.
        assert!(
            with_fallbacks > 0,
            "no built-in network has fallbacks; test is vacuous"
        );
    }

    #[test]
    fn resolve_rpc_endpoints_user_primary_with_fallbacks() {
        let net = pulsechain_mainnet();
        let (primary, fallbacks) =
            resolve_rpc_endpoints(&net, Some("https://rpc-pulsechain.g4mm4.io"), None);
        assert_eq!(primary, "https://rpc-pulsechain.g4mm4.io");
        assert!(fallbacks.contains(&"https://rpc.pulsechain.com".to_string()));
        assert!(fallbacks.contains(&"https://pulsechain-rpc.publicnode.com".to_string()));
        assert!(!fallbacks.contains(&primary));
    }

    #[test]
    fn known_rpc_endpoints_lists_primary_and_fallbacks() {
        let net = pulsechain_mainnet();
        let eps = net.known_rpc_endpoints();
        assert_eq!(eps.len(), 6);
        assert_eq!(eps[0].label, "Official");
        assert!(eps.iter().any(|e| e.url == "https://rpc.pulsechainrpc.com"));
        assert!(eps.iter().any(|e| e.url == "https://rpc.gigatheminter.com"));
    }
}
