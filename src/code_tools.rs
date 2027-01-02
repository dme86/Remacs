//! Contextual actions and read-only navigation share the searchable picker.
//! A workspace edit can only reach the editor through an explicit preview.
use super::*;
use lsp::{Encoding, Target, Tool};
use serde_json::Value;
use workspace_edit::Plan;

pub(super) fn plain(s: &str, limit: usize) -> String {
    s.chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

enum Choice {
    Command(&'static str),
    Jump(Target),
    Action(Value, Encoding),
    Preview,
}

pub(super) struct Panel {
    pub title: &'static str,
    pub note: String,
    items: Vec<(String, Choice)>,
    plan: Option<Plan>,
    pub offset: usize,
}

impl Panel {
    fn new(title: &'static str, note: String) -> Self {
        Self {
            title,
            note,
            items: Vec::new(),
            plan: None,
            offset: 0,
        }
    }
    pub fn entries(&self, query: &str) -> Vec<(usize, String)> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, (label, _))| query.is_empty() || matches_buffer(label, query))
            .map(|(i, (label, _))| {
                if self.offset == 0 {
                    (i, label.clone())
                } else {
                    (
                        i,
                        format!("‹ {}", label.chars().skip(self.offset).collect::<String>()),
                    )
                }
            })
            .collect()
    }
    pub fn scroll_sideways(&mut self, right: bool) {
        let longest = self
            .items
            .iter()
            .map(|(label, _)| label.chars().count())
            .max()
            .unwrap_or(0);
        self.offset = if right {
            (self.offset + 12).min(longest.saturating_sub(12))
        } else {
            self.offset.saturating_sub(12)
        };
    }
    pub fn preview(&self) -> bool {
        self.plan.is_some()
    }
}

impl Editor {
    pub(super) fn slot_doc(&self, i: usize) -> &Document {
        if i == self.active_slot {
            &self.doc
        } else {
            &self.slots[i].as_ref().unwrap().doc
        }
    }

    fn panel(&mut self, panel: Panel, selected: usize) {
        self.dismiss_help();
        self.lsp.cancel_navigation();
        self.message.clear();
        self.buffer_picker = Some(BufferPicker {
            panel: Some(panel),
            selected,
            ..Default::default()
        });
    }

    pub(super) fn symbol(&self) -> String {
        let line = self.doc.line();
        let ident = |c: char| c == '_' || c == '$' || c.is_alphanumeric();
        let mut start = self.doc.col;
        let mut end = start;
        if !line.get(start).is_some_and(|c| ident(*c)) {
            return String::new();
        }
        while start > 0 && ident(line[start - 1]) {
            start -= 1;
        }
        while end < line.len() && ident(line[end]) {
            end += 1;
        }
        line[start..end].iter().take(100).collect()
    }

    // Bound the work on the paint path. Only an explicit help request parses
    // the file and builds the full menu with the resolved Lua shortcuts.
    pub(super) fn context_hint(&self) -> &'static str {
        if self.mode != Mode::Normal
            || self.prompt.is_some()
            || self.buffer_picker.is_some()
            || self.tree.as_ref().is_some_and(|t| t.focused)
            || self.mason_picker.is_some()
            || self.plugin_picker.is_some()
        {
            return "";
        }
        let items = self.lsp.diagnostics(&self.doc);
        let index = items.partition_point(|d| d.row < self.doc.row);
        if items.get(index).is_some_and(|d| d.row == self.doc.row) {
            return " · F1 Issue";
        }
        let line = self.doc.line();
        let mut tail = line[self.doc.col..].iter().take(128).copied().peekable();
        let ident = |c: &char| *c == '_' || *c == '$' || c.is_alphanumeric();
        if !tail.peek().is_some_and(ident) {
            return "";
        }
        if tail.skip_while(ident).find(|c| !c.is_whitespace()) == Some('(') {
            " · F1 Actions"
        } else {
            ""
        }
    }

    pub(super) fn context_help(&mut self) {
        let symbol = self.symbol();
        let (kind, inside) = function_select::cursor_context(&self.doc).unwrap_or_else(|| {
            let tail = self.doc.line()[self.doc.col..]
                .iter()
                .skip_while(|c| c.is_alphanumeric() || **c == '_' || **c == '$')
                .find(|c| !c.is_whitespace());
            (
                if tail == Some(&'(') {
                    "Function call"
                } else {
                    "Symbol"
                },
                false,
            )
        });
        let symbol_here = !symbol.is_empty() && kind != "Text";
        let issue = self
            .lsp
            .diagnostics(&self.doc)
            .iter()
            .find(|d| d.row == self.doc.row);
        let caps = self
            .doc
            .path
            .as_deref()
            .and_then(|path| self.lsp.capabilities(path));
        let supports = |name: &str| caps.is_some_and(|c| c[name] == true || c[name].is_object());
        let note = if symbol_here {
            format!("{kind} · {symbol}")
        } else {
            "Editor actions".into()
        };
        let mut panel = Panel::new("CONTEXT HELP", note);
        let keys = self.lua.shortcuts().unwrap_or_default();
        let mut add = |cmd: &'static str, label: &str| {
            let key = keys
                .get(cmd)
                .map(|s| {
                    s.strip_prefix("space ")
                        .map_or_else(|| s.clone(), |rest| format!("SPC {rest}"))
                })
                .unwrap_or_else(|| format!(":{cmd}"));
            panel.items.push((
                format!("{:<11} {}", plain(&key, 28), plain(label, 220)),
                Choice::Command(cmd),
            ));
        };
        if let Some(d) = issue {
            if supports("codeActionProvider") {
                add("lsp-actions", "Quick fixes and refactorings");
            }
            add("diagnostic_line", &format!("{} · {}", d.level, d.message));
        }
        if symbol_here {
            if supports("definitionProvider") && kind != "Function declaration" {
                add("lsp-definition", "Go to definition");
                add("lsp-peek", "Peek at definition here");
            }
            if supports("referencesProvider") {
                add("lsp-references", "Find references in workspace");
            }
            if supports("hoverProvider") {
                add("lsp-hover", "Show documentation and type");
            }
            if supports("implementationProvider") {
                add("lsp-implementation", "Go to implementation");
            }
            if supports("renameProvider") {
                add("lsp-rename", "Rename this symbol…");
            }
        }
        if issue.is_none() && supports("codeActionProvider") {
            add("lsp-actions", "Code actions here");
        }
        if inside {
            add("select_function", "Select enclosing function");
            add("foldtoggle", "Fold or reopen enclosing function");
        }
        if caps.is_none() && self.doc.path.is_some() {
            add("mason", "Language servers · none connected for this file");
        }
        if !self.lsp.diagnostics(&self.doc).is_empty() {
            add("diagnostics", "Browse diagnostics");
        }
        if self.doc.dirty {
            add("save", "Save current file");
        }
        if self.slots.len() > 1 {
            add("buffer_last", "Switch to previous buffer");
        }
        add(
            "markdown",
            if self.markdown_enabled() {
                "Hide Markdown preview"
            } else {
                "Show live Markdown preview"
            },
        );
        add("markdown_browser", "Toggle Markdown preview in browser");
        add("buffer_picker", "Search open buffers");
        add(
            "bufferline",
            if self.bufferline {
                "Hide buffer line"
            } else {
                "Show buffer line"
            },
        );
        if self.windows.len() > 1 {
            add("window_next", "Focus next split");
            add(
                "window_zoom",
                if self.window_zoomed {
                    "Restore split layout"
                } else {
                    "Maximize split"
                },
            );
            add("window_equalize", "Balance splits");
        }
        add("window_split", "Split to the right");
        add("window_hsplit", "Split below");
        add("search_forward", "Search in buffer");
        self.panel(panel, 0);
    }

    fn code_config(&self) -> Option<lsp_plugin::ServerConfig> {
        let path = self.doc.path.as_ref()?;
        let cwd = env::current_dir().ok()?;
        self.with_lua(10, |_| self.lsp_plugin.server_for(path, &cwd))
            .ok()
            .flatten()
    }

    pub(super) fn request_tool(&mut self, tool: Tool) {
        let Some(config) = self.code_config() else {
            self.message = "No language server for this file · :mason".into();
            return;
        };
        self.lsp.cancel_navigation();
        let path = self.doc.path.as_ref().unwrap();
        self.message = match self.lsp.request(
            &config,
            path,
            self.doc.revision,
            self.doc.row,
            self.doc.col,
            RequestKind::Tool(tool),
        ) {
            Ok(true) => "LSP · requesting…  Esc cancel".into(),
            Ok(false) => "Language server unavailable · :mason".into(),
            Err(err) => format!("LSP: {err}"),
        };
    }

    pub(super) fn receive_tool(
        &mut self,
        context: CompletionContext,
        tool: Tool,
        encoding: Encoding,
        result: Value,
    ) {
        if self.mode != Mode::Normal
            || self.buffer_picker.is_some()
            || self.prompt.is_some()
            || self.doc.path.as_deref().map(lsp::absolute) != Some(context.origin)
            || self.doc.revision != context.revision
            || (self.doc.row, self.doc.col) != context.cursor
        {
            return;
        }
        match tool {
            Tool::References | Tool::Implementation | Tool::Peek => {
                let items = result
                    .as_array()
                    .map_or_else(|| std::slice::from_ref(&result), Vec::as_slice);
                let mut targets: Vec<_> = items
                    .iter()
                    .filter_map(|v| lsp::parse_definition(v, encoding))
                    .filter(|t| t.row < usize::MAX && t.character < usize::MAX)
                    .collect();
                if targets.is_empty() {
                    self.message = match tool {
                        Tool::References => "No references found",
                        Tool::Implementation => "No implementation found",
                        _ => "No definition found",
                    }
                    .into();
                    return;
                }
                if tool == Tool::Peek {
                    self.peek(targets.remove(0));
                    return;
                }
                if tool == Tool::Implementation && targets.len() == 1 {
                    self.apply_lsp_definition(targets.remove(0));
                    return;
                }
                targets.sort_by(|a, b| {
                    (&a.path, a.row, a.character).cmp(&(&b.path, b.row, b.character))
                });
                targets.dedup_by(|a, b| {
                    a.path == b.path && a.row == b.row && a.character == b.character
                });
                let root = self.project_root();
                let mut panel = Panel::new(
                    if tool == Tool::References {
                        "REFERENCES"
                    } else {
                        "IMPLEMENTATIONS"
                    },
                    format!("{} · Enter jump · Ctrl+O return", self.symbol()),
                );
                for t in targets {
                    let path = t.path.strip_prefix(&root).unwrap_or(&t.path);
                    let label = format!(
                        "{}:{}:{}  {}",
                        t.path.file_name().unwrap_or_default().to_string_lossy(),
                        t.row + 1,
                        t.character + 1,
                        path.parent().unwrap_or(Path::new("")).display()
                    );
                    panel.items.push((plain(&label, 300), Choice::Jump(t)));
                }
                self.panel(panel, 0);
            }
            Tool::Actions => {
                let mut panel = Panel::new("CODE ACTIONS", "Enter preview · Esc cancel".into());
                let resolve = self
                    .doc
                    .path
                    .as_deref()
                    .and_then(|p| self.lsp.capabilities(p))
                    .is_some_and(|c| c["codeActionProvider"]["resolveProvider"] == true);
                let Value::Array(actions) = result else {
                    self.message = "No code actions here".into();
                    return;
                };
                for action in actions {
                    let Some(title) = action["title"].as_str() else {
                        continue;
                    };
                    if !action["disabled"].is_null()
                        || !action["command"].is_null()
                        || !(action["edit"].is_object() || resolve && !action["data"].is_null())
                    {
                        continue;
                    }
                    panel
                        .items
                        .push((plain(title, 300), Choice::Action(action, encoding)));
                }
                if panel.items.is_empty() {
                    self.message = "No supported text actions here".into();
                } else {
                    self.panel(panel, 0);
                }
            }
            Tool::Rename(_) => self.preview_edit(&result, encoding),
            Tool::ResolveAction(_) => {
                if !result["command"].is_null() || !result["disabled"].is_null() {
                    self.message = "Action requires an unsupported command or is disabled".into();
                } else {
                    self.preview_edit(&result["edit"], encoding);
                }
            }
        }
    }

    fn peek(&mut self, target: Target) {
        let mut panel = Panel::new(
            "PEEK DEFINITION",
            format!(
                "{}:{} · Enter jump · Esc stay",
                plain(
                    &target
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    120
                ),
                target.row + 1
            ),
        );
        let disk;
        let doc = if let Some(i) = self.named_slot(&target.path) {
            self.slot_doc(i)
        } else {
            if !target
                .path
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
            {
                self.message = "Cannot preview this file · use gd".into();
                return;
            }
            let Ok(d) = Document::open(target.path.clone()) else {
                self.message = "Cannot read definition".into();
                return;
            };
            disk = d;
            &disk
        };
        if target.row >= doc.lines.len() {
            self.message = "Definition moved · retry".into();
            return;
        }
        let first = target.row.saturating_sub(2);
        for (i, line) in doc.lines.iter().enumerate().skip(first).take(100) {
            let text: String = line.iter().take(500).collect();
            panel.items.push((
                format!(
                    "{}{:4}  {}",
                    if i == target.row { "▶" } else { " " },
                    i + 1,
                    plain(&text, 500)
                ),
                Choice::Jump(target.clone()),
            ));
        }
        self.panel(panel, target.row - first);
    }

    fn preview_edit(&mut self, edit: &Value, encoding: Encoding) {
        let Some(config) = self.code_config() else {
            self.message = "No workspace".into();
            return;
        };
        match Plan::prepare(self, &config.root, encoding, edit) {
            Ok(mut plan) => {
                let mut panel = Panel::new(
                    "REVIEW EDITS",
                    "Ctrl+Y apply all to buffers · Esc cancel · ←→ scroll · :wa save all".into(),
                );
                panel.items = std::mem::take(&mut plan.rows)
                    .into_iter()
                    .map(|s| (s, Choice::Preview))
                    .collect();
                panel.plan = Some(plan);
                self.panel(panel, 0);
            }
            Err(error) => self.message = format!("LSP: {error}"),
        }
    }

    pub(super) fn choose_panel(&mut self, mut panel: Panel, index: usize) {
        match panel.items.swap_remove(index).1 {
            Choice::Command(cmd) => self.lua_command(cmd),
            Choice::Jump(target) => self.apply_lsp_definition(target),
            Choice::Action(action, encoding) => {
                if action["edit"].is_object() {
                    self.preview_edit(&action["edit"], encoding);
                } else {
                    self.request_tool(Tool::ResolveAction(Box::new(action)));
                }
            }
            Choice::Preview => unreachable!("preview confirmation is separate"),
        }
    }

    pub(super) fn confirm_plan(&mut self, mut panel: Panel) {
        if let Some(plan) = panel.plan.take() {
            self.message = match plan.apply(self) {
                Ok(n) => format!("Updated {n} buffer(s) · u undo per buffer · :wa save all"),
                Err(err) => err,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, thread};
    use url::Url;

    struct Project(PathBuf);
    impl Project {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = env::temp_dir().join(format!(
                "vimacs-code-tools-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            fs::create_dir(path.join("src")).unwrap();
            fs::write(
                path.join("Cargo.toml"),
                "[package]\nname='code_tools_test'\nversion='0.1.0'\nedition='2021'\n",
            )
            .unwrap();
            fs::write(path.join("src/sample.rs"), "pub fn value() -> u32 { 42 }\n").unwrap();
            fs::write(
                path.join("src/lib.rs"),
                "mod sample;\npub fn run() -> u32 { sample::value() }\n",
            )
            .unwrap();
            Self(path.canonicalize().unwrap())
        }
        fn editor(&self) -> Editor {
            let mut doc = Document::open(self.0.join("src/lib.rs")).unwrap();
            doc.row = 1;
            doc.col = doc.line().iter().collect::<String>().find("value").unwrap();
            Editor::new(doc)
        }
        fn uri(&self, name: &str) -> String {
            Url::from_file_path(self.0.join(name)).unwrap().to_string()
        }
    }
    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn key(e: &mut Editor, code: KeyCode) {
        e.key(KeyEvent::new(code, KeyModifiers::NONE), 28);
    }
    fn type_keys(e: &mut Editor, text: &str) {
        for c in text.chars() {
            key(e, KeyCode::Char(c));
        }
    }
    fn context(e: &Editor) -> CompletionContext {
        CompletionContext {
            origin: lsp::absolute(e.doc.path.as_ref().unwrap()),
            revision: e.doc.revision,
            cursor: (e.doc.row, e.doc.col),
        }
    }
    fn location(uri: &str, line: usize, col: usize) -> Value {
        json!({"uri":uri,"range":{"start":{"line":line,"character":col},"end":{"line":line,"character":col+5}}})
    }
    fn edit(line: usize, col: usize) -> Value {
        json!({"range":location("",line,col)["range"],"newText":"count"})
    }
    fn confirm(e: &mut Editor) {
        e.key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL), 28);
    }
    fn render(e: &mut Editor) -> String {
        let mut output = Vec::new();
        e.draw_at(&mut output, 120, 30).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn context_help_understands_calls_declarations_comments_and_live_keys() {
        let project = Project::new();
        let mut e = project.editor();
        assert_eq!(
            function_select::cursor_context(&e.doc),
            Some(("Function call", true))
        );
        e.command("leader ,");
        type_keys(&mut e, ",?");
        let frame = render(&mut e);
        assert!(frame.contains("CONTEXT HELP") && frame.contains("Function call · value"));
        assert!(frame.contains(", v f") && frame.contains("Select enclosing function"));
        type_keys(&mut e, "splitbelow");
        key(&mut e, KeyCode::Enter);
        assert_eq!(e.windows.len(), 2);
        e.doc.col = 7;
        assert_eq!(
            function_select::cursor_context(&e.doc),
            Some(("Function declaration", true))
        );
        e.doc.lines[1] = "// value()".chars().collect();
        e.doc.invalidate_syntax_from(1);
        e.doc.col = 4;
        assert_eq!(
            function_select::cursor_context(&e.doc),
            Some(("Text", false))
        );
        key(&mut e, KeyCode::F(1));
        assert!(render(&mut e).contains("Editor actions"));
        key(&mut e, KeyCode::Esc);
        assert!(e.buffer_picker.is_none());
    }

    #[test]
    fn peek_references_and_implementations_obey_cursor_and_jump_history() {
        let project = Project::new();
        let mut e = project.editor();
        let loc = location(&project.uri("src/sample.rs"), 0, 7);
        let cursor = context(&e);
        assert!(render(&mut e).contains("F1 Actions"));
        e.receive_tool(cursor.clone(), Tool::Peek, Encoding::Utf16, loc.clone());
        assert_eq!(e.slots.len(), 1);
        let preview = render(&mut e);
        assert!(preview.contains("pub fn value"), "{} {preview}", e.message);
        key(&mut e, KeyCode::Esc);
        assert!(context(&e) == cursor);
        e.receive_tool(
            cursor.clone(),
            Tool::References,
            Encoding::Utf16,
            json!([loc, loc]),
        );
        assert_eq!(e.buffer_picker_view().unwrap().matches.len(), 1);
        type_keys(&mut e, "sam");
        key(&mut e, KeyCode::Enter);
        assert_eq!(e.doc.col, 7);
        assert_eq!(e.slots.len(), 2);
        e.doc.insert('X');
        e.jump_back();
        assert!(context(&e) == cursor);
        e.receive_tool(cursor.clone(), Tool::Peek, Encoding::Utf16, loc.clone());
        assert!(render(&mut e).contains("Xvalue"));
        key(&mut e, KeyCode::Esc);
        e.doc.col += 1;
        e.receive_tool(cursor, Tool::Implementation, Encoding::Utf16, json!([loc]));
        assert_eq!(e.active_slot, 0);
        e.receive_tool(
            context(&e),
            Tool::Implementation,
            Encoding::Utf16,
            json!([loc]),
        );
        assert_eq!(e.active_slot, 1);
        assert!(e.doc.dirty);
    }

    #[test]
    fn workspace_preflight_is_atomic_and_undo_preserves_dirty_buffers() {
        let project = Project::new();
        let mut e = project.editor();
        e.doc.end();
        e.doc.insert('!');
        let original = e.doc.lsp_text();
        let result = json!({"documentChanges":[
            {"textDocument":{"uri":project.uri("src/lib.rs"),"version":null},"edits":[edit(1,30)]},
            {"textDocument":{"uri":project.uri("src/sample.rs"),"version":null},"edits":[edit(0,7)]}
        ]});
        let file = project.0.join("src/sample.rs");
        let text = fs::read_to_string(&file).unwrap();
        e.preview_edit(&result, Encoding::Utf16);
        assert!(render(&mut e).contains("REVIEW EDITS"));
        key(&mut e, KeyCode::Enter);
        assert_eq!(e.doc.lsp_text(), original);
        key(&mut e, KeyCode::Esc);
        assert_eq!(e.slots.len(), 1);
        e.preview_edit(&result, Encoding::Utf16);
        fs::write(&file, "changed").unwrap();
        confirm(&mut e);
        assert!(e.message.contains("changed since preview"), "{}", e.message);
        assert_eq!(e.doc.lsp_text(), original);
        assert!(e.doc.history.undo.is_empty());
        fs::write(&file, &text).unwrap();
        e.preview_edit(&result, Encoding::Utf16);
        confirm(&mut e);
        assert_eq!(e.doc.lsp_text(), original.replace("value", "count"));
        assert_eq!(e.slot_doc(1).lsp_text(), text.replace("value", "count"));
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        e.undo();
        assert_eq!(e.doc.lsp_text(), original);
        e.switch_buffer(1);
        e.undo();
        assert_eq!(e.doc.lsp_text(), text);
    }

    #[test]
    fn quickfix_picker_does_not_run_commands_and_requires_confirmation() {
        let project = Project::new();
        let mut e = project.editor();
        let result = json!([
            {"title":"Disabled","disabled":{"reason":"unavailable"},"edit":{}},
            {"title":"Command","command":"outside"},
            {"title":"Fix name","edit":{"changes":{(project.uri("src/lib.rs")):[edit(1,e.doc.col)]}}}
        ]);
        e.receive_tool(context(&e), Tool::Actions, Encoding::Utf16, result);
        assert_eq!(e.buffer_picker_view().unwrap().matches, ["Fix name"]);
        key(&mut e, KeyCode::Enter);
        assert!(!e.doc.dirty);
        confirm(&mut e);
        assert!(e.doc.lsp_text().contains("sample::count()"));
        e.undo();
        assert!(e.doc.lsp_text().contains("sample::value()"));
    }

    #[test]
    fn unsupported_and_ambiguous_workspace_edits_are_rejected() {
        let project = Project::new();
        let e = project.editor();
        let uri = project.uri("src/lib.rs");
        for bad in [
            json!({"documentChanges":[{"kind":"delete","uri":uri}]}),
            json!({"documentChanges":[{"textDocument":{"uri":uri,"version":100},"edits":[edit(1,1)]}]}),
            json!({"changes":{(uri.clone()):[edit(1,1),edit(1,2)]}}),
            json!({"changes":{(uri.clone()):[edit(222,0)]}}),
            json!({"changes":{"https://example.org/a":[edit(0,1)]}}),
            json!({"changes":{(Url::from_file_path(env::current_dir().unwrap().join("Cargo.toml")).unwrap().to_string()):[edit(0,0)]}}),
        ] {
            assert!(Plan::prepare(&e, &project.0, Encoding::Utf16, &bad).is_err());
        }
        assert!(!e.doc.dirty);
    }

    #[test]
    #[ignore = "requires rust-analyzer and Rust sources"]
    fn actual_rust_analyzer_cross_file_peek_references_and_rename() {
        let _server = crate::lsp::analyzer_test_guard();
        let project = Project::new();
        let mut e = project.editor();
        fn wait_panel(e: &mut Editor, title: &str) {
            let start = Instant::now();
            while e.buffer_picker.is_none() && start.elapsed() < Duration::from_secs(30) {
                e.poll_lsp();
                if e.message.contains("LSP exited") || e.message.contains("LSP request failed") {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                e.buffer_picker
                    .as_ref()
                    .and_then(|b| b.panel.as_ref())
                    .map(|p| p.title),
                Some(title),
                "{}",
                e.message
            );
        }
        type_keys(&mut e, "gD");
        wait_panel(&mut e, "PEEK DEFINITION");
        assert_eq!(e.slots.len(), 1);
        key(&mut e, KeyCode::Esc);
        key(&mut e, KeyCode::F(1));
        let frame = render(&mut e);
        assert!(
            frame.contains("Find references") && frame.contains("Function call · value"),
            "{frame}"
        );
        key(&mut e, KeyCode::Esc);
        type_keys(&mut e, "gr");
        wait_panel(&mut e, "REFERENCES");
        key(&mut e, KeyCode::Esc);
        type_keys(&mut e, " crcount");
        key(&mut e, KeyCode::Enter);
        wait_panel(&mut e, "REVIEW EDITS");
        confirm(&mut e);
        assert_eq!(e.dirty_buffers(), 2, "{}", e.message);
        assert!(e.doc.lsp_text().contains("sample::count()"));
        assert!(e.slot_doc(1).lsp_text().contains("fn count()"));
    }
}
