//! Keep desktop selection ownership alive. Headless unit tests use memory only.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Clipboard {
    // Don't paste stale desktop contents after a failed export.
    local_only: bool,
    #[cfg(not(test))]
    osc52: bool,
    #[cfg(not(test))]
    system: Option<arboard::Clipboard>,
    #[cfg(test)]
    text: Option<String>,
    #[cfg(test)]
    pub fail_writes: bool,
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            #[cfg(not(test))]
            osc52: std::env::var("VIMACS_CLIPBOARD").as_deref() == Ok("osc52"),
            ..Self::default()
        }
    }

    #[cfg(not(test))]
    fn native<T>(
        &mut self,
        mut operation: impl FnMut(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        // Recreate a broken connection once. Always keep a successful one alive.
        let mut attempt = || {
            if self.system.is_none() {
                self.system = Some(arboard::Clipboard::new()?);
            }
            let result = operation(self.system.as_mut().expect("initialized"));
            if result.is_err() {
                self.system = None;
            }
            result
        };
        attempt()
            .or_else(|_| attempt())
            .map_err(|error| error.to_string())
    }

    pub fn read(&mut self) -> Result<String, String> {
        if self.local_only {
            return Err("Using internal register".into());
        }
        #[cfg(test)]
        {
            self.text.clone().ok_or_else(|| "Clipboard is empty".into())
        }
        #[cfg(not(test))]
        {
            if self.osc52 {
                return Err("OSC 52 is write-only".into());
            }
            self.native(|clipboard| match clipboard.get_text() {
                // A cleared clipboard or image must never replay an old yank.
                Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
                result => result,
            })
        }
    }

    pub fn write(&mut self, text: &str) -> Result<&'static str, String> {
        self.local_only = true;
        #[cfg(test)]
        {
            if self.fail_writes {
                return Err("Test clipboard unavailable".into());
            }
            self.text = Some(text.to_owned());
        }
        #[cfg(not(test))]
        {
            if self.osc52 {
                // No acknowledgement or remote reads. Keep p/P local.
                send_osc52(io::stdout().lock(), text).map_err(|err| err.to_string())?;
                return Ok("sent to terminal via OSC 52");
            }
            self.write_desktop(text)?;
        }
        self.local_only = false;
        Ok("system clipboard")
    }

    #[cfg(not(test))]
    fn write_desktop(&mut self, text: &str) -> Result<(), String> {
        // These helpers own the selection even after the editor exits.
        #[cfg(target_os = "linux")]
        if let Some((program, args)) = linux_writer(
            std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()),
            std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()),
        ) {
            if pipe_copy(Command::new(program).args(args), text).is_ok() {
                return Ok(());
            }
        }

        let result = self.native(|clipboard| clipboard.set_text(text));
        #[cfg(target_os = "macos")]
        let result = result.or_else(|error| {
            pipe_copy(
                Command::new("/usr/bin/pbcopy").env("LC_ALL", "en_US.UTF-8"),
                text,
            )
            .map_err(|e| format!("{error}, pbcopy: {e}"))
        });
        result
    }
}

#[cfg(any(test, target_os = "linux"))]
fn linux_writer(wayland: bool, x11: bool) -> Option<(&'static str, &'static [&'static str])> {
    if wayland {
        Some(("wl-copy", &["--type", "text/plain;charset=utf-8"]))
    } else if x11 {
        Some(("xclip", &["-selection", "clipboard", "-in"]))
    } else {
        None
    }
}

// Pipe literal UTF-8 through stdin, never through shell arguments. Bound both
// the pipe write (which can block on large yanks) and the child process.
fn pipe_copy(command: &mut Command, text: &str) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        // The helper may keep serving clipboard requests after Vimacs exits.
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(1);
    let bytes = text.as_bytes().to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(&bytes));
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() && writer.is_finished() => {
                return writer
                    .join()
                    .map_err(|_| io::Error::other("clipboard writer failed"))?;
            }
            Ok(Some(status)) if !status.success() => {
                return Err(io::Error::other(status.to_string()))
            }
            Ok(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(result
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
            }
        }
    }
}

fn send_osc52(mut out: impl Write, text: &str) -> io::Result<()> {
    write!(out, "\x1b]52;c;{}\x07", STANDARD.encode(text))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc52_encodes_control_characters_and_preserves_newlines() {
        let mut bytes = vec![];
        let text = "ß\n世界\x1b\x07\n";
        send_osc52(&mut bytes, text).unwrap();
        let data = bytes
            .strip_prefix(b"\x1b]52;c;")
            .unwrap()
            .strip_suffix(b"\x07")
            .unwrap();
        assert_eq!(STANDARD.decode(data).unwrap(), text.as_bytes());
    }

    #[test]
    fn linux_prefers_wayland_and_uses_clipboard_not_primary() {
        assert_eq!(linux_writer(true, true).unwrap().0, "wl-copy");
        assert_eq!(
            linux_writer(false, true).unwrap().1,
            ["-selection", "clipboard", "-in"]
        );
        assert!(linux_writer(false, false).is_none());
    }

    #[test]
    fn stalled_helper_cannot_block_a_large_yank_forever() {
        let err = pipe_copy(Command::new("sleep").arg("15"), &"x".repeat(1_000_000)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn helper_handles_large_input_and_reports_failure() {
        pipe_copy(&mut Command::new("cat"), &"ß\n".repeat(100_000)).unwrap();
        assert!(pipe_copy(&mut Command::new("false"), "test").is_err());
    }
}
