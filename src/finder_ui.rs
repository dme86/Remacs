//! A visible, centered fuzzy-file dialog that overlays the editor.
//! The Lua tree owns query/ranking; this module draws only the small popup,
//! avoiding full-screen redraws while typing or moving between results.
use std::io::{self, Write};

use crossterm::{
    cursor::MoveTo,
    queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::plugins::FinderView;

const BG: Color = Color::Rgb {
    r: 34,
    g: 35,
    b: 44,
};
const INPUT_BG: Color = Color::Rgb {
    r: 49,
    g: 46,
    b: 64,
};
const HIGHLIGHT_BG: Color = Color::Rgb {
    r: 77,
    g: 65,
    b: 99,
};
const BORDER_FG: Color = Color::Rgb {
    r: 153,
    g: 139,
    b: 183,
};
const TEXT_FG: Color = Color::Rgb {
    r: 220,
    g: 221,
    b: 231,
};
const MUTED_FG: Color = Color::Rgb {
    r: 155,
    g: 160,
    b: 177,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: usize,
    pub height: usize,
}

pub fn rect_for(cols: u16, editor_rows: usize) -> Option<Rect> {
    let cols = cols as usize;
    if cols < 22 || editor_rows < 7 {
        return None;
    }
    let width = (cols * 3 / 4).clamp(42, 100).min(cols);
    let height = (editor_rows * 2 / 3).clamp(8, 24).min(editor_rows);
    Some(Rect {
        x: ((cols - width) / 2) as u16,
        y: ((editor_rows - height) / 2) as u16,
        width,
        height,
    })
}

fn pad(text: &str, width: usize) -> String {
    let mut result = String::new();
    let mut cells = 0;
    for ch in text.chars() {
        let size = UnicodeWidthChar::width(ch).unwrap_or(0);
        if cells + size > width {
            break;
        }
        result.push(ch);
        cells += size;
    }
    result.extend(std::iter::repeat_n(' ', width.saturating_sub(cells)));
    result
}

/// Shared catalog layout. Measure the unfiltered catalog so typing a query
/// never moves the remaining rows sideways.
pub(super) struct Columns {
    name: usize,
    group: usize,
    action: usize,
}

impl Columns {
    pub fn new<'a>(popup: usize, catalog: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        // Two borders, selection prefix and one cell of right padding.
        let width = popup.saturating_sub(7);
        let (name, group) = catalog.fold((0, 0), |(n, g), (a, b)| {
            (n.max(a.width()), g.max(b.width()))
        });
        let name = name.min(
            (width / 3)
                .clamp(5, 26)
                .max(width.saturating_sub(15).min(13)),
        );
        let rest = width.saturating_sub(name + 3);
        // Keep the command or installation state visible before metadata.
        let group = group.min(rest.saturating_sub(15));
        let group = if rest < 22 { 0 } else { group };
        let action = rest.saturating_sub(if group == 0 { 0 } else { group + 3 });
        Self {
            name,
            group,
            action,
        }
    }

    pub fn row(&self, name: &str, group: &str, action: &str, detail: &str) -> String {
        fn cell(text: &str, width: usize) -> String {
            let clean: String = text.chars().filter(|c| !c.is_control()).collect();
            if width > 0 && clean.width() > width {
                format!("{}…", pad(&clean, width - 1))
            } else {
                pad(&clean, width)
            }
        }
        let mut row = cell(name, self.name);
        if self.group > 0 {
            row.push_str("   ");
            row.push_str(&cell(group, self.group));
        }
        row.push_str("   ");
        let span = if self.action >= 40 { 17 } else { 12 };
        if !detail.is_empty() && action.width() <= span && self.action >= span + 3 + detail.width()
        {
            row.push_str(&cell(action, span));
            row.push_str("   ");
            row.push_str(&cell(detail, detail.width()));
        } else {
            row.push_str(&cell(action, self.action));
        }
        row.truncate(row.trim_end().len());

        row
    }
}

// Keep the newest portion of long searches visible near the input cursor.
fn trailing_query(query: &str, cells: usize) -> String {
    let mut current = 0usize;
    let mut chars = Vec::new();
    for ch in query.chars().rev() {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if current + width > cells {
            break;
        }
        chars.push(ch);
        current += width;
    }
    chars.iter().rev().collect()
}

pub(super) fn file_split(rect: Rect) -> Option<usize> {
    (rect.width >= 72 && rect.height >= 10).then_some(rect.width * 52 / 100)
}
pub fn file_cursor(rect: Rect, finder: &FinderView) -> (u16, u16) {
    let Some(left) = file_split(rect) else {
        return search_cursor(rect, &finder.query);
    };
    let width = left - 7 - format!(" {} / {} ", finder.total_matches, finder.scanned).len();
    (
        rect.x + 5 + trailing_query(&finder.query, width).width() as u16,
        rect.y + rect.height as u16 - 2,
    )
}

pub fn search_cursor(rect: Rect, query: &str) -> (u16, u16) {
    let visible = trailing_query(query, rect.width.saturating_sub(7));
    let x = rect.x as usize + 5 + UnicodeWidthStr::width(visible.as_str());
    ((x.min(rect.x as usize + rect.width - 2)) as u16, rect.y + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Tools(&'static str, bool),
    Manual(bool),
    Files,
    Buffers,
    Diagnostics,
    Hover,
    Mason,
    Plugins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Border,
    Input,
    Normal,
    Selected,
    Footer,
}

#[derive(Default)]
pub struct Cache {
    pub(super) preview: Option<crate::file_preview::Preview>,
    rect: Option<Rect>,
    painted: Vec<Option<(String, Style)>>,
}

impl Cache {
    /// When the dialog disappears or changes geometry, return its old area so
    /// the ordinary editor/sidebar caches can repaint the cells underneath.
    pub fn set_rect(&mut self, next: Option<Rect>) -> Option<Rect> {
        if self.rect == next {
            return None;
        }
        let previous = self.rect;
        self.rect = next;
        self.painted.clear();
        self.preview = None;
        previous
    }

    /// A lower layer repainted part of the popup. Invalidate only the
    /// intersecting popup row so the overlay is composited on top again.
    /// Without this, the file tree can overwrite the left edge of cached
    /// popup rows while typing (notably where the panes overlap).
    pub fn invalidate_underpaint(&mut self, x: usize, y: usize, width: usize) {
        if width == 0 {
            return;
        }
        let Some(rect) = self.rect else {
            return;
        };
        let left = rect.x as usize;
        let right = left + rect.width;
        if x >= right || x.saturating_add(width) <= left {
            return;
        }
        if let Some(relative_y) = y.checked_sub(rect.y as usize) {
            if let Some(row) = self.painted.get_mut(relative_y) {
                *row = None;
            }
        }
    }

    pub fn preview_cursor(&self, rect: Rect) -> Option<(u16, u16)> {
        let p = self.preview.as_ref().filter(|p| p.focused)?;
        let left = file_split(rect)?;
        let x = rect.x + left as u16;
        if p.searching {
            let width = rect.width - left - 10 - p.status().len();
            Some((
                x + 5 + trailing_query(&p.query, width).width() as u16,
                rect.y,
            ))
        } else {
            Some((x + 1, rect.y + 1 + p.row.saturating_sub(p.top) as u16))
        }
    }

    pub fn paint_files(
        &mut self,
        output: &mut impl Write,
        rect: Rect,
        finder: &FinderView,
        root: &std::path::Path,
        preview: bool,
        buffer: Option<&crate::document::Document>,
    ) -> io::Result<()> {
        let Some(left) = file_split(rect).filter(|_| preview) else {
            self.preview = None;
            return self.paint(output, rect, finder, PickerKind::Files);
        };
        let key = finder
            .selected
            .checked_sub(1)
            .and_then(|i| finder.matches.get(i));
        if self.preview.as_ref().map(|p| &p.path) != key.map(|name| root.join(name)).as_ref() {
            self.preview = key.map(|name| {
                crate::file_preview::Preview::load(root, name, buffer, rect.height - 2)
            });
        }
        if let Some(p) = &mut self.preview {
            p.refresh(rect.width - left - 4);
        }
        self.paint_columns(output, rect, finder, left, None)
    }

    pub fn paint_manual(
        &mut self,
        output: &mut impl Write,
        rect: Rect,
        finder: &FinderView,
        book: &crate::manual::Manual,
        preview: bool,
    ) -> io::Result<()> {
        let Some(left) = file_split(rect).filter(|_| preview && !book.reading()) else {
            return self.paint(output, rect, finder, PickerKind::Manual(book.reading()));
        };
        let lines = finder
            .matches
            .get(finder.selected.saturating_sub(1))
            .map(|title| book.preview(title, rect.width - left - 4))
            .unwrap_or_default();
        self.paint_columns(output, rect, finder, left, Some(&lines))
    }

    fn paint_columns(
        &mut self,
        output: &mut impl Write,
        rect: Rect,
        finder: &FinderView,
        left: usize,
        help: Option<&[String]>,
    ) -> io::Result<()> {
        let right = rect.width - left;
        let preview = self.preview.as_ref().filter(|_| help.is_none());
        self.painted.resize_with(rect.height, || None);
        let capacity = rect.height - 5;
        let start = finder
            .selected
            .saturating_sub(capacity)
            .min(finder.matches.len().saturating_sub(capacity));
        let count = (finder.matches.len() - start).min(capacity);
        let top = 1 + capacity - count;
        let border = |title: &str, w: usize| {
            let title = pad(title, w - 5);
            let title = title.trim_end();
            format!("╭─ {title} {}╮", "─".repeat(w - title.width() - 5))
        };
        let bottom = |w: usize| format!("╰{}╯", "─".repeat(w - 2));
        for (row, painted) in self.painted.iter_mut().enumerate() {
            let (mut line, style) = if row == 0 {
                (
                    border(
                        if help.is_some() {
                            "HELP · Topics"
                        } else {
                            "FIND FILES · Results"
                        },
                        left,
                    ),
                    Style::Border,
                )
            } else if row == rect.height - 4 || row == rect.height - 1 {
                (bottom(left), Style::Border)
            } else if row == rect.height - 3 {
                (
                    border(
                        if help.is_some() {
                            "Search help"
                        } else {
                            "Search files"
                        },
                        left,
                    ),
                    Style::Border,
                )
            } else if row == rect.height - 2 {
                let total = format!(" {} / {} ", finder.total_matches, finder.scanned);
                let width = left - 6 - total.len();
                (
                    format!(
                        "│  > {}{total}│",
                        pad(&trailing_query(&finder.query, width - 1), width)
                    ),
                    Style::Input,
                )
            } else if count == 0 && row == 1 {
                (
                    format!("│{}│", pad("  No matches", left - 2)),
                    Style::Footer,
                )
            } else if row >= top {
                let i = start + row - top;
                let active = i + 1 == finder.selected;
                let name = &finder.matches[i];
                let kind = if help.is_some() {
                    "? "
                } else {
                    match name.rsplit('.').next().unwrap_or("") {
                        "rs" | "lua" | "go" | "py" | "js" | "ts" => "<>",
                        "md" | "txt" => "¶ ",
                        "toml" | "json" | "yaml" | "yml" => "{}",
                        "png" | "jpg" | "svg" => "▧ ",
                        _ => "· ",
                    }
                };
                let safe: String = name
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                let short = if safe.width() > left - 8 {
                    format!("…{}", trailing_query(&safe, left - 9))
                } else {
                    safe
                };
                (
                    format!(
                        "│{} {kind} {}│",
                        if active { '›' } else { ' ' },
                        pad(&short, left - 7)
                    ),
                    if active {
                        Style::Selected
                    } else {
                        Style::Normal
                    },
                )
            } else {
                (format!("│{}│", " ".repeat(left - 2)), Style::Normal)
            };
            let fg = if style == Style::Border {
                BORDER_FG
            } else {
                TEXT_FG
            };
            let bg = match style {
                Style::Selected => HIGHLIGHT_BG,
                Style::Input => INPUT_BG,
                _ => BG,
            };
            let mut rendered = Vec::new();
            queue!(
                rendered,
                SetBackgroundColor(bg),
                SetForegroundColor(fg),
                Print(&line),
                SetBackgroundColor(BG),
                SetForegroundColor(BORDER_FG)
            )?;
            if row == 0 && preview.is_some_and(|p| p.moved || p.truncated) {
                let p = preview.unwrap();
                let mut title = if p.searching {
                    let status = p.status();
                    format!(
                        "/ {} {status}",
                        trailing_query(&p.query, right - 10 - status.len())
                    )
                } else {
                    format!("File Preview · L{}", p.row + 1)
                };
                if p.truncated {
                    title.push_str(" · partial");
                }
                line = border(title.trim_end(), right);
            } else if row == 0 {
                line = border(
                    if help.is_some() {
                        "Enter to read"
                    } else {
                        "File Preview"
                    },
                    right,
                );
            } else if row == rect.height - 1 {
                line = bottom(right);
            } else {
                line = format!("│{}│", " ".repeat(right - 2));
            }
            queue!(rendered, Print(line))?;
            if row > 0 && row < rect.height - 1 {
                if let Some(text) = help
                    .or_else(|| preview.map(|p| p.rendered.as_slice()))
                    .and_then(|lines| lines.get(row - 1))
                {
                    if preview.is_some_and(|p| p.moved && p.top + row - 1 == p.row) {
                        queue!(
                            rendered,
                            MoveTo(rect.x + left as u16 + 1, rect.y + row as u16),
                            SetBackgroundColor(HIGHLIGHT_BG),
                            Print(" ".repeat(right - 2))
                        )?;
                    }
                    queue!(
                        rendered,
                        MoveTo(rect.x + left as u16 + 2, rect.y + row as u16),
                        SetForegroundColor(TEXT_FG),
                        Print(text)
                    )?;
                }
            }
            let rendered = String::from_utf8(rendered).expect("UTF-8 terminal row");
            if painted.as_ref().is_some_and(|(prev, _)| prev == &rendered) {
                continue;
            }
            queue!(
                output,
                MoveTo(rect.x, rect.y + row as u16),
                Print(&rendered),
                ResetColor
            )?;
            *painted = Some((rendered, style));
        }
        Ok(())
    }
    pub fn paint(
        &mut self,
        output: &mut impl Write,
        rect: Rect,
        finder: &FinderView,
        kind: PickerKind,
    ) -> io::Result<()> {
        self.painted.resize_with(rect.height, || None);
        let interior = rect.width.saturating_sub(2);
        let available = rect.height.saturating_sub(5);

        let selected = finder.selected.max(1);
        let start = selected
            .saturating_sub(available)
            .min(finder.matches.len().saturating_sub(available));

        for (row, painted) in self.painted.iter_mut().enumerate() {
            let (line, style) = if row == 0 {
                let custom;
                let title = match kind {
                    PickerKind::Manual(true) => "─ HELP · Read ",
                    PickerKind::Manual(false) => "─ HELP · Topics ",
                    PickerKind::Tools(name, _) => {
                        custom = format!("─ {name} ");
                        &custom as &str
                    }
                    PickerKind::Files => "─ FIND FILES ",
                    PickerKind::Buffers => "─ SWITCH BUFFER ",
                    PickerKind::Diagnostics => "─ DIAGNOSTICS ",
                    PickerKind::Hover => "─ LSP HOVER ",
                    PickerKind::Mason => "─ MASON · LANGUAGE SERVERS ",
                    PickerKind::Plugins => "─ PLUGINS ",
                };
                // Terminal geometry is measured in cells, not UTF-8 bytes.
                let filler = rect.width.saturating_sub(2 + UnicodeWidthStr::width(title));
                (format!("╭{title}{}╮", "─".repeat(filler)), Style::Border)
            } else if row == 1 {
                let query = trailing_query(&finder.query, rect.width.saturating_sub(7));
                (
                    format!(
                        "│{}│",
                        pad(
                            &if kind == PickerKind::Hover {
                                "  Documentation · Esc to close".to_string()
                            } else {
                                format!("  > {query}")
                            },
                            interior
                        )
                    ),
                    Style::Input,
                )
            } else if row == 2 {
                (format!("├{}┤", "─".repeat(interior)), Style::Border)
            } else if row == rect.height - 2 {
                let label = match kind {
                    PickerKind::Manual(true) => format!("  {}/{} · Esc back · Ctrl+G close",selected.min(finder.total_matches),finder.total_matches),
                    PickerKind::Manual(false) => format!("  {} topics · Enter read · Esc close",finder.total_matches),
                    PickerKind::Tools(_, true) => "  Ctrl+Y apply all · Esc cancel".into(),
                    PickerKind::Tools(_, false) => format!(
                        "  {} results · ↑↓ choose · Enter open · Esc cancel",
                        finder.total_matches
                    ),
                    PickerKind::Files => format!(
                        "  {} matches · {} indexed · Enter open · Ctrl+V vertical · Ctrl+S horizontal · Esc cancel",
                        finder.total_matches, finder.scanned
                    ),
                    PickerKind::Diagnostics => format!(
                        "  {} matches · ↑↓ choose · Enter jump · Esc cancel",
                        finder.total_matches
                    ),
                    PickerKind::Buffers => format!(
                        "  {} matches · {} buffers · ↑↓ choose · Enter switch · Esc cancel",
                        finder.total_matches, finder.scanned
                    ),
                    PickerKind::Hover => "  Rust language server · Esc close".to_string(),
                    PickerKind::Plugins => format!(
                        "  {}/{} plugins · Enter open/install · Ctrl+U update · Esc close",
                        finder.total_matches, finder.scanned
                    ),
                    PickerKind::Mason => {
                        "  Enter install · Ctrl+U update · Ctrl+S sync · Ctrl+R update all"
                            .to_string()
                    }
                };
                (format!("│{}│", pad(&label, interior)), Style::Footer)
            } else if row == rect.height - 1 {
                (format!("╰{}╯", "─".repeat(interior)), Style::Border)
            } else {
                let index = start + row - 3;
                let entry = finder.matches.get(index);
                let is_selected =
                    kind != PickerKind::Hover && entry.is_some() && index + 1 == selected;
                let label = match entry {
                    Some(path) if kind == PickerKind::Hover => format!("  {path}"),
                    Some(path) => format!("  {} {path}", if is_selected { '>' } else { ' ' }),
                    None if row == 3 && finder.matches.is_empty() && finder.query.is_empty() => {
                        match kind {
                            PickerKind::Manual(_) | PickerKind::Tools(_, _) => {
                                "  No matches".to_string()
                            }
                            PickerKind::Files => "  No project files found".to_string(),
                            PickerKind::Diagnostics => "  No matching diagnostics".to_string(),
                            PickerKind::Buffers => "  No open buffers".to_string(),
                            PickerKind::Hover => "  No hover information".to_string(),
                            PickerKind::Mason => "  No configured language servers".to_string(),
                            PickerKind::Plugins => {
                                "  No matches · :plugins add NAME REPO".to_string()
                            }
                        }
                    }
                    None if row == 3 && finder.matches.is_empty() => {
                        "  No matches — try another query".to_string()
                    }
                    None => String::new(),
                };
                (
                    format!("│{}│", pad(&label, interior)),
                    if is_selected {
                        Style::Selected
                    } else {
                        Style::Normal
                    },
                )
            };
            if painted.as_ref().is_some_and(|(previous, previous_style)| {
                previous == &line && *previous_style == style
            }) {
                continue;
            }
            let (background, foreground) = match style {
                Style::Border => (BG, BORDER_FG),
                Style::Input => (INPUT_BG, TEXT_FG),
                Style::Selected => (HIGHLIGHT_BG, TEXT_FG),
                Style::Footer => (BG, MUTED_FG),
                Style::Normal => (BG, TEXT_FG),
            };
            queue!(
                output,
                MoveTo(rect.x, rect.y + row as u16),
                SetBackgroundColor(background),
                SetForegroundColor(foreground),
                Print(&line),
                ResetColor
            )?;
            *painted = Some((line, style));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_columns_use_cell_widths_and_keep_actions_on_narrow_screens() {
        let catalog = [("短名", "Go"), ("rust_analyzer", "TypeScript / JavaScript")];
        for width in 22..=100 {
            let layout = Columns::new(width, catalog.into_iter());
            let a = layout.row("短名", "Go", "installed", "system");
            let b = layout.row("rust_analyzer", "TypeScript / JavaScript", "missing", "");
            assert!(a.width() <= width - 7 && b.width() <= width - 7);
            assert!(a.starts_with("短名") && b.starts_with("rust"));
            assert_eq!(
                a.split_once("inst").unwrap().0.width(),
                b.split_once("miss").unwrap().0.width()
            );
            if width >= 60 {
                assert_eq!(
                    a.split_once("Go").unwrap().0.width(),
                    b.split_once("Type").unwrap().0.width()
                );
            }
        }
        let narrow = Columns::new(32, catalog.into_iter());
        assert_eq!(
            narrow.row("rust_analyzer", "Rust", "installed", "system"),
            "rust_anal…   installed"
        );
        let wide = Columns::new(100, catalog.into_iter());
        assert!(wide
            .row("短名", "Go", "installed", "system")
            .ends_with("system"));
    }

    #[test]
    fn mason_overlay_shows_status_and_action_hints() {
        let view = FinderView {
            query: "".into(),
            matches: vec![
                Columns::new(90, [("rust_analyzer", "Rust")].into_iter()).row(
                    "rust_analyzer",
                    "Rust",
                    "installed",
                    "system",
                ),
            ],
            selected: 1,
            total_matches: 1,
            scanned: 6,
        };
        let rect = rect_for(120, 32).unwrap();
        let mut cache = Cache::default();
        cache.set_rect(Some(rect));
        let mut rendered = Vec::new();
        cache
            .paint(&mut rendered, rect, &view, PickerKind::Mason)
            .unwrap();
        let text = String::from_utf8(rendered).unwrap();
        assert!(text.contains("MASON"));
        assert!(text.contains("rust_analyzer"));
        assert!(text.contains("Ctrl+S sync"));
    }

    #[test]
    fn hover_overlay_reuses_cached_dialog_without_search_controls() {
        let view = FinderView {
            query: String::new(),
            matches: vec!["fn greet(name: &str)".into(), "Rust documentation".into()],
            selected: 0,
            total_matches: 2,
            scanned: 2,
        };
        let rect = rect_for(80, 30).unwrap();
        let mut cache = Cache::default();
        cache.set_rect(Some(rect));
        let mut output = Vec::new();
        cache
            .paint(&mut output, rect, &view, PickerKind::Hover)
            .unwrap();
        let display = String::from_utf8(output).unwrap();
        assert!(display.contains("LSP HOVER"));
        assert!(display.contains("fn greet(name: &str)"));
        assert!(display.contains("Esc to close"));
        assert!(!display.contains("Enter switch"));
    }

    #[test]
    fn popup_is_centered_and_not_in_status_area() {
        let rect = rect_for(120, 38).unwrap();
        assert!(rect.x > 0 && rect.y > 0);
        assert!(rect.y as usize + rect.height <= 38);
        assert_eq!(rect_for(18, 38), None);
        assert_eq!(rect_for(80, 6), None);
    }

    #[test]
    fn popup_is_visible_with_initial_matches_and_cached_on_next_draw() {
        let finder = FinderView {
            query: String::new(),
            matches: vec!["README.md".into(), "src/main.rs".into()],
            selected: 1,
            total_matches: 2,
            scanned: 2,
        };
        let rect = rect_for(80, 30).unwrap();
        let mut cache = Cache::default();
        cache.set_rect(Some(rect));
        let mut output = Vec::new();
        cache
            .paint(&mut output, rect, &finder, PickerKind::Files)
            .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("FIND FILES"));
        assert!(output.contains("README.md"));
        assert!(output.contains("src/main.rs"));
        assert!(output.contains("indexed"));
        assert!(!output.contains("\x1b[2J"));
        let mut subsequent = Vec::new();
        cache
            .paint(&mut subsequent, rect, &finder, PickerKind::Files)
            .unwrap();
        assert!(subsequent.is_empty(), "unchanged search should not repaint");
        assert_eq!(cache.set_rect(None), Some(rect));
    }

    #[test]
    fn popup_repairs_rows_overwritten_by_the_underlying_tree() {
        let finder = FinderView {
            query: "p".into(),
            matches: vec!["src/plugins.rs".into(), "plugins/tree.lua".into()],
            selected: 1,
            total_matches: 2,
            scanned: 14,
        };
        // For a wide terminal the centered popup overlaps the tree gutter.
        let rect = rect_for(120, 38).unwrap();
        assert!(rect.x < 34);
        let mut cache = Cache::default();
        cache.set_rect(Some(rect));
        cache
            .paint(&mut Vec::new(), rect, &finder, PickerKind::Files)
            .unwrap();

        // Ordinary repeated draws still avoid redundant popup output.
        let mut no_update = Vec::new();
        cache
            .paint(&mut no_update, rect, &finder, PickerKind::Files)
            .unwrap();
        assert!(no_update.is_empty());

        // Simulate an underlying tree repaint crossing the popup's left edge.
        cache.invalidate_underpaint(0, rect.y as usize, 34);
        let mut repaired = Vec::new();
        cache
            .paint(&mut repaired, rect, &finder, PickerKind::Files)
            .unwrap();
        let text = String::from_utf8(repaired).unwrap();
        assert!(text.contains("FIND FILES"), "popup title must be restored");
        assert!(
            !text.contains("src/plugins.rs"),
            "other popup rows stay cached"
        );

        // A repaint at the search prompt must restore that row as well.
        cache.invalidate_underpaint(0, rect.y as usize + 1, 34);
        let mut repaired = Vec::new();
        cache
            .paint(&mut repaired, rect, &finder, PickerKind::Files)
            .unwrap();
        let text = String::from_utf8(repaired).unwrap();
        assert!(text.contains("  > p"), "search input must not be clipped");

        // Unrelated terminal regions must not invalidate the dialog.
        cache.invalidate_underpaint(0, rect.y as usize + 1, rect.x as usize);
        cache.invalidate_underpaint(0, 0, 34);
        let mut unchanged = Vec::new();
        cache
            .paint(&mut unchanged, rect, &finder, PickerKind::Files)
            .unwrap();
        assert!(unchanged.is_empty());
    }

    #[test]
    fn unicode_input_keeps_cursor_inside_dialog() {
        let rect = rect_for(60, 20).unwrap();
        let (x, y) = search_cursor(rect, "hällo🦀".repeat(20).as_str());
        assert!(x as usize <= rect.x as usize + rect.width - 2);
        assert_eq!(y, rect.y + 1);
    }
}
