//! Resources belong to a Lua registration owner. Only committed actions get
//! here. Background workers communicate through bounded, per-job channels.
use super::*;
use mlua::Table;
use std::{
    collections::BTreeMap,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

type Reply = Result<(i32, String, String), String>;
struct Job {
    owner: String,
    rx: Receiver<Reply>,
    cancel: mpsc::Sender<()>,
    repeat: bool,
}
impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
    }
}

fn capture(mut pipe: impl io::Read) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    while let Ok(n) = pipe.read(&mut chunk) {
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n.min(1048576 - bytes.len())]);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn run(argv: Vec<String>, cwd: PathBuf, cancel: &Receiver<()>) -> Reply {
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || capture(stdout));
    let err = thread::spawn(move || capture(stderr));
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok((
                status.code().unwrap_or(-1),
                out.join().unwrap_or_default(),
                err.join().unwrap_or_default(),
            ));
        }
        if cancel.recv_timeout(Duration::from_millis(20)).is_ok() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
    }
}

#[derive(Default)]
pub(super) struct Resources {
    pub headless: bool,
    pub error: Option<String>,
    jobs: BTreeMap<u64, Job>,
    status: BTreeMap<String, String>,
    view: Option<View>,
}
struct View {
    owner: String,
    title: String,
    lines: Vec<String>,
    position: String,
    width: usize,
    height: usize,
    token: Option<u64>,
    selected: usize,
}

fn clean(s: String) -> String {
    s.chars().filter(|c| !c.is_control()).take(4096).collect()
}

impl Resources {
    pub fn pending(&self) -> bool {
        !self.jobs.is_empty()
    }
    pub fn visible(&self) -> bool {
        self.view.is_some()
    }
    pub fn status(&self) -> String {
        self.status.values().cloned().collect::<Vec<_>>().join(" ")
    }
    pub fn paint(&self, out: &mut impl Write, cols: u16, rows: u16) -> io::Result<()> {
        let Some(v) = &self.view else { return Ok(()) };
        let (w, h) = (cols as usize, rows.saturating_sub(2) as usize);
        if w < 4 || h < 2 {
            return Ok(());
        }
        let width = (w * v.width / 100).clamp(4, w);
        let height = (h * v.height / 100).clamp(2, h);
        let x = match v.position.as_str() {
            "left" => 0,
            "right" => w - width,
            _ => (w - width) / 2,
        };
        let y = match v.position.as_str() {
            "top" => 0,
            "bottom" => h - height,
            _ => (h - height) / 2,
        };
        let start = v.selected.saturating_sub(height - 2);
        for i in 0..height {
            let line = if i == 0 {
                &v.title
            } else {
                v.lines.get(start + i - 1).map_or("", String::as_str)
            };
            let active = i > 0 && start + i - 1 == v.selected && v.token.is_some();
            queue!(
                out,
                MoveTo(x as u16, (y + i) as u16),
                SetBackgroundColor(if active {
                    Color::DarkBlue
                } else if i == 0 {
                    Color::DarkCyan
                } else {
                    Color::DarkGrey
                }),
                SetForegroundColor(Color::White),
                Print(fit_cells(line, width)),
                ResetColor
            )?;
        }
        queue!(out, crossterm::cursor::Hide)
    }
}

impl Editor {
    pub(super) fn extension(&mut self, a: Table) -> mlua::Result<()> {
        let owner = a.get::<String>("owner")?;
        let kind = a.get::<String>("kind")?;
        match kind.as_str() {
            "release" | "clear" => {
                if kind == "release" {
                    self.extensions.jobs.retain(|_, job| job.owner != owner);
                }
                self.extensions.status.remove(&owner);
                if self
                    .extensions
                    .view
                    .as_ref()
                    .is_some_and(|v| v.owner == owner)
                {
                    self.extensions.view = None;
                    self.screen.size = None;
                }
                self.gutter(a)?;
            }
            "status" => {
                self.extensions.status.insert(owner, clean(a.get("text")?));
            }
            "view" => {
                let lines = a
                    .get::<Vec<String>>("lines")?
                    .into_iter()
                    .map(clean)
                    .collect();
                let view = View {
                    owner,
                    title: clean(a.get("title")?),
                    lines,
                    position: a.get("position")?,
                    width: a.get::<usize>("width")?.clamp(1, 100),
                    height: a.get::<usize>("height")?.clamp(1, 100),
                    token: a.get("token")?,
                    selected: 0,
                };
                self.extensions.view = Some(view);
                self.screen.size = None;
            }
            "cancel" => {
                let token = a.get::<u64>("token")?;
                if self
                    .extensions
                    .jobs
                    .get(&token)
                    .is_some_and(|j| j.owner == owner)
                {
                    self.extensions.jobs.remove(&token);
                }
            }
            _ => {
                if self.extensions.jobs.len() >= 64 {
                    return Err(mlua::Error::external("job limit reached"));
                }
                let token = a.get::<u64>("token")?;
                let argv = a.get::<Option<Vec<String>>>("argv")?.unwrap_or_default();
                let cwd = a
                    .get::<Option<String>>("cwd")?
                    .map(PathBuf::from)
                    .unwrap_or_else(|| self.project_root());
                let watch = a.get::<Option<String>>("path")?.map(PathBuf::from);
                let repeat = watch.is_some();
                let delay = Duration::from_millis(a.get::<u64>("ms")?.clamp(1, 86400000));
                let (tx, rx) = mpsc::sync_channel(1);
                let (cancel, stop) = mpsc::channel();
                thread::spawn(move || {
                    if !argv.is_empty() {
                        let _ = tx.send(run(argv, cwd, &stop));
                        return;
                    }
                    let stamp = || {
                        watch
                            .as_ref()
                            .and_then(|p| std::fs::metadata(p).ok())
                            .map(|m| (m.len(), m.modified().ok()))
                    };
                    let mut before = stamp();
                    while let Err(mpsc::RecvTimeoutError::Timeout) = stop.recv_timeout(delay) {
                        let after = stamp();
                        if !repeat || before != after {
                            before = after;
                            let _ = tx.try_send(Ok((0, String::new(), String::new())));
                            if !repeat {
                                break;
                            }
                        }
                    }
                });
                self.extensions.jobs.insert(
                    token,
                    Job {
                        owner,
                        rx,
                        cancel,
                        repeat,
                    },
                );
            }
        }
        Ok(())
    }

    pub(super) fn poll_extensions(&mut self) {
        let mut ready = Vec::new();
        self.extensions
            .jobs
            .retain(|token, job| match job.rx.try_recv() {
                Ok(reply) => {
                    ready.push((*token, reply));
                    job.repeat
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
            });
        for (token, reply) in ready {
            self.emit_lua(&format!("job-{token}"), |data| match reply {
                Ok((code, out, err)) => {
                    data.set("code", code)?;
                    data.set("stdout", out)?;
                    data.set("stderr", err)
                }
                Err(err) => data.set("error", err),
            });
            self.drain_lua_actions();
        }
    }

    pub(super) fn extension_key(&mut self, key: KeyEvent) -> bool {
        let Some(v) = &mut self.extensions.view else {
            return false;
        };
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => v.selected = v.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                v.selected = (v.selected + 1).min(v.lines.len().saturating_sub(1))
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                let token = v.token;
                let selected = v.selected;
                self.extensions.view = None;
                self.screen.size = None;
                if let Some(token) = token {
                    self.emit_lua(&format!("job-{token}"), |data| {
                        if key.code == KeyCode::Enter {
                            data.set("index", selected + 1)?;
                        }
                        Ok(())
                    });
                    self.drain_lua_actions();
                }
            }
            _ => {}
        }
        true
    }
}
