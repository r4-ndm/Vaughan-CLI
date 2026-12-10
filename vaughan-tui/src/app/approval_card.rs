//! Keep the F1–F3 chrome strip honest around an approval card.
//!
//! An F3 wallet that is only *previewed* (↑/↓ without Enter) is not the active
//! wallet, yet the strip shows it. When a sign request arrived during such a
//! preview, the strip named one wallet while another would sign; with hidden
//! (passphrase) wallets the user typed the previewed wallet's passphrase, the
//! device opened that wallet, and the sign was refused (Hyperliquid Enable
//! Trading, 2026-12-10). So opening a card abandons any preview, and the strip
//! is frozen while the card is up — changing wallet or network there would
//! change what signs after the user reviewed it.
//!
//! Split out of `app.rs`, which is at its size budget.

use crossterm::event::KeyEvent;

use super::{App, Screen};
use crate::jobs::ChromeFocus;

impl App {
    /// Call before opening any approval card.
    ///
    /// Abandons an uncommitted F1–F3 preview (as Esc would) so the strip shows
    /// the wallet and network that will sign, then records where to return
    /// once the card closes.
    pub(super) fn prepare_approval_card(&mut self) {
        if self.chrome.focus != ChromeFocus::None || self.f3_rename.is_some() {
            let was_account = self.chrome.focus == ChromeFocus::Account;
            self.cancel_chrome_focus();
            if was_account {
                // Restore F2 to the committed (active) wallet, as Esc does.
                self.sync_f2_to_displayed();
            }
        }
        self.approve_return = self.approve_return_screen();
    }

    /// Show the result of a hardware sign (dApp or console).
    ///
    /// Failures go in the red box that stays until Enter, wrapped over several
    /// rows — the wrong-passphrase explanation is too long for one flash line.
    pub(super) fn show_hw_sign_outcome(&mut self, outcome: Option<Result<String, String>>) {
        match outcome {
            Some(Ok(notice)) => self.set_flash(notice),
            Some(Err(reason)) => self.set_error_flash("Signing failed", reason_rows(&reason)),
            None => {}
        }
    }

    /// Route `key` to the F1–F3 strip; true if it was consumed.
    ///
    /// Off while locked and while an approval card is up (see module docs).
    pub(super) fn try_chrome_hotkey(&mut self, key: KeyEvent) -> bool {
        self.screen() != Screen::Approve
            && self.wallet().is_unlocked()
            && self.handle_chrome_hotkey(key)
    }
}

/// Characters per row in the failure box; fits an 80-column terminal.
const REASON_ROW_CHARS: usize = 56;

/// `reason` word-wrapped into flash-table rows (each row is cut to one line).
fn reason_rows(reason: &str) -> Vec<(String, String)> {
    let mut lines: Vec<String> = Vec::new();
    for word in reason.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= REASON_ROW_CHARS => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| (if i == 0 { "Reason" } else { "" }.to_string(), line))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_rows_wrap_without_losing_words() {
        let reason = "The device opened \"perp-Px-hyper\" (0xFE47…Fd63) but \"T1-PX-ETHW\" \
                      (0x2825…2596) is selected. Enter T1-PX-ETHW's passphrase, or select \
                      perp-Px-hyper (F3, Enter) and reload the site.";
        let rows = reason_rows(reason);
        assert!(rows.len() > 1);
        assert_eq!(rows[0].0, "Reason");
        assert!(rows[1..].iter().all(|(label, _)| label.is_empty()));
        assert!(rows
            .iter()
            .all(|(_, v)| v.chars().count() <= REASON_ROW_CHARS));
        let joined: Vec<&str> = rows.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(
            joined.join(" "),
            reason.split_whitespace().collect::<Vec<_>>().join(" ")
        );
    }

    #[test]
    fn reason_rows_empty_reason_is_empty() {
        assert!(reason_rows("").is_empty());
    }
}
