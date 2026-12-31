//! An editor-relative documentation panel. All coordinates use terminal cells.
use super::*;
use crate::{
    finder_ui::Rect,
    help::{Book, Page},
};

const BG: Color = Color::Rgb {
    r: 33,
    g: 36,
    b: 44,
};
const FG: Color = Color::Rgb {
    r: 222,
    g: 224,
    b: 231,
};
const BORDER: Color = Color::Rgb {
    r: 143,
    g: 131,
    b: 179,
};
const CODE: Color = Color::Rgb {
    r: 152,
    g: 212,
    b: 167,
};
const ACCENT: Color = Color::Rgb {
    r: 255,
    g: 206,
    b: 135,
};
const ACTIVE: Color = Color::Rgb {
    r: 81,
    g: 65,
    b: 105,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Body,
    Code,
    Accent,
    Active,
    Border,
    Link,
}

#[derive(Default, PartialEq, Eq)]
struct Line {
    runs: Vec<(Tone, String)>,
    width: usize,
    link: Option<String>,
}

impl Line {
    fn push(&mut self, c: char, tone: Tone) {
        self.width += c.width().unwrap_or(0);
        if let Some((_, text)) = self.runs.last_mut().filter(|(last, _)| *last == tone) {
            text.push(c);
        } else {
            self.runs.push((tone, c.to_string()));
        }
    }

    fn paint(&self, out: &mut impl Write, width: usize) -> io::Result<()> {
        queue!(
            out,
            SetBackgroundColor(BG),
            SetForegroundColor(BORDER),
            Print("│ ")
        )?;
        // OSC 8 is produced here, never copied from server output. Show the
        // actual URL as a fallback for terminals without hyperlink support.
        if let Some(link) = &self.link {
            write!(out, "\x1b]8;;{link}\x1b\\")?;
        }
        for (tone, text) in &self.runs {
            let fg = match tone {
                Tone::Body => FG,
                Tone::Code => CODE,
                Tone::Active | Tone::Accent => ACCENT,
                Tone::Border => BORDER,
                Tone::Link => Color::Cyan,
            };
            queue!(
                out,
                SetBackgroundColor(if *tone == Tone::Active { ACTIVE } else { BG }),
                SetForegroundColor(fg),
                Print(text)
            )?;
        }
        if self.link.is_some() {
            write!(out, "\x1b]8;;\x1b\\")?;
        }
        queue!(
            out,
            SetBackgroundColor(BG),
            SetForegroundColor(BORDER),
            Print(" ".repeat(width.saturating_sub(self.width + 3))),
            Print("│"),
            ResetColor
        )
    }
}

fn rule(width: usize) -> Line {
    Line {
        runs: vec![(Tone::Border, "─".repeat(width))],
        width,
        link: None,
    }
}

// Break long identifiers only when a whole word would not fit. Retain the
// signature's scalar offsets across wraps and strip untrusted control codes.
fn wrap(
    lines: &mut Vec<Line>,
    width: usize,
    text: &str,
    base: Tone,
    active: Option<(usize, usize)>,
) {
    let mut line = Line::default();
    let mut index = 0;
    let mut inline = false;
    for word in text.split_inclusive(char::is_whitespace) {
        let size = word.trim_end().width();
        if line.width > 0 && line.width + size > width && size <= width {
            lines.push(std::mem::take(&mut line));
        }
        let keyword = base == Tone::Code
            && matches!(
                word.trim(),
                "function" | "fn" | "pub" | "def" | "let" | "->" | "return"
            );
        for c in word.chars() {
            let pos = index;
            index += 1;
            if c.is_control() {
                continue;
            }
            if base == Tone::Body && c == '`' {
                inline = !inline;
                continue;
            }
            let tone = if active.is_some_and(|(a, b)| a <= pos && pos < b) {
                Tone::Active
            } else if inline {
                Tone::Code
            } else if keyword {
                Tone::Accent
            } else {
                base
            };
            if line.width + c.width().unwrap_or(0) > width {
                lines.push(std::mem::take(&mut line));
                if c.is_whitespace() {
                    continue;
                }
            }
            line.push(c, tone);
        }
    }
    if !line.runs.is_empty() {
        lines.push(line);
    }
}

fn format_page(page: &Page, width: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    if !page.label.is_empty() {
        wrap(&mut lines, width, &page.label, Tone::Code, page.active);
    }
    if !page.parameter.is_empty() && page.parameter != page.docs {
        wrap(&mut lines, width, &page.parameter, Tone::Accent, None);
    }
    let mut code = false;
    let mut divider = !lines.is_empty();
    for raw in page.docs.lines() {
        let text = raw.trim();
        if text.starts_with("```") {
            code = !code;
            divider = !lines.is_empty();
            continue;
        }
        if text == "---" && !code {
            divider = !lines.is_empty();
            continue;
        }
        if text.is_empty() {
            continue;
        }
        if divider {
            lines.push(rule(width));
            divider = false;
        }
        if code {
            wrap(&mut lines, width, raw, Tone::Code, None);
        } else if let Some((label, url)) = text
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once("]("))
            .filter(|(_, url)| url.starts_with("https://") || url.starts_with("http://"))
        {
            let first = lines.len();
            wrap(&mut lines, width, label, Tone::Accent, None);
            wrap(&mut lines, width, url, Tone::Link, None);
            if let Ok(uri) = url::Url::parse(url) {
                if uri.has_host()
                    && uri.username().is_empty()
                    && uri.password().is_none()
                    && uri.as_str().len() <= 2048
                {
                    for line in &mut lines[first..] {
                        line.link = Some(uri.to_string());
                    }
                }
            }
        } else {
            wrap(&mut lines, width, text, Tone::Body, None);
        }
    }
    lines
}

#[derive(Default)]
pub(super) struct Cache {
    rect: Option<Rect>,
    content: Option<(Page, usize)>,
    lines: Vec<Line>,
    heading: String,
    offset: usize,
    dirty: bool,
}

impl Cache {
    pub fn max_scroll(&self) -> usize {
        self.rect
            .map_or(0, |rect| self.lines.len().saturating_sub(rect.height - 2))
    }

    // Prefer a panel next to completion, otherwise use the opposite side
    // of the cursor line. Never obscure the selection or a sibling split.
    pub fn prepare(
        &mut self,
        book: Option<&Book>,
        pane: windows::PaneRect,
        cursor: (usize, usize),
        menu: Option<Rect>,
    ) -> Option<Rect> {
        let old = self.rect;
        let next = book.and_then(|book| {
            let page = book.pages.get(book.selected)?;
            let right = pane.x + pane.width;
            let bottom = pane.y + pane.height.saturating_sub(1);
            if !(pane.y..bottom).contains(&cursor.1) {
                return None;
            }
            let above = cursor.1.saturating_sub(pane.y);
            let below = bottom.saturating_sub(cursor.1 + 1);
            let up = menu.map_or(above > below, |m| m.y as usize > cursor.1);
            let mut available = if up { above } else { below };
            let mut width = pane.width.min(76);
            let mut x = cursor.0.min(right - width).max(pane.x);
            let mut adjacent = None;
            if let Some(m) = menu {
                let left = (m.x as usize).saturating_sub(pane.x + 1);
                let start = m.x as usize + m.width + 1;
                let space = right.saturating_sub(start);
                if left.max(space) >= 36 || available < 3 && left.max(space) >= 20 {
                    width = left.max(space).min(76);
                    x = if space >= left {
                        start
                    } else {
                        m.x as usize - width - 1
                    };
                    available = bottom.saturating_sub(pane.y);
                    adjacent = Some(m.y as usize);
                }
            }
            if width < 18 || available < 3 {
                return None;
            }
            if self
                .content
                .as_ref()
                .is_none_or(|(last, w)| last != page || *w != width)
            {
                self.lines = format_page(page, width - 4);
                self.content = Some((page.clone(), width));
                self.dirty = true;
            }
            if self.lines.is_empty() {
                return None;
            }
            let height = (self.lines.len() + 2).min(available).min(18);
            let y = if let Some(top) = adjacent {
                top.min(bottom - height)
            } else if up {
                cursor.1 - height
            } else {
                cursor.1 + 1
            };
            let offset = book.scroll.min(self.lines.len().saturating_sub(height - 2));
            let heading = if book.pages.len() > 1 {
                format!("{}/{}  {}", book.selected + 1, book.pages.len(), page.title)
            } else {
                page.title.clone()
            };
            self.dirty |= self.heading != heading || self.offset != offset;
            self.heading = heading;
            self.offset = offset;
            Some(Rect {
                x: x as u16,
                y: y as u16,
                width,
                height,
            })
        });
        self.rect = next;
        if next != old {
            self.dirty = true;
            if next.is_none() {
                self.content = None;
                self.lines.clear();
            }
            return old;
        }
        None
    }

    pub fn invalidate_row(&mut self, y: usize) {
        if self
            .rect
            .is_some_and(|r| (r.y as usize..r.y as usize + r.height).contains(&y))
        {
            self.dirty = true;
        }
    }

    pub fn paint(&mut self, out: &mut impl Write) -> io::Result<()> {
        let Some(r) = self.rect.filter(|_| self.dirty) else {
            return Ok(());
        };
        let title = fit_cells(&self.heading.replace('\n', " "), r.width - 4);
        queue!(
            out,
            MoveTo(r.x, r.y),
            SetBackgroundColor(BG),
            SetForegroundColor(BORDER),
            Print("╭ "),
            SetForegroundColor(CODE),
            Print(title),
            SetForegroundColor(BORDER),
            Print(" ╮"),
            ResetColor
        )?;
        for (n, line) in self
            .lines
            .iter()
            .skip(self.offset)
            .take(r.height - 2)
            .enumerate()
        {
            queue!(out, MoveTo(r.x, r.y + 1 + n as u16))?;
            line.paint(out, r.width)?;
        }
        let hint = if self.max_scroll() > 0 {
            format!(" Alt+↑↓ {}/{} ", self.offset + 1, self.max_scroll() + 1)
        } else {
            String::new()
        };
        let hint = if hint.width() > r.width - 2 {
            String::new()
        } else {
            hint
        };
        let border = "─".repeat(r.width - 2 - hint.width());
        queue!(
            out,
            MoveTo(r.x, r.y + r.height as u16 - 1),
            SetBackgroundColor(BG),
            SetForegroundColor(BORDER),
            Print(format!("╰{border}{hint}╯")),
            ResetColor
        )?;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_views_never_cover_completion_cursor_or_sibling_windows() {
        let book: Book = Page {
            title: "Documentation".into(),
            docs: "Word 界 ".repeat(120),
            ..Page::default()
        }
        .into();
        let labels = vec!["require(modname)".to_owned(); 7];
        let mut cache = Cache::default();
        for width in [6, 17, 18, 24, 40, 58, 77, 125] {
            for height in 1..30 {
                let pane = windows::PaneRect {
                    window: 1,
                    x: 14,
                    y: 8,
                    width,
                    height,
                };
                for y in 0..height {
                    let cursor = (pane.x + width / 2, pane.y + y);
                    let menu =
                        completion_ui::rect_for(width as u16, height - 1, (width / 2, y), &labels)
                            .map(|mut menu| {
                                menu.x += pane.x as u16;
                                menu.y += pane.y as u16;
                                menu
                            });
                    for menu in [menu, None] {
                        cache.prepare(Some(&book), pane, cursor, menu);
                        let Some(r) = cache.rect else { continue };
                        let x = r.x as usize;
                        let y = r.y as usize;
                        assert!(x >= pane.x && x + r.width <= pane.x + width);
                        assert!(y >= pane.y && y + r.height < pane.y + height);
                        assert!(
                            !(x..x + r.width).contains(&cursor.0)
                                || !(y..y + r.height).contains(&cursor.1)
                        );
                        if let Some(menu) = menu {
                            assert!(
                                x + r.width <= menu.x as usize
                                    || x >= menu.x as usize + menu.width
                                    || y + r.height <= menu.y as usize
                                    || y >= menu.y as usize + menu.height
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn documentation_has_safe_links_and_active_argument_after_wrapping() {
        let book: Book = Page {
            title: "Signature".into(),
            label: "f(long_parameter, value)".into(),
            active: Some((18, 23)),
            parameter: String::new(),
            docs: "[Manual](https://example.org/doc)\n[Local](file:///tmp/secret)\n\x1b[2Jtext"
                .into(),
        }
        .into();
        let mut cache = Cache::default();
        let pane = windows::PaneRect {
            window: 0,
            x: 0,
            y: 0,
            width: 22,
            height: 20,
        };
        cache.prepare(Some(&book), pane, (0, 0), None);
        assert!(cache.lines.iter().any(|line| line
            .runs
            .iter()
            .any(|(t, s)| *t == Tone::Active && s == "value")));
        let mut out = Vec::new();
        cache.paint(&mut out).unwrap();
        let rendered = String::from_utf8(out).unwrap();
        assert!(rendered.contains("\x1b]8;;https://example.org/doc"));
        assert!(!rendered.contains("\x1b]8;;file:") && !rendered.contains("\x1b[2J"));
        let mut next = Vec::new();
        cache.paint(&mut next).unwrap();
        assert!(next.is_empty());
    }
}
