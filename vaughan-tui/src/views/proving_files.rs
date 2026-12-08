//! RAILGUN proving files: the download consent screen and prefetch progress
//! (opt-in `railgun` feature).
//!
//! Spending shielded funds needs circuit files fetched from public IPFS
//! gateways. Nothing downloads until the user reads who sees the request and
//! presses Enter here; consent is per download and never remembered. The files
//! are hash-checked against the pinned railgun-rust rev and written atomically,
//! so leaving this screen mid-download is safe: the background thread finishes
//! (or fails) on its own, and `p` reopens the progress.
//! Policy: `docs/decisions/railgun-go-no-go.md` → "Proving files".

use std::path::Path;
use std::sync::mpsc;

use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};
use tokio::runtime::Handle;
use vaughan_railgun::proving::{gateway_hosts, ProofFiles, PREFETCH_SIZES};

/// Approximate download size of [`PREFETCH_SIZES`], for the consent text.
const PREFETCH_MB: u32 = 30;

enum Msg {
    Progress(usize, usize),
    Done(Result<(), String>),
}

enum Stage {
    /// Consent screen (or "nothing to download" when every prefetch size is on disk).
    Confirm,
    Downloading {
        done: usize,
        total: usize,
    },
    Done(Result<(), String>),
}

/// What a key press did on this screen.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Stay on this screen.
    Stay,
    /// Return to the Private panel.
    Back,
}

/// Consent + prefetch screen for RAILGUN proving files.
pub struct ProvingFilesView {
    files: ProofFiles,
    missing: Vec<(usize, usize)>,
    stage: Stage,
    rx: Option<mpsc::Receiver<Msg>>,
}

impl ProvingFilesView {
    /// Open the screen for files under `profile_dir`. Touches no network.
    ///
    /// # Errors
    /// When the private cache directory can't be created (message for the UI).
    pub fn open(profile_dir: &Path) -> Result<Self, String> {
        let files = ProofFiles::offline(profile_dir).map_err(|e| e.user_message())?;
        let missing = files.missing_prefetch();
        Ok(Self {
            files,
            missing,
            stage: Stage::Confirm,
            rx: None,
        })
    }

    /// True while the background download runs.
    #[must_use]
    pub fn is_downloading(&self) -> bool {
        self.rx.is_some()
    }

    /// Drain progress from the background download (call every UI tick).
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let mut finished = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::Progress(done, total) => self.stage = Stage::Downloading { done, total },
                Msg::Done(result) => {
                    self.stage = Stage::Done(result);
                    finished = true;
                }
            }
        }
        if finished {
            self.rx = None;
            self.missing = self.files.missing_prefetch();
        }
    }

    /// Enter starts the download (the user's consent); Esc goes back.
    pub fn handle_key(&mut self, code: crossterm::event::KeyCode, handle: &Handle) -> Action {
        use crossterm::event::KeyCode;
        match code {
            KeyCode::Esc => Action::Back,
            KeyCode::Enter if matches!(self.stage, Stage::Confirm) && !self.missing.is_empty() => {
                self.start(handle);
                Action::Stay
            }
            KeyCode::Enter if matches!(self.stage, Stage::Done(_)) => Action::Back,
            _ => Action::Stay,
        }
    }

    fn start(&mut self, handle: &Handle) {
        // The only place consent is granted: after Enter on the confirm screen.
        let files = self.files.clone().with_download_consent();
        let (tx, rx) = mpsc::channel();
        let total = self.missing.len();
        self.stage = Stage::Downloading { done: 0, total };
        self.rx = Some(rx);
        let handle = handle.clone();
        std::thread::spawn(move || {
            let result = handle.block_on(files.prefetch(|done, total| {
                let _ = tx.send(Msg::Progress(done, total));
            }));
            let _ = tx.send(Msg::Done(result.map_err(|e| e.user_message())));
        });
    }

    pub fn lines(&self) -> Vec<Line<'static>> {
        let dim = Style::default().fg(Color::DarkGray);
        let have = PREFETCH_SIZES.len() - self.missing.len();
        let mut lines = vec![
            Line::from("RAILGUN proving files"),
            Line::from(""),
            Line::from(format!(
                "Common sizes on disk: {have} of {} (unshields spending 1–3 notes).",
                PREFETCH_SIZES.len()
            )),
            Line::from(""),
        ];
        match &self.stage {
            Stage::Confirm if self.missing.is_empty() => {
                lines.push(Line::from(
                    "Nothing to download. Larger spends fetch their file when needed, \
                     after asking you.",
                ));
                lines.push(Line::from(""));
                lines.push(Line::from("Esc back"));
            }
            Stage::Confirm => {
                lines.push(Line::from(format!(
                    "Download {} file set(s), about {PREFETCH_MB} MB, from public IPFS gateways:",
                    self.missing.len()
                )));
                for host in gateway_hosts() {
                    lines.push(Line::from(format!("  {host}")));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(
                    "They see your IP address, the time, and which circuit sizes you fetch. \
                     They can't change the files: each is checked against a hash built into \
                     Vaughan.",
                ));
                lines.push(Line::from(Span::styled(
                    "Fetching now, ahead of time, means a later unshield doesn't trigger a \
                     download at the moment you spend.",
                    dim,
                )));
                lines.push(Line::from(""));
                lines.push(Line::from("Enter download · Esc cancel"));
            }
            Stage::Downloading { done, total } => {
                lines.push(Line::from(format!(
                    "Downloading and checking… {done} of {total}"
                )));
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Esc goes back; the download keeps going and p shows it again.",
                    dim,
                )));
            }
            Stage::Done(Ok(())) => {
                lines.push(Line::from("Done: files downloaded and hash-checked."));
                lines.push(Line::from(""));
                lines.push(Line::from("Enter/Esc back"));
            }
            Stage::Done(Err(e)) => {
                lines.push(Line::from(Span::styled(
                    format!("Download failed: {e}"),
                    Style::default().fg(Color::Yellow),
                )));
                lines.push(Line::from(
                    "Files that finished are kept; p tries the rest again.",
                ));
                lines.push(Line::from(""));
                lines.push(Line::from("Enter/Esc back"));
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyCode;

    fn text(v: &ProvingFilesView) -> String {
        v.lines()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn confirm_names_gateways_and_what_they_see() {
        let dir = tempfile::tempdir().unwrap();
        let v = ProvingFilesView::open(dir.path()).unwrap();
        let t = text(&v);
        assert!(t.contains("0 of 6"), "{t}");
        assert!(t.contains("ipfs.io"), "{t}");
        assert!(t.contains("IP address"), "{t}");
        assert!(t.contains("Enter download"), "{t}");
        assert!(!v.is_downloading());
    }

    #[test]
    fn esc_on_confirm_downloads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut v = ProvingFilesView::open(dir.path()).unwrap();
        assert_eq!(v.handle_key(KeyCode::Esc, rt.handle()), Action::Back);
        assert!(!v.is_downloading());
        // Other keys don't start it either.
        assert_eq!(v.handle_key(KeyCode::Char('y'), rt.handle()), Action::Stay);
        assert!(!v.is_downloading());
    }

    #[test]
    fn failure_message_reaches_the_screen() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = ProvingFilesView::open(dir.path()).unwrap();
        let (tx, rx) = mpsc::channel();
        v.rx = Some(rx);
        tx.send(Msg::Progress(1, 6)).unwrap();
        v.poll();
        assert!(text(&v).contains("1 of 6"));
        tx.send(Msg::Done(Err("gateway timeout".into()))).unwrap();
        v.poll();
        assert!(!v.is_downloading());
        assert!(text(&v).contains("Download failed: gateway timeout"));
    }
}
