//! Convert CommonMark events to cell-bounded, source-mapped terminal rows.
use super::*;
mod picture;
mod table;
use crossterm::style::{Attribute, ContentStyle, Stylize};
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};

#[derive(Default)]
pub(super) struct Line {
    pub source: usize,
    pub width: usize,
    pub decoration: bool,
    pub picture: Option<std::rc::Rc<graphics::Strip>>,
    runs: Vec<(ContentStyle, String)>,
}

impl Line {
    fn push(&mut self, style: ContentStyle, ch: char, cells: usize) {
        if self.runs.last().is_none_or(|run| run.0 != style) {
            self.runs.push((style, String::new()));
        }
        self.runs.last_mut().unwrap().1.push(ch);
        self.width += cells;
    }

    fn append(&mut self, style: ContentStyle, text: &str) {
        if self.runs.last().is_none_or(|run| run.0 != style) {
            self.runs.push((style, String::new()));
        }
        self.runs.last_mut().unwrap().1.push_str(text);
        self.width += text.width();
    }

    pub fn paint(&self, out: &mut Vec<u8>) -> io::Result<()> {
        for (style, text) in &self.runs {
            queue!(out, Print(style.apply(text)))?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Writer {
    width: usize,
    lines: Vec<Line>,
    line: Line,
    quote: usize,
    indent: usize,
    code: bool,
}

impl Writer {
    fn finish(&mut self) {
        if !self.line.runs.is_empty() {
            self.lines.push(std::mem::take(&mut self.line));
        }
    }

    fn begin(&mut self, row: usize) {
        if !self.line.runs.is_empty() {
            return;
        }
        if self.lines.last().is_some_and(|last| row > last.source + 1) {
            self.lines.push(Line {
                source: row - 1,
                ..Line::default()
            });
        }
        self.line.source = row;
        let quote = self.quote.min(self.width / 4);
        for _ in 0..quote {
            self.line.push(ContentStyle::new().dark_cyan(), '┃', 1);
            self.line.push(ContentStyle::new(), ' ', 1);
        }
        for _ in 0..self.indent.min(self.width / 2 - quote * 2) {
            self.line.push(ContentStyle::new(), ' ', 1);
        }
        if self.code {
            self.line.push(ContentStyle::new().dark_grey(), '┊', 1);
            self.line.push(ContentStyle::new(), ' ', 1);
        }
    }

    fn write(&mut self, mut row: usize, style: ContentStyle, text: &str) {
        for token in text.split_inclusive(char::is_whitespace) {
            let word = token.trim_end().width();
            if !self.code && word <= self.width && self.line.width + word > self.width {
                self.finish();
            }
            for ch in token.chars() {
                if ch == '\n' {
                    self.begin(row);
                    self.finish();
                    row += 1;
                    continue;
                }
                // Never pass escape sequences, C0 or C1 controls to the terminal.
                if ch == '\t' {
                    self.begin(row);
                    let spaces = char_width(
                        ch,
                        self.line.width.saturating_sub(2 * usize::from(self.code)),
                    );
                    for _ in 0..spaces {
                        if self.line.width == self.width {
                            self.finish();
                            self.begin(row);
                        }
                        self.line.push(style, ' ', 1);
                    }
                    continue;
                }
                let ch = if ch.is_control() { '�' } else { ch };
                let cells = ch.width().unwrap_or(0);
                if self.line.width + cells > self.width {
                    self.finish();
                    if ch == ' ' && !self.code {
                        continue;
                    }
                }
                self.begin(row);
                self.line.push(style, ch, cells);
            }
        }
    }

    fn prefix_width(&self) -> usize {
        (self.quote.min(self.width / 4) * 2 + self.indent).min(self.width / 2)
    }

    fn rule(&mut self, row: usize, ch: char, length: usize, style: ContentStyle) {
        self.begin(row);
        self.line.decoration = true;
        self.line.append(
            style,
            &ch.to_string()
                .repeat(length.min(self.width - self.line.width)),
        );
        self.finish();
    }

    fn finish_heading(&mut self, level: u8, start: usize) {
        self.finish();
        let Some(last) = self
            .lines
            .last()
            .filter(|l| l.source >= start && !l.decoration)
        else {
            return;
        };
        let row = last.source;
        match level {
            1 => self.rule(row, '━', self.width, ContentStyle::new().dark_cyan()),
            2 => self.rule(
                row,
                '─',
                last.width.saturating_sub(self.prefix_width()).max(4),
                ContentStyle::new().dark_grey(),
            ),
            _ => {}
        }
    }
}

#[cfg(test)]
fn parse(text: &str, width: usize) -> Vec<Line> {
    with_images(text, width, &mut graphics::Graphics::default())
}

pub(super) fn with_images(
    text: &str,
    width: usize,
    graphics: &mut graphics::Graphics,
) -> Vec<Line> {
    let mut html_picture = picture::Html::default();
    let mut skip_alt = 0usize;
    let breaks: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    let mut out = Writer {
        width,
        ..Writer::default()
    };
    let mut style = ContentStyle::new();
    let mut styles = Vec::new();
    let mut lists = Vec::new();
    let mut links = Vec::new();
    let mut table = table::Table::default();
    let mut in_table = false;
    for (event, span) in Parser::new_ext(text, options()).into_offset_iter() {
        if skip_alt > 0 {
            match event {
                Event::Start(_) => skip_alt += 1,
                Event::End(_) => skip_alt -= 1,
                _ => {}
            }
            continue;
        }
        let row = breaks.partition_point(|offset| *offset < span.start);
        if in_table {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => table.rows.push((row, Vec::new())),
                Event::Start(Tag::TableCell) => {
                    table.rows.last_mut().unwrap().1.push(String::new())
                }
                Event::Text(s) | Event::Code(s) | Event::InlineHtml(s) => {
                    if let Some(cell) = table.rows.last_mut().and_then(|r| r.1.last_mut()) {
                        cell.extend(s.chars().map(|c| match c {
                            '\n' | '\r' | '\t' => ' ',
                            c if c.is_control() => '�',
                            c => c,
                        }));
                    }
                }
                Event::End(TagEnd::Table) => {
                    std::mem::take(&mut table).paint(&mut out);
                    in_table = false;
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => {
                if let Tag::Table(align) = tag {
                    table.align = align;
                    out.finish();
                    in_table = true;
                    continue;
                }
                if let Tag::Image { dest_url, .. } = &tag {
                    if out.draw_picture(graphics, row, dest_url, None) {
                        skip_alt = 1;
                        continue;
                    }
                }
                styles.push(style);
                match tag {
                    Tag::Heading { level, .. } => {
                        out.finish();
                        style = match level as u8 {
                            1 => style.bold().cyan(),
                            2 => style.bold().magenta(),
                            3 => {
                                out.write(row, style.dark_cyan(), "▌ ");
                                style.bold()
                            }
                            4 => style.bold().italic(),
                            5 => style.italic().cyan(),
                            _ => style.italic().dark_grey(),
                        };
                    }
                    Tag::BlockQuote(_) => {
                        out.finish();
                        out.quote += 1;
                        style = style.italic();
                    }
                    Tag::CodeBlock(kind) => {
                        out.finish();
                        if let CodeBlockKind::Fenced(info) = kind {
                            let lang = info.split_whitespace().next().unwrap_or("");
                            if !lang.is_empty() {
                                out.write(row, style.dark_grey(), &format!("╭─ {lang}"));
                                out.finish();
                            }
                        }
                        style = style.yellow();
                        out.code = true;
                    }
                    Tag::List(start) => {
                        out.finish();
                        lists.push(start);
                    }
                    Tag::Item => {
                        out.finish();
                        out.indent = 2 * lists.len().saturating_sub(1);
                        let marker = if let Some(Some(n)) = lists.last_mut() {
                            let marker = format!("{n}. ");
                            *n = n.saturating_add(1);
                            marker
                        } else {
                            "• ".into()
                        };
                        out.write(row, style.cyan(), &marker);
                        out.indent += marker.width();
                    }
                    Tag::Strong => style = style.bold(),
                    Tag::Emphasis => style = style.italic(),
                    Tag::Strikethrough => style = style.attribute(Attribute::CrossedOut),
                    Tag::Link {
                        dest_url,
                        link_type,
                        ..
                    } => {
                        links.push(
                            (!matches!(link_type, LinkType::Autolink | LinkType::Email))
                                .then_some(dest_url),
                        );
                        style = style.cyan().underlined();
                    }
                    Tag::Image { dest_url, .. } => {
                        links.push(Some(dest_url));
                        out.write(row, style.dark_grey(), "Image · ");
                        style = style.magenta();
                    }
                    _ => {}
                }
            }
            Event::End(tag) => {
                style = styles.pop().unwrap_or_default();
                match tag {
                    TagEnd::Paragraph | TagEnd::HtmlBlock => out.finish(),
                    TagEnd::Heading(level) => out.finish_heading(level as u8, row),
                    TagEnd::CodeBlock => {
                        out.finish();
                        out.code = false;
                    }
                    TagEnd::BlockQuote(_) => {
                        out.finish();
                        out.quote -= 1;
                    }
                    TagEnd::Item => {
                        out.finish();
                        out.indent = 2 * lists.len().saturating_sub(1);
                    }
                    TagEnd::List(_) => {
                        out.finish();
                        lists.pop();
                        out.indent = 2 * lists.len();
                    }
                    TagEnd::Link | TagEnd::Image => {
                        if let Some(Some(url)) = links.pop() {
                            let end = breaks.partition_point(|offset| *offset < span.end);
                            out.write(end, style.dark_grey(), &format!(" ({url})"));
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(text) => out.write(row, style, &text),
            Event::Html(text) | Event::InlineHtml(text) => {
                html_picture.write(&mut out, graphics, row, style, &text)
            }
            Event::Code(text) => out.write(row, style.yellow(), &text),
            Event::SoftBreak | Event::HardBreak => out.finish(),
            Event::TaskListMarker(done) => out.write(
                row,
                if done { style.green() } else { style.yellow() },
                if done { "☑ " } else { "☐ " },
            ),
            Event::Rule => {
                out.finish();
                out.write(row, style.dark_grey(), &"─".repeat(width / 2));
                out.finish();
            }
            _ => {}
        }
    }
    out.finish();
    out.lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> String {
        lines
            .iter()
            .map(|line| {
                line.runs
                    .iter()
                    .map(|(_, s)| s.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn styles_links_tasks_quotes_code_and_table_cells() {
        let md = "# Title\r\n\r\n> **hello** *world*\r\n\r\n- [x] done\n- [ ] next\n\n3. three\n4. four\n\n[Docs](https://example.org)\n\n```rs\n  let x = 1;\n```\n\n| Foo | Bar |\n|---|---|\n| a | **b** |";
        let lines = parse(md, 44);
        let plain = text(&lines);
        for expected in [
            "Title",
            "┃ hello world",
            "☑ done",
            "☐ next",
            "3. three",
            "4. four",
            "Docs (https://example.org)",
            "╭─ rs",
            "┊   let x = 1;",
            "Foo │ Bar",
            "a   │ b",
        ] {
            assert!(plain.contains(expected), "{expected} in {plain}");
        }
        assert!(lines[0].runs[0].0.attributes.has(Attribute::Bold));
        assert!(lines
            .windows(2)
            .all(|pair| pair[0].source <= pair[1].source));
        assert_eq!(
            lines
                .iter()
                .find(|line| text(std::slice::from_ref(line)).contains("let x"))
                .unwrap()
                .source,
            md.lines().position(|line| line.contains("let x")).unwrap()
        );
    }

    #[test]
    fn controls_are_inert_and_unicode_stays_within_the_pane() {
        let md = "> > > > > > > > > > **世界こんにちは**\n\n\u{1b}[2J\u{9b}31m\n\n```\n\tlong世界世界世界世界世界\n```\n\n&amp; &#27; ![alt](pic.png)\n\n<em>inline</em>";
        let lines = parse(md, 17);
        for line in &lines {
            let s = text(std::slice::from_ref(line));
            assert!(!s.chars().any(char::is_control));
            assert!(line.width <= 17, "{s}");
            assert_eq!(s.width(), line.width);
        }
        assert!(text(&lines).contains("alt"));
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    fn plain(line: &Line) -> String {
        line.runs.iter().map(|(_, s)| s.as_str()).collect()
    }
    #[test]
    fn alignments_and_wrapped_cells_keep_the_grid_intact() {
        let md="| Name | State | Total |\n|:---|:---:|---:|\n| Zoë | yes | 2 |\n| 東京 | many more words | 125 |";
        let lines = parse(md, 26);
        let grid: Vec<_> = lines.iter().map(plain).collect();
        assert_eq!(grid[0], "╭──────┬─────────┬───────╮");
        assert_eq!(grid[2], "├──────┼─────────┼───────┤");
        assert_eq!(grid[3], "│ Zoë  │   yes   │     2 │");
        assert_eq!(grid[5], "│ 東京 │  many   │   125 │");
        assert_eq!(grid[6], "│      │  more   │       │");
        assert!(grid.iter().all(|line| line.width() == grid[0].width()));
        assert!(lines
            .windows(2)
            .all(|pair| pair[0].source <= pair[1].source));
    }
    #[test]
    fn narrow_tables_and_nested_grids_respect_the_pane() {
        let md =
            "> | Title | Count | Notes |\n> |----|---|---|\n> | Demo | 255 | 世界👩‍💻testlongword |";
        for width in 17..64 {
            let lines = parse(md, width);
            let visible = lines.iter().map(plain).collect::<Vec<_>>().join("\n");
            for word in ["Demo", "Count", "255", "Notes"] {
                assert!(visible.contains(word), "{width}: {visible}");
            }
            assert!(
                lines.iter().all(|line| line.width <= width),
                "{width}: {visible}"
            );
            if width == 17 {
                assert!(visible.contains("Count  255"));
            }
        }
    }
    #[test]
    fn six_heading_levels_are_visually_distinct() {
        let lines = parse(
            "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six",
            32,
        );
        assert_eq!(plain(&lines[1]), "━".repeat(32));
        assert_eq!(plain(&lines[3]), "────");
        assert_eq!(plain(&lines[4]), "▌ Three");
        let titles: Vec<_> = lines
            .iter()
            .filter(|l| !l.decoration)
            .map(|l| l.runs.last().unwrap().0)
            .collect();
        assert_eq!(titles.len(), 6);
        for (i, s) in titles.iter().enumerate() {
            assert!(!titles[..i].contains(s));
        }
    }
}
