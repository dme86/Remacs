//! Small PTY host for the Lua toggleterm plugin.
//! The Lua plugin owns mappings, commands and visibility. Rust merely launches
//! the command in a real TTY, decodes VT escape sequences and draws a popup.
use std::{
    io::{self, Read, Write},
    num::NonZeroU16,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use crossterm::{
    cursor::MoveTo,
    event::{KeyCode, KeyEvent, KeyModifiers},
    queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use unicode_width::UnicodeWidthChar;

const BG: Color = Color::Rgb {
    r: 33,
    g: 34,
    b: 41,
};
const BORDER: Color = Color::Rgb {
    r: 215,
    g: 153,
    b: 33,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Rect {
    pub fn inner(self) -> (u16, u16) {
        (self.height - 2, self.width - 2)
    }
}

pub fn popup_rect(cols: u16, editor_rows: usize) -> Option<Rect> {
    if cols < 54 || editor_rows < 14 {
        return None;
    }
    let width = ((cols as usize * 9 / 10).max(54)).min(cols as usize - 2) as u16;
    let height = ((editor_rows * 4 / 5).max(12)).min(editor_rows - 2) as u16;
    Some(Rect {
        x: (cols - width) / 2,
        y: ((editor_rows - height as usize) / 2) as u16,
        width,
        height,
    })
}

pub struct Session {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send>,
    writer: Box<dyn Write + Send>,
    receiver: Receiver<Vec<u8>>,
    pub parser: vt100::Parser,
    pub title: String,
    size: (u16, u16), // rows, columns
    waiting: bool,
    startup: Option<(Instant, std::path::PathBuf)>,
}

impl Session {
    pub fn spawn(command: &str, cwd: &Path, title: String, rect: Rect) -> io::Result<Self> {
        match command {
            "shell" => Self::preferred(std::env::var("SHELL").ok().as_deref(), cwd, title, rect),
            "safe-shell" => Self::safe(cwd, rect, false),
            binary => Self::launch(binary, cwd, title, rect, false, false),
        }
    }

    fn preferred(shell: Option<&str>, cwd: &Path, title: String, rect: Rect) -> io::Result<Self> {
        if let Some(binary) = shell.filter(|s| Path::new(s).is_absolute()) {
            match Self::launch(binary, cwd, title, rect, true, false) {
                Ok(session) => return Ok(session),
                Err(error) if cwd.is_dir() => {
                    return Self::safe(cwd, rect, true).map_err(|fallback| {
                        io::Error::other(format!("{error}; /bin/sh: {fallback}"))
                    })
                }
                Err(error) => return Err(error),
            }
        }
        Self::safe(cwd, rect, true)
    }

    fn safe(cwd: &Path, rect: Rect, fallback: bool) -> io::Result<Self> {
        let title = if fallback {
            "Shell unavailable · fallback /bin/sh"
        } else {
            "Safe shell · /bin/sh"
        };
        Self::launch("/bin/sh", cwd, title.into(), rect, true, true)
    }

    fn launch(
        binary: &str,
        cwd: &Path,
        title: String,
        rect: Rect,
        interactive: bool,
        safe: bool,
    ) -> io::Result<Self> {
        if !cwd.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "project directory missing",
            ));
        }
        let (rows, cols) = rect.inner();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(io::Error::other)?;
        let mut builder = CommandBuilder::new(binary);
        if interactive {
            builder.arg("-i");
            builder.env("SHELL", binary);
            builder.env("PWD", cwd);
            builder.env_remove("LINES");
            builder.env_remove("COLUMNS");
        }
        if safe {
            builder.env_remove("ENV");
            builder.env_remove("BASH_ENV");
            builder.env_remove("PROMPT_COMMAND");
            builder.env("PS1", "vimacs $ ");
        }
        builder.cwd(cwd);
        builder.env("TERM", "xterm-256color");
        builder.env("COLORTERM", "truecolor");
        let child = pair
            .slave
            .spawn_command(builder)
            .map_err(io::Error::other)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let writer = pair.master.take_writer().map_err(io::Error::other)?;
        // Bounded channel avoids unbounded memory growth if a hidden shell
        // produces a lot of output. Poll continuously even while hidden.
        let (tx, receiver) = mpsc::sync_channel(64);
        thread::Builder::new()
            .name("vimacs-toggleterm-pty".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    };
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            master: pair.master,
            child,
            writer,
            receiver,
            parser: vt100::Parser::new(
                NonZeroU16::new(rows).unwrap(),
                NonZeroU16::new(cols).unwrap(),
                1000,
            ),
            title,
            size: (rows, cols),
            waiting: interactive,
            startup: (interactive && !safe).then(|| (Instant::now(), cwd.to_owned())),
        })
    }

    pub fn resize(&mut self, rect: Rect) -> io::Result<()> {
        let size = rect.inner();
        if self.size == size {
            return Ok(());
        }
        self.master
            .resize(PtySize {
                rows: size.0,
                cols: size.1,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io::Error::other)?;
        self.parser.set_size(
            NonZeroU16::new(size.0).unwrap(),
            NonZeroU16::new(size.1).unwrap(),
        );
        self.size = size;
        Ok(())
    }

    /// Process a limited number of chunks to avoid starving keyboard input.
    pub fn poll(&mut self) -> io::Result<bool> {
        for _ in 0..64 {
            match self.receiver.try_recv() {
                Ok(bytes) => {
                    self.parser.process(&bytes);
                    if self.waiting && !self.parser.screen().contents().trim().is_empty() {
                        self.waiting = false;
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        // Never replace a live shell or replay typed commands. Retry only
        // an early exit before any user input, once, in the same project.
        if self
            .startup
            .as_ref()
            .is_some_and(|(start, _)| start.elapsed() >= Duration::from_secs(3))
        {
            self.startup = None;
        }
        if self.child.try_wait()?.is_none() {
            return Ok(false);
        }
        if let Some((_, cwd)) = self.startup.take() {
            let rect = Rect {
                x: 0,
                y: 0,
                width: self.size.1 + 2,
                height: self.size.0 + 2,
            };
            *self = Self::safe(&cwd, rect, true)?;
            return Ok(false);
        }
        Ok(true)
    }

    pub fn input(&mut self, event: KeyEvent) -> io::Result<()> {
        let encoded = encode_key(event, self.parser.screen().application_cursor());
        if !encoded.is_empty() {
            self.startup = None;
            self.writer.write_all(&encoded)?;
            self.writer.flush()?;
        }
        Ok(())
    }

    pub fn paste(&mut self, text: &str) -> io::Result<()> {
        self.startup = None;
        self.writer.write_all(text.as_bytes())?;
        self.writer.flush()
    }

    pub fn cursor(&self, rect: Rect) -> (u16, u16) {
        let (row, col) = self.parser.screen().cursor_position();
        (
            rect.x + 1 + col.min(rect.width - 3),
            rect.y + 1 + row.min(rect.height - 3),
        )
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Encode the keys needed by interactive full-screen terminal programs.
/// Esc remains a normal child key; Ctrl+T to hide is dispatched by the host
/// before reaching this function.
pub fn encode_key(event: KeyEvent, application_cursor: bool) -> Vec<u8> {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);
    let shift = event.modifiers.contains(KeyModifiers::SHIFT);
    let code = match event.code {
        KeyCode::Char(c) if ctrl && c.is_ascii_alphabetic() => {
            vec![c.to_ascii_lowercase() as u8 - b'a' + 1]
        }
        KeyCode::Char(' ') if ctrl => vec![0],
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => b"\r".to_vec(),
        KeyCode::Tab if shift => b"\x1b[Z".to_vec(),
        KeyCode::Tab => b"\t".to_vec(),
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => match (application_cursor, ctrl, alt) {
            (_, true, _) => b"\x1b[1;5A".to_vec(),
            (_, _, true) => b"\x1b[1;3A".to_vec(),
            (true, _, _) => b"\x1bOA".to_vec(),
            _ => b"\x1b[A".to_vec(),
        },
        KeyCode::Down => match (application_cursor, ctrl, alt) {
            (_, true, _) => b"\x1b[1;5B".to_vec(),
            (_, _, true) => b"\x1b[1;3B".to_vec(),
            (true, _, _) => b"\x1bOB".to_vec(),
            _ => b"\x1b[B".to_vec(),
        },
        KeyCode::Right => {
            if ctrl {
                b"\x1b[1;5C".to_vec()
            } else {
                b"\x1b[C".to_vec()
            }
        }
        KeyCode::Left => {
            if ctrl {
                b"\x1b[1;5D".to_vec()
            } else {
                b"\x1b[D".to_vec()
            }
        }
        KeyCode::Home => b"\x1b[H".to_vec(),
        KeyCode::End => b"\x1b[F".to_vec(),
        KeyCode::Delete => b"\x1b[3~".to_vec(),
        KeyCode::Insert => b"\x1b[2~".to_vec(),
        KeyCode::PageUp => b"\x1b[5~".to_vec(),
        KeyCode::PageDown => b"\x1b[6~".to_vec(),
        KeyCode::F(n) if (1..=4).contains(&n) => vec![0x1b, b'O', b'P' + n - 1],
        KeyCode::F(n) if (5..=12).contains(&n) => format!(
            "\x1b[{}~",
            [15, 17, 18, 19, 20, 21, 23, 24][(n - 5) as usize]
        )
        .into_bytes(),
        _ => Vec::new(),
    };
    if alt && !code.is_empty() && !matches!(event.code, KeyCode::Up | KeyCode::Down) {
        let mut out = vec![0x1b];
        out.extend_from_slice(&code);
        out
    } else {
        code
    }
}

#[derive(Default)]
pub struct PopupCache {
    rect: Option<Rect>,
    rows: Vec<Option<String>>,
}

impl PopupCache {
    pub fn set_rect(&mut self, next: Option<Rect>) -> Option<Rect> {
        if self.rect == next {
            return None;
        }
        let old = self.rect;
        self.rect = next;
        self.rows.clear();
        old
    }

    pub fn invalidate_underpaint(&mut self, x: usize, y: usize, width: usize) {
        let Some(rect) = self.rect else {
            return;
        };
        if width == 0
            || x >= (rect.x + rect.width) as usize
            || x.saturating_add(width) <= rect.x as usize
        {
            return;
        }
        if let Some(local) = y.checked_sub(rect.y as usize) {
            if let Some(row) = self.rows.get_mut(local) {
                *row = None;
            }
        }
    }

    pub fn paint(&mut self, out: &mut impl Write, rect: Rect, session: &Session) -> io::Result<()> {
        self.rows.resize_with(rect.height as usize, || None);
        let interior = (rect.width - 2) as usize;
        // Query rows just once. VT100 may output SGR formatting; never emit
        // the child stream's raw cursor-addressing sequences into Vimacs.
        let content: Vec<String> = session
            .parser
            .screen()
            .rows_formatted(0, rect.width - 2)
            .collect();
        let title = format!("─ {} ", session.title);
        for (i, painted) in self.rows.iter_mut().enumerate() {
            let line = if i == 0 {
                let text = fit(&title, interior);
                format!("╭{text}╮")
            } else if i == rect.height as usize - 1 {
                format!("╰{}╯", "─".repeat(interior))
            } else if i == 1 && session.waiting {
                crate::fit_cells(" Starting shell…  Ctrl+T then :terminal safe", interior)
            } else {
                content.get(i - 1).cloned().unwrap_or_default()
            };
            if painted.as_ref() == Some(&line) {
                continue;
            }
            let y = rect.y + i as u16;
            if i == 0 || i == rect.height as usize - 1 {
                queue!(
                    out,
                    MoveTo(rect.x, y),
                    SetBackgroundColor(BG),
                    SetForegroundColor(BORDER),
                    Print(&line),
                    ResetColor
                )?;
            } else {
                // The PTY uses the outer terminal's default background after
                // SGR 0/49. Use that same default for gaps and trailing cells,
                // keeping the popup theme confined to the frame.
                queue!(
                    out,
                    MoveTo(rect.x, y),
                    SetBackgroundColor(BG),
                    SetForegroundColor(BORDER),
                    Print("│"),
                    ResetColor,
                    Print(" ".repeat(interior)),
                    SetBackgroundColor(BG),
                    SetForegroundColor(BORDER),
                    Print("│"),
                    ResetColor,
                    MoveTo(rect.x + 1, y),
                    Print(&line),
                    ResetColor
                )?;
            }
            *painted = Some(line);
        }
        Ok(())
    }
}

fn fit(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for ch in text.chars() {
        let cells = UnicodeWidthChar::width(ch).unwrap_or(0);
        if n + cells > width {
            break;
        }
        n += cells;
        out.push(ch);
    }
    out.push_str(&"─".repeat(width - n));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    #[test]
    fn popup_bounds_and_dimensions() {
        let rect = popup_rect(120, 37).unwrap();
        assert!(rect.x > 0 && rect.y > 0);
        assert!(rect.x + rect.width <= 120);
        assert!(rect.y as usize + rect.height as usize <= 37);
        assert!(rect.inner().0 >= 10);
        assert_eq!(popup_rect(50, 38), None);
        assert_eq!(popup_rect(90, 12), None);
    }

    #[test]
    fn arrow_and_control_keys_are_encoded_for_tui_children() {
        let key = |code, mods| encode_key(KeyEvent::new(code, mods), false);
        assert_eq!(key(KeyCode::Char('j'), KeyModifiers::NONE), b"j");
        assert_eq!(key(KeyCode::Char('g'), KeyModifiers::CONTROL), b"\x07");
        assert_eq!(key(KeyCode::Enter, KeyModifiers::NONE), b"\r");
        assert_eq!(key(KeyCode::Esc, KeyModifiers::NONE), b"\x1b");
        assert_eq!(key(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
        assert_eq!(key(KeyCode::Char('j'), KeyModifiers::ALT), b"\x1bj");
        assert_eq!(key(KeyCode::Backspace, KeyModifiers::NONE), b"\x7f");
        assert_eq!(key(KeyCode::Tab, KeyModifiers::SHIFT), b"\x1b[Z");
    }

    #[cfg(unix)]
    #[test]
    fn fallback_shell_is_interactive_and_runs_in_the_requested_project() {
        let project = tempfile::tempdir().unwrap();
        let cwd = project.path();
        std::fs::write(cwd.join("project-marker"), "").unwrap();
        let rect = popup_rect(100, 35).unwrap();
        for shell in [
            None,
            Some(""),
            Some("/missing/vimacs-shell"),
            Some("/usr/bin/false"),
        ] {
            let mut session = Session::preferred(shell, cwd, "startup".into(), rect).unwrap();
            let mut frame = Vec::new();
            PopupCache::default()
                .paint(&mut frame, rect, &session)
                .unwrap();
            assert!(String::from_utf8(frame).unwrap().contains("Starting shell"));
            let wait = |session: &mut Session, text: &str| {
                for _ in 0..250 {
                    assert!(!session.poll().unwrap());
                    if session.parser.screen().contents().contains(text) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                panic!("Missing {text} in {:?}", session.parser.screen().contents());
            };
            wait(&mut session, "vimacs $");
            assert!(session.title.contains("fallback"));
            session
                .paste("test -t 0 && test -f project-marker && printf 'READY_%s\\n' HERE\r")
                .unwrap();
            wait(&mut session, "READY_HERE");
        }
        assert!(Session::preferred(None, &cwd.join("absent"), "test".into(), rect).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn explicit_shell_exit_does_not_restart_the_session() {
        let rect = popup_rect(100, 35).unwrap();
        let mut session =
            Session::preferred(Some("/bin/sh"), &std::env::temp_dir(), "test".into(), rect)
                .unwrap();
        session.paste("exit\r").unwrap();
        for _ in 0..200 {
            if session.poll().unwrap() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("exit did not end the session");
    }

    #[cfg(unix)]
    #[test]
    fn real_pty_is_interactive_and_popup_repaints_only_changed_rows() {
        let cwd = std::env::temp_dir();
        let rect = popup_rect(100, 35).unwrap();
        let mut session =
            Session::spawn("/bin/sh", &cwd, "dme :: integration terminal".into(), rect).unwrap();

        // Run a command inside a genuine PTY, rather than just mocking VT
        // output. This catches broken pipe setup and reader-thread wiring.
        session
            .writer
            .write_all(b"printf 'PTY_%s\\n' IS_WORKING\r")
            .unwrap();
        session.writer.flush().unwrap();
        let mut found = false;
        for _ in 0..120 {
            session.poll().unwrap();
            if session
                .parser
                .screen()
                .contents()
                .contains("PTY_IS_WORKING")
            {
                found = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(found, "shell output must reach the terminal emulator");

        let mut popup = PopupCache::default();
        popup.set_rect(Some(rect));
        let mut initial = Vec::new();
        popup.paint(&mut initial, rect, &session).unwrap();
        let rendered = String::from_utf8(initial).unwrap();
        assert!(rendered.contains("dme :: integration terminal"));
        assert!(rendered.contains("PTY_IS_WORKING"));

        let mut idle = Vec::new();
        popup.paint(&mut idle, rect, &session).unwrap();
        assert!(idle.is_empty(), "unchanged PTY rows must not be repainted");

        popup.invalidate_underpaint(rect.x as usize, rect.y as usize + 1, rect.width as usize);
        let mut repaired = Vec::new();
        popup.paint(&mut repaired, rect, &session).unwrap();
        assert!(
            !repaired.is_empty(),
            "overdrawn terminal line must be restored"
        );
        assert_eq!(popup.set_rect(None), Some(rect));
    }

    #[cfg(unix)]
    #[test]
    fn popup_uses_one_default_background_across_tui_resets_and_empty_cells() {
        crossterm::style::force_color_output(true);
        let rect = popup_rect(100, 35).unwrap();
        let mut session =
            Session::spawn("/bin/sh", &std::env::temp_dir(), "test".into(), rect).unwrap();
        session.waiting = false;
        session
            .parser
            .process(b"\x1b[32mFiles\x1b[0m plain\x1b[2;5H\x1b[44mDiff\x1b[49m end\x1b[4;20Hx");
        let mut frame = Vec::new();
        PopupCache::default()
            .paint(&mut frame, rect, &session)
            .unwrap();
        let mut outer = vt100::Parser::new(
            NonZeroU16::new(40).unwrap(),
            NonZeroU16::new(110).unwrap(),
            0,
        );
        outer.process(&frame);
        let (height, width) = rect.inner();
        for row in 0..height {
            for col in 0..width {
                let expected = session.parser.screen().cell(row, col).unwrap();
                let actual = outer
                    .screen()
                    .cell(rect.y + 1 + row, rect.x + 1 + col)
                    .unwrap();
                assert_eq!(
                    actual.bgcolor(),
                    expected.bgcolor(),
                    "row {row}, column {col}"
                );
            }
        }
    }

    #[test]
    fn vt100_handles_lazygit_style_sgr_and_cursor_control() {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(12).unwrap(),
            NonZeroU16::new(80).unwrap(),
            32,
        );
        parser.process(b"\x1b[H\x1b[31mStage changes\x1b[0m\r\n");
        assert!(parser.screen().contents().contains("Stage changes"));
        assert!(parser
            .screen()
            .rows_formatted(0, 80)
            .next()
            .unwrap()
            .contains("Stage changes"));
    }
}
