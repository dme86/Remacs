//! Optional single-row buffer strip between status and minibuffer.
use super::*;

impl Editor {
    pub(super) fn bufferline_action(&mut self, args: &str) {
        self.bufferline = match args {
            "on" => true,
            "off" => false,
            "" | "toggle" => !self.bufferline,
            _ => {
                self.message = "Use :bufferline on, off or toggle".into();
                return;
            }
        };
        self.message = if self.bufferline {
            "Buffer line on · Ctrl+P switch"
        } else {
            "Buffer line off"
        }
        .into();
    }

    fn buffer_strip(&self, width: usize) -> String {
        let label = |i: usize| {
            let d = self.slot_doc(i);
            let name = d
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("[No Name]");
            let name = code_tools::plain(name, 32);
            format!(
                " {}{} {}{} ",
                if i == self.active_slot { "▶" } else { "" },
                i + 1,
                if d.dirty { "●" } else { "" },
                name
            )
        };
        let mut start = self.active_slot;
        let mut end = start + 1;
        let mut strip = label(start);
        let fits = |s: &str| UnicodeWidthStr::width(s) + 4 <= width;
        loop {
            let mut changed = false;
            if start > 0 {
                let left = format!("{}│{strip}", label(start - 1));
                if fits(&left) {
                    strip = left;
                    start -= 1;
                    changed = true;
                }
            }
            if end < self.slots.len() {
                let right = format!("{strip}│{}", label(end));
                if fits(&right) {
                    strip = right;
                    end += 1;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if start > 0 && width > 10 {
            strip.insert_str(0, "‹ ");
        }
        if end < self.slots.len() {
            strip.push_str(" ›");
        }
        fit_cells(&strip, width)
    }

    pub(super) fn paint_bufferline(
        &mut self,
        out: &mut impl Write,
        width: usize,
        row: u16,
    ) -> io::Result<()> {
        let text = self.buffer_strip(width);
        if self.screen.bufferline.as_ref() != Some(&text) {
            queue!(
                out,
                MoveTo(0, row),
                SetBackgroundColor(Color::Rgb {
                    r: 34,
                    g: 35,
                    b: 44
                }),
                SetForegroundColor(Color::Cyan),
                Print(&text),
                ResetColor
            )?;
            self.screen.bufferline = Some(text);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strip_tracks_active_dirty_files_and_preserves_splits_and_minibuffer() {
        let mut e = Editor::new(Document::empty());
        e.doc.path = Some("one.txt".into());
        e.doc.insert('x');
        e.open("two-不存在.txt".into());
        e.command("bufferline on");
        assert!(e.window_split());
        let mut out = Vec::new();
        e.draw_at(&mut out, 100, 24).unwrap();
        let mut vt = vt100::Parser::new(24u16.try_into().unwrap(), 100u16.try_into().unwrap(), 0);
        vt.process(&out);
        let screen = vt.screen().contents();
        assert!(
            screen.contains("1 ●one.txt") && screen.contains("▶2 two-不存在.txt"),
            "{screen}"
        );
        assert_eq!(e.current_layout()[0].height, 22);
        e.switch_buffer(0);
        e.command("command_prompt");
        out.clear();
        e.draw_at(&mut out, 100, 24).unwrap();
        vt.process(&out);
        assert!(vt.screen().contents().contains("▶1 ●one.txt"));
        assert_eq!(vt.screen().cursor_position(), (23, 1));
        e.command("bufferline off");
        out.clear();
        e.draw_at(&mut out, 100, 24).unwrap();
        vt.process(&out);
        assert!(!vt.screen().contents().contains("▶1 ●one.txt"));
        assert_eq!(e.current_layout()[0].height, 23);
    }
}
