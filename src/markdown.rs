//! The terminal preview stays inside the focused pane. A separate, opt-in
//! browser preview is pinned to one buffer, even while focus moves elsewhere.
use super::*;
use windows::PaneRect;

mod browser;
mod graphics;
mod images;
mod render;

fn options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options;
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

#[derive(Default)]
pub(super) struct Preview {
    enabled: HashSet<u64>,
    graphics: graphics::Graphics,
    path: Option<PathBuf>,
    browser: Option<browser::Browser>,
    // Keep only the most recent rendering, even with many open buffers.
    key: Option<(u64, u64, usize)>,
    lines: Vec<render::Line>,
    viewport: Option<(usize, usize, usize)>,
    top: usize,
}

impl Preview {
    pub(super) fn close(&mut self, id: u64) {
        if self.browser.as_ref().is_some_and(|b| b.id == id) {
            self.browser = None;
        }
        self.hide_terminal(id);
    }

    fn hide_terminal(&mut self, id: u64) {
        self.enabled.remove(&id);
        if self.key.is_some_and(|key| key.0 == id) {
            self.key = None;
            self.lines = Vec::new();
            self.graphics.clear();
        }
    }

    fn prepare(&mut self, id: u64, doc: &Document, width: usize, height: usize) -> usize {
        let key = (id, doc.revision, width);
        let viewport = (doc.row, doc.col, height);
        let changed = self.key != Some(key) || self.path != doc.path;
        if changed {
            if self.key.is_none_or(|k| k.0 != id || k.2 != width) || self.path != doc.path {
                self.graphics.clear();
            }
            self.path.clone_from(&doc.path);
            self.graphics.begin(doc.path.as_deref());
            self.lines = render::with_images(&doc.lsp_text(), width, &mut self.graphics);
            self.graphics.finish();
            self.key = Some(key);
        }
        let mut first = self.lines.partition_point(|line| line.source < doc.row);
        let mut end = self.lines.partition_point(|line| line.source <= doc.row);
        // The cursor belongs on text, never on a table border or heading rule.
        while first < end && self.lines[first].decoration {
            first += 1;
        }
        while end > first && self.lines[end - 1].decoration {
            end -= 1;
        }
        // Long paragraphs can occupy more than a page. Follow the cursor
        // through their wrapped rows even when the source line doesn't change.
        let focus = if first < end {
            first + (end - first).saturating_mul(doc.col) / (doc.line().len() + 1)
        } else {
            end.saturating_sub(1)
        };
        if changed || self.viewport != Some(viewport) {
            self.top = focus.saturating_sub(height / 2);
            self.viewport = Some(viewport);
        }
        self.top = self.top.min(self.lines.len().saturating_sub(height));
        focus
    }
}

impl Editor {
    pub(super) fn sync_markdown_browser(&self) {
        if let Some(browser) = &self.markdown.browser {
            if let Some(slot) = self.buffer_ids.iter().position(|&id| id == browser.id) {
                browser.update(self.slot_doc(slot));
            }
        }
    }

    fn toggle_browser(&mut self) {
        let id = self.buffer_ids[self.active_slot];
        if self.markdown.browser.as_ref().is_some_and(|b| b.id == id) {
            self.markdown.browser = None;
            self.message = "Browser preview stopped".into();
            return;
        }
        match browser::Browser::start(id, &self.doc).and_then(|b| {
            b.launch()?;
            Ok(b)
        }) {
            Ok(browser) => {
                self.markdown.browser = Some(browser);
                self.message = "Live browser preview · :md browser to stop".into();
            }
            Err(error) => self.message = format!("Cannot open browser preview · {error}"),
        }
    }

    pub(super) fn markdown_enabled(&self) -> bool {
        self.markdown
            .enabled
            .contains(&self.buffer_ids[self.active_slot])
    }

    pub(super) fn markdown_action(&mut self, args: &str) {
        let enabled = match args {
            "browser" => return self.toggle_browser(),
            "light" | "dark" => {
                self.markdown.graphics.dark = args == "dark";
                self.markdown.key = None;
                true
            }
            name if name.starts_with("images") => {
                let mode = name.strip_prefix("images ").unwrap_or("");
                if mode.is_empty() {
                    self.message = format!(
                        "Markdown images · {:?} · :md images auto/blocks/kitty/iterm/off",
                        self.markdown.graphics.mode
                    );
                    return;
                }
                let Some(mode) = graphics::Mode::from_name(mode) else {
                    self.message = "Use :md images auto, blocks, kitty, iterm or off".into();
                    return;
                };
                self.markdown.graphics.mode = mode;
                self.markdown.key = None;
                true
            }
            "stop" => {
                self.markdown.browser = None;
                self.message = "Browser preview stopped".into();
                return;
            }
            "on" => true,
            "off" => false,
            "" | "toggle" => !self.markdown_enabled(),
            "up" | "down" => {
                if self.markdown_enabled() {
                    self.markdown.top = if args == "up" {
                        self.markdown.top.saturating_sub(3)
                    } else {
                        self.markdown.top.saturating_add(3)
                    };
                }
                return;
            }
            _ => {
                self.message = "Use :md on, off, toggle, up, down, browser or stop".into();
                return;
            }
        };
        let id = self.buffer_ids[self.active_slot];
        if enabled {
            self.markdown.enabled.insert(id);
            self.message = if self
                .current_layout()
                .into_iter()
                .find(|pane| pane.window == self.active_window)
                .and_then(|mut pane| self.preview_rect(&mut pane))
                .is_some()
            {
                "Live Markdown · Alt+↑/↓ Scroll · :md browser · F5 Close"
            } else {
                "Markdown preview enabled · Enlarge this pane to see it"
            }
            .into();
        } else {
            if args == "off" {
                self.markdown.close(id);
            } else {
                self.markdown.hide_terminal(id);
            }
            self.message = "Markdown preview off".into();
        }
    }

    pub(super) fn preview_rect(&self, source: &mut PaneRect) -> Option<PaneRect> {
        if !self.markdown_enabled() {
            return None;
        }
        let mut preview = *source;
        if source.width >= 78 && source.height >= 4 {
            source.width /= 2;
            preview.x += source.width;
            preview.width -= source.width;
        } else if source.width >= 20 && source.height >= 10 {
            source.height /= 2;
            preview.y += source.height;
            preview.height -= source.height;
        } else {
            return None;
        }
        Some(preview)
    }

    pub(super) fn paint_markdown(
        &mut self,
        output: &mut impl Write,
        rect: PaneRect,
        obscured: bool,
    ) -> io::Result<()> {
        let width = rect.width - 3;
        let height = rect.height - 1;
        let preview = &mut self.markdown;
        let focus = preview.prepare(self.buffer_ids[self.active_slot], &self.doc, width, height);
        let screen = &mut self.screen;
        screen.preview.resize_with(rect.height, Vec::new);
        let mut bytes = Vec::new();
        for (row, old) in screen.preview.iter_mut().enumerate() {
            bytes.clear();
            let y = rect.y + row;
            let index = preview.top + row;
            let mut kitty = false;
            if row == height {
                let label = format!(" Markdown · LIVE   Ln {}   F5 Close", self.doc.row + 1);
                queue!(
                    bytes,
                    SetBackgroundColor(Color::DarkGrey),
                    SetForegroundColor(Color::Cyan),
                    Print(fit_cells(&label, rect.width)),
                    ResetColor
                )?;
            } else {
                let active = index == focus;
                let marker = if active { "▎ " } else { "│ " };
                queue!(
                    bytes,
                    SetForegroundColor(if active { Color::Cyan } else { Color::DarkGrey }),
                    Print(marker),
                    ResetColor
                )?;
                let used = if let Some(line) = preview.lines.get(index) {
                    if let Some(strip) = &line.picture {
                        // Clear old cells first. Native graphics keep the cursor
                        // in place, while block glyphs advance it normally.
                        queue!(bytes, Print(" ".repeat(width + 1)))?;
                        if !obscured {
                            let center = (width - strip.columns) / 2;
                            queue!(bytes, MoveTo((rect.x + 2 + center) as u16, y as u16))?;
                            strip.paint(&mut bytes, y)?;
                            kitty = strip.kitty();
                        }
                        width + 1
                    } else {
                        line.paint(&mut bytes)?;
                        line.width
                    }
                } else {
                    0
                };
                queue!(bytes, Print(" ".repeat(width + 1 - used)))?;
            }
            if *old != bytes {
                if screen.kitty_rows.remove(&y) {
                    graphics::remove(output, y)?;
                }
                if kitty {
                    screen.kitty_rows.insert(y);
                }
                queue!(output, MoveTo(rect.x as u16, y as u16), ResetColor)?;
                output.write_all(&bytes)?;
                std::mem::swap(old, &mut bytes);
                screen
                    .completion
                    .invalidate_underpaint(rect.x, y, rect.width);
                screen.finder.invalidate_underpaint(rect.x, y, rect.width);
                screen.terminal.invalidate_underpaint(rect.x, y, rect.width);
            }
        }
        Ok(())
    }
}

impl ScreenCache {
    pub(super) fn clear_graphics(&mut self, output: &mut impl Write) -> io::Result<()> {
        for row in self.kitty_rows.drain() {
            graphics::remove(output, row)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    fn readme() -> Editor {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
        let mut doc = Document::open(path).unwrap();
        doc.lines.truncate(12);
        Editor::new(doc)
    }

    fn draw(e: &mut Editor) -> String {
        let mut bytes = Vec::new();
        e.draw_at(&mut bytes, 120, 36).unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn readme_picture_renders_in_terminal_and_switches_theme() {
        crossterm::style::force_color_output(true);
        let mut e = readme();
        e.command("md images blocks");
        e.command("md dark");
        let dark = draw(&mut e);
        assert!(dark.contains('▀') && !dark.contains("Image · "));
        assert!(e.markdown.browser.is_none());
        assert!(!draw(&mut e).contains('▀'));
        e.command("md light");
        let light = draw(&mut e);
        assert!(light.contains('▀'));
        assert!(!e.markdown.graphics.dark);
        assert!(light.len() < dark.len());
        e.command("md images off");
        let fallback = draw(&mut e);
        assert!(fallback.contains("Image · Vimacs") && !fallback.contains('▀'));
    }

    #[test]
    fn native_strips_repaint_and_disappear_on_overlay_or_close() {
        let mut e = readme();
        e.command("md images kitty");
        let n = draw(&mut e).matches("\x1b_Ga=T").count();
        assert!(n > 1);
        assert!(!draw(&mut e).contains("\x1b_G"));
        e.open_buffer_picker();
        assert_eq!(draw(&mut e).matches("\x1b_Ga=d").count(), n);
        e.buffer_picker = None;
        assert_eq!(draw(&mut e).matches("\x1b_Ga=T").count(), n);
        e.command("md images iterm");
        let switched = draw(&mut e);
        assert_eq!(switched.matches("\x1b_Ga=d").count(), n);
        assert_eq!(switched.matches("\x1b]1337;File=").count(), n);
        e.command("md images kitty");
        draw(&mut e);
        e.command("md off");
        assert_eq!(draw(&mut e).matches("\x1b_Ga=d").count(), n);
    }

    #[test]
    fn markdown_png_in_a_named_document_replaces_the_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        image::RgbaImage::from_pixel(48, 32, image::Rgba([255, 0, 0, 255]))
            .save(tmp.path().join("a b.png"))
            .unwrap();
        let mut e = Editor::new(Document::from_text(
            "![demo](a%20b.png)\n\n![absent](missing.png)",
        ));
        e.command("md images blocks");
        assert!(draw(&mut e).contains("demo"));
        e.doc.path = Some(tmp.path().join("file.md"));
        let screen = draw(&mut e);
        assert!(screen.contains('▀'));
        assert_eq!(
            e.markdown
                .lines
                .iter()
                .filter(|l| l.picture.is_some())
                .count(),
            2
        );
        assert!(screen.contains("absent"));
    }
}
