//! Diagnostics stay attached to the server's synchronized document snapshot.
use super::*;
use lsp::Diagnostic;

pub(super) fn gutter(items: &[Diagnostic], row: usize, number: &mut String) -> Option<Color> {
    if number.is_empty() {
        return None;
    }
    let first = items.partition_point(|d| d.row < row);
    let level = items[first..]
        .iter()
        .take_while(|d| d.row == row)
        .map(|d| d.level)
        .min_by_key(|c| match c {
            'E' => 0,
            'W' => 1,
            'I' => 2,
            _ => 3,
        })?;
    number.pop();
    number.pop();
    number.push(level);
    number.push(' ');
    Some(match level {
        'E' => Color::Red,
        'W' => Color::Yellow,
        'I' => Color::Cyan,
        _ => Color::DarkCyan,
    })
}

pub(super) fn summary(items: &[Diagnostic]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut text = String::new();
    for level in ['E', 'W', 'I', 'H'] {
        let count = items.iter().filter(|d| d.level == level).count();
        if count > 0 {
            text.push_str(&format!(" {level}{count}"));
        }
    }
    text
}

impl Editor {
    pub(super) fn diagnostic_action(&mut self, name: &str) {
        let items = self.lsp.diagnostics(&self.doc);
        if items.is_empty() {
            self.message = "No diagnostics for this buffer".into();
            return;
        }
        let here = (self.doc.row, self.doc.col);
        let index = match name {
            "diagnostics" => {
                self.buffer_picker = Some(BufferPicker {
                    diagnostics: true,
                    ..Default::default()
                });
                return;
            }
            "diagnostic_next" => items.partition_point(|d| (d.row, d.col) <= here) % items.len(),
            "diagnostic_previous" => items
                .partition_point(|d| (d.row, d.col) < here)
                .checked_sub(1)
                .unwrap_or(items.len() - 1),
            _ => {
                let messages: Vec<_> = items
                    .iter()
                    .filter(|d| d.row == here.0)
                    .map(Diagnostic::label)
                    .collect();
                if messages.is_empty() {
                    self.message = "No diagnostics on this line".into();
                } else {
                    self.hover_popup = Some(messages.join("\n"));
                }
                return;
            }
        };
        self.jump_diagnostic(index);
    }

    pub(super) fn jump_diagnostic(&mut self, index: usize) {
        let Some(d) = self.lsp.diagnostics(&self.doc).get(index) else {
            return;
        };
        let (row, col) = (d.row, d.col);
        self.message = d.label();
        if (row, col) != (self.doc.row, self.doc.col) {
            self.record_current_jump();
            self.doc.row = row;
            self.doc.col = col;
        }
    }
}
