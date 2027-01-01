//! Drive visibility from the existing event loop, independent of terminal idle timeouts.
use super::*;
use crossterm::cursor::SetCursorStyle;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Blink,
    Steady,
    Terminal,
}

pub(super) struct Cursor {
    mode: Mode,
    interval: u64,
    timeout: u64,
    activity: Instant,
    applied: Option<bool>,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            mode: Mode::Blink,
            interval: 600,
            timeout: 0,
            activity: Instant::now(),
            applied: None,
        }
    }
}

impl Cursor {
    pub fn restart(&mut self) {
        self.activity = Instant::now();
    }

    fn visible(&self, idle: Duration) -> bool {
        self.mode != Mode::Blink
            || (self.timeout != 0 && idle.as_secs() >= self.timeout)
            || (idle.as_millis() / u128::from(self.interval)).is_multiple_of(2)
    }

    pub fn paint(&mut self, out: &mut impl Write, child_cursor: Option<bool>) -> io::Result<()> {
        // A terminal popup owns its own cursor visibility.
        let native = child_cursor.is_some() || self.mode == Mode::Terminal;
        if self.applied != Some(native) {
            let style = if native {
                SetCursorStyle::DefaultUserShape
            } else {
                SetCursorStyle::SteadyBlock
            };
            queue!(out, style)?;
            self.applied = Some(native);
        }
        // The frame starts with Hide. Only expose the final editing position.
        if child_cursor.unwrap_or_else(|| self.visible(self.activity.elapsed())) {
            queue!(out, Show)?;
        }
        Ok(())
    }

    pub fn configure(&mut self, args: &str) -> String {
        let words = args.split_whitespace().collect::<Vec<_>>();
        match words.as_slice() {
            [] => {}
            ["reset"] => *self = Self::default(),
            ["blink", "on"] => {
                self.mode = Mode::Blink;
                self.timeout = 0;
            }
            ["blink", "off"] => self.mode = Mode::Steady,
            ["blink", "terminal"] => self.mode = Mode::Terminal,
            ["interval", ms] => match ms.parse::<u64>() {
                Ok(n @ 100..=5000) => self.interval = n,
                _ => return "Cursor interval must be 100–5000 ms".into(),
            },
            ["timeout", secs] => match secs.parse::<u64>() {
                Ok(n) => {
                    self.timeout = n;
                    self.mode = Mode::Blink;
                }
                _ => return "Cursor timeout must be a whole number of seconds".into(),
            },
            _ => {
                return "Use :cursor blink on/off/terminal | interval MS | timeout SEC | reset"
                    .into()
            }
        }
        self.restart();
        match self.mode {
            Mode::Steady => "Cursor · steady block".into(),
            Mode::Terminal => "Cursor · terminal default".into(),
            Mode::Blink => {
                let stop = if self.timeout == 0 {
                    "no timeout".into()
                } else {
                    format!("steady after {} s", self.timeout)
                };
                format!("Cursor · blink every {} ms · {stop}", self.interval)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blink_continues_until_configured_timeout() {
        let mut c = Cursor::default();
        for start in [0, 6000, 3600000] {
            assert!(c.visible(Duration::from_millis(start)));
            assert!(!c.visible(Duration::from_millis(start + 600)));
        }
        c.configure("interval 250");
        c.configure("timeout 2");
        assert!(!c.visible(Duration::from_millis(1750)));
        assert!(c.visible(Duration::from_millis(2250)));
        c.configure("timeout 0");
        assert!(!c.visible(Duration::from_millis(2250)));
        c.configure("interval 0");
        assert_eq!(c.interval, 250);
        c.configure("blink off");
        assert!(c.visible(Duration::from_millis(250)));
    }

    #[test]
    fn commands_input_and_child_cursor_respect_visibility() {
        let mut editor = Editor::new(Document::empty());
        editor.command("cursor interval 5000");
        assert_eq!(editor.cursor.interval, 5000);
        editor.cursor.activity = Instant::now() - Duration::from_secs(6);
        let mut parser = vt100::Parser::new(20.try_into().unwrap(), 80.try_into().unwrap(), 0);
        let mut frame = Vec::new();
        editor.draw_at(&mut frame, 80, 20).unwrap();
        parser.process(&frame);
        assert!(parser.screen().hide_cursor());
        editor.key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE), 18);
        frame.clear();
        editor.draw_at(&mut frame, 80, 20).unwrap();
        parser.process(&frame);
        assert!(!parser.screen().hide_cursor());
        frame.clear();
        editor.cursor.paint(&mut frame, Some(false)).unwrap();
        assert!(!frame.ends_with(b"\x1b[?25h"));
        editor.cursor.paint(&mut frame, Some(true)).unwrap();
        assert!(frame.ends_with(b"\x1b[?25h"));
    }
}
