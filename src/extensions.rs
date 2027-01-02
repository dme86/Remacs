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

const MAX_JOBS: usize = 64;
const MAX_VIEWS: usize = 32;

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

// Drain both pipes in the worker itself. A grandchild may inherit either
// pipe, so a blocking read or join would prevent cancellation indefinitely.
fn nonblocking(pipe: &impl std::os::fd::AsRawFd) -> io::Result<()> {
    let fd = pipe.as_raw_fd();
    // The Child owns this descriptor throughout both calls.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn drain(pipe: &mut impl io::Read, bytes: &mut Vec<u8>) -> io::Result<(bool, bool)> {
    let mut chunk = [0; 16384];
    // Bound a turn even when the producer never stops writing.
    for _ in 0..16 {
        match pipe.read(&mut chunk) {
            Ok(0) => return Ok((true, false)),
            Ok(n) => bytes.extend_from_slice(&chunk[..n.min(1048576 - bytes.len())]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok((false, false)),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok((false, true))
}

fn run(argv: Vec<String>, cwd: PathBuf, cancel: &Receiver<()>) -> Reply {
    use std::os::unix::process::CommandExt;
    if !matches!(cancel.try_recv(), Err(TryRecvError::Empty)) {
        return Err("cancelled".into());
    }
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let result = (|| -> io::Result<_> {
        nonblocking(&stdout)?;
        nonblocking(&stderr)?;
        loop {
            let (done_out, busy_out) = drain(&mut stdout, &mut out)?;
            let (done_err, busy_err) = drain(&mut stderr, &mut err)?;
            // Keep the leader unreaped until EOF so its process group ID
            // cannot be reused while a descendant holds a pipe open.
            if done_out && done_err {
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
            }
            let delay = if busy_out || busy_err {
                Duration::ZERO
            } else {
                Duration::from_millis(10)
            };
            if !matches!(
                cancel.recv_timeout(delay),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return Err(io::Error::other("cancelled"));
            }
        }
    })();
    match result {
        Ok(status) => Ok((
            status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )),
        Err(error) => {
            // process_group(0) made this child leader of its own group.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            let _ = child.wait();
            Err(error.to_string())
        }
    }
}

#[derive(Default)]
pub(super) struct Resources {
    pub headless: bool,
    pub error: Option<String>,
    jobs: BTreeMap<u64, Job>,
    status: BTreeMap<String, String>,
    views: BTreeMap<u64, View>,
    workers: Vec<thread::JoinHandle<()>>,
}
struct View {
    input: bool,
    searchable: bool,
    query: String,
    previews: Vec<Vec<String>>,
    keys: Vec<String>,
    matches: Vec<usize>,
    owner: String,
    title: String,
    lines: Vec<String>,
    position: String,
    width: usize,
    height: usize,
    token: Option<u64>,
    selected: usize,
}

impl View {
    fn filter(&mut self) {
        self.matches = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                (self.query.is_empty() || matches_buffer(l, &self.query)).then_some(i)
            })
            .collect();
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
    }
    fn append(&mut self, s: &str) {
        self.query.push_str(s);
        self.query = clean(std::mem::take(&mut self.query));
        self.selected = 0;
        self.filter();
    }
}

fn clean(s: String) -> String {
    s.chars().filter(|c| !c.is_control()).take(4096).collect()
}

impl Drop for Resources {
    fn drop(&mut self) {
        self.jobs.clear();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}
impl Resources {
    pub fn paste(&mut self, text: &str) {
        if let Some(v) = self
            .views
            .values_mut()
            .next_back()
            .filter(|v| v.input || v.searchable)
        {
            v.append(&text.lines().collect::<Vec<_>>().join(" "));
        }
    }
    pub fn pending(&self) -> bool {
        !self.jobs.is_empty()
    }
    pub fn visible(&self) -> bool {
        !self.views.is_empty()
    }
    pub fn status(&self) -> String {
        self.status.values().cloned().collect::<Vec<_>>().join(" ")
    }
    pub fn paint(&self, out: &mut impl Write, cols: u16, rows: u16) -> io::Result<()> {
        for v in self.views.values() {
            Self::paint_view(v, out, cols, rows)?;
        }
        Ok(())
    }
    fn paint_view(v: &View, out: &mut impl Write, cols: u16, rows: u16) -> io::Result<()> {
        let (w, h) = (cols as usize, rows.saturating_sub(2) as usize);
        if w < 4 || h < 2 {
            return Ok(());
        }
        let width = (w * v.width / 100).clamp(4, w);
        let height = if v.input {
            2
        } else {
            (h * v.height / 100).clamp(2, h)
        };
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
        let header = 1 + usize::from(v.searchable || v.input);
        let start = (v.selected + header + 1).saturating_sub(height);
        let preview = v
            .matches
            .get(v.selected)
            .and_then(|i| v.previews.get(*i))
            .filter(|_| width >= 72);
        let prompt = format!("› {}▏", v.query);
        for i in 0..height {
            let pos = (start + i).saturating_sub(header);
            let line = if i == 0 {
                &v.title
            } else if i < header {
                &prompt
            } else if v.searchable && v.matches.is_empty() && i == header {
                "No matches"
            } else {
                v.matches.get(pos).map_or("", |n| v.lines[*n].as_str())
            };
            let active =
                i >= header && pos == v.selected && v.token.is_some() && !v.matches.is_empty();
            let rendered = if let Some(lines) = preview.filter(|_| i >= header) {
                let left = width * 3 / 5;
                format!(
                    "{} │ {}",
                    fit_cells(line, left),
                    fit_cells(
                        lines.get(i - header).map_or("", String::as_str),
                        width - left - 3
                    )
                )
            } else {
                fit_cells(line, width)
            };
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
                Print(rendered),
                ResetColor
            )?;
        }
        queue!(out, crossterm::cursor::Hide)
    }
}

impl Editor {
    // Simulate predictable failures before retiring a working generation.
    // Include actions already queued by successful siblings, in delivery order.
    // This does not execute editor commands or launch any processes.
    pub(super) fn preflight_lifecycle(&self, actions: Table) -> mlua::Result<()> {
        let mut jobs: BTreeMap<_, _> = self
            .extensions
            .jobs
            .iter()
            .map(|(&id, job)| (id, job.owner.clone()))
            .collect();
        let mut views: BTreeMap<_, _> = self
            .extensions
            .views
            .iter()
            .map(|(&id, view)| (id, view.owner.clone()))
            .collect();
        for action in actions.sequence_values::<Table>() {
            let action = action?;
            let kind = action.get::<String>("kind")?;
            let owner = || action.get::<String>("owner");
            match kind.as_str() {
                "release" | "clear" => {
                    let who = owner()?;
                    views.retain(|_, v| *v != who);
                    if kind == "release" {
                        jobs.retain(|_, v| *v != who);
                    }
                }
                "job" => {
                    jobs.insert(action.get::<u64>("token")?, owner()?);
                    if jobs.len() > MAX_JOBS {
                        return Err(mlua::Error::external("job limit reached"));
                    }
                }
                "view" => {
                    views.insert(action.get::<u64>("id")?, owner()?);
                    if views.len() > MAX_VIEWS {
                        return Err(mlua::Error::external("view limit reached"));
                    }
                }
                "cancel" | "close_view" => {
                    let (map, field) = if kind == "cancel" {
                        (&mut jobs, "token")
                    } else {
                        (&mut views, "id")
                    };
                    let id = action.get::<u64>(field)?;
                    if map.get(&id) == Some(&owner()?) {
                        map.remove(&id);
                    }
                }
                "switch" | "close" | "edit" | "cursor" | "set_lines" | "insert" | "gutter"
                | "decorate" => {
                    let id = action.get::<u64>("id")?;
                    let index = self
                        .buffer_ids
                        .iter()
                        .position(|v| *v == id)
                        .ok_or_else(|| mlua::Error::external("buffer no longer exists"))?;
                    if kind == "edit"
                        && action.get::<u64>("revision")? != self.slot_doc(index).revision
                    {
                        return Err(mlua::Error::external(
                            "buffer changed before transaction commit",
                        ));
                    }
                }
                "window" => {
                    if let Some(id) = action.get::<Option<u64>>("id")? {
                        if !self.windows.iter().any(|window| window.id == id) {
                            return Err(mlua::Error::external("window no longer exists"));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn extension(&mut self, a: Table) -> mlua::Result<()> {
        let owner = a.get::<String>("owner")?;
        let kind = a.get::<String>("kind")?;
        match kind.as_str() {
            "release" | "clear" => {
                if kind == "release" {
                    self.extensions.jobs.retain(|_, job| job.owner != owner);
                }
                self.extensions.status.remove(&owner);
                let before = self.extensions.views.len();
                self.extensions.views.retain(|_, v| {
                    if v.owner != owner {
                        return true;
                    }
                    if let Some(token) = v.token {
                        self.lua.forget_callback(token);
                    }
                    false
                });
                if self.extensions.views.len() != before {
                    self.screen.size = None;
                }
                self.gutter(a)?;
            }
            "status" => {
                self.extensions.status.insert(owner, clean(a.get("text")?));
            }
            "close_view" => {
                let id = a.get::<u64>("id")?;
                if self
                    .extensions
                    .views
                    .get(&id)
                    .is_some_and(|v| v.owner == owner)
                {
                    if let Some(token) = self.extensions.views.remove(&id).and_then(|v| v.token) {
                        self.lua.forget_callback(token);
                    }
                    self.screen.size = None;
                }
            }
            "view" => {
                let id = a.get::<u64>("id")?;
                if self.extensions.views.len() >= MAX_VIEWS {
                    return Err(mlua::Error::external("view limit reached"));
                }

                let lines = a
                    .get::<Vec<String>>("lines")?
                    .into_iter()
                    .map(clean)
                    .collect();
                let mut view = View {
                    input: a.get("input")?,
                    searchable: a.get("searchable")?,
                    query: clean(a.get("query")?),
                    keys: a.get("keys")?,
                    matches: vec![],
                    previews: a
                        .get::<Vec<String>>("previews")?
                        .iter()
                        .map(|s| s.lines().map(|l| clean(l.into())).collect())
                        .collect(),
                    owner,
                    title: clean(a.get("title")?),
                    lines,
                    position: a.get("position")?,
                    width: a.get::<usize>("width")?.clamp(1, 100),
                    height: a.get::<usize>("height")?.clamp(1, 100),
                    token: a.get("token")?,
                    selected: a.get::<usize>("selected")?.saturating_sub(1),
                };
                view.filter();
                self.extensions.views.insert(id, view);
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
                if self.extensions.jobs.len() >= MAX_JOBS {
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
                self.extensions.workers.retain(|w| !w.is_finished());
                let worker = thread::Builder::new()
                    .spawn(move || {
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
                    })
                    .map_err(mlua::Error::external)?;
                self.extensions.workers.push(worker);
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
        let Some((&id, v)) = self.extensions.views.iter_mut().next_back() else {
            return false;
        };
        let typing = v.input || v.searchable;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let action = match key.code {
            KeyCode::Char(c) if ctrl && v.keys.contains(&c.to_string()) => Some(c.to_string()),
            _ => None,
        };
        match key.code {
            KeyCode::Esc | KeyCode::Enter => (),
            _ if action.is_some() => (),
            KeyCode::Char(c) if typing && !ctrl => {
                v.append(&c.to_string());
                return true;
            }
            KeyCode::Backspace if typing => {
                v.query.pop();
                v.selected = 0;
                v.filter();
                return true;
            }
            KeyCode::Char(_) if ctrl => return true,
            KeyCode::Up | KeyCode::Char('k') => {
                v.selected = v.selected.saturating_sub(1);
                return true;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                v.selected = (v.selected + 1).min(v.matches.len().saturating_sub(1));
                return true;
            }
            KeyCode::Char('q') => (),
            _ => return true,
        }
        let selected = v.matches.get(v.selected).copied();
        if key.code == KeyCode::Enter && v.searchable && selected.is_none() {
            return true;
        }
        let v = self.extensions.views.remove(&id).unwrap();
        self.screen.size = None;
        if let Some(token) = v.token {
            self.emit_lua(&format!("job-{token}"), |data| {
                if key.code == KeyCode::Enter || action.is_some() {
                    data.set("query", v.query.as_str())?;
                    data.set("position", v.selected + 1)?;
                    data.set("key", action)?;
                    if v.input {
                        data.set("value", v.query.as_str())?;
                    } else if let Some(n) = selected {
                        data.set("index", n + 1)?;
                    }
                }
                Ok(())
            });
            self.drain_lua_actions();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_after_parent_exit_stops_descendant_holding_pipes() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_owned();
        let (cancel, stop) = mpsc::channel();
        let (done, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            let reply = run(
                vec![
                    "sh".into(),
                    "-c".into(),
                    "(sleep 1; touch escaped) & echo ready > ready; exit 0".into(),
                ],
                cwd,
                &stop,
            );
            done.send(reply).unwrap();
        });
        let start = Instant::now();
        while !dir.path().join("ready").exists() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(10));
        }
        thread::sleep(Duration::from_millis(60));
        cancel.send(()).unwrap();
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap_err(),
            "cancelled"
        );
        worker.join().unwrap();
        thread::sleep(Duration::from_millis(1050));
        assert!(!dir.path().join("escaped").exists());
    }

    #[test]
    fn drains_both_streams_even_after_output_cap() {
        let (_cancel, stop) = mpsc::channel();
        let (code, out, err) = run(
            vec![
                "sh".into(),
                "-c".into(),
                "head -c 1100000 /dev/zero; head -c 1100000 /dev/zero >&2".into(),
            ],
            std::env::temp_dir(),
            &stop,
        )
        .unwrap();
        assert_eq!((code, out.len(), err.len()), (0, 1048576, 1048576));
    }

    fn eval(e: &mut Editor, script: &str) {
        e.with_lua(20, |lua| lua.eval(script)).unwrap();
        e.drain_lua_actions();
    }

    fn lifecycle_editor() -> Editor {
        let mut e = Editor::new(Document::empty());
        eval(
            &mut e,
            r#"
          local v = vimacs
          runs, retired = 0, {}
          v.state.shared = {version=0}
          package.preload.demo = function()
            runs = runs+1
            local version, shared, config = runs, v.state.shared, nil
            return {
              version=version,
              setup=function(opts)
                config=opts
                config.version=version
                shared.version=version
                v.commands.add("version",function() last_command=config.version end)
                v.hooks.add("probe","demo",function() last_hook=version end)
                v.keymap.set("normal","f22","version")
                v.ui.statusline("generation "..version)
                v.async.timer(60000,function() error("unexpected timer") end)
                if overflow then
                  for i=1,33 do v.ui.popup{lines={"too many"}} end
                end
              end,
              teardown=function()
                table.insert(retired,{version,shared.version,require("demo").version})
                -- Simulate destructive cleanup, including a captured table alias.
                config.version=-1
                shared.version=-1
                v.state.shared=nil
                v.commands.remove("version")
                v.keymap.del("normal","f22")
                v.hooks.remove("probe","demo")
                package.loaded.demo=nil
                v.ui.clear()
                v.buffer.insert(nil,"teardown leaked")
                v.async.schedule(function() error("teardown leaked") end)
                if fail_teardown then error("cleanup error") end
              end
            }
          end
          v.plugins.setup({demo={}})
        "#,
        );
        assert_eq!(e.extensions.jobs.len(), 1);
        e
    }

    fn assert_live(e: &mut Editor, version: usize) {
        eval(
            e,
            &format!(
                r#"
            assert(require("demo").version=={version})
            assert(vimacs.state.shared.version=={version})
            assert(vimacs.commands.run("version"))
            vimacs.emit("probe")
            assert(last_command=={version} and last_hook=={version})
            assert(vimacs.keymap.list()["normal:f22"]=="demo")
        "#
            ),
        );
        assert_eq!(e.extensions.status(), format!("generation {version}"));
        assert_eq!(e.extensions.jobs.len(), 1);
        assert!(e.extensions.views.is_empty());
        assert_eq!(e.doc.lsp_text(), "");
    }

    #[test]
    fn retiring_generation_sees_its_state_and_cannot_mutate_replacement() {
        let mut e = lifecycle_editor();
        let old = *e.extensions.jobs.keys().next().unwrap();
        eval(&mut e, "vimacs.plugins.reload('demo')");
        eval(
            &mut e,
            "assert(#retired==1 and table.concat(retired[1],',')=='1,1,1')",
        );
        assert!(!e.extensions.jobs.contains_key(&old));
        assert_live(&mut e, 2);
    }

    #[test]
    fn teardown_error_does_not_poison_next_generation() {
        let mut e = lifecycle_editor();
        eval(&mut e, "fail_teardown=true; vimacs.plugins.reload('demo')");
        assert!(e.message.contains("cleanup error"));
        assert_live(&mut e, 2);
        eval(&mut e, "fail_teardown=false; vimacs.plugins.reload('demo')");
        assert_live(&mut e, 3);
    }

    #[test]
    fn sibling_callback_failure_preserves_earlier_committed_actions() {
        let mut e = lifecycle_editor();
        eval(
            &mut e,
            r#"
          vimacs.hooks.add("replace","reload",function() vimacs.plugins.reload("demo") end)
          vimacs.commands.add("fail",function()
            vimacs.buffer.insert(nil,"discard")
            error("command failed")
          end)
        "#,
        );
        e.emit_lua("replace", |_| Ok(()));
        e.lua_command("fail");
        assert!(e.message.contains("command failed"));
        assert_live(&mut e, 2);
    }

    #[test]
    fn failed_outer_callback_restores_lifecycle_and_discards_release_and_jobs() {
        let mut e = lifecycle_editor();
        let generation = e.lua.generation();
        let old = *e.extensions.jobs.keys().next().unwrap();
        eval(
            &mut e,
            r#"
          vimacs.commands.add("bad",function()
            vimacs.plugins.reload("demo")
            vimacs.buffer.insert(nil,"discard")
            error("outer failure")
          end)
        "#,
        );
        let err = e.with_lua(20, |lua| lua.execute("bad", "")).unwrap_err();
        assert!(err.to_string().contains("outer failure"));
        assert!(e.lua.take_actions().unwrap().is_empty());
        assert_eq!(e.lua.generation(), generation);
        assert!(e.extensions.jobs.contains_key(&old));
        eval(&mut e, "assert(#retired==1 and retired[1][1]==2)");
        assert_live(&mut e, 1);

        // A caught inner error rolls back only its own work.
        eval(
            &mut e,
            r#"
          vimacs.ui.statusline("outer")
          assert(not pcall(vimacs.commands.run,"bad"))
          vimacs.message("survived")
        "#,
        );
        assert_eq!(e.message, "survived");
        assert_eq!(e.extensions.jobs.len(), 1);
        assert!(e.extensions.jobs.contains_key(&old));
        assert_eq!(e.lua.generation(), generation);
        assert!(e.extensions.status().contains("outer"));
        eval(
            &mut e,
            "assert(#retired==2 and retired[2][1]==3 and require('demo').version==1)",
        );
    }

    #[test]
    fn over_limit_replacement_is_rejected_before_releasing_live_resources() {
        let mut e = lifecycle_editor();
        let old = *e.extensions.jobs.keys().next().unwrap();
        let err = e
            .with_lua(20, |lua| {
                lua.eval("overflow=true; vimacs.plugins.reload('demo')")
            })
            .unwrap_err();
        assert!(err.to_string().contains("view limit reached"));
        assert!(e.lua.take_actions().unwrap().is_empty());
        assert!(e.extensions.jobs.contains_key(&old));
        assert_live(&mut e, 1);
        eval(&mut e, "overflow=false; vimacs.plugins.reload('demo')");
        assert_live(&mut e, 3);
    }

    #[test]
    fn failing_lazy_command_can_be_retried_without_orphaned_resources() {
        let mut e = Editor::new(Document::empty());
        eval(
            &mut e,
            r#"
          attempts=0
          package.preload.lazy_test=function()
            return {setup=function()
              attempts=attempts+1
              vimacs.ui.statusline("loaded")
              vimacs.commands.add("activate",function()
                if attempts==1 then error("retry") end
                vimacs.message("activated")
              end)
            end}
          end
          vimacs.plugins.setup({lazy_test={command="activate"}})
        "#,
        );
        eval(&mut e,"assert(not pcall(vimacs.commands.run,'activate')); assert(package.loaded.lazy_test==nil)");
        assert!(e.extensions.status().is_empty());
        eval(
            &mut e,
            "assert(vimacs.commands.run('activate') and attempts==2)",
        );
        assert_eq!(e.extensions.status(), "loaded");
        assert_eq!(e.message, "activated");
    }

    #[test]
    fn independent_view_owners_cannot_close_each_other() {
        let mut e = Editor::new(Document::empty());
        eval(
            &mut e,
            r#"
          vimacs._with_owner("first",function()
            first=vimacs.ui.picker({lines={"a"}},function() error("closed picker") end)
          end)
          vimacs._with_owner("second",function()
            second=vimacs.ui.panel({lines={"b"}})
            assert(first~=second)
            vimacs.ui.close(first)
          end)
        "#,
        );
        assert_eq!(e.extensions.views.len(), 2);
        eval(&mut e, "vimacs._with_owner('first',vimacs.ui.close,first)");
        assert_eq!(e.extensions.views.len(), 1);
        assert_eq!(e.extensions.views.values().next().unwrap().owner, "second");
        eval(&mut e, "vimacs._with_owner('second',vimacs.ui.clear)");
        assert!(!e.extensions.visible());
    }

    #[test]
    fn failed_host_actions_report_limits_and_release_callbacks() {
        let mut e = Editor::new(Document::empty());
        e.extensions.headless = true;
        eval(
            &mut e,
            "for i=1,65 do vimacs.async.timer(60000,function() end) end",
        );
        assert_eq!(e.extensions.jobs.len(), 64);
        assert!(e.extensions.error.take().unwrap().contains("job limit"));
        eval(
            &mut e,
            "assert(not vimacs.async.cancel(65)); for i=1,64 do assert(vimacs.async.cancel(i)) end",
        );
        assert!(e.extensions.jobs.is_empty());
        eval(
            &mut e,
            "for i=1,33 do vimacs.ui.picker({lines={'a'}},function() end) end",
        );
        assert_eq!(e.extensions.views.len(), 32);
        assert!(e.extensions.error.take().unwrap().contains("view limit"));
        eval(&mut e, "vimacs.ui.clear()");
        eval(
            &mut e,
            "for _,x in ipairs(vimacs.plugins.inspect()) do assert(not x.name:match('^job%-')) end",
        );
    }

    #[test]
    fn range_replacement_splices_only_selected_lines_and_rejects_stale_revisions() {
        let mut e = Editor::new(Document::from_text("alpha\nbeta\ngamma"));
        let untouched = e.doc.lines[0].as_ptr();
        eval(
            &mut e,
            r#"
            vimacs.buffer.edit_range(nil,2,2,function(d)
              assert(#d.lines==1 and d.lines[1]=="beta")
              d.lines={"one","two"}
            end)
        "#,
        );
        assert_eq!(e.doc.lsp_text(), "alpha\none\ntwo\ngamma");
        assert_eq!(untouched, e.doc.lines[0].as_ptr());
        assert_eq!(e.doc.history.undo.len(), 1);
        e.with_lua(10, |lua| {
            lua.eval("vimacs.buffer.edit_range(nil,1,1,function(d) d.lines={} end)")
        })
        .unwrap();
        e.doc.insert('!');
        e.drain_lua_actions();
        assert!(e.message.contains("buffer changed"));
        assert_eq!(e.doc.lines.len(), 4);
        eval(
            &mut e,
            "vimacs.buffer.edit_range(nil,1,4,function(d) d.lines={} end)",
        );
        assert_eq!(e.doc.lines.len(), 1);
        assert!(e.doc.line().is_empty());
    }
}
