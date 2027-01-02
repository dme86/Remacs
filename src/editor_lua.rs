//! The editor side of the Lua boundary: short-lived read access, queued native
//! mutations and revision-based events. No Lua callback retains an Editor borrow.
use super::*;
use mlua::{Table, Value};
use windows::Axis::{Columns, Rows};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BufferObservation {
    path: Option<PathBuf>,
    revision: u64,
    dirty: bool,
    row: usize,
    col: usize,
}

impl Editor {
    fn edit_visual(&mut self, command: &str) {
        let Some(range) = self.selection else { return };
        let linewise = self.mode == Mode::VisualLine;
        let change = command == "visual_change";
        let yank = command == "visual_yank";
        self.leave_visual();
        if !linewise && range.start == range.end {
            return;
        }
        if !yank {
            self.remember();
        }
        let register = if linewise {
            let rows = range.start.row..range.end.row + 1;
            let lines = if yank {
                self.doc.row = rows.start;
                self.doc.col = 0;
                self.doc.lines[rows].to_vec()
            } else {
                let replacement = if change { vec![Vec::new()] } else { Vec::new() };
                self.doc.replace_lines(rows, replacement)
            };
            Register::Lines(lines)
        } else {
            let text = self.doc.text_in_range(range);
            if !yank {
                self.doc.delete_text_range(range);
            }
            Register::Text(text)
        };
        if change {
            self.begin_insert();
            self.insert_changed = true;
        }
        self.store_register(
            register,
            if yank {
                "Selection copied"
            } else {
                "Selection deleted (u to undo)"
            },
        );
    }

    fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Visual | Mode::VisualLine => "visual",
        }
    }

    pub(super) fn buffer_document(&self, id: u64) -> Option<&Document> {
        let index = self
            .buffer_ids
            .iter()
            .position(|candidate| *candidate == id)?;
        if index == self.active_slot {
            Some(&self.doc)
        } else {
            self.slots.get(index)?.as_ref().map(|buffer| &buffer.doc)
        }
    }

    fn lua_context(&self, page_height: usize) -> mlua::Result<Table> {
        let lua = self.lua.lua();
        let context = lua.create_table()?;
        context.set("filetype", self.file_extension())?;
        context.set("current", self.buffer_ids[self.active_slot])?;
        context.set("mode", self.mode_name())?;
        context.set("visual_line", self.mode == Mode::VisualLine)?;
        context.set(
            "count",
            self.count.map(|count| count.min(i64::MAX as usize)),
        )?;
        context.set("page_height", page_height.max(1))?;
        let buffers = lua.create_table()?;
        for (index, id) in self.buffer_ids.iter().enumerate() {
            let doc = if index == self.active_slot {
                &self.doc
            } else {
                &self.slots[index].as_ref().expect("inactive buffer").doc
            };
            let buffer = lua.create_table()?;
            buffer.set("id", *id)?;
            buffer.set(
                "path",
                doc.path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
            )?;
            buffer.set("dirty", doc.dirty)?;
            buffer.set("revision", doc.revision)?;
            buffer.set("row", doc.row + 1)?;
            buffer.set("col", doc.col + 1)?;
            buffer.set("line_count", doc.lines.len())?;
            buffers.set(index + 1, buffer)?;
        }
        context.set("buffers", buffers)?;
        context.set("window", self.active_window_id())?;
        let windows = lua.create_table()?;
        for (index, window) in self.windows.iter().enumerate() {
            let active = index == self.active_window;
            let metadata = lua.create_table()?;
            metadata.set("id", window.id)?;
            metadata.set(
                "buffer",
                if active {
                    self.buffer_ids[self.active_slot]
                } else {
                    window.buffer_id
                },
            )?;
            metadata.set("active", active)?;
            metadata.set("row", if active { self.doc.row } else { window.row } + 1)?;
            metadata.set("col", if active { self.doc.col } else { window.col } + 1)?;
            metadata.set(
                "scroll_row",
                if active {
                    self.scroll_row
                } else {
                    window.scroll_row
                } + 1,
            )?;
            metadata.set(
                "scroll_col",
                if active {
                    self.scroll_col
                } else {
                    window.scroll_col
                } + 1,
            )?;
            metadata.set("weight", window.weight)?;
            windows.set(index + 1, metadata)?;
        }
        context.set("windows", windows)?;
        context.set("plugins", self.plugin_context()?)?;
        Ok(context)
    }

    pub(super) fn with_lua<T>(
        &self,
        page_height: usize,
        operation: impl FnOnce(&LuaRuntime) -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        let runtime = self.lua.clone();
        runtime.set_context(self.lua_context(page_height)?)?;
        let api: Table = runtime.lua().globals().get("vimacs")?;
        let result = runtime.lua().scope(|scope| {
            let provider = scope.create_function(|lua, id: u64| {
                let doc = self
                    .buffer_document(id)
                    .ok_or_else(|| mlua::Error::external("buffer no longer exists"))?;
                lua.create_sequence_from(
                    doc.lines.iter().map(|line| line.iter().collect::<String>()),
                )
            })?;
            api.set("_get_lines", provider)?;
            api.set(
                "_get_range",
                scope.create_function(|lua, (id, first, last): (u64, usize, usize)| {
                    let doc = self
                        .buffer_document(id)
                        .ok_or_else(|| mlua::Error::external("buffer no longer exists"))?;
                    let slice = doc
                        .lines
                        .get(first.saturating_sub(1)..last)
                        .ok_or_else(|| mlua::Error::external("invalid range"))?;
                    lua.create_sequence_from(
                        slice.iter().map(|line| line.iter().collect::<String>()),
                    )
                })?,
            )?;
            api.set(
                "_preflight",
                scope.create_function(|_, actions: Table| self.preflight_lifecycle(actions))?,
            )?;
            api.set(
                "_snapshot",
                scope.create_function(|lua, path: String| {
                    let path = path_identity(Path::new(&path));
                    let meta = match std::fs::metadata(&path) {
                        Ok(m) if m.is_file() && m.len() <= 2_097_152 => true,
                        Ok(_) => {
                            return Err(mlua::Error::external("expected regular file up to 2 MiB"))
                        }
                        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                        Err(e) => return Err(mlua::Error::external(e)),
                    };
                    let result = lua.create_table()?;
                    result.set("path", path.to_string_lossy().as_ref())?;
                    result.set("exists", meta)?;
                    let disk;
                    let doc = if let Some(i) = self.named_slot(&path) {
                        result.set("id", self.buffer_ids[i])?;
                        self.slot_doc(i)
                    } else {
                        disk = Document::open(path).map_err(mlua::Error::external)?;
                        &disk
                    };
                    result.set("revision", doc.revision)?;
                    result.set("dirty", doc.dirty)?;
                    result.set(
                        "lines",
                        lua.create_sequence_from(
                            doc.lines.iter().map(|l| l.iter().collect::<String>()),
                        )?,
                    )?;
                    Ok(result)
                })?,
            )?;
            api.set(
                "_functions",
                scope.create_function(|lua, id: u64| {
                    let doc = self
                        .buffer_document(id)
                        .ok_or_else(|| mlua::Error::external("unknown buffer"))?;
                    let rows = function_select::functions(doc).map_err(mlua::Error::external)?;
                    let results = lua.create_table()?;
                    for (i, (start, end)) in rows.into_iter().enumerate() {
                        let entry = lua.create_table()?;
                        entry.set("first", start + 1)?;
                        entry.set("last", end + 1)?;
                        results.set(i + 1, entry)?;
                    }
                    Ok(results)
                })?,
            )?;
            operation(&runtime)
        });
        // Do not leave an expired scoped callback reachable between dispatches.
        api.set("_functions", Value::Nil)?;
        api.set("_snapshot", Value::Nil)?;
        api.set("_get_lines", Value::Nil)?;
        api.set("_get_range", Value::Nil)?;
        api.set("_preflight", Value::Nil)?;
        result
    }

    fn file_extension(&self) -> String {
        self.doc
            .path
            .as_ref()
            .and_then(|p| p.extension())
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    pub(super) fn dispatch_lua_key(&mut self, key: KeyEvent, page_height: usize) -> bool {
        let Some(name) = key_notation(key) else {
            return false;
        };
        if !self.lua.has_key(self.mode_name(), &name).unwrap_or(true)
            && !(self.mode == Mode::Normal
                && self
                    .lua
                    .has_key(&format!("normal@{}", self.file_extension()), &name)
                    .unwrap_or(true))
        {
            return false;
        }
        let result = self.with_lua(page_height, |runtime| {
            runtime.dispatch_key(self.mode_name(), &name)
        });
        match result {
            Ok(handled) => {
                if handled {
                    if !self.lua.key_pending() {
                        self.count = None;
                    }
                    self.drain_lua_actions();
                }
                handled
            }
            Err(error) => {
                self.drain_lua_actions();
                let _ = self.lua.cancel_keys();
                self.count = None;
                self.message = format!("Lua key error: {error}");
                true
            }
        }
    }

    pub(super) fn lua_command(&mut self, text: &str) {
        let (name, args) = text
            .split_once(char::is_whitespace)
            .map_or((text, ""), |(name, args)| (name, args.trim()));
        let result = self.with_lua(10, |runtime| match name {
            "lua" => runtime.eval(args).map(|()| true),
            "luafile" => runtime.load_file(Path::new(args)).map(|()| true),
            "reload" if args.is_empty() => runtime.load_config(),
            "reload" => runtime.reload(args).map(|()| true),
            _ => runtime.execute(name, args),
        });
        match result {
            Ok(true) => {
                self.drain_lua_actions();
                self.refresh_lua_catalog();
            }
            Ok(false) if name == "reload" => {
                self.message = "No init.lua configuration found".into()
            }
            Ok(false) => self.message = format!("Unknown command: {text}"),
            Err(error) => {
                self.drain_lua_actions();
                self.message = format!("Lua error: {error}");
            }
        }
    }

    fn refresh_lua_catalog(&mut self) {
        if self.lua_generation == self.lua.generation() {
            return;
        }
        self.lua_generation = self.lua.generation();
        let result = MasonPlugin::new(self.lua.clone())
            .and_then(|plugin| self.mason.reload_catalog(&plugin));
        if let Err(error) = result {
            self.message = format!("Mason catalog: {error}");
        }
        self.lsp_plugin.clear_cache();
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let resolved: Vec<_> = std::iter::once(&self.doc)
            .chain(self.slots.iter().flatten().map(|buffer| &buffer.doc))
            .filter_map(|doc| doc.path.as_ref())
            .map(|path| self.with_lua(10, |_| self.lsp_plugin.server_for(path, &cwd)))
            .collect();
        let configurations: Vec<_> = resolved
            .into_iter()
            .filter_map(|result| match result {
                Ok(config) => config,
                Err(error) => {
                    self.message = format!("LSP configuration: {error}");
                    None
                }
            })
            .collect();
        self.lsp.reconfigure(&configurations);
        self.lsp_document_versions = None;
        self.lsp_present.clear();
        self.hover_popup = None;
        self.dismiss_help();
        self.dismiss_completion();
    }

    // Lua already rolls back to the failing callback's savepoint. Even on
    // an error, deliver any earlier successful callbacks' remaining actions.
    pub(super) fn drain_lua_actions(&mut self) {
        let actions = match self.lua.take_actions() {
            Ok(actions) => actions,
            Err(error) => {
                self.message = format!("Lua actions: {error}");
                if self.extensions.headless {
                    self.extensions.error = Some(self.message.clone());
                }
                return;
            }
        };
        for action in actions {
            let token = action.get::<Option<u64>>("token").ok().flatten();
            if let Err(error) = self.apply_lua_action(action) {
                if let Some(token) = token {
                    self.lua.forget_callback(token);
                }
                self.message = format!("Lua action: {error}");
                if self.extensions.headless {
                    self.extensions.error = Some(self.message.clone());
                }
            }
        }
        self.refresh_lua_catalog();
    }

    fn update_file(&mut self, a: Table) -> mlua::Result<()> {
        let path = PathBuf::from(a.get::<String>("path")?);
        let index = self.named_slot(&path);
        let expected = a.get::<Vec<String>>("expected")?;
        let lines = a.get::<Vec<String>>("lines")?;
        if lines.is_empty() || lines.iter().any(|s| s.contains(['\n', '\r'])) {
            return Err(mlua::Error::external("invalid replacement lines"));
        }
        let mut disk = Document::open(path.clone()).map_err(mlua::Error::external)?;
        let current = index.map_or(&disk, |i| self.slot_doc(i));
        if index.map(|i| self.buffer_ids[i]) != a.get::<Option<u64>>("id")?
            || current.revision != a.get::<u64>("revision")?
            || path.exists() != a.get::<bool>("exists")?
            || !current
                .lines
                .iter()
                .map(|s| s.iter().collect::<String>())
                .eq(expected)
            || (!current.dirty && current.lines != disk.lines)
        {
            return Err(mlua::Error::external(
                "file changed, refresh before updating",
            ));
        }
        let lines: Vec<Vec<char>> = lines.iter().map(|s| s.chars().collect()).collect();
        if let Some(i) = index {
            let id = self.buffer_ids[i];
            let doc = if i == self.active_slot {
                self.remember();
                &mut self.doc
            } else {
                let d = &mut self.slots[i].as_mut().unwrap().doc;
                d.begin_change();
                d
            };
            let dirty = doc.dirty;
            mutate_document(doc, Some(lines), None, None);
            if dirty {
                self.message = format!("Updated unsaved buffer {} · :w to save", path.display());
                return Ok(());
            }
            doc.save(None, false).map_err(mlua::Error::external)?;
            self.lua_saved.push(id);
            self.signs.saved(id);
        } else {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(mlua::Error::external)?;
            }
            disk.lines = lines;
            disk.save(None, false).map_err(mlua::Error::external)?;
        }
        self.message = format!("Saved {}", path.display());
        Ok(())
    }

    fn apply_lua_action(&mut self, action: Table) -> mlua::Result<()> {
        let kind: String = action.get("kind")?;
        match kind.as_str() {
            "gutter" | "diff" | "decorate" => self.gutter(action)?,
            "clear" | "release" | "status" | "job" | "cancel" | "view" | "close_view" => {
                self.extension(action)?
            }
            "core" => {
                let name: String = action.get("name")?;
                let args: Option<Table> = action.get("args")?;
                self.native_command(&name, args)?;
            }
            "message" => self.message = action.get("text")?,
            "plugin" => self.plugin_lua_action(action)?,
            "visit" => {
                let path = PathBuf::from(action.get::<String>("path")?);
                let split = match action.get::<Option<String>>("split")?.as_deref() {
                    Some("vertical") => Some((windows::Axis::Columns, false)),
                    Some("horizontal") => Some((windows::Axis::Rows, false)),
                    None => None,
                    _ => return Err(mlua::Error::external("invalid split")),
                };
                let row = action.get::<usize>("row")?.saturating_sub(1);
                let before = self.windows.len();
                self.open_in_window(path.clone(), split);
                if self.named_slot(&path) == Some(self.active_slot)
                    && (split.is_none() || self.windows.len() > before)
                {
                    self.doc.row = row.min(self.doc.lines.len() - 1);
                    self.doc.col = 0;
                }
            }
            "file_update" => self.update_file(action)?,
            "open" => self.open(action.get("path")?),
            "switch" => {
                let id: u64 = action.get("id")?;
                let index = self
                    .buffer_ids
                    .iter()
                    .position(|value| *value == id)
                    .ok_or_else(|| mlua::Error::external("buffer no longer exists"))?;
                self.switch_buffer(index);
            }
            "window" => {
                let op: String = action.get("op")?;
                match op.as_str() {
                    "split" | "hsplit" => {
                        let path: Option<String> = action.get("path")?;
                        if self.split_axis(if op == "hsplit" { Rows } else { Columns }) {
                            if let Some(path) = path {
                                self.open(path);
                            }
                        }
                    }
                    "focus" | "close" | "only" => {
                        let id: u64 = action.get("id")?;
                        if !self.windows.iter().any(|window| window.id == id) {
                            return Err(mlua::Error::external("window no longer exists"));
                        }
                        match op.as_str() {
                            "focus" => {
                                self.window_focus(id);
                            }
                            "close" => {
                                self.window_close_id(id);
                            }
                            _ => {
                                self.window_only_id(id);
                            }
                        }
                    }
                    "resize" => self.window_resize(action.get("delta")?),
                    "zoom" => self.window_zoom(),
                    "swap" => self.window_swap(),
                    "equalize" => self.window_equalize(),
                    _ => return Err(mlua::Error::external("unknown window operation")),
                }
            }
            "close" => {
                let id: u64 = action.get("id")?;
                let index = self
                    .buffer_ids
                    .iter()
                    .position(|value| *value == id)
                    .ok_or_else(|| mlua::Error::external("buffer no longer exists"))?;
                let force = action.get::<Option<bool>>("force")?.unwrap_or(false);
                if index == self.active_slot {
                    self.close_buffer(force);
                } else {
                    let buffer = self.slots[index].as_ref().expect("inactive buffer");
                    if buffer.doc.dirty && !force {
                        self.message = "Buffer modified; save it or use force to discard".into();
                        return Ok(());
                    }
                    self.slots.remove(index);
                    self.markdown.close(self.buffer_ids.remove(index));
                    if index < self.active_slot {
                        self.active_slot -= 1;
                    }
                    self.last_slot = self.last_slot.and_then(|last| {
                        if last == index {
                            None
                        } else {
                            Some(if last > index { last - 1 } else { last })
                        }
                    });
                    self.repair_window_buffers();
                    self.message = "Buffer closed".into();
                }
            }
            "edit" | "set_lines" | "insert" | "cursor" => {
                let id: u64 = action.get("id")?;
                let index = self
                    .buffer_ids
                    .iter()
                    .position(|value| *value == id)
                    .ok_or_else(|| mlua::Error::external("buffer no longer exists"))?;
                if kind == "edit" && action.get::<u64>("revision")? != self.slot_doc(index).revision
                {
                    return Err(mlua::Error::external(
                        "buffer changed before transaction commit",
                    ));
                }
                let range = if let Some(first) = action.get::<Option<usize>>("first")? {
                    let last = action.get::<usize>("last")?;
                    if first == 0 || last < first || last > self.slot_doc(index).lines.len() {
                        return Err(mlua::Error::external("invalid line range"));
                    }
                    Some(first - 1..last)
                } else {
                    None
                };
                // Validate every value before taking snapshots or touching text.
                let lines = if kind == "set_lines" || kind == "edit" {
                    let lines = action
                        .get::<Table>("lines")?
                        .sequence_values::<String>()
                        .collect::<mlua::Result<Vec<_>>>()?;
                    if lines.iter().any(|line| line.contains(['\r', '\n'])) {
                        return Err(mlua::Error::external(
                            "buffer lines must not contain newlines",
                        ));
                    }
                    Some(if lines.is_empty() && range.is_none() {
                        vec![Vec::new()]
                    } else {
                        lines.iter().map(|line| line.chars().collect()).collect()
                    })
                } else {
                    None
                };
                let text = if kind == "insert" {
                    Some(normalize_pasted_text(&action.get::<String>("text")?))
                } else {
                    None
                };
                let position = if kind == "cursor" || kind == "edit" {
                    Some((
                        action.get::<usize>("row")?.saturating_sub(1),
                        action.get::<usize>("col")?.saturating_sub(1),
                    ))
                } else {
                    None
                };
                let apply = |doc: &mut Document| {
                    if let Some(range) = range {
                        let start = range.start;
                        let replacement = lines.expect("validated range replacement");
                        doc.record_rows(
                            start,
                            range.len(),
                            replacement
                                .len()
                                .max(usize::from(range.len() == doc.lines.len())),
                        );
                        doc.lines.splice(range, replacement);
                        if doc.lines.is_empty() {
                            doc.lines.push(Vec::new());
                        }
                        doc.invalidate_syntax_from(start.min(doc.lines.len() - 1));
                        doc.dirty = true;
                        mutate_document(doc, None, None, position);
                    } else {
                        mutate_document(doc, lines, text, position);
                    }
                };
                if index == self.active_slot {
                    if kind != "cursor" {
                        self.remember();
                        self.insert_changed = false;
                    }
                    apply(&mut self.doc);
                    self.dismiss_completion();
                    if self.mode.is_visual() {
                        self.leave_visual();
                    }
                } else {
                    let buffer = self.slots[index].as_mut().expect("inactive buffer");
                    if kind != "cursor" {
                        buffer.doc.begin_change();
                    }
                    apply(&mut buffer.doc);
                }
            }
            _ => {
                return Err(mlua::Error::external(format!(
                    "unknown editor action: {kind}"
                )))
            }
        }
        Ok(())
    }

    fn native_command(&mut self, name: &str, args: Option<Table>) -> mlua::Result<()> {
        let args = args.unwrap_or(self.lua.lua().create_table()?);
        let explicit: Option<usize> = args.get("count")?;
        let count = explicit.unwrap_or(1);
        let height = args
            .get::<Option<usize>>("page_height")?
            .unwrap_or(10)
            .max(1);
        if let Some(motion) = motions::Motion::parse(name) {
            self.doc.navigate(motion, count);
            if self.mode.is_visual() {
                self.update_visual_selection();
            }
            return Ok(());
        }
        match name {
            "save" => {
                let path = args
                    .get::<Option<String>>("path")?
                    .filter(|path| !path.is_empty())
                    .map(PathBuf::from);
                self.save(path, args.get::<Option<bool>>("force")?.unwrap_or(false));
            }
            "save_all" => self.save_all(),
            "quit" => self.quit(),
            "quit_force" => self.running = false,
            "write_quit" => {
                if self.doc.path.is_some() {
                    if self.save(None, false) {
                        self.quit();
                    }
                } else {
                    self.message = "Choose a filename with :w or Space f s first".into();
                }
            }
            "open" => self.open(args.get("path")?),
            "open_prompt" => self.prompt = Some(Prompt::Open(String::new())),
            "command_prompt" => self.start_command(),
            "diagnostics" | "diagnostic_next" | "diagnostic_previous" | "diagnostic_line" => {
                self.diagnostic_action(name)
            }
            "search_forward" | "search_backward" => {
                self.start_search(name == "search_backward", count)
            }
            "search_next" | "search_previous" => {
                self.repeat_search(name == "search_previous", count)
            }
            "buffer_picker" => {
                if self.buffer_picker.is_some() {
                    self.buffer_picker = None;
                } else {
                    self.open_buffer_picker();
                }
            }
            "buffer_next" => self.cycle_buffer(true),
            "buffer_previous" => self.cycle_buffer(false),
            "buffer_last" => self.last_buffer(),
            "buffer_close" => {
                self.close_buffer(args.get::<Option<bool>>("force")?.unwrap_or(false))
            }
            "window_split" | "window_hsplit" => {
                let path: Option<String> = args.get("path")?;
                let opened = if name == "window_hsplit" {
                    self.split_axis(Rows)
                } else {
                    self.window_split()
                };
                if opened {
                    if let Some(path) = path {
                        self.open(path);
                    }
                }
            }
            "window_next" => self.window_cycle(true),
            "window_previous" => self.window_cycle(false),
            "window_left" => self.window_direction(Columns, false),
            "window_right" => self.window_direction(Columns, true),
            "window_up" => self.window_direction(Rows, false),
            "window_down" => self.window_direction(Rows, true),
            "window_taller" | "window_shorter" => {
                let delta = explicit.unwrap_or(2).min(isize::MAX as usize) as isize;
                self.resize_axis(
                    Rows,
                    if name == "window_taller" {
                        delta
                    } else {
                        -delta
                    },
                );
            }
            "window_close" => {
                self.window_close();
            }
            "window_only" => self.window_only(),
            "window_zoom" => self.window_zoom(),
            "window_swap" => self.window_swap(),
            "window_grow" => {
                self.window_resize(explicit.unwrap_or(5).min(isize::MAX as usize) as isize)
            }
            "window_shrink" => {
                self.window_resize(-(explicit.unwrap_or(5).min(isize::MAX as usize) as isize))
            }
            "window_equalize" => self.window_equalize(),
            "tree.toggle" | "tree_toggle" => self.toggle_tree(),
            "tree_find" | "tree_popup" => {
                let standalone =
                    name == "tree_popup" && !self.tree.as_ref().is_some_and(|t| t.visible);
                if !self.tree.as_ref().is_some_and(|t| t.visible) {
                    self.toggle_tree();
                }
                if let Some(tree) = self.tree.as_mut().filter(|t| t.visible) {
                    tree.focus();
                    if standalone {
                        tree.visible = false;
                        self.message.clear();
                    }
                    self.tree_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
                }
            }
            "terminal" | "terminal.toggle" => self.toggle_terminal(&args.get::<String>("kind")?),
            "signature" => {
                self.signature_action(&args.get::<Option<String>>("args")?.unwrap_or_default())
            }
            "manual" => self.open_manual(&args.get::<String>("query")?),
            "context_help" => self.context_help(),

            "cursor" => self.message = self.cursor.configure(&args.get::<String>("args")?),
            "numberstyle" => self.number_style_command(&args.get::<String>("args")?),
            "popup" => self.message = self.popups.configure(&args.get::<String>("args")?),
            "bufferline" => {
                self.bufferline_action(&args.get::<Option<String>>("args")?.unwrap_or_default())
            }
            "lsp" => self.lsp_action(&args.get::<String>("action")?),
            "lsp.definition" => self.lsp_action("definition"),
            "lsp.hover" => self.lsp_action("hover"),
            "mason" => self.mason_command(&args.get::<Option<String>>("args")?.unwrap_or_default()),
            "plugins" => {
                self.plugins_command(&args.get::<Option<String>>("args")?.unwrap_or_default())
            }
            "select_function" => self.select_function(),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "insert_mode" => self.begin_insert(),
            "append" => {
                if self.doc.col < self.doc.line().len() {
                    self.doc.col += 1;
                }
                self.begin_insert();
            }
            "insert_home" => {
                self.doc.home();
                self.begin_insert();
            }
            "insert_end" => {
                self.doc.end();
                self.begin_insert();
            }
            "open_below" | "open_above" => {
                self.remember();
                if name == "open_below" {
                    self.doc.insert_line_below(Vec::new());
                } else {
                    self.doc.insert_line_above(Vec::new());
                }
                self.begin_insert();
                self.insert_changed = true;
            }
            "left" if matches!(self.mode, Mode::Normal | Mode::VisualLine) => {
                self.doc.col = self.doc.col.saturating_sub(count)
            }
            "right" if matches!(self.mode, Mode::Normal | Mode::VisualLine) => {
                if !self.doc.line().is_empty() {
                    self.doc.col = self
                        .doc
                        .col
                        .saturating_add(count)
                        .min(self.doc.line().len() - 1);
                }
            }
            "left" => self.doc.left(),
            "right" => self.doc.right(),
            "up" | "down"
                if self.mode == Mode::Normal
                    && (count > 1
                        || self.signs.hidden(
                            self.buffer_ids[self.active_slot],
                            if name == "up" {
                                self.doc.row.saturating_sub(1)
                            } else {
                                self.doc.row + 1
                            },
                        )) =>
            {
                self.doc.row = self.signs.step(
                    self.buffer_ids[self.active_slot],
                    self.doc.row,
                    count,
                    name == "down",
                    self.doc.lines.len(),
                );
                self.doc.col = self.doc.col.min(self.doc.line().len());
            }
            "down" if count == 1 => self.doc.down(),
            "up" if count == 1 => self.doc.up(),
            "down" => {
                self.doc.row = self
                    .doc
                    .row
                    .saturating_add(count)
                    .min(self.doc.lines.len() - 1);
                self.doc.col = self.doc.col.min(self.doc.line().len());
            }
            "up" => {
                self.doc.row = self.doc.row.saturating_sub(count);
                self.doc.col = self.doc.col.min(self.doc.line().len());
            }
            "home" => self.doc.home(),
            "end" => {
                self.doc.end();
                if self.mode == Mode::Normal {
                    self.doc.col = self.doc.col.saturating_sub(1);
                }
            }
            "first_line" | "last_line" => {
                self.record_current_jump();
                self.doc.row = explicit.map_or_else(
                    || {
                        if name == "first_line" {
                            0
                        } else {
                            self.doc.lines.len() - 1
                        }
                    },
                    |line| line.saturating_sub(1).min(self.doc.lines.len() - 1),
                );
                self.doc.home();
            }
            "delete_char" => {
                if self.doc.col < self.doc.line().len() {
                    self.remember();
                    let text = self.doc.line()[self.doc.col].to_string();
                    self.doc.delete();
                    self.store_register(Register::Text(text), "Character deleted");
                }
            }
            "delete_line" => {
                self.remember();
                let row = self.doc.row;
                let lines = self.doc.replace_lines(row..row + 1, Vec::new());
                self.store_register(Register::Lines(lines), "Line deleted");
            }
            "yank_line" => {
                let start = self.doc.row;
                let end = start.saturating_add(count).min(self.doc.lines.len());
                self.store_register(
                    Register::Lines(self.doc.lines[start..end].to_vec()),
                    "Lines copied",
                );
            }
            "clipboard" => self.export_register("Register copied"),
            "version" => {
                let name = env!("CARGO_PKG_NAME");
                let current = update::VERSION;
                self.message = match &self.available_update {
                    Some(v) => {
                        format!("{name} v{current} → v{v} · Run {name} --upgrade in a shell")
                    }
                    None => format!("{name} v{current} · Run {name} --check-update in a shell"),
                };
            }
            "paste" | "paste_before" => self.paste_clipboard(name == "paste_before"),
            "visual_mode" => self.enter_visual(Mode::Visual, count),
            "visual_line_mode" => self.enter_visual(Mode::VisualLine, count),
            "visual_move_down" | "visual_move_up" => {
                self.move_visual_lines(name == "visual_move_down", count)
            }
            "markdown" => {
                self.markdown_action(&args.get::<Option<String>>("args")?.unwrap_or_default())
            }
            "visual_swap_ends" => self.swap_visual_ends(),
            "visual_yank" | "visual_delete" | "visual_change" => self.edit_visual(name),
            "scroll_down_half" | "scroll_up_half" | "scroll_down_page" | "scroll_up_page" => {
                let half = name.ends_with("half");
                let amount = if half {
                    explicit.unwrap_or((height / 2).max(1))
                } else {
                    height.saturating_sub(2).max(1).saturating_mul(count)
                };
                self.scroll_lines(name.starts_with("scroll_down"), amount, height);
            }
            "jump_back" => self.jump_back(),
            "jump_forward" => self.jump_forward(),
            "change_back" => self.jump_to_change(true),
            "change_forward" => self.jump_to_change(false),
            "normal_mode" => {
                self.search_highlight = false;
                match self.mode {
                    Mode::Insert => self.leave_insert(),
                    Mode::Visual | Mode::VisualLine => self.leave_visual(),
                    _ => {}
                }
                self.sequence = Sequence::None;
                self.count = None;
                self.lua.cancel_keys()?;
            }
            "cancel" => {
                if self.mode.is_visual() {
                    self.leave_visual();
                }
                self.sequence = Sequence::None;
                self.count = None;
                self.lua.cancel_keys()?;
                self.message = "Cancelled".into();
            }
            "syntax" => match args.get::<Option<String>>("args")?.as_deref() {
                Some("on") => {
                    self.syntax.set_enabled(true);
                    self.message = "Syntax highlighting enabled".into();
                }
                Some("off") => {
                    self.syntax.set_enabled(false);
                    self.message = "Syntax highlighting disabled".into();
                }
                _ => self.message = "Usage: syntax on|off".into(),
            },
            "jumps" => {
                self.message = format!(
                    "{} jump locations (Ctrl+O older, Alt+Right newer)",
                    self.jumps.entries().len()
                )
            }
            "changes" => {
                self.message = format!(
                    "{} recent edits (g; older, g, newer)",
                    self.jumps.changes().len()
                )
            }
            _ => {
                return Err(mlua::Error::external(format!(
                    "unknown native command: {name}"
                )))
            }
        }
        if self.mode.is_visual()
            && matches!(
                name,
                "left" | "right" | "up" | "down" | "home" | "end" | "first_line" | "last_line"
            )
        {
            self.update_visual_selection();
        }
        Ok(())
    }

    fn mason_command(&mut self, args: &str) {
        match args.trim() {
            "" => self.open_mason_picker(),
            "sync" | "install" => {
                let count = self.mason.queue_all(false);
                self.message = format!("Mason queued {count} missing servers");
            }
            "update" => {
                let count = self.mason.queue_all(true);
                self.message = format!("Mason queued {count} server updates");
            }
            "log" => {
                self.message = format!(
                    "Mason installation log: {}",
                    self.mason.log_path().display()
                )
            }
            args => {
                if let Some((command, id)) = args.split_once(' ') {
                    if matches!(command, "install" | "update") {
                        self.message = self
                            .mason
                            .queue(id.trim(), command == "update")
                            .unwrap_or_else(|error| error);
                        return;
                    }
                }
                self.message = "Usage: mason [sync|install ID|update [ID]|log]".into();
            }
        }
    }

    pub(super) fn emit_lua(&mut self, name: &str, fields: impl FnOnce(&Table) -> mlua::Result<()>) {
        let result = self.with_lua(10, |runtime| {
            let data = runtime.lua().create_table()?;
            fields(&data)?;
            runtime.emit(name, data)
        });
        if let Err(error) = result {
            self.message = format!("Lua hook ({name}): {error}");
            if self.extensions.headless {
                self.extensions.error = Some(self.message.clone());
            }
        }
    }

    pub(super) fn sync_lua_events(&mut self) {
        // Hooks may edit text or switch buffers. Publish the next generation
        // after applying queued actions, with a fixed bound on recursive hooks.
        for _ in 0..16 {
            self.repair_window_buffers();
            let window_snapshot: Vec<_> = self
                .windows
                .iter()
                .map(|window| (window.id, window.buffer_id, window.weight))
                .collect();
            let window_changed = self.lua_windows != window_snapshot
                || self.lua_window != Some(self.active_window_id());
            let previous_window = self.lua_window.replace(self.active_window_id());
            self.lua_windows = window_snapshot;
            let observed: HashMap<_, _> = self
                .buffer_ids
                .iter()
                .enumerate()
                .map(|(index, id)| {
                    let doc = if index == self.active_slot {
                        &self.doc
                    } else {
                        &self.slots[index].as_ref().expect("inactive buffer").doc
                    };
                    (
                        *id,
                        BufferObservation {
                            path: doc.path.clone(),
                            revision: doc.revision,
                            dirty: doc.dirty,
                            row: doc.row,
                            col: doc.col,
                        },
                    )
                })
                .collect();
            let previous = std::mem::replace(&mut self.lua_observed, observed.clone());
            let current = self.buffer_ids[self.active_slot];
            let entered = self.lua_current.replace(current) != Some(current);
            let mode_changed = self.lua_mode.replace(self.mode) != Some(self.mode);
            let mut emitted = false;
            for id in previous.keys().filter(|id| !observed.contains_key(id)) {
                self.emit_lua("buffer_close", |data| {
                    data.set("id", *id)?;
                    data.set(
                        "path",
                        previous[id]
                            .path
                            .as_ref()
                            .map(|p| p.to_string_lossy().into_owned()),
                    )
                });
                emitted = true;
            }
            for (id, value) in &observed {
                let event = match previous.get(id) {
                    None => Some("buffer_open"),
                    Some(old) if old.revision != value.revision => Some("buffer_change"),
                    _ => None,
                };
                if let Some(event) = event {
                    self.emit_lua(event, |data| {
                        data.set("id", *id)?;
                        data.set(
                            "path",
                            value
                                .path
                                .as_ref()
                                .map(|p| p.to_string_lossy().into_owned()),
                        )?;
                        data.set("revision", value.revision)
                    });
                    emitted = true;
                }
                if previous
                    .get(id)
                    .is_some_and(|old| (old.row, old.col) != (value.row, value.col))
                {
                    let hidden = self.signs.hidden(*id, value.row);
                    self.emit_lua("cursor_move", |data| {
                        data.set("hidden", hidden)?;
                        data.set("id", *id)?;
                        data.set("row", value.row + 1)?;
                        data.set("col", value.col + 1)
                    });
                    emitted = true;
                }
            }
            for id in std::mem::take(&mut self.lua_saved) {
                let path = observed
                    .get(&id)
                    .and_then(|value| value.path.as_ref())
                    .map(|p| p.to_string_lossy().into_owned());
                self.emit_lua("buffer_saved", |data| {
                    data.set("id", id)?;
                    data.set("path", path)
                });
                emitted = true;
            }
            if entered {
                let path = observed[&current]
                    .path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned());
                self.emit_lua("buffer_enter", |data| {
                    data.set("id", current)?;
                    data.set("path", path)
                });
                emitted = true;
            }
            if mode_changed {
                let mode = self.mode_name();
                self.emit_lua("mode_changed", |data| data.set("mode", mode));
                emitted = true;
            }
            if window_changed {
                let current = self.active_window_id();
                let count = self.windows.len();
                self.emit_lua("window_change", |data| {
                    data.set("id", current)?;
                    data.set("current", current)?;
                    data.set("previous", previous_window)?;
                    data.set("count", count)
                });
                emitted = true;
            }
            self.drain_lua_actions();
            if !emitted {
                return;
            }
        }
        let _ = self.lua.take_actions();
        self.message = "Lua hooks stopped: recursive editor changes exceeded 16 rounds".into();
    }

    pub(super) fn load_lua_config(&mut self) {
        self.load_managed_plugins();
        let config_name = self.lua.config_dir().join("init.lua").display().to_string();
        if let Ok(errors) = self.lua.startup_errors() {
            if !errors.is_empty() {
                self.message = format!("Lua plugin fallback: {}", errors.join("; "));
            }
        }
        let result = self.with_lua(10, LuaRuntime::load_config);
        match result {
            Ok(_) => self.drain_lua_actions(),
            Err(error) => {
                self.drain_lua_actions();
                self.message = format!("Lua configuration ({config_name}): {error}");
            }
        }
        if !cfg!(test) {
            self.managed_plugins.check_all();
            // User init.lua can opt into Mason's existing startup policy.
            let result = MasonPlugin::new(self.lua.clone())
                .and_then(|plugin| self.mason.auto_queue(&plugin));
            if let Err(error) = result {
                self.message = format!("Mason startup policy: {error}");
            }
        }
        self.sync_lua_events();
        self.emit_lua("editor_ready", |_| Ok(()));
        self.drain_lua_actions();
    }
}

pub(super) fn mutate_document(
    doc: &mut Document,
    lines: Option<Vec<Vec<char>>>,
    text: Option<String>,
    position: Option<(usize, usize)>,
) {
    if let Some(lines) = lines {
        doc.record_replacement(&lines);
        doc.lines = lines;
        doc.row = doc.row.min(doc.lines.len() - 1);
        doc.col = doc.col.min(doc.line().len());
        doc.dirty = true;
        doc.invalidate_syntax_from(0);
    }
    if let Some(text) = text {
        doc.insert_text(&text);
    }
    if let Some((row, col)) = position {
        doc.row = row.min(doc.lines.len() - 1);
        doc.col = col.min(doc.line().len());
    }
}

fn key_notation(key: KeyEvent) -> Option<String> {
    let name = match key.code {
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => "backtab".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        KeyCode::F(number) => format!("f{number}"),
        KeyCode::Null => "ctrl-space".into(),
        _ => return None,
    };
    let mut prefix = String::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        prefix.push_str("ctrl-");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        prefix.push_str("alt-");
    }
    if key.modifiers.contains(KeyModifiers::SHIFT)
        && !matches!(key.code, KeyCode::Char(_) | KeyCode::BackTab)
    {
        prefix.push_str("shift-");
    }
    Some(format!("{prefix}{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Project(PathBuf);

    impl Project {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "vimacs-lua-editor-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn editor(text: &str) -> Editor {
        let mut editor = Editor::new(Document::from_text(text));
        editor.sync_lua_events();
        editor
    }

    fn eval(editor: &mut Editor, source: &str) {
        editor.with_lua(10, |runtime| runtime.eval(source)).unwrap();
        editor.drain_lua_actions();
        editor.sync_lua_events();
    }

    fn press(editor: &mut Editor, key: KeyCode) {
        editor.key(KeyEvent::new(key, KeyModifiers::NONE), 10);
    }

    #[test]
    fn draft_and_picker_have_single_undo_and_own_input() {
        let mut e = editor("original");
        eval(
            &mut e,
            r#"
          vimacs.buffer.transaction(nil,function(d)
            d.lines[1]="changed"
            d.lines[2]=d.lines[1].." again"
            d.row,d.col=2,3
          end)
          vimacs.ui.decorate(nil,{{row=1,text="hint"}})
          vimacs.ui.picker({lines={"a","b"}},function(item) vimacs.message(item) end)
        "#,
        );
        assert_eq!((e.doc.row, e.doc.col), (1, 2));
        assert_eq!(e.signs.note(1, 0, 10), "  hint");
        press(&mut e, KeyCode::Down);
        press(&mut e, KeyCode::Enter);
        assert_eq!(e.message, "b");
        assert_eq!(e.doc.history.undo.len(), 1);
        press(&mut e, KeyCode::Char('u'));
        assert_eq!(e.doc.lsp_text(), "original");
    }

    #[test]
    fn visual_maps_share_bindings_and_expose_the_selection_kind() {
        let mut editor = editor("abc");
        eval(
            &mut editor,
            r#"
            vimacs.keymap.set("visual", "z", function(ctx)
                assert(ctx.mode == "visual")
                vimacs.state.linewise = ctx.visual_line
            end)
        "#,
        );
        for (key, linewise) in [('V', true), ('v', false)] {
            press(&mut editor, KeyCode::Char(key));
            press(&mut editor, KeyCode::Char('z'));
            eval(
                &mut editor,
                &format!("assert(vimacs.state.linewise == {linewise})"),
            );
        }
    }

    #[test]
    fn registered_keys_and_commands_share_persistent_state_and_counts() {
        let mut editor = editor("text");
        eval(
            &mut editor,
            r#"
            vimacs.state.test_calls = 0
            vimacs.commands.add("test-count", function(args, context)
                assert(args == "")
                vimacs.state.test_calls = vimacs.state.test_calls + 1
                vimacs.state.test_count = context.count
            end)
            vimacs.keymap.set("normal", "space z", "test-count")
            "#,
        );
        for key in ['3', ' ', 'z'] {
            press(&mut editor, KeyCode::Char(key));
        }
        eval(
            &mut editor,
            "assert(vimacs.state.test_calls == 1 and vimacs.state.test_count == 3)",
        );
        editor.command("test-count");
        eval(
            &mut editor,
            "assert(vimacs.state.test_calls == 2 and vimacs.state.test_count == nil)",
        );
        assert_eq!(editor.doc.lsp_text(), "text");
    }

    #[test]
    fn lazy_unicode_buffer_edits_preserve_snapshots_cursor_and_undo() {
        let mut editor = editor("héllo\n界");
        eval(
            &mut editor,
            r#"
            local id = vimacs.buffer.current()
            local lines = vimacs.buffer.get_lines(id)
            assert(lines[1] == "héllo" and lines[2] == "界")
            assert(vimacs.buffer.get_lines(id, 2, 2)[1] == "界")
            vimacs.buffer.set_lines(id, { "café", "世界" })
            assert(vimacs.buffer.get_lines(id)[1] == "héllo")
            "#,
        );
        assert_eq!(editor.doc.lsp_text(), "café\n世界");
        assert!(editor.doc.dirty);
        assert_eq!(editor.doc.history.undo.len(), 1);
        editor.command("undo");
        assert_eq!(editor.doc.lsp_text(), "héllo\n界");
        eval(
            &mut editor,
            r#"
            local id = vimacs.buffer.current()
            vimacs.buffer.set_cursor(id, 2, 2)
            vimacs.buffer.insert(id, "🙂")
            "#,
        );
        assert_eq!(editor.doc.lsp_text(), "héllo\n界🙂");
        assert_eq!((editor.doc.row, editor.doc.col), (1, 2));
        editor.command("undo");
        assert_eq!(editor.doc.lsp_text(), "héllo\n界");
    }

    #[test]
    fn editing_an_inactive_buffer_preserves_focus_and_its_own_undo() {
        let project = Project::new();
        let first = project.file("one.txt", "first 界");
        let second = project.file("two.txt", "second café");
        let mut editor = Editor::new(Document::open(first).unwrap());
        let first_id = editor.buffer_ids[editor.active_slot];
        editor.open(second.to_string_lossy().into_owned());
        editor.sync_lua_events();
        let active_id = editor.buffer_ids[editor.active_slot];
        editor
            .lua
            .lua()
            .globals()
            .set("target_id", first_id)
            .unwrap();
        eval(
            &mut editor,
            r#"
            assert(vimacs.buffer.get_lines(target_id)[1] == "first 界")
            vimacs.buffer.set_lines(target_id, { "changed 🙂" })
            "#,
        );
        assert_eq!(editor.buffer_ids[editor.active_slot], active_id);
        assert_eq!(editor.doc.lsp_text(), "second café");
        assert!(editor.doc.history.undo.is_empty());
        assert_eq!(
            editor.buffer_document(first_id).unwrap().lsp_text(),
            "changed 🙂"
        );
        eval(&mut editor, "vimacs.buffer.switch(target_id)");
        editor.command("undo");
        assert_eq!(editor.doc.lsp_text(), "first 界");
        assert_eq!(editor.buffer_ids[editor.active_slot], first_id);
    }

    #[test]
    fn closed_buffer_ids_are_not_reused_or_silently_retargeted() {
        let mut editor = editor("original");
        let original_id = editor.buffer_ids[editor.active_slot];
        editor
            .lua
            .lua()
            .globals()
            .set("old_id", original_id)
            .unwrap();
        eval(&mut editor, "vimacs.buffer.close(old_id, false)");
        assert_ne!(editor.buffer_ids[editor.active_slot], original_id);
        assert!(editor.buffer_document(original_id).is_none());
        editor.command("lua vimacs.buffer.set_lines(old_id, {'wrong buffer'})");
        assert!(editor.message.contains("buffer no longer exists"));
        assert_eq!(editor.doc.lsp_text(), "");
        eval(
            &mut editor,
            "assert(#vimacs.buffer.list() == 1 and vimacs.buffer.current() ~= old_id)",
        );
    }

    #[test]
    fn save_hooks_receive_buffer_identity_for_dirty_and_clean_writes() {
        let project = Project::new();
        let path = project.file("saved.txt", "initial");
        let mut editor = Editor::new(Document::open(path.clone()).unwrap());
        editor.sync_lua_events();
        editor
            .lua
            .lua()
            .globals()
            .set("expected_path", path.to_string_lossy().into_owned())
            .unwrap();
        eval(
            &mut editor,
            r#"
            vimacs.state.saved_count = 0
            vimacs.hooks.add("buffer_saved", "test.saved", function(event)
                assert(event.id == vimacs.buffer.current())
                assert(event.path == expected_path)
                vimacs.state.saved_count = vimacs.state.saved_count + 1
            end)
            vimacs.buffer.insert(vimacs.buffer.current(), "changed ")
            "#,
        );
        editor.command("w");
        assert!(!editor.doc.dirty);
        editor.command("w");
        eval(&mut editor, "assert(vimacs.state.saved_count == 2)");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "changed initial");
    }

    #[test]
    fn failed_plugin_command_discards_queued_text_mutations() {
        let mut editor = editor("keep this 界");
        eval(
            &mut editor,
            r#"
            vimacs.commands.add("broken-plugin", function()
                vimacs.buffer.set_lines(vimacs.buffer.current(), { "discard this" })
                error("plugin failure")
            end)
            "#,
        );
        editor.command("broken-plugin");
        assert!(editor.message.contains("plugin failure"));
        assert_eq!(editor.doc.lsp_text(), "keep this 界");
        assert!(editor.doc.history.undo.is_empty());
        eval(
            &mut editor,
            "vimacs.buffer.insert(vimacs.buffer.current(), 'still working ')",
        );
        assert_eq!(editor.doc.lsp_text(), "still working keep this 界");
    }

    #[test]
    fn tree_callbacks_and_following_hooks_have_fresh_lazy_buffer_access() {
        let project = Project::new();
        let first = project.file("old.txt", "old contents");
        let second = project.file("fresh.txt", "fresh 界");
        let mut editor = Editor::new(Document::open(first).unwrap());
        editor.sync_lua_events();
        editor.toggle_tree();
        eval(
            &mut editor,
            r#"
            local tree = require("vimacs.tree")
            tree.on_key = function(key)
                assert(key == "j")
                local id = vimacs.buffer.current()
                assert(id == expected_id)
                assert(vimacs.buffer.get(id).path == expected_path)
                assert(vimacs.buffer.get_lines(id)[1] == "fresh 界")
                vimacs.state.tree_buffer_id = id
                vimacs.buffer.insert(id, "tree ")
                return { action = "editor" }
            end
            vimacs.hooks.add("buffer_change", "test.lazy-hook", function(event)
                assert(event.id == vimacs.buffer.current())
                vimacs.state.hook_line = vimacs.buffer.get_lines(event.id)[1]
            end)
            "#,
        );
        // Switch without another Lua command: the adapter must refresh the
        // context instead of reusing metadata from the previous buffer.
        editor.open(second.to_string_lossy().into_owned());
        let current = editor.buffer_ids[editor.active_slot];
        editor
            .lua
            .lua()
            .globals()
            .set("expected_id", current)
            .unwrap();
        editor
            .lua
            .lua()
            .globals()
            .set("expected_path", second.to_string_lossy().into_owned())
            .unwrap();
        editor.tree.as_mut().unwrap().focus();
        press(&mut editor, KeyCode::Char('j'));
        assert_eq!(editor.doc.lsp_text(), "tree fresh 界");
        assert!(!editor.tree.as_ref().unwrap().focused);
        editor.command("lua vimacs.buffer.insert(vimacs.buffer.current(), 'command ')");
        assert_eq!(editor.doc.lsp_text(), "tree command fresh 界");
        eval(
            &mut editor,
            r#"
            assert(vimacs.state.tree_buffer_id == expected_id)
            assert(vimacs.state.hook_line == "tree command fresh 界")
            "#,
        );
    }

    #[test]
    fn file_reload_removes_stale_bindings_and_rolls_back_failed_changes() {
        let project = Project::new();
        let plugin = project.file(
            "test-plugin.lua",
            r#"
            vimacs.state.reload_test = vimacs.state.reload_test or { loads = 0 }
            vimacs.state.reload_test.loads = vimacs.state.reload_test.loads + 1
            vimacs.commands.add("old-plugin", function() vimacs.message("old") end)
            vimacs.keymap.set("normal", "space z", "old-plugin")
            vimacs.keymap.set("normal", "space y", "old-plugin")
            "#,
        );
        let mut editor = editor("unchanged");
        editor.command(&format!("luafile {}", plugin.display()));
        for key in [' ', 'z'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.message, "old");
        std::fs::write(
            &plugin,
            r#"
            vimacs.state.reload_test.loads = vimacs.state.reload_test.loads + 1
            vimacs.commands.add("new-plugin", function() vimacs.message("new") end)
            vimacs.keymap.set("normal", "space z", "new-plugin")
            "#,
        )
        .unwrap();
        editor.command(&format!("reload {}", plugin.display()));
        eval(
            &mut editor,
            "assert(not vimacs.commands.run('old-plugin')); assert(vimacs.keymap.list()['normal:space y'] == nil); assert(vimacs.state.reload_test.loads == 2)",
        );
        for key in [' ', 'z'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.message, "new");
        std::fs::write(
            &plugin,
            r#"
            vimacs.commands.add("new-plugin", function() vimacs.message("broken") end)
            vimacs.buffer.set_lines(vimacs.buffer.current(), { "bad reload" })
            error("reload rejected")
            "#,
        )
        .unwrap();
        editor.command(&format!("reload {}", plugin.display()));
        assert!(editor.message.contains("reload rejected"));
        assert_eq!(editor.doc.lsp_text(), "unchanged");
        for key in [' ', 'z'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.message, "new");
        eval(&mut editor, "assert(vimacs.state.reload_test.loads == 2)");
    }
    #[test]
    fn deleting_empty_visual_selection_preserves_register_and_clipboard() {
        let mut editor = Editor::new(Document::empty());
        editor.store_register(Register::Text("keep".into()), "Copied");
        editor.enter_visual(Mode::Visual, 1);
        editor.command("visual_delete");
        assert_eq!(editor.clipboard.read().unwrap(), "keep");
        assert!(matches!(editor.register, Some(Register::Text(ref text)) if text == "keep"));
        assert!(editor.doc.history.undo.is_empty());
    }

    #[test]
    fn closing_inactive_buffer_preserves_insert_mode_and_active_cursor() {
        let mut editor = Editor::new(Document::from_text("first"));
        let previous = editor.buffer_ids[0];
        let root =
            std::env::temp_dir().join(format!("vimacs-close-inactive-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        editor.open(root.join("second.txt").to_string_lossy().into_owned());
        let active = editor.buffer_ids[editor.active_slot];
        editor.begin_insert();
        editor.doc.insert_text("text");
        editor.command(&format!("lua vimacs.buffer.close({previous})"));
        assert_eq!(editor.buffer_ids, [active]);
        assert_eq!(editor.mode, Mode::Insert);
        assert_eq!((editor.doc.row, editor.doc.col), (0, 4));
        assert_eq!(editor.doc.lsp_text(), "text");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lua_window_metadata_and_operations_use_deferred_stable_views() {
        let mut editor = editor("hello\nworld");
        editor.screen.size = Some((120, 24));
        eval(
            &mut editor,
            r#"
            vimacs.state.original_window = vimacs.window.current()
            local windows = vimacs.window.list()
            assert(#windows == 1 and windows[1].active)
            assert(windows[1].buffer == vimacs.buffer.current())
            assert(windows[1].row == 1 and windows[1].col == 1)
            windows[1].weight = 999999
            vimacs.window.split()
            assert(#vimacs.window.list() == 1, "writes are deferred")
        "#,
        );
        assert_eq!(editor.windows.len(), 2);
        assert_eq!(
            editor.buffer_ids.len(),
            1,
            "views must share buffer storage"
        );
        eval(
            &mut editor,
            r#"
            local windows = vimacs.window.list()
            assert(#windows == 2 and windows[2].active)
            assert(windows[1].id ~= windows[2].id)
            assert(windows[1].buffer == windows[2].buffer)
            assert(windows[1].weight ~= 999999)
            vimacs.window.focus(vimacs.state.original_window)
        "#,
        );
        assert_eq!(editor.active_window, 0);
        eval(
            &mut editor,
            "assert(vimacs.window.current() == vimacs.state.original_window)",
        );
    }

    #[test]
    fn split_views_share_lua_edits_and_buffer_undo() {
        let mut editor = editor("original");
        editor.screen.size = Some((120, 24));
        let first = editor.active_window_id();
        editor.command("vsplit");
        eval(&mut editor, "vimacs.buffer.insert(nil, 'new ')");
        assert_eq!(editor.doc.lsp_text(), "new original");
        assert!(editor.window_focus(first));
        assert_eq!(editor.doc.lsp_text(), "new original");
        editor.command("undo");
        assert_eq!(editor.doc.lsp_text(), "original");
        assert_eq!(editor.windows.len(), 2);
        assert_eq!(editor.buffer_ids.len(), 1);
    }

    #[test]
    fn split_file_and_close_window_keep_modified_buffer_and_quit_protection() {
        let project = Project::new();
        let first = project.file("one.txt", "first");
        let second = project.file("two.txt", "second");
        let mut editor = Editor::new(Document::open(first).unwrap());
        editor.screen.size = Some((120, 24));
        editor.command(&format!("vs {}", second.display()));
        assert_eq!(editor.windows.len(), 2);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.txt"));
        eval(&mut editor, "vimacs.buffer.insert(nil, 'changed ')");
        editor.command("close");
        assert_eq!(editor.windows.len(), 1);
        assert_eq!(editor.buffer_ids.len(), 2);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("one.txt"));
        assert_eq!(editor.dirty_buffers(), 1);
        editor.command("q");
        assert!(matches!(editor.prompt, Some(Prompt::Quit)));
        assert!(editor.running);
    }

    #[test]
    fn window_api_inactive_close_preserves_insert_mode_and_active_view() {
        let mut editor = editor("hello");
        editor.screen.size = Some((120, 24));
        let first = editor.active_window_id();
        assert!(editor.window_split());
        let active = editor.active_window_id();
        editor.begin_insert();
        editor.doc.col = 3;
        editor.command(&format!("lua vimacs.window.close({first})"));
        assert_eq!(editor.windows.len(), 1);
        assert_eq!(editor.active_window_id(), active);
        assert_eq!(editor.mode, Mode::Insert);
        assert_eq!((editor.doc.row, editor.doc.col), (0, 3));
        editor.command("close");
        assert_eq!(editor.windows.len(), 1, "last view stays open");
        assert!(editor.running);
    }

    #[test]
    fn window_commands_bindings_and_change_hooks_use_public_lua_registry() {
        let mut editor = editor("hello");
        editor.screen.size = Some((140, 24));
        eval(
            &mut editor,
            r#"
            vimacs.state.window_events = {}
            vimacs.hooks.add("window_change", "test.windows", function(event)
                assert(event.current == vimacs.window.current())
                assert(event.count == #vimacs.window.list())
                table.insert(vimacs.state.window_events, event.count)
            end)
        "#,
        );
        for key in [' ', 'w', 'v'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.windows.len(), 2);
        let right = editor.active_window_id();
        editor.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL), 10);
        press(&mut editor, KeyCode::Char('o'));
        assert_ne!(editor.active_window_id(), right);
        editor.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL), 10);
        press(&mut editor, KeyCode::Char('l'));
        assert_eq!(editor.active_window_id(), right);
        editor.command("wincmd v");
        assert_eq!(editor.windows.len(), 3);
        editor.command("only");
        assert_eq!(editor.windows.len(), 1);
        editor.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL), 10);
        press(&mut editor, KeyCode::Char('3'));
        assert_eq!(editor.windows.len(), 2);
        editor.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL), 10);
        editor.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL), 10);
        assert!(
            matches!(editor.prompt, Some(Prompt::Open(_))),
            "legacy C-x C-f remains intact"
        );
        editor.prompt = None;
        eval(&mut editor, "assert(#vimacs.state.window_events >= 5)");
    }

    #[test]
    fn failing_lua_window_command_discards_queued_split_and_invalid_id_is_safe() {
        let mut editor = editor("hello");
        editor.screen.size = Some((120, 24));
        eval(
            &mut editor,
            r#"
            vimacs.commands.add("bad-window", function()
                vimacs.window.split()
                error("do not apply")
            end)
        "#,
        );
        editor.command("bad-window");
        assert_eq!(editor.windows.len(), 1);
        assert!(editor.message.contains("do not apply"));
        editor.command("lua vimacs.window.focus(999999)");
        assert_eq!(editor.windows.len(), 1);
        assert!(editor.message.contains("window no longer exists"));
    }
}
