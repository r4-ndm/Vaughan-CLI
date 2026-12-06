//! The chrome strip under the wallet address, shown on every unlocked screen:
//! a running agent transaction's progress line, then the current toast or
//! summary table (green for success, red for a failure that waits for Enter).
//!
//! Moved out of `views/mod.rs` (at its size budget) when the progress line was
//! added: an MCP approval no longer freezes the screen, so the user can be on any
//! screen while it runs and must still see that it is running and how it ended.

use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::app::App;
use crate::jobs::spinner_frame;
use crate::views::approve::verify_table_compact_lines;

/// Draw the progress line (if a job runs) and the toast / table (if any).
pub(super) fn render_chrome_flash(frame: &mut Frame, area: Rect, app: &App) {
    let chrome = app.chrome();
    let mut lines: Vec<Line> = Vec::new();
    if let Some(progress) = app.mcp_progress_line() {
        lines.push(Line::from(Span::styled(
            format!("{} {progress}", spinner_frame(app.tick())),
            Style::default().fg(Color::Yellow),
        )));
    }
    let tone = if chrome.flash_error {
        Color::Red
    } else {
        Color::Green
    };
    let heading = chrome.flash_title.as_deref().or(chrome.flash.as_deref());
    if let Some(text) = heading {
        lines.push(Line::from(Span::styled(
            text.to_string(),
            Style::default().fg(tone).add_modifier(Modifier::BOLD),
        )));
    }
    if let Some(rows) = &chrome.flash_table {
        for line in verify_table_compact_lines(rows, area.width.saturating_sub(2)) {
            lines.push(line.style(Style::default().fg(tone)));
        }
    }
    if chrome.flash_dismiss_on_enter && (chrome.flash_table.is_some() || heading.is_some()) {
        lines.push(Line::from(Span::styled(
            "Enter — OK",
            Style::default().fg(Color::DarkGray),
        )));
    }
    if lines.is_empty() {
        return;
    }
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
}
