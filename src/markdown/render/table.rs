//! Lay out whole columns before wrapping individual cells. A table must
//! never be passed through paragraph wrapping after its borders are placed.
use super::*;
use pulldown_cmark::Alignment;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Table {
    pub align: Vec<Alignment>,
    pub rows: Vec<(usize, Vec<String>)>,
}

fn wrap(cell: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for word in cell.split_whitespace() {
        let size = word.width();
        if used > 0 && used + 1 + size > width {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        if used > 0 {
            line.push(' ');
            used += 1;
        }
        for g in word.graphemes(true) {
            let n = g.width();
            if n > width {
                // An unusually long grapheme must not spill into the next cell.
                if used == width {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push('�');
                used += 1;
                continue;
            }
            if used + n > width {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push_str(g);
            used += n;
        }
    }
    lines.push(line);
    lines
}

impl Table {
    fn widths(&self, available: usize) -> Option<Vec<usize>> {
        let n = self.align.len();
        let budget = available.checked_sub(3 * n + 1)?;
        let mut widths = vec![2; n];
        for (_, row) in &self.rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(cell.width());
            }
        }
        // Keep short columns compact. Share the remaining space among the
        // longer ones, switching to labelled records before they get cramped.
        let mut spare = budget.checked_sub(widths.iter().map(|&w| w.min(6)).sum())?;
        let mut fitted: Vec<_> = widths.iter().map(|&w| w.min(6)).collect();
        while spare > 0 {
            let before = spare;
            for (w, &natural) in fitted.iter_mut().zip(&widths) {
                if *w < natural && spare > 0 {
                    *w += 1;
                    spare -= 1;
                }
            }
            if before == spare {
                break;
            }
        }
        Some(fitted)
    }

    pub(super) fn paint(self, out: &mut Writer) {
        let Some((head, labels)) = self.rows.first() else {
            return;
        };
        let available = out.width - out.prefix_width();
        let border = ContentStyle::new().dark_grey();
        let heading = ContentStyle::new().bold().cyan();
        let Some(widths) = self.widths(available) else {
            // At phone-sized widths, retain a label next to every value.
            for (i, (row, cells)) in self.rows.iter().enumerate() {
                if i == 0 && self.rows.len() > 1 {
                    continue;
                }
                if i > 1 {
                    out.rule(*row, '─', available, border);
                }
                for (j, cell) in cells.iter().enumerate() {
                    if i > 0 {
                        let label = labels
                            .get(j)
                            .filter(|s| !s.is_empty())
                            .cloned()
                            .unwrap_or_else(|| format!("#{}", j + 1));
                        out.write(*row, heading, &format!("{label}  "));
                    }
                    out.write(
                        *row,
                        if i == 0 { heading } else { ContentStyle::new() },
                        if cell.is_empty() { "—" } else { cell },
                    );
                    out.finish();
                }
            }
            return;
        };
        let rule = |out: &mut Writer, row, left: char, join: char, right: char| {
            out.begin(row);
            out.line.decoration = true;
            out.line.push(border, left, 1);
            for (i, &w) in widths.iter().enumerate() {
                out.line.append(border, &"─".repeat(w + 2));
                out.line
                    .push(border, if i + 1 == widths.len() { right } else { join }, 1);
            }
            out.finish();
        };
        rule(out, *head, '╭', '┬', '╮');
        let mut previous_wrapped = false;
        for (i, (row, cells)) in self.rows.iter().enumerate() {
            let values: Vec<_> = widths
                .iter()
                .enumerate()
                .map(|(j, &w)| wrap(cells.get(j).map_or("", String::as_str), w))
                .collect();
            let height = values.iter().map(Vec::len).max().unwrap_or(1);
            if i == 1 || (i > 1 && (previous_wrapped || height > 1)) {
                rule(out, if i == 1 { head + 1 } else { *row }, '├', '┼', '┤');
            }
            previous_wrapped = height > 1;
            for k in 0..height {
                out.begin(*row);
                out.line.push(border, '│', 1);
                for (j, &w) in widths.iter().enumerate() {
                    let s = values[j].get(k).map_or("", String::as_str);
                    let pad = w.saturating_sub(s.width());
                    let left = match self.align[j] {
                        Alignment::Center => pad / 2,
                        Alignment::Right => pad,
                        _ => 0,
                    };
                    let style = if i == 0 { heading } else { ContentStyle::new() };
                    out.line.append(style, &" ".repeat(left + 1));
                    out.line.append(style, s);
                    out.line.append(style, &" ".repeat(pad - left + 1));
                    out.line.push(border, '│', 1);
                }
                out.finish();
            }
        }
        rule(out, self.rows.last().unwrap().0, '╰', '┴', '╯');
    }
}
