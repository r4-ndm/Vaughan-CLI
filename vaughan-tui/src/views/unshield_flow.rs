//! Unshield ERC-20 tokens from the RAILGUN private balance (Private panel `u`).
//!
//! Sepolia only (`deployment::shield_enabled`), `railgun` feature only. The
//! two-step approval from `docs/decisions/railgun-go-no-go.md`:
//!
//! 1. **Preview** (no keys touched): amount, RAILGUN's unshield fee, what the
//!    recipient receives, notes spent and change, and the linkage warnings.
//!    Enter proves locally ([`UiJob::ProveUnshield`]); nothing is sent. If the
//!    needed proving file isn't on disk, a consent screen comes first.
//! 2. **Approve**: the proven call, decoded from its calldata, with gas.
//!    Enter signs and broadcasts from the public wallet the preview was made for.
//!
//! The proof job checks the calldata against the preview and the Merkle root
//! on-chain (`vaughan_railgun::unshield`). Native ETH (RelayAdapt unwrap) isn't
//! supported yet: unshield WETH, then unwrap it publicly. Esc cancels at any
//! step; nothing is signed or sent without Enter on the Approve card.

use alloy::primitives::{Address, U256};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use tokio::runtime::Handle;
use vaughan_core::chains::evm::utils::parse_address;
use vaughan_core::chains::{EvmTransaction, Fee};
use vaughan_core::core::{
    format_base_units, humanize, parse_native_amount, HumanizeContext, WalletState,
};
use vaughan_core::error::WalletError;
use vaughan_railgun::cache::{self, CacheKey};
use vaughan_railgun::deployment::{self, RailgunDeployment};
use vaughan_railgun::keys::RailgunAccount;
use vaughan_railgun::proving::{gateway_hosts, ProofFiles};
use vaughan_railgun::transact::{preview_unshield, UnshieldPreview, UnshieldTransactionProposal};
use vaughan_railgun::unshield::{circuit_size, unshield_fee_bps};

use crate::app::KeyOutcome;
use crate::input::{Input, InputAction};
use crate::jobs::{UiJob, UiJobResult};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Token,
    Recipient,
    Amount,
}

enum Stage {
    Form,
    /// Step 1: proofless preview card.
    Preview,
    /// The proving file for this unshield isn't on disk: ask before downloading.
    NeedsFile,
    /// The proof job is running.
    Proving,
    /// Estimating gas for the proven call.
    EstimatingGas,
    /// Step 2: final approval card with the gas fee.
    Approve(Fee),
    /// Submitting the EVM transaction.
    Broadcasting,
    /// Done: EVM transaction hash.
    Done(String),
}

/// Everything fixed when the form is submitted; the preview card shows it.
pub struct Prepared {
    pub deployment: RailgunDeployment,
    /// Public wallet that will send the transaction (active when previewed).
    pub owner: Address,
    pub network: String,
    pub symbol: String,
    pub decimals: u8,
    pub preview: UnshieldPreview,
    /// Proving circuit `(inputs, outputs)` this unshield needs.
    pub circuit: (usize, usize),
    /// Whether that circuit was on disk when the preview was made (display
    /// only; Enter checks again).
    pub file_on_disk: bool,
}

/// The unshield flow's state; owned by the Receive view while open.
pub struct UnshieldFlow {
    stage: Stage,
    field: Field,
    token: Input,
    recipient: Input,
    amount: Input,
    status: String,
    prepared: Option<Prepared>,
    proposal: Option<UnshieldTransactionProposal>,
    followup: Option<UiJob>,
}

impl Default for UnshieldFlow {
    fn default() -> Self {
        Self::new()
    }
}

impl UnshieldFlow {
    pub fn new() -> Self {
        let mut token = Input::new(false, "WETH or an ERC-20 token address (0x…)");
        token.set_value("WETH");
        Self {
            stage: Stage::Form,
            field: Field::Amount,
            token,
            recipient: Input::new(false, "public recipient (0x…), leave blank for this wallet"),
            amount: Input::new(false, "amount, e.g. 0.01"),
            status: String::new(),
            prepared: None,
            proposal: None,
            followup: None,
        }
    }

    /// Job to spawn after the last result (proof → estimate).
    /// Hash of the transaction this flow sent, once on the "sent" screen.
    pub fn sent_hash(&self) -> Option<&str> {
        match &self.stage {
            Stage::Done(hash) => Some(hash),
            _ => None,
        }
    }

    pub fn take_followup(&mut self) -> Option<UiJob> {
        self.followup.take()
    }

    pub fn lines(&self, wallet: &WalletState) -> Vec<Line<'static>> {
        let dim = Style::default().fg(Color::DarkGray);
        let mut lines = vec![
            Line::from("Unshield from RAILGUN (Sepolia)"),
            Line::from(""),
        ];
        match &self.stage {
            Stage::Form => {
                lines.push(Line::from("Tab switch field · Enter continue · Esc back"));
                lines.push(Line::from(""));
                for (field, label, input) in [
                    (Field::Token, "Token    ", &self.token),
                    (Field::Recipient, "Recipient", &self.recipient),
                    (Field::Amount, "Amount   ", &self.amount),
                ] {
                    let mark = if self.field == field { "> " } else { "  " };
                    let mut line = Line::from(format!("{mark}{label}  "));
                    if self.field == field {
                        line.spans.extend(input.line().spans);
                    } else {
                        line.push_span(Span::raw(input.display()));
                    }
                    lines.push(line);
                }
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Moves private tokens back to a public address. The next step is a \
                     preview; no keys are used until you confirm it.",
                    dim,
                )));
            }
            Stage::Preview => lines.extend(self.preview_card(wallet)),
            Stage::NeedsFile => lines.extend(self.needs_file_card()),
            Stage::Proving => {
                lines.push(Line::from("Proving locally… (seconds; nothing is sent)"));
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled("Esc cancels", dim)));
            }
            Stage::EstimatingGas => {
                lines.push(Line::from("Proof checked. Estimating gas…"));
            }
            Stage::Approve(fee) => lines.extend(self.approve_card(wallet, fee)),
            Stage::Broadcasting => {
                lines.push(Line::from("Broadcasting unshield transaction…"));
            }
            Stage::Done(hash) => {
                lines.extend([
                    Line::from(format!("Unshield sent: {hash}")),
                    Line::from(""),
                    Line::from(
                        "Once it confirms, funds arrive at the public recipient address. \
                         Esc back: the Private panel waits for the confirmations, then \
                         rescans by itself.",
                    ),
                    Line::from(""),
                    Line::from("Esc back"),
                ]);
            }
        }
        if !self.status.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                self.status.clone(),
                Style::default().fg(Color::Yellow),
            )));
        }
        lines
    }

    fn preview_card(&self, wallet: &WalletState) -> Vec<Line<'static>> {
        let dim = Style::default().fg(Color::DarkGray);
        let Some(p) = &self.prepared else {
            return Vec::new();
        };
        let pv = &p.preview;
        let amount = |v| format!("{} {}", units(v, p.decimals), p.symbol);
        let is_self = active_address(wallet) == Some(pv.recipient);
        let recipient = if is_self {
            format!("{:#x} (your active public wallet)", pv.recipient)
        } else {
            format!("{:#x} (external address)", pv.recipient)
        };
        let (i, o) = p.circuit;
        let mut lines = vec![
            Line::from("Unshield preview (step 1 of 2)"),
            Line::from(format!("Token:          {} {:#x}", p.symbol, pv.token)),
            Line::from(format!("Unshield:       {}", amount(pv.amount))),
            Line::from(format!(
                "RAILGUN fee:    {} ({})",
                amount(pv.fee),
                bps_percent(pv.fee_bps)
            )),
            Line::from(format!("Recipient gets: {}", amount(pv.received()))),
            Line::from(format!("Recipient:      {recipient}")),
            Line::from(format!(
                "Notes spent:    {} totalling {}",
                pv.input_notes_count,
                amount(pv.total_input_amount)
            )),
            Line::from(format!(
                "Change:         {} (stays private)",
                amount(pv.change_amount)
            )),
            Line::from(format!("Network:        {}", p.network)),
            Line::from(format!(
                "Proving file:   {i}x{o}, {}",
                if p.file_on_disk {
                    "on disk"
                } else {
                    "not on disk (asks before downloading)"
                }
            )),
            Line::from(""),
        ];
        lines.extend(linkage_warning(p.owner, dim));
        if !is_self {
            lines.push(Line::from(Span::styled(
                "Funds go to an external address, not your wallet.",
                Style::default().fg(Color::Red),
            )));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(
            "Enter proves locally with your spending key (nothing is sent) · Esc cancel",
        ));
        lines
    }

    fn needs_file_card(&self) -> Vec<Line<'static>> {
        let dim = Style::default().fg(Color::DarkGray);
        let Some(p) = &self.prepared else {
            return Vec::new();
        };
        let (i, o) = p.circuit;
        let mut lines = vec![
            Line::from(format!(
                "This unshield needs proving file {i}x{o}, which isn't on disk."
            )),
            Line::from("Download it (a few MB) from public IPFS gateways:"),
        ];
        for host in gateway_hosts() {
            lines.push(Line::from(format!("  {host}")));
        }
        lines.extend([
            Line::from(""),
            Line::from(
                "They see your IP address, the time, and which file you fetch, right before \
                 you spend. The file is checked against a hash built into Vaughan.",
            ),
            Line::from(Span::styled(
                "p in the Private panel prefetches common sizes ahead of time.",
                dim,
            )),
            Line::from(""),
            Line::from("Enter download and prove · Esc cancel"),
        ]);
        lines
    }

    fn approve_card(&self, wallet: &WalletState, fee: &Fee) -> Vec<Line<'static>> {
        let dim = Style::default().fg(Color::DarkGray);
        let (Some(p), Some(proposal)) = (&self.prepared, &self.proposal) else {
            return Vec::new();
        };
        let pv = &proposal.preview;
        let amount = |v| format!("{} {}", units(v, p.decimals), p.symbol);
        let mut lines = vec![
            Line::from("Unshield (step 2 of 2: final approval)"),
            Line::from(format!("Token:          {} {:#x}", p.symbol, pv.token)),
            Line::from(format!("Unshield:       {}", amount(pv.amount))),
            Line::from(format!(
                "RAILGUN fee:    {} ({})",
                amount(pv.fee),
                bps_percent(pv.fee_bps)
            )),
            Line::from(format!("Recipient gets: {}", amount(pv.received()))),
            Line::from(format!("Recipient:      {:#x}", pv.recipient)),
            Line::from(format!("Contract:       RAILGUN {:#x}", proposal.to)),
            Line::from(format!("From:           {:#x}", p.owner)),
            Line::from(format!("Network:        {}", p.network)),
            Line::from(format!("Gas fee:        {}", fee.total)),
        ];
        let net = wallet.networks().active();
        let ctx = HumanizeContext {
            chain_id: p.deployment.chain_id,
            from: Some(p.owner),
            native_symbol: &net.native_symbol,
            native_decimals: net.decimals,
        };
        let h = humanize(&ctx, proposal.to, U256::ZERO, &proposal.calldata);
        lines.push(Line::from(format!("Decoded:        {}", h.summary)));
        for w in h.warnings {
            lines.push(Line::from(format!("Safety:         {}", w.message())));
        }
        lines.push(Line::from(Span::styled(
            "Proof made locally and checked: calldata matches this card, Merkle root \
             is on-chain.",
            dim,
        )));
        lines.push(Line::from(""));
        lines.extend(linkage_warning(p.owner, dim));
        lines.push(Line::from(""));
        if proposal.has_proof {
            lines.push(Line::from("Enter signs and broadcasts · Esc cancel"));
        } else {
            lines.push(Line::from(Span::styled(
                "No proof: broadcast disabled · Esc cancel",
                Style::default().fg(Color::Yellow),
            )));
        }
        lines
    }

    pub fn handle_key(
        &mut self,
        key: KeyEvent,
        wallet: &mut WalletState,
        handle: &Handle,
    ) -> KeyOutcome {
        match self.stage {
            Stage::Form => match key.code {
                KeyCode::Esc => KeyOutcome::Back,
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                    self.field = match self.field {
                        Field::Token => Field::Recipient,
                        Field::Recipient => Field::Amount,
                        Field::Amount => Field::Token,
                    };
                    KeyOutcome::Consumed
                }
                KeyCode::Enter => {
                    self.submit_form(wallet, handle);
                    KeyOutcome::Consumed
                }
                _ => {
                    let input = match self.field {
                        Field::Token => &mut self.token,
                        Field::Recipient => &mut self.recipient,
                        Field::Amount => &mut self.amount,
                    };
                    match input.handle_key(key) {
                        InputAction::Submitted => self.submit_form(wallet, handle),
                        InputAction::Consumed | InputAction::Ignored => {}
                    }
                    KeyOutcome::Consumed
                }
            },
            Stage::Preview => match key.code {
                KeyCode::Esc => self.cancel("Cancelled — no keys were used."),
                KeyCode::Enter => self.confirm_preview(wallet),
                _ => KeyOutcome::Consumed,
            },
            Stage::NeedsFile => match key.code {
                KeyCode::Esc => self.cancel("Cancelled — nothing was downloaded."),
                KeyCode::Enter => self.start_proof(true),
                _ => KeyOutcome::Consumed,
            },
            Stage::Proving => match key.code {
                // The job finishes on its own; its result is ignored after this.
                KeyCode::Esc => self.cancel("Cancelled — the proof is discarded, nothing sent."),
                _ => KeyOutcome::Consumed,
            },
            Stage::Approve(_) => match key.code {
                KeyCode::Esc => self.cancel("Cancelled — unshield was not broadcast."),
                KeyCode::Enter => self.broadcast(wallet),
                _ => KeyOutcome::Consumed,
            },
            Stage::Done(_) => match key.code {
                KeyCode::Esc | KeyCode::Enter => KeyOutcome::Back,
                _ => KeyOutcome::Consumed,
            },
            Stage::EstimatingGas | Stage::Broadcasting => match key.code {
                KeyCode::Esc => KeyOutcome::Back,
                _ => KeyOutcome::Consumed,
            },
        }
    }

    /// Feed a background job result into the flow.
    pub fn apply_job_result(&mut self, result: UiJobResult) {
        let outcome = match (&self.stage, result) {
            (Stage::Proving, UiJobResult::UnshieldProof(r)) => r.map(|proposal| {
                if let Some(p) = &self.prepared {
                    self.followup = Some(UiJob::EstimateEvmFee {
                        tx: evm_tx(p, &proposal),
                    });
                }
                self.proposal = Some(proposal);
                self.status.clear();
                self.stage = Stage::EstimatingGas;
            }),
            (Stage::EstimatingGas, UiJobResult::Fee(r)) => {
                r.map(|fee| self.stage = Stage::Approve(fee))
            }
            (Stage::Broadcasting, UiJobResult::Send(r)) => r.map(|receipt| {
                self.status.clear();
                self.stage = Stage::Done(receipt.hash);
            }),
            _ => Ok(()),
        };
        if let Err(e) = outcome {
            self.cancel(&e.user_message());
        }
    }

    fn cancel(&mut self, status: &str) -> KeyOutcome {
        self.stage = Stage::Form;
        self.proposal = None;
        self.followup = None;
        self.status = status.to_string();
        KeyOutcome::Consumed
    }

    fn submit_form(&mut self, wallet: &WalletState, handle: &Handle) {
        match prepare(
            wallet,
            handle,
            self.token.value(),
            self.recipient.value(),
            self.amount.value(),
        ) {
            Ok(prep) => {
                self.prepared = Some(prep);
                self.status.clear();
                self.stage = Stage::Preview;
            }
            Err(e) => self.status = e.user_message(),
        }
    }

    /// Enter on the preview: prove if the file is on disk, else ask first.
    fn confirm_preview(&mut self, wallet: &WalletState) -> KeyOutcome {
        let Some(p) = &self.prepared else {
            return KeyOutcome::Consumed;
        };
        let (i, o) = p.circuit;
        if proof_files(wallet).is_some_and(|f| f.has(i, o)) {
            self.start_proof(false)
        } else {
            self.stage = Stage::NeedsFile;
            KeyOutcome::Consumed
        }
    }

    fn start_proof(&mut self, download: bool) -> KeyOutcome {
        let Some(p) = &self.prepared else {
            return KeyOutcome::Consumed;
        };
        let job = UiJob::ProveUnshield(crate::jobs::railgun::ProveUnshield {
            owner: p.owner,
            chain_id: p.deployment.chain_id,
            preview: p.preview.clone(),
            download,
        });
        self.status.clear();
        self.stage = Stage::Proving;
        KeyOutcome::StartJob(job)
    }

    fn broadcast(&mut self, wallet: &WalletState) -> KeyOutcome {
        let (Some(p), Some(proposal)) = (&self.prepared, &self.proposal) else {
            return KeyOutcome::Consumed;
        };
        let fee = match &self.stage {
            Stage::Approve(f) => f.clone(),
            _ => return KeyOutcome::Consumed,
        };
        if !proposal.has_proof {
            self.status = "No proof: this unshield can't be broadcast.".into();
            return KeyOutcome::Consumed;
        }
        // Sign only from the wallet and network the user previewed.
        if active_address(wallet) != Some(p.owner)
            || wallet.networks().active().chain_id != p.deployment.chain_id
        {
            return self
                .cancel("The active wallet or network changed since the preview; start again.");
        }
        let tx = evm_tx(p, proposal);
        self.stage = Stage::Broadcasting;
        KeyOutcome::StartJob(UiJob::SendEvmWithFee { tx, fee })
    }
}

/// The EVM call for a proven unshield, sent from the previewed wallet.
fn evm_tx(p: &Prepared, proposal: &UnshieldTransactionProposal) -> EvmTransaction {
    EvmTransaction {
        from: format!("{:#x}", p.owner),
        to: format!("{:#x}", proposal.to),
        value: "0".into(),
        data: Some(format!("0x{}", hex::encode(&proposal.calldata))),
        gas_limit: None,
        gas_price: None,
        max_fee_per_gas: None,
        max_priority_fee_per_gas: None,
        nonce: None,
        chain_id: p.deployment.chain_id,
    }
}

/// Self-broadcast links the sending public wallet to this unshield on-chain.
fn linkage_warning(owner: Address, dim: Style) -> Vec<Line<'static>> {
    vec![
        Line::from(Span::styled(
            format!(
                "Linkage: you send this transaction from your public wallet {owner:#x}, so \
                 anyone can see that wallet unshielded these funds to the recipient."
            ),
            Style::default().fg(Color::Yellow),
        )),
        Line::from(Span::styled(
            "Broadcasters that hide the sender come later (Phase 4).",
            dim,
        )),
    ]
}

fn active_address(wallet: &WalletState) -> Option<Address> {
    wallet
        .active_address()
        .ok()
        .and_then(|a| parse_address(a).ok())
}

/// Proving files under this profile; offline (looking only, never downloads).
fn proof_files(wallet: &WalletState) -> Option<ProofFiles> {
    wallet
        .path()
        .parent()
        .and_then(|dir| ProofFiles::offline(dir).ok())
}

fn prepare(
    wallet: &WalletState,
    handle: &Handle,
    token_str: &str,
    recipient_str: &str,
    amount_str: &str,
) -> Result<Prepared, WalletError> {
    let net = wallet.networks().active();
    let chain_id = net.chain_id;
    let deployment = deployment::for_chain(chain_id).ok_or_else(|| {
        WalletError::NetworkError("RAILGUN is not deployed on this network".into())
    })?;
    if !deployment::shield_enabled(chain_id) {
        return Err(WalletError::NetworkError(
            "RAILGUN unshield is Sepolia-only for now".into(),
        ));
    }
    let owner: Address = parse_address(wallet.active_address()?)?;
    let rpc_url = wallet
        .active_rpc_url_list()?
        .into_iter()
        .next()
        .ok_or_else(|| WalletError::NetworkError("no RPC configured".into()))?;
    let provider = vaughan_railgun::scan::connect(&rpc_url)?;

    let t = token_str.trim();
    let (token, symbol, decimals) =
        if t.eq_ignore_ascii_case("eth") || t.eq_ignore_ascii_case("native") {
            return Err(WalletError::InvalidTransaction(
                "Unshielding straight to native ETH isn't supported yet. Unshield WETH, then \
             unwrap it from your public wallet."
                    .into(),
            ));
        } else if t.is_empty() || t.eq_ignore_ascii_case("weth") {
            let weth = deployment::wrapped_base_token(chain_id)
                .ok_or_else(|| WalletError::Other("no WETH known for this chain".into()))?;
            (weth, "WETH".to_string(), 18u8)
        } else {
            let addr = parse_address(t)?;
            let (sym, dec) = handle
                .block_on(vaughan_railgun::balance::token_metadata(&provider, addr))
                .unwrap_or_else(|| ("TOKEN".into(), 18));
            (addr, sym, dec)
        };

    let recipient = match recipient_str.trim() {
        "" => owner,
        r => parse_address(r)?,
    };

    let amount: U256 = parse_native_amount(amount_str.trim(), decimals)?
        .parse()
        .map_err(|_| WalletError::InvalidAmount("amount".into()))?;
    if amount.is_zero() {
        return Err(WalletError::InvalidAmount(
            "amount must be above zero".into(),
        ));
    }

    let account = wallet.with_hd_seed(RailgunAccount::from_seed)??;
    let profile_dir = wallet
        .path()
        .parent()
        .ok_or_else(|| WalletError::Other("missing profile directory".into()))?;
    let path = cache::cache_path(profile_dir, chain_id, account.hd_index());
    let cache_key = CacheKey::derive(&account)?;
    let scan_state =
        cache::load(&path, &cache_key, &deployment, account.hd_index())?.ok_or_else(|| {
            WalletError::Other(
                "No scanned notes in cache. Press 'r' in Private panel to scan first.".into(),
            )
        })?;
    let utxos: Vec<_> = scan_state
        .utxos()
        .iter()
        .filter(|w| !w.is_spent())
        .map(|w| w.utxo.clone())
        .collect();
    if utxos.is_empty() {
        return Err(WalletError::Other(
            "No unspent private notes found. Shield tokens first.".into(),
        ));
    }

    let fee_bps = handle.block_on(unshield_fee_bps(&provider, &deployment))?;
    let preview = preview_unshield(&utxos, token, recipient, amount, false, fee_bps)?;
    let circuit = circuit_size(&utxos, token, amount)?;
    let file_on_disk = ProofFiles::offline(profile_dir)?.has(circuit.0, circuit.1);

    Ok(Prepared {
        deployment,
        owner,
        network: net.name.clone(),
        symbol,
        decimals,
        preview,
        circuit,
        file_on_disk,
    })
}

fn units(value: U256, decimals: u8) -> String {
    format_base_units(&value.to_string(), decimals)
}

/// `25` → `"0.25%"`.
fn bps_percent(bps: u16) -> String {
    format!("{}.{:02}%", bps / 100, bps % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wallet in a temp profile dir that lives as long as the returned guard.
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

    fn fee() -> Fee {
        Fee {
            total: "0.0001 ETH".into(),
            currency: "ETH".into(),
            details: vaughan_core::chains::FeeDetails::Evm {
                gas_limit: 100_000,
                max_fee_per_gas: Some("1000000000".into()),
                max_priority_fee_per_gas: Some("1000000".into()),
            },
        }
    }

    fn sent(hash: &str) -> UiJobResult {
        use vaughan_core::core::{BroadcastEntry, BroadcastReceipt};
        UiJobResult::Send(Ok(BroadcastReceipt {
            hash: hash.into(),
            entry: BroadcastEntry {
                hash: hash.into(),
                label: "Contract".into(),
                chain_id: deployment::SEPOLIA_CHAIN_ID,
                from: String::new(),
                to: String::new(),
                value: "0".into(),
                data: None,
                nonce: 0,
                gas_limit: None,
                max_fee_per_gas: None,
                max_priority_fee_per_gas: None,
                status: vaughan_core::chains::TxStatus::Pending,
                replaces: None,
            },
        }))
    }

    fn text(flow: &UnshieldFlow, w: &WalletState) -> String {
        flow.lines(w)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn eth(tenths: u64) -> U256 {
        U256::from(tenths) * U256::from(10u64).pow(U256::from(17u64))
    }

    /// A flow on the preview card: unshield 1.0 of 2.0 WETH to `owner`, 0.25% fee.
    fn previewed(w: &WalletState, circuit: (usize, usize)) -> UnshieldFlow {
        let owner = active_address(w).unwrap();
        let weth = deployment::wrapped_base_token(deployment::SEPOLIA_CHAIN_ID).unwrap();
        let mut flow = UnshieldFlow::new();
        flow.prepared = Some(Prepared {
            deployment: deployment::for_chain(deployment::SEPOLIA_CHAIN_ID).unwrap(),
            owner,
            network: "Sepolia".into(),
            symbol: "WETH".into(),
            decimals: 18,
            preview: UnshieldPreview {
                token: weth,
                recipient: owner,
                amount: eth(10),
                is_unwrap_base: false,
                input_notes_count: 1,
                total_input_amount: eth(20),
                change_amount: eth(10),
                fee_bps: 25,
                fee: U256::from(2_500_000_000_000_000u64),
            },
            circuit,
            file_on_disk: false,
        });
        flow.stage = Stage::Preview;
        flow
    }

    fn proposal(flow: &UnshieldFlow, has_proof: bool) -> UnshieldTransactionProposal {
        let p = flow.prepared.as_ref().unwrap();
        UnshieldTransactionProposal {
            to: p.deployment.contract,
            calldata: vec![0x12, 0x34],
            preview: p.preview.clone(),
            has_proof,
        }
    }

    #[test]
    fn form_prefills_weth() {
        let (_d, w) = unlocked_wallet();
        let flow = UnshieldFlow::new();
        assert!(text(&flow, &w).contains("WETH"));
        assert!(matches!(flow.stage, Stage::Form));
    }

    #[test]
    fn preview_shows_fee_received_and_linkage() {
        let (_d, w) = unlocked_wallet();
        let flow = previewed(&w, (1, 2));
        let t = text(&flow, &w);
        assert!(t.contains("Unshield:       1 WETH"), "{t}");
        assert!(t.contains("RAILGUN fee:    0.0025 WETH (0.25%)"), "{t}");
        assert!(t.contains("Recipient gets: 0.9975 WETH"), "{t}");
        assert!(t.contains("your active public wallet"), "{t}");
        assert!(t.contains("1x2, not on disk"), "{t}");
        assert!(t.contains("Linkage:"), "{t}");
    }

    #[test]
    fn missing_file_asks_before_any_job_then_proves_with_consent() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));

        // Enter on the preview: file missing → consent screen, no job yet.
        let out = flow.handle_key(KeyEvent::from(KeyCode::Enter), &mut w, rt.handle());
        assert!(matches!(out, KeyOutcome::Consumed));
        assert!(matches!(flow.stage, Stage::NeedsFile));
        let t = text(&flow, &w);
        assert!(t.contains("ipfs.io") && t.contains("IP address"), "{t}");

        // Enter again = consent: the proof job may download.
        let out = flow.handle_key(KeyEvent::from(KeyCode::Enter), &mut w, rt.handle());
        assert!(matches!(
            out,
            KeyOutcome::StartJob(UiJob::ProveUnshield(ref j)) if j.download
        ));
        assert!(matches!(flow.stage, Stage::Proving));
    }

    #[test]
    fn esc_on_consent_downloads_nothing() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));
        flow.handle_key(KeyEvent::from(KeyCode::Enter), &mut w, rt.handle());
        let out = flow.handle_key(KeyEvent::from(KeyCode::Esc), &mut w, rt.handle());
        assert!(matches!(out, KeyOutcome::Consumed));
        assert!(matches!(flow.stage, Stage::Form));
        assert!(flow.status.contains("nothing was downloaded"));
    }

    #[test]
    fn proof_leads_to_gas_estimate_of_the_proven_call() {
        let (_d, w) = unlocked_wallet();
        let mut flow = previewed(&w, (1, 2));
        flow.stage = Stage::Proving;
        let proved = proposal(&flow, true);
        flow.apply_job_result(UiJobResult::UnshieldProof(Ok(proved.clone())));
        assert!(matches!(flow.stage, Stage::EstimatingGas));
        let Some(UiJob::EstimateEvmFee { tx }) = flow.take_followup() else {
            panic!("expected a gas estimate");
        };
        let owner = active_address(&w).unwrap();
        assert_eq!(tx.from, format!("{owner:#x}"));
        assert_eq!(tx.to, format!("{:#x}", proved.to));
        assert_eq!(tx.data.as_deref(), Some("0x1234"));
        assert_eq!(tx.value, "0");
    }

    #[test]
    fn failed_proof_returns_to_the_form_with_the_reason() {
        let (_d, w) = unlocked_wallet();
        let mut flow = previewed(&w, (1, 2));
        flow.stage = Stage::Proving;
        flow.apply_job_result(UiJobResult::UnshieldProof(Err(
            WalletError::InvalidTransaction("RAILGUN unshield: amount differs".into()),
        )));
        assert!(matches!(flow.stage, Stage::Form));
        assert!(flow.proposal.is_none());
        assert!(flow.take_followup().is_none());
        assert!(flow.status.contains("amount differs"), "{}", flow.status);
    }

    #[test]
    fn proof_arriving_after_cancel_is_ignored() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));
        flow.stage = Stage::Proving;
        flow.handle_key(KeyEvent::from(KeyCode::Esc), &mut w, rt.handle());
        let proved = proposal(&flow, true);
        flow.apply_job_result(UiJobResult::UnshieldProof(Ok(proved)));
        assert!(matches!(flow.stage, Stage::Form));
        assert!(flow.proposal.is_none());
        assert!(flow.take_followup().is_none());
    }

    #[test]
    fn proved_proposal_broadcasts_with_fee() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));
        flow.proposal = Some(proposal(&flow, true));
        flow.stage = Stage::Approve(fee());
        let t = text(&flow, &w);
        assert!(t.contains("Recipient gets: 0.9975 WETH"), "{t}");
        assert!(t.contains("Gas fee:        0.0001 ETH"), "{t}");
        assert!(t.contains("Enter signs and broadcasts"), "{t}");

        let out = flow.handle_key(KeyEvent::from(KeyCode::Enter), &mut w, rt.handle());
        assert!(matches!(flow.stage, Stage::Broadcasting));
        assert!(matches!(
            out,
            KeyOutcome::StartJob(UiJob::SendEvmWithFee { ref fee, .. }) if fee.total == "0.0001 ETH"
        ));
        assert_eq!(flow.sent_hash(), None);
        flow.apply_job_result(sent("0xunshield_hash"));
        let t = text(&flow, &w);
        assert!(t.contains("Unshield sent: 0xunshield_hash"), "{t}");
        assert!(t.contains("rescans by itself"), "{t}");
        // Receive hands this to the Private panel's confirmation watch.
        assert_eq!(flow.sent_hash(), Some("0xunshield_hash"));
    }

    #[test]
    fn proofless_proposal_cannot_broadcast() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));
        flow.proposal = Some(proposal(&flow, false));
        flow.stage = Stage::Approve(fee());
        assert!(text(&flow, &w).contains("broadcast disabled"));
        let out = flow.handle_key(KeyEvent::from(KeyCode::Enter), &mut w, rt.handle());
        assert!(matches!(out, KeyOutcome::Consumed));
        assert!(matches!(flow.stage, Stage::Approve(_)));
        assert!(flow.take_followup().is_none());
    }

    #[test]
    fn broadcast_refused_when_the_wallet_changed() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));
        flow.proposal = Some(proposal(&flow, true));
        flow.stage = Stage::Approve(fee());
        // The preview was made for another public wallet.
        flow.prepared.as_mut().unwrap().owner = Address::repeat_byte(9);
        let out = flow.handle_key(KeyEvent::from(KeyCode::Enter), &mut w, rt.handle());
        assert!(matches!(out, KeyOutcome::Consumed));
        assert!(matches!(flow.stage, Stage::Form));
        assert!(flow.status.contains("changed since the preview"));
    }

    #[test]
    fn esc_on_preview_uses_no_keys() {
        let (_d, mut w) = unlocked_wallet();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut flow = previewed(&w, (1, 2));
        let out = flow.handle_key(KeyEvent::from(KeyCode::Esc), &mut w, rt.handle());
        assert!(matches!(out, KeyOutcome::Consumed));
        assert!(matches!(flow.stage, Stage::Form));
        assert!(flow.status.contains("no keys were used"));
    }

    #[test]
    fn bps_formats_as_percent() {
        assert_eq!(bps_percent(25), "0.25%");
        assert_eq!(bps_percent(100), "1.00%");
        assert_eq!(bps_percent(0), "0.00%");
    }
}
