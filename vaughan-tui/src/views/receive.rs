//! Receive: public address, stealth URI, and scan/sweep of stealth notes.
//!
//! `y` copies the public address; `u` copies the stealth URI — both via
//! clipboard helpers so mouse-select never grabs box borders. With the
//! `railgun` feature, `0` opens the read-only RAILGUN private balance (letters
//! are global shortcuts here).

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
    Frame,
};
use tokio::runtime::Handle;
use vaughan_core::core::{StealthNote, WalletState};
use vaughan_provider::EventBus;

use crate::app::KeyOutcome;
use crate::brand;
use crate::clipboard;

#[cfg(feature = "railgun")]
mod proving_files;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Address,
    Notes,
    #[cfg(feature = "railgun")]
    Shielded,
    #[cfg(feature = "railgun")]
    Shield,
    #[cfg(feature = "railgun")]
    Unshield,
    #[cfg(feature = "railgun")]
    ProvingFiles,
}

pub struct ReceiveView {
    stage: Stage,
    notes: Vec<StealthNote>,
    selected: usize,
    status: String,
    #[cfg(feature = "railgun")]
    shielded: super::shielded::ShieldedPanel,
    #[cfg(feature = "railgun")]
    shield: Option<super::shield_flow::ShieldFlow>,
    #[cfg(feature = "railgun")]
    unshield: Option<super::unshield_flow::UnshieldFlow>,
    /// Kept while a download runs so `p` can show its progress again.
    #[cfg(feature = "railgun")]
    proving: Option<proving_files::ProvingFilesView>,
}

impl Default for ReceiveView {
    fn default() -> Self {
        Self {
            stage: Stage::Address,
            notes: Vec::new(),
            selected: 0,
            status: String::new(),
            #[cfg(feature = "railgun")]
            shielded: super::shielded::ShieldedPanel::default(),
            #[cfg(feature = "railgun")]
            shield: None,
            #[cfg(feature = "railgun")]
            unshield: None,
            #[cfg(feature = "railgun")]
            proving: None,
        }
    }
}

impl ReceiveView {
    pub fn render(&self, frame: &mut Frame, area: Rect, wallet: &WalletState) {
        let net = wallet.networks().active();
        match self.stage {
            Stage::Address => self.render_address(frame, area, wallet, net.name.as_str()),
            Stage::Notes => {
                let text = self.notes_lines(net.native_symbol.as_str());
                let inner =
                    brand::render_faded_box(frame, area, Some(brand::fade_line(" Receive ")));
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
            }
            #[cfg(feature = "railgun")]
            Stage::Shielded => {
                let text = self.shielded.lines(net.name.as_str());
                let inner =
                    brand::render_faded_box(frame, area, Some(brand::fade_line(" Private ")));
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
            }
            #[cfg(feature = "railgun")]
            Stage::Shield => {
                let text = self
                    .shield
                    .as_ref()
                    .map(|s| s.lines(wallet))
                    .unwrap_or_default();
                let inner =
                    brand::render_faded_box(frame, area, Some(brand::fade_line(" Private ")));
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
            }
            #[cfg(feature = "railgun")]
            Stage::Unshield => {
                let text = self
                    .unshield
                    .as_ref()
                    .map(|u| u.lines(wallet))
                    .unwrap_or_default();
                let inner =
                    brand::render_faded_box(frame, area, Some(brand::fade_line(" Private ")));
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
            }
            #[cfg(feature = "railgun")]
            Stage::ProvingFiles => {
                let text = self
                    .proving
                    .as_ref()
                    .map(proving_files::ProvingFilesView::lines)
                    .unwrap_or_default();
                let inner =
                    brand::render_faded_box(frame, area, Some(brand::fade_line(" Private ")));
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
            }
        }
    }

    /// Drain background work (RAILGUN scan progress); call every UI tick.
    pub fn poll(&mut self) {
        #[cfg(feature = "railgun")]
        {
            self.shielded.poll();
            if let Some(p) = self.proving.as_mut() {
                p.poll();
            }
        }
    }

    /// Feed a background job result to the shield or unshield flow (if open).
    pub fn apply_job_result(&mut self, _result: crate::jobs::UiJobResult) {
        #[cfg(feature = "railgun")]
        {
            if let Some(flow) = self.shield.as_mut() {
                flow.apply_job_result(_result);
            } else if let Some(flow) = self.unshield.as_mut() {
                flow.apply_job_result(_result);
            }
        }
    }

    /// Next job the shield or unshield flow wants spawned (allowance → estimate → …).
    pub fn take_followup(&mut self) -> Option<crate::jobs::UiJob> {
        #[cfg(feature = "railgun")]
        {
            if let Some(flow) = self.shield.as_mut() {
                return flow.take_followup();
            }
            if let Some(flow) = self.unshield.as_mut() {
                return flow.take_followup();
            }
        }
        None
    }

    /// Open the read-only RAILGUN private balance panel and start background scan.
    #[cfg(feature = "railgun")]
    #[allow(clippy::needless_pass_by_ref_mut)]
    pub fn open_private(&mut self, wallet: &mut WalletState, handle: &Handle) {
        self.stage = Stage::Shielded;
        self.shielded.start(wallet, handle);
    }

    /// Address / URI on unbordered rows so copy/select stays clean.
    fn render_address(&self, frame: &mut Frame, area: Rect, wallet: &WalletState, net_name: &str) {
        let address = wallet
            .active_address()
            .ok()
            .map(|a| a.to_string())
            .unwrap_or_else(|| "(locked)".into());
        let stealth = wallet.stealth_uri().ok();

        let [head, addr_row, mid, uri_row, foot] = Layout::vertical([
            Constraint::Length(4),
            Constraint::Length(2),
            Constraint::Length(3),
            Constraint::Min(2),
            Constraint::Length(4),
        ])
        .areas(area);

        let head_inner = brand::render_faded_box(frame, head, Some(brand::fade_line(" Receive ")));
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(format!("Network: {net_name}")),
                Line::from("Public address (y copy) · stealth URI (u copy)"),
            ]),
            head_inner,
        );

        frame.render_widget(
            Paragraph::new(Line::from(brand::colored_address_spans(&address))),
            addr_row,
        );

        let mid_inner = brand::render_faded_box(frame, mid, None);
        frame.render_widget(
            Paragraph::new(Line::from("Stealth URI (one-time receive path):")),
            mid_inner,
        );

        let uri_line = match &stealth {
            Some(uri) => Line::from(Span::styled(uri.clone(), Style::default().fg(Color::Cyan))),
            None => Line::from("(unlock to show stealth URI)"),
        };
        frame.render_widget(Paragraph::new(uri_line).wrap(Wrap { trim: false }), uri_row);

        let keys = if cfg!(feature = "railgun") {
            "y address · u stealth URI · s scan notes · 0 private (RAILGUN) · Esc dashboard"
        } else {
            "y address · u stealth URI · s scan notes · Esc dashboard"
        };
        let mut foot_lines = vec![Line::from(keys)];
        if !self.status.is_empty() {
            foot_lines.push(Line::from(Span::styled(
                self.status.clone(),
                Style::default().fg(Color::Yellow),
            )));
        }
        let foot_inner = brand::render_faded_box(frame, foot, None);
        frame.render_widget(Paragraph::new(foot_lines), foot_inner);
    }

    fn notes_lines(&self, symbol: &str) -> Vec<Line<'static>> {
        let mut lines = vec![
            Line::from(format!("Stealth notes ({symbol})")),
            Line::from("↑↓ select   Enter sweep to public address   Esc back"),
            Line::from(""),
        ];
        if self.notes.is_empty() {
            lines.push(Line::from("No funded stealth notes found."));
        } else {
            for (i, note) in self.notes.iter().enumerate() {
                let mark = if i == self.selected { ">" } else { " " };
                lines.push(Line::from(format!(
                    "{mark} {}  {}",
                    note.balance_formatted, note.announcement.stealth_address
                )));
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

    pub fn allows_footer_shortcuts(&self) -> bool {
        // Every RAILGUN stage uses letters itself (panel keys, form fields).
        // The app asks this *after* handling the key, so a stage entered by
        // that key (`u`, `p`) must be listed too or the key also navigates.
        #[cfg(feature = "railgun")]
        if matches!(
            self.stage,
            Stage::Shielded | Stage::Shield | Stage::Unshield | Stage::ProvingFiles
        ) {
            return false;
        }
        true
    }

    pub fn handle_key(
        &mut self,
        key: KeyEvent,
        wallet: &mut WalletState,
        handle: &Handle,
        _events: &EventBus,
    ) -> KeyOutcome {
        match self.stage {
            Stage::Address => match key.code {
                KeyCode::Esc => KeyOutcome::Back,
                KeyCode::Char('s') => {
                    self.scan(wallet, handle);
                    KeyOutcome::Handled
                }
                #[cfg(feature = "railgun")]
                KeyCode::Char('0') => {
                    self.open_private(wallet, handle);
                    KeyOutcome::Handled
                }
                // `y` falls through to the global copy so it gets the address pulse.
                KeyCode::Char('u') | KeyCode::Char('U') => match wallet.stealth_uri() {
                    Ok(uri) => match clipboard::copy_text(&uri) {
                        Ok(()) => KeyOutcome::Flash("Stealth URI copied".into()),
                        Err(e) => KeyOutcome::Flash(e),
                    },
                    Err(e) => {
                        self.status = e.user_message();
                        KeyOutcome::Handled
                    }
                },
                _ => KeyOutcome::NotHandled,
            },
            Stage::Notes => match key.code {
                KeyCode::Esc => {
                    self.stage = Stage::Address;
                    KeyOutcome::Consumed
                }
                KeyCode::Up => {
                    self.selected = self.selected.saturating_sub(1);
                    KeyOutcome::Consumed
                }
                KeyCode::Down => {
                    if !self.notes.is_empty() {
                        self.selected = (self.selected + 1).min(self.notes.len() - 1);
                    }
                    KeyOutcome::Consumed
                }
                KeyCode::Enter => {
                    self.sweep(wallet, handle);
                    KeyOutcome::Consumed
                }
                _ => KeyOutcome::NotHandled,
            },
            #[cfg(feature = "railgun")]
            Stage::Shielded => match key.code {
                KeyCode::Esc => {
                    self.stage = Stage::Address;
                    KeyOutcome::Consumed
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    self.shielded.start(wallet, handle);
                    KeyOutcome::Consumed
                }
                KeyCode::Char('x') | KeyCode::Char('X') => {
                    self.shielded.stop();
                    KeyOutcome::Consumed
                }
                KeyCode::Char('f') | KeyCode::Char('F') => {
                    self.shielded.quick_sync(wallet, handle);
                    KeyOutcome::Consumed
                }
                KeyCode::Char('z') | KeyCode::Char('Z') => match self.shielded.receive_address() {
                    Some(addr) => match clipboard::copy_text(addr) {
                        Ok(()) => KeyOutcome::Flash("0zk address copied".into()),
                        Err(e) => KeyOutcome::Flash(e),
                    },
                    None => KeyOutcome::Flash("0zk receive address is testnet-only for now".into()),
                },
                KeyCode::Char('s') | KeyCode::Char('S') => {
                    let chain_id = wallet.networks().active().chain_id;
                    if vaughan_railgun::deployment::shield_enabled(chain_id) {
                        self.shield = Some(super::shield_flow::ShieldFlow::new());
                        self.stage = Stage::Shield;
                        KeyOutcome::Consumed
                    } else {
                        KeyOutcome::Flash("Shielding is Sepolia-only for now".into())
                    }
                }
                KeyCode::Char('u') | KeyCode::Char('U') => {
                    let chain_id = wallet.networks().active().chain_id;
                    if vaughan_railgun::deployment::shield_enabled(chain_id) {
                        self.unshield = Some(super::unshield_flow::UnshieldFlow::new());
                        self.stage = Stage::Unshield;
                        KeyOutcome::Consumed
                    } else {
                        KeyOutcome::Flash("Unshielding is Sepolia-only for now".into())
                    }
                }
                KeyCode::Char('p') | KeyCode::Char('P') => self.open_proving_files(wallet),
                _ => KeyOutcome::NotHandled,
            },
            #[cfg(feature = "railgun")]
            Stage::Shield | Stage::Unshield => self.flow_key(key, wallet, handle),
            #[cfg(feature = "railgun")]
            Stage::ProvingFiles => {
                use proving_files::Action;
                let Some(view) = self.proving.as_mut() else {
                    self.stage = Stage::Shielded;
                    return KeyOutcome::Consumed;
                };
                if view.handle_key(key.code, handle) == Action::Back {
                    if !view.is_downloading() {
                        self.proving = None;
                    }
                    self.stage = Stage::Shielded;
                }
                KeyOutcome::Consumed
            }
        }
    }

    /// Keys for the open shield or unshield flow. Leaving a "sent" screen
    /// hands the transaction to the Private panel, which waits for its
    /// confirmations and then rescans by itself.
    #[cfg(feature = "railgun")]
    fn flow_key(&mut self, key: KeyEvent, wallet: &mut WalletState, handle: &Handle) -> KeyOutcome {
        let (outcome, sent) = match (self.shield.as_mut(), self.unshield.as_mut()) {
            (Some(flow), _) if self.stage == Stage::Shield => (
                flow.handle_key(key, wallet, handle),
                flow.sent_hash().map(str::to_owned),
            ),
            (_, Some(flow)) if self.stage == Stage::Unshield => (
                flow.handle_key(key, wallet, handle),
                flow.sent_hash().map(str::to_owned),
            ),
            _ => {
                self.stage = Stage::Shielded;
                return KeyOutcome::Consumed;
            }
        };
        if !matches!(outcome, KeyOutcome::Back) {
            return outcome;
        }
        self.shield = None;
        self.unshield = None;
        self.stage = Stage::Shielded;
        if let Some(tx) = sent.and_then(|h| h.parse().ok()) {
            self.shielded.watch(wallet, handle, tx);
        }
        KeyOutcome::Consumed
    }

    /// Open the proving-file screen (spending chains only), reusing a running
    /// download's view so its progress shows.
    #[cfg(feature = "railgun")]
    fn open_proving_files(&mut self, wallet: &WalletState) -> KeyOutcome {
        let chain_id = wallet.networks().active().chain_id;
        if !vaughan_railgun::deployment::shield_enabled(chain_id) {
            return KeyOutcome::Flash("Proving files are only needed on Sepolia for now".into());
        }
        if !self.proving.as_ref().is_some_and(|p| p.is_downloading()) {
            let Some(profile_dir) = wallet.path().parent() else {
                return KeyOutcome::Flash("No profile directory for proving files".into());
            };
            match proving_files::ProvingFilesView::open(profile_dir) {
                Ok(view) => self.proving = Some(view),
                Err(e) => return KeyOutcome::Flash(e),
            }
        }
        self.stage = Stage::ProvingFiles;
        KeyOutcome::Consumed
    }

    fn scan(&mut self, wallet: &WalletState, handle: &Handle) {
        self.status = "Scanning announcer logs…".into();
        match handle.block_on(wallet.scan_stealth_notes()) {
            Ok(notes) => {
                self.notes = notes;
                self.selected = 0;
                self.stage = Stage::Notes;
                self.status = if self.notes.is_empty() {
                    "No funded notes.".into()
                } else {
                    format!("{} note(s)", self.notes.len())
                };
            }
            Err(e) => self.status = e.user_message(),
        }
    }

    fn sweep(&mut self, wallet: &WalletState, handle: &Handle) {
        let Some(note) = self.notes.get(self.selected).cloned() else {
            self.status = "No note selected.".into();
            return;
        };
        // Capture the privacy link note: the sweep destination is the active
        // public account, which ties the stealth address to it on-chain. Shown
        // alongside the result so it is not missed.
        let linkage = wallet.stealth_sweep_linkage_warning();
        match handle.block_on(wallet.sweep_stealth_note(&note)) {
            Ok(hash) => {
                self.status = match linkage {
                    Some(w) => format!("Swept: {hash}. Note: {w}"),
                    None => format!("Swept to public address: {hash}"),
                };
                self.scan(wallet, handle);
            }
            Err(e) => self.status = e.user_message(),
        }
    }
}

#[cfg(all(test, feature = "railgun"))]
mod tests {
    use super::*;

    fn private_panel(network: &str) -> (tempfile::TempDir, WalletState, ReceiveView) {
        let dir = tempfile::tempdir().unwrap();
        let mut wallet = WalletState::load(dir.path().join("w.json")).unwrap();
        wallet.set_active_network(network).unwrap();
        let view = ReceiveView {
            stage: Stage::Shielded,
            ..ReceiveView::default()
        };
        (dir, wallet, view)
    }

    fn press(
        view: &mut ReceiveView,
        wallet: &mut WalletState,
        rt: &tokio::runtime::Runtime,
        code: KeyCode,
    ) -> KeyOutcome {
        view.handle_key(KeyEvent::from(code), wallet, rt.handle(), &EventBus::new())
    }

    #[test]
    fn p_opens_proving_files_without_downloading_and_esc_drops_it() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (dir, mut wallet, mut view) = private_panel("sepolia");
        assert!(matches!(
            press(&mut view, &mut wallet, &rt, KeyCode::Char('p')),
            KeyOutcome::Consumed
        ));
        assert!(view.stage == Stage::ProvingFiles);
        let p = view.proving.as_ref().expect("view opened");
        assert!(!p.is_downloading());
        // Opening created the private cache dir but fetched no files.
        let artifacts = dir.path().join("railgun/prover_cache/artifacts");
        assert!(!artifacts.exists() || artifacts.read_dir().unwrap().next().is_none());

        press(&mut view, &mut wallet, &rt, KeyCode::Esc);
        assert!(view.stage == Stage::Shielded);
        assert!(view.proving.is_none());
    }

    #[test]
    fn p_is_refused_where_spending_is_off() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_dir, mut wallet, mut view) = private_panel("pulsechain");
        let out = press(&mut view, &mut wallet, &rt, KeyCode::Char('p'));
        assert!(matches!(out, KeyOutcome::Flash(m) if m.contains("Sepolia")));
        assert!(view.proving.is_none());
        assert!(view.stage == Stage::Shielded);
    }

    /// The app runs a key as a footer shortcut too when the view allows them
    /// *after* handling it. Keys that open a RAILGUN stage, and letters typed
    /// inside one, must not also navigate (`p` → LP, `u` → HEX).
    #[test]
    fn railgun_stages_keep_their_letters_from_footer_shortcuts() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_dir, mut wallet, mut view) = private_panel("sepolia");
        assert!(!view.allows_footer_shortcuts());
        for (open, stage) in [('p', Stage::ProvingFiles), ('u', Stage::Unshield)] {
            press(&mut view, &mut wallet, &rt, KeyCode::Char(open));
            assert!(view.stage == stage, "{open}");
            assert!(!view.allows_footer_shortcuts(), "{open}");
            // Typing into the stage stays in it.
            press(&mut view, &mut wallet, &rt, KeyCode::Char('a'));
            assert!(!view.allows_footer_shortcuts(), "{open} then a");
            press(&mut view, &mut wallet, &rt, KeyCode::Esc);
            if view.stage != Stage::Shielded {
                press(&mut view, &mut wallet, &rt, KeyCode::Esc);
            }
            assert!(view.stage == Stage::Shielded, "{open} esc");
        }
        // The plain Receive screen still allows them.
        press(&mut view, &mut wallet, &rt, KeyCode::Esc);
        assert!(view.stage == Stage::Address);
        assert!(view.allows_footer_shortcuts());
    }
}
