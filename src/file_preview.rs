//! Bounded, read-only preview of the selected project file.
use crate::{document::Document, syntax::SyntaxEngine};
use crossterm::style::SetForegroundColor;
use std::{fmt::Write, fs, io::Read, path::Path};
use unicode_width::UnicodeWidthChar;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::PathBuf;

const LIMIT: usize = 2 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;

fn read(path: &Path, buffer: Option<&Document>) -> Result<(Vec<String>, bool), &'static str> {
    let mut bytes = Vec::new();
    if let Some(doc) = buffer {
        for (i, line) in doc.lines.iter().enumerate() {
            if i > 0 {
                bytes.push(b'\n');
            }
            for c in line {
                bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                if bytes.len() > LIMIT {
                    break;
                }
            }
            if bytes.len() > LIMIT {
                break;
            }
        }
    } else {
        fs::File::open(path)
            .and_then(|f| f.take((LIMIT + 1) as u64).read_to_end(&mut bytes))
            .map_err(|_| "Cannot read file")?;
    }
    if bytes.contains(&0) {
        return Err("Binary file");
    }
    if bytes.is_empty() {
        return Err("Empty file");
    }
    let truncated = bytes.len() > LIMIT;
    bytes.truncate(LIMIT);
    let text = String::from_utf8_lossy(&bytes);
    let mut iter = text.lines();
    let lines = iter.by_ref().take(MAX_ROWS).map(String::from).collect();
    Ok((lines, truncated || iter.next().is_some()))
}

#[derive(Default)]
pub struct Preview {
    pub path: PathBuf,
    lines: Vec<String>,
    pub rendered: Vec<String>,
    pub top: usize,
    pub row: usize,
    pub focused: bool,
    pub searching: bool,
    pub query: String,
    pub truncated: bool,
    matches: Vec<usize>,
    height: usize,
    pub moved: bool,
}
impl Preview {
    pub fn load(root: &Path, name: &str, buffer: Option<&Document>, height: usize) -> Self {
        let path = root.join(name);
        let mut p = Self {
            path,
            height,
            ..Self::default()
        };
        let result = match (root.canonicalize(), p.path.canonicalize()) {
            (Ok(base), Ok(path)) if path.starts_with(&base) && path.is_file() => {
                read(&path, buffer)
            }
            _ => Err("Preview unavailable"),
        };
        match result {
            Ok((lines, truncated)) => {
                p.lines = lines;
                p.truncated = truncated;
            }
            Err(msg) => p.rendered.push(msg.into()),
        }
        p
    }

    pub fn refresh(&mut self, width: usize) {
        if self.lines.is_empty() {
            return;
        }
        // Center jumps to a remote match, but keep single-line scrolling stable.
        let top = if self.row > self.top + self.height || self.row + 1 < self.top {
            self.row
                .saturating_sub(self.height / 2)
                .min(self.lines.len().saturating_sub(self.height))
        } else {
            self.top
                .min(self.row)
                .max((self.row + 1).saturating_sub(self.height))
        };
        if self.top != top || self.rendered.is_empty() {
            self.top = top;
            let end = (top + self.height).min(self.lines.len());
            let digits = self.lines.len().to_string().len();
            self.rendered = highlight(
                &self.path,
                &self.lines[top..end],
                width.saturating_sub(digits + 2),
            );
            for (i, text) in self.rendered.iter_mut().enumerate() {
                *text = format!("{:>digits$}  {text}", top + i + 1);
            }
        }
    }
    fn find(&mut self) {
        self.matches.clear();
        if self.query.is_empty() {
            return;
        }
        let query = self.query.to_lowercase();
        for (i, line) in self.lines.iter().enumerate() {
            if line.to_lowercase().contains(&query) {
                self.matches.push(i);
            }
        }
        if let Some(&row) = self.matches.first() {
            self.row = row;
            self.moved = true;
        }
    }
    fn next(&mut self, back: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        let i = if back {
            self.matches.partition_point(|&r| r < self.row) + n - 1
        } else {
            self.matches.partition_point(|&r| r <= self.row)
        };
        self.row = self.matches[i % n];
        self.moved = true;
    }
    pub fn status(&self) -> String {
        let pos = self.matches.binary_search(&self.row).map_or(0, |i| i + 1);
        format!("{pos}/{}", self.matches.len())
    }
    pub fn paste(&mut self, text: &str) -> bool {
        if !self.focused {
            return false;
        }
        self.searching = true;
        self.query.extend(
            text.chars()
                .take(128usize.saturating_sub(self.query.chars().count())),
        );
        self.find();
        true
    }
    pub fn key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if self.lines.is_empty() {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == Char('f') {
            self.focused = true;
            self.moved = true;
            self.searching = true;
            self.query.clear();
            self.matches.clear();
            return true;
        }
        if !self.focused && !matches!(key.code, Right | PageUp | PageDown) {
            return false;
        }
        if ctrl && matches!(key.code, Char('s' | 'v')) || key.code == Enter {
            return self.searching && !self.query.is_empty() && self.matches.is_empty();
        }
        self.focused = true;
        self.moved = true;
        let last = self.lines.len() - 1;
        match key.code {
            Esc if self.searching => self.searching = false,
            Left | Esc | BackTab => {
                self.focused = false;
                self.searching = false;
            }
            Right => (),
            PageUp => self.row = self.row.saturating_sub(self.height - 1),
            PageDown => self.row = (self.row + self.height - 1).min(last),
            Up | Down if self.searching && !self.query.is_empty() => self.next(key.code == Up),
            Up => self.row = self.row.saturating_sub(1),
            Down => self.row = (self.row + 1).min(last),
            Home => self.row = 0,
            End => self.row = last,
            Char('u') if ctrl => {
                self.query.clear();
                self.find();
            }
            Char(_) if ctrl => (),
            Backspace if self.searching => {
                self.query.pop();
                self.find();
            }
            Char(c) if self.searching => return self.paste(&c.to_string()),
            Char('/') => {
                self.searching = true;
                self.query.clear();
                self.matches.clear();
            }
            Char('j') => self.row = (self.row + 1).min(last),
            Char('k') => self.row = self.row.saturating_sub(1),
            Char('n' | 'N') => self.next(key.code == Char('N')),
            _ => (),
        }
        true
    }
}

fn highlight(path: &Path, lines: &[String], width: usize) -> Vec<String> {
    let text = lines
        .iter()
        .map(|line| {
            let mut cells = 0;
            let mut s = String::new();
            for ch in line.chars().take(512) {
                if ch == '\t' {
                    let n = 4 - cells % 4;
                    if cells + n > width {
                        break;
                    }
                    s.push_str(&" ".repeat(n));
                    cells += n;
                } else if !ch.is_control() {
                    cells += ch.width().unwrap_or(0);
                    if cells > width {
                        break;
                    }
                    s.push(ch);
                }
            }
            s
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut doc = Document::from_text(&text);
    doc.path = Some(path.to_owned());
    let mut syntax = SyntaxEngine::new(&doc);
    doc.lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let mut row = String::new();
            let mut pos = 0;
            for span in syntax.spans(&doc, i).unwrap_or_default() {
                row.extend(&line[pos..span.start]);
                let _ = write!(row, "{}", SetForegroundColor(span.foreground));
                row.extend(&line[span.start..span.end]);
                pos = span.end;
            }
            row.extend(&line[pos..]);
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_switches_with_selection_without_opening_a_buffer() {
        use crate::finder_ui::{file_cursor, Cache};
        use crate::plugins::FinderView;
        let root = std::env::temp_dir().join(format!("vimacs-preview-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.lua"), "local sample = 42\n\x1b[2J").unwrap();
        fs::write(root.join("b.bin"), b"abc\0binary").unwrap();
        let mut view = FinderView {
            query: "".into(),
            matches: vec!["a.lua".into(), "b.bin".into()],
            selected: 1,
            total_matches: 2,
            scanned: 2,
        };
        let rect = crate::popups::Settings::default()
            .finder_rect(120, 30)
            .unwrap();
        let mut cache = Cache::default();
        cache.set_rect(Some(rect));
        let mut paint = |v: &FinderView| {
            let mut out = Vec::new();
            cache
                .paint_files(&mut out, rect, v, &root, true, None)
                .unwrap();
            String::from_utf8(out).unwrap()
        };
        let frame = paint(&view);
        assert!(
            frame.contains("File Preview")
                && frame.contains("Search files")
                && frame.contains("sample")
        );
        assert!(!frame.contains("\x1b[2J"));
        assert_eq!(file_cursor(rect, &view).1, rect.y + rect.height as u16 - 2);
        assert!(paint(&view).is_empty());
        view.selected = 2;
        assert!(paint(&view).contains("Binary file"));
        fs::remove_dir_all(root).unwrap();
    }
}
