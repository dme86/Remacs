//! Bounded, read-only preview of the selected project file.
use crate::{document::Document, syntax::SyntaxEngine};
use crossterm::style::SetForegroundColor;
use std::{fmt::Write, fs, io::Read, path::Path};
use unicode_width::UnicodeWidthChar;

pub fn lines(root: &Path, name: &str, width: usize, height: usize) -> Vec<String> {
    let Some(path) = root
        .join(name)
        .canonicalize()
        .ok()
        .filter(|p| root.canonicalize().is_ok_and(|base| p.starts_with(base)) && p.is_file())
    else {
        return vec!["Preview unavailable".into()];
    };
    let mut bytes = Vec::new();
    if fs::File::open(&path)
        .and_then(|f| f.take(65536).read_to_end(&mut bytes))
        .is_err()
    {
        return vec!["Cannot read file".into()];
    }
    if bytes.contains(&0) {
        return vec!["Binary file".into()];
    }
    if bytes.is_empty() {
        return vec!["Empty file".into()];
    }
    let text = String::from_utf8_lossy(&bytes)
        .lines()
        .take(height)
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
    doc.path = Some(path);
    let mut syntax = SyntaxEngine::new(&doc);
    doc.lines
        .iter()
        .take(height)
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
            cache.paint_files(&mut out, rect, v, &root, true).unwrap();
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
