//! Vimacs: a minimal terminal editor with Vim-style modes and Doom-inspired leader keys.
#[cfg(test)]
mod benchmarks;
mod bufferline;
mod clipboard;
mod code_tools;
mod command_panel;
mod completion;
mod completion_ui;
mod cursor;
mod diagnostics;
mod diff;
mod document;
mod editor_lua;
mod extensions;
mod file_preview;
mod finder_ui;
mod function_select;
mod help;
mod help_ui;
mod history;
mod jumps;
mod lsp;
mod lsp_plugin;
mod lua_runtime;
mod manual;
mod markdown;
mod mason;
mod mason_plugin;
mod motions;
#[cfg(test)]
mod navigation_tests;
mod number_style;
#[cfg(test)]
mod org_tests;
mod plugin_lock;
mod plugin_manager;
#[cfg(test)]
mod plugin_tests;
mod plugin_ui;
mod plugins;
mod popup_terminal;
mod popups;
mod search;
mod substitute;
mod syntax;
mod toggleterm_plugin;
mod update;
mod window_render;
#[cfg(test)]
mod window_tests;
mod windows;
mod workspace_edit;

use std::{
    collections::{HashMap, HashSet},
    env,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use clipboard::Clipboard;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute, queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use document::Document;
use finder_ui::{
    rect_for as finder_rect_for, search_cursor as finder_cursor, Cache as FinderCache, PickerKind,
};
use function_select::{around_function, Position, TextRange};
use jumps::{JumpManager, Location};
use lsp::{Event as LspEvent, Manager as LspManager, RequestKind};
use lsp_plugin::LspPlugin;
use lua_runtime::LuaRuntime;
use mason::{Event as MasonEvent, Manager as MasonManager};
use mason_plugin::MasonPlugin;
use plugins::{FinderView, TreeAction, TreePlugin};
use popup_terminal::{PopupCache as TerminalPopupCache, Session as TerminalSession};
use syntax::{Span, SyntaxEngine};
use toggleterm_plugin::{Action as TerminalAction, ToggleTermPlugin};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use windows::Window;

const TAB_WIDTH: usize = 4;
const MAX_UNDO: usize = 100;
const MAX_UNDO_BYTES: usize = 32 * 1024 * 1024; // per-buffer history budget
const COMPLETION_DELAY: Duration = Duration::from_millis(150);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(5);
// Subtle current-line tint. The normal terminal background is unchanged.
const CURRENT_LINE_BG: Color = Color::Rgb {
    r: 49,
    g: 50,
    b: 57,
};
const GUTTER_BG: Color = Color::Rgb {
    r: 35,
    g: 36,
    b: 42,
};
const GUTTER_FG: Color = Color::Rgb {
    r: 116,
    g: 119,
    b: 132,
};
const VISUAL_SELECTION_BG: Color = Color::Rgb {
    r: 83,
    g: 69,
    b: 111,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
}

impl Mode {
    fn is_visual(self) -> bool {
        matches!(self, Self::Visual | Self::VisualLine)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Sequence {
    #[default]
    None,
    MarkSet,
    MarkLine,
    MarkExact,
}

enum Prompt {
    Rename(String),
    SaveAs(String),
    Open(String),
    Command(String),
    Search(search::Search),
    Quit,
}

#[derive(Clone)]
enum Register {
    Text(String),
    Lines(Vec<Vec<char>>),
}

impl Register {
    fn clipboard_text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Lines(lines) => {
                let mut text = String::new();
                for line in lines {
                    text.extend(line);
                    text.push('\n');
                }
                text
            }
        }
    }
}

#[derive(Default)]
struct ScreenCache {
    preview: Vec<Vec<u8>>,
    kitty_rows: HashSet<usize>,
    bufferline: Option<String>,
    size: Option<(u16, u16)>,
    origin: Option<(usize, usize)>,
    syntax_enabled: Option<bool>,
    sidebar_width: usize,
    sidebar_lines: Vec<Option<SidebarPaint>>,
    window_layout: Vec<(usize, usize, usize, usize)>,
    window_render: window_render::Cache,
    window_dividers: Vec<bool>,
    finder: FinderCache,
    completion: completion_ui::Cache,
    help: help_ui::Cache,
    terminal: TerminalPopupCache,
    lines: Vec<Option<PaintedLine>>,
    status: Option<String>,
    message: Option<(String, String)>,
}

#[derive(Clone, PartialEq, Eq)]
struct SidebarPaint {
    style: Option<plugins::TreeStyle>,
    text: String,
    active: bool,
    focused: bool,
}

struct PaintedLine {
    index: usize,
    content: Option<Vec<char>>,
    gutter: String,
    active: bool,
    selected: Option<(usize, usize)>,
}

/// Inactive buffers retain their unsaved content and independent undo/redo,
/// cursor and scroll state. Switching moves ownership without cloning text.
struct StoredBuffer {
    doc: Document,
    scroll_row: usize,
    scroll_col: usize,
}

#[derive(Default)]
struct BufferPicker {
    manual: Option<manual::Manual>,
    panel: Option<code_tools::Panel>,
    diagnostics: bool,
    query: String,
    selected: usize,
}

#[derive(Clone, PartialEq, Eq)]
struct CompletionContext {
    origin: PathBuf,
    revision: u64,
    cursor: (usize, usize),
}

struct PendingCompletion {
    context: CompletionContext,
    since: Instant,
    manual: bool,
}

struct CompletionMenu {
    context: CompletionContext,
    encoding: lsp::Encoding,
    items: Vec<completion::Item>,
    labels: Vec<String>,
    selected: usize,
    incomplete: bool,
}

// Only path and filename are compared for fuzzy matching. No filesystem scan
// is needed: a buffer picker typically only contains a handful of entries.
fn matches_buffer(label: &str, query: &str) -> bool {
    let mut letters = label.to_lowercase().chars().collect::<Vec<_>>().into_iter();
    query
        .to_lowercase()
        .chars()
        .all(|wanted| letters.by_ref().any(|actual| actual == wanted))
}

fn normalize_pasted_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn path_identity(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    // Normalise the parent even for a newly created, not-yet-existing file.
    absolute
        .parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok())
        .and_then(|parent| absolute.file_name().map(|file| parent.join(file)))
        .unwrap_or(absolute)
}

const WELCOME: &str = "NORMAL | F1 Context help | i Insert | Ctrl+P Buffers | :q Quit";

struct Editor {
    markdown: markdown::Preview,
    bufferline: bool,
    doc: Document,
    syntax: SyntaxEngine,
    slots: Vec<Option<StoredBuffer>>,
    buffer_ids: Vec<u64>,
    next_buffer_id: u64,
    windows: Vec<Window>,
    layout: windows::Layout,
    active_window: usize,
    window_zoomed: bool,
    next_window_id: u64,
    suppress_window_sync: bool,
    active_slot: usize,
    last_slot: Option<usize>,
    buffer_picker: Option<BufferPicker>,
    mason_picker: Option<BufferPicker>,
    plugin_picker: Option<BufferPicker>,
    hover_popup: Option<String>,
    help: help::State,
    completion_menu: Option<CompletionMenu>,
    completion_pending: Option<PendingCompletion>,
    completion_due: Option<Instant>,
    mason: MasonManager,
    managed_plugins: plugin_manager::Manager,
    plugin_load_errors: HashMap<String, String>,
    plugin_restart_required: bool,
    lua: LuaRuntime,
    lua_generation: u64,
    lua_observed: HashMap<u64, editor_lua::BufferObservation>,
    lua_current: Option<u64>,
    lua_mode: Option<Mode>,
    lua_saved: Vec<u64>,
    lua_windows: Vec<(u64, u64, u32)>,
    lua_window: Option<u64>,
    lsp_plugin: LspPlugin,
    lsp: LspManager,
    lsp_document_versions: Option<Vec<(PathBuf, u64)>>,
    lsp_present: HashSet<PathBuf>,
    jumps: JumpManager,
    toggleterm: ToggleTermPlugin,
    terminals: HashMap<String, TerminalSession>,
    tree: Option<TreePlugin>,
    screen: ScreenCache,
    scroll_row: usize,
    scroll_col: usize,
    mode: Mode,
    selection: Option<TextRange>,
    visual_anchor: Option<Position>,
    sequence: Sequence,
    count: Option<usize>,
    prompt: Option<Prompt>,
    extensions: extensions::Resources,
    signs: diff::State,
    cursor: cursor::Cursor,
    number_style: number_style::NumberStyle,
    popups: popups::Settings,
    command_names: Vec<String>,
    command_choice: Option<usize>,
    last_search: Option<search::Pattern>,
    search_highlight: bool,
    message: String,
    available_update: Option<semver::Version>,
    register: Option<Register>,
    clipboard: Clipboard,
    insert_changed: bool,
    running: bool,
}

impl Editor {
    fn new(doc: Document) -> Self {
        let root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let lua = LuaRuntime::new(&root).expect("bundled Lua runtime");
        Self::with_runtime(doc, lua)
    }

    fn with_runtime(doc: Document, lua: LuaRuntime) -> Self {
        let syntax = SyntaxEngine::new(&doc);
        let mason_plugin = MasonPlugin::new(lua.clone()).expect("bundled plugins/mason.lua");
        let mason = MasonManager::new(&mason_plugin).expect("valid Mason Lua catalog");
        Self {
            doc,
            syntax,
            slots: vec![None],
            buffer_ids: vec![1],
            next_buffer_id: 2,
            windows: vec![Window::initial(1)],
            layout: windows::Layout::default(),
            active_window: 0,
            window_zoomed: false,
            next_window_id: 2,
            suppress_window_sync: false,
            active_slot: 0,
            last_slot: None,
            buffer_picker: None,
            mason_picker: None,
            plugin_picker: None,
            hover_popup: None,
            markdown: markdown::Preview::default(),
            bufferline: false,
            help: help::State::default(),
            completion_menu: None,
            completion_pending: None,
            completion_due: None,
            mason,
            managed_plugins: plugin_manager::Manager::new(if cfg!(test) {
                env::temp_dir().join(format!("vimacs-no-user-plugins-{}", std::process::id()))
            } else {
                plugin_manager::default_root()
            }),
            plugin_load_errors: HashMap::new(),
            plugin_restart_required: false,
            lua_generation: lua.generation(),
            lua_observed: HashMap::new(),
            lua_current: None,
            lua_mode: None,
            lua_saved: Vec::new(),
            lua_windows: Vec::new(),
            lua_window: None,
            lsp_plugin: LspPlugin::new(lua.clone()).expect("bundled plugins/lsp.lua"),
            lsp: LspManager::default(),
            lsp_document_versions: None,
            lsp_present: HashSet::new(),
            // Unit tests must not write to the real user's persistent state
            // or race each other while modifying the global jump history.
            jumps: if cfg!(test) {
                JumpManager::memory_only()
            } else {
                JumpManager::load_default()
            },
            toggleterm: ToggleTermPlugin::new(lua.clone()).expect("bundled toggleterm.lua plugin"),
            lua,
            terminals: HashMap::new(),
            tree: None,
            screen: ScreenCache::default(),
            scroll_row: 0,
            scroll_col: 0,
            mode: Mode::Normal,
            selection: None,
            visual_anchor: None,
            sequence: Sequence::None,
            count: None,
            prompt: None,
            extensions: Default::default(),
            signs: Default::default(),
            cursor: cursor::Cursor::default(),
            number_style: number_style::NumberStyle::default(),
            popups: popups::Settings::default(),
            command_names: Vec::new(),
            command_choice: None,
            last_search: None,
            search_highlight: false,
            message: WELCOME.into(),
            available_update: None,
            register: None,
            clipboard: Clipboard::new(),
            insert_changed: false,
            running: true,
        }
    }

    fn project_root(&self) -> PathBuf {
        let current = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        project_root_for(self.doc.path.as_deref(), &current)
    }

    fn toggle_terminal(&mut self, kind: &str) {
        let root = self.project_root();
        let action = match self.with_lua(10, |_| self.toggleterm.toggle(kind, &root)) {
            Ok(action) => action,
            Err(error) => {
                self.message = format!("toggleterm: {error}");
                return;
            }
        };
        match action {
            TerminalAction::Open {
                kind,
                command,
                cwd,
                title,
            } => {
                let (cols, rows) = terminal::size().unwrap_or((100, 35));
                let Some(rect) = self
                    .toggleterm
                    .rect(&kind, cols, rows.saturating_sub(2) as usize)
                else {
                    let _ = self.with_lua(10, |_| self.toggleterm.exited(&kind));
                    self.message = "Terminal is too small for the floating popup".into();
                    return;
                };
                match TerminalSession::spawn(&command, Path::new(&cwd), title, rect) {
                    Ok(session) => {
                        self.terminals.insert(kind, session);
                        self.buffer_picker = None;
                    }
                    Err(error) => {
                        let _ = self.with_lua(10, |_| self.toggleterm.exited(&kind));
                        self.message = format!(
                            "Cannot launch {command} in {}: {error}",
                            Path::new(&cwd).display()
                        );
                    }
                }
            }
            TerminalAction::Show { kind } => {
                if !self.terminals.contains_key(&kind) {
                    let _ = self.with_lua(10, |_| self.toggleterm.exited(&kind));
                    self.message = "Terminal session exited; reopen to start a new one".into();
                } else {
                    self.buffer_picker = None;
                }
            }
            TerminalAction::Hide => {}
            TerminalAction::Error(error) => self.message = error,
        }
    }

    fn poll_terminals(&mut self) {
        let mut ended = Vec::new();
        for (kind, session) in &mut self.terminals {
            match session.poll() {
                Ok(true) => ended.push((kind.clone(), format!("{kind} terminal exited"))),
                Ok(false) => {}
                Err(error) => {
                    ended.push((kind.clone(), format!("Terminal process error: {error}")));
                }
            }
        }
        for (kind, message) in ended {
            self.terminals.remove(&kind);
            let _ = self.with_lua(10, |_| self.toggleterm.exited(&kind));
            self.message = message;
        }
    }

    fn lsp_action(&mut self, action: &str) {
        use lsp::Tool;
        match action {
            "references" => return self.request_tool(Tool::References),
            "implementation" => return self.request_tool(Tool::Implementation),
            "peek" => return self.request_tool(Tool::Peek),
            "actions" => return self.request_tool(Tool::Actions),
            "rename" => {
                if self.symbol().is_empty() {
                    self.message = "Place the cursor on a symbol".into();
                } else {
                    self.prompt = Some(Prompt::Rename(String::new()));
                }
                return;
            }
            _ => {}
        }
        self.lsp.cancel_navigation();
        let Some(path) = self.doc.path.as_ref() else {
            self.message = "LSP requires a named file".into();
            return;
        };
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let config = match self.with_lua(10, |_| self.lsp_plugin.server_for(path, &cwd)) {
            Ok(Some(config)) => config,
            Ok(None) => {
                self.message = "No language server configured for this file".into();
                return;
            }
            Err(error) => {
                self.message = format!("LSP plugin error: {error}");
                return;
            }
        };
        let kind = match action {
            "definition" => RequestKind::Definition,
            "hover" => RequestKind::Hover,
            _ => {
                self.message = format!("Unsupported LSP action: {action}");
                return;
            }
        };
        match self.lsp.request(
            &config,
            path,
            self.doc.revision,
            self.doc.row,
            self.doc.col,
            kind,
        ) {
            Ok(true) => self.message = format!("{}: {action} requested", config.language),
            Ok(false) => {
                self.message = format!("{} LSP unavailable; check rust-analyzer", config.language)
            }
            Err(error) => self.message = format!("Cannot start {} LSP: {error}", config.language),
        }
    }

    fn completion_eligible(&self) -> bool {
        self.mode == Mode::Insert
            && self.doc.path.is_some()
            && self.prompt.is_none()
            && self.buffer_picker.is_none()
            && self.mason_picker.is_none()
            && self.plugin_picker.is_none()
            && self.hover_popup.is_none()
            && !self.tree.as_ref().is_some_and(|tree| tree.focused)
            && self
                .with_lua(10, |_| self.toggleterm.active())
                .ok()
                .flatten()
                .is_none()
    }

    fn completion_trigger(&self) -> bool {
        let line = &self.doc.line()[..self.doc.col];
        let n = self.popups.trigger;
        n > 0
            && (line.last() == Some(&'.')
                || line.ends_with(&[':', ':'])
                || (line.len() >= n
                    && line[line.len() - n..]
                        .iter()
                        .all(|c| c.is_alphanumeric() || *c == '_')))
    }

    fn completion_context_matches(&self, context: &CompletionContext) -> bool {
        self.completion_eligible()
            && self.doc.revision == context.revision
            && (self.doc.row, self.doc.col) == context.cursor
            && self
                .doc
                .path
                .as_ref()
                .is_some_and(|path| lsp::absolute(path) == context.origin)
    }

    fn dismiss_completion(&mut self) {
        self.completion_menu = None;
        self.completion_pending = None;
        self.help.resolve_due = None;
        self.completion_due = None;
        self.lsp.cancel_completion();
    }

    fn request_completion(&mut self, manual: bool) {
        self.dismiss_completion();
        if !self.completion_eligible() {
            return;
        }
        let path = self.doc.path.as_ref().unwrap().clone();
        let templates = completion::go_templates(&self.doc);
        if !templates.is_empty() {
            let context = CompletionContext {
                origin: lsp::absolute(&path),
                revision: self.doc.revision,
                cursor: (self.doc.row, self.doc.col),
            };
            self.open_suggestions(context, lsp::Encoding::Utf16, templates, false);
        }
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let config = match self.with_lua(10, |_| self.lsp_plugin.server_for(&path, &cwd)) {
            Ok(Some(config)) => config,
            Ok(None) => {
                if manual {
                    self.message = "No language server configured for this file".into();
                }
                return;
            }
            Err(error) => {
                if manual {
                    self.message = format!("Completion configuration: {error}");
                }
                return;
            }
        };
        // Synchronize first so the server computes edits against this revision.
        self.sync_lsp_documents();
        match self.lsp.request(
            &config,
            &path,
            self.doc.revision,
            self.doc.row,
            self.doc.col,
            RequestKind::Completion,
        ) {
            Ok(true) => {
                self.completion_pending = Some(PendingCompletion {
                    context: CompletionContext {
                        origin: lsp::absolute(&path),
                        revision: self.doc.revision,
                        cursor: (self.doc.row, self.doc.col),
                    },
                    since: Instant::now(),
                    manual,
                });
                self.lsp.flush(&self.lsp_present);
                if manual {
                    self.message = "Completion requested".into();
                }
            }
            Ok(false) => {
                if manual {
                    self.message = "No LSP completion provider available".into();
                }
            }
            Err(error) => {
                if manual {
                    self.message = format!("Completion: {error}");
                }
            }
        }
    }

    fn poll_completion(&mut self) {
        if self
            .completion_pending
            .as_ref()
            .is_some_and(|pending| pending.since.elapsed() >= COMPLETION_TIMEOUT)
        {
            let manual = self.completion_pending.as_ref().unwrap().manual;
            self.completion_pending = None;
            self.lsp.cancel_completion();
            if manual {
                self.message = "Completion timed out; Ctrl+Space retries".into();
            }
        }
        if self.completion_due.is_some_and(|due| Instant::now() >= due) {
            self.request_completion(false);
        }
    }

    fn show_completions(
        &mut self,
        context: CompletionContext,
        encoding: lsp::Encoding,
        list: completion::List,
    ) {
        if self
            .completion_pending
            .as_ref()
            .map(|pending| &pending.context)
            != Some(&context)
            || !self.completion_context_matches(&context)
        {
            return;
        }
        let manual = self.completion_pending.take().unwrap().manual;
        let incomplete = list.incomplete;
        // A delayed server response must not change a template the user is browsing.
        if self
            .completion_menu
            .as_ref()
            .is_some_and(|m| m.selected != 0)
        {
            return;
        }
        let mut items = completion::suggestions(list, &self.doc, encoding);
        for template in completion::go_templates(&self.doc) {
            if !items
                .iter()
                .any(|i| i.label == template.label && i.kind == "snip")
            {
                items.push(template);
            }
        }
        if items.is_empty() {
            self.completion_menu = None;
            if manual {
                self.message = "No completions at cursor".into();
            }
            return;
        }
        self.open_suggestions(context, encoding, items, incomplete);
    }

    fn open_suggestions(
        &mut self,
        context: CompletionContext,
        encoding: lsp::Encoding,
        items: Vec<completion::Item>,
        incomplete: bool,
    ) {
        let labels = items
            .iter()
            .map(|item| {
                let label: String = item.label.chars().take(160).collect();
                if self.popups.kinds && !item.kind.is_empty() {
                    format!("{:5} {label}", item.kind)
                } else {
                    label
                }
            })
            .collect();
        self.completion_menu = Some(CompletionMenu {
            context,
            encoding,
            items,
            labels,
            selected: 0,
            incomplete,
        });
        self.schedule_resolve();
    }

    fn accept_completion(&mut self) {
        let Some(menu) = self.completion_menu.take() else {
            return;
        };
        self.completion_pending = None;
        self.help.resolve_due = None;
        self.completion_due = None;
        self.lsp.cancel_completion();
        if !self.completion_context_matches(&menu.context) {
            return;
        }
        let Some(item) = menu.items.get(menu.selected) else {
            return;
        };
        let change = self.current_location();
        match completion::apply(&mut self.doc, item, menu.encoding) {
            Ok(()) => {
                if let Some(location) = change {
                    if let Err(error) = self.jumps.record_change(location) {
                        self.message = format!("Change history could not be saved: {error}");
                    }
                }
                self.insert_changed = false;
            }
            Err(error) => self.message = format!("Cannot apply completion: {error}"),
        }
    }

    fn sync_lsp_documents(&mut self) {
        // Cursor movement and idle ticks do not change document identity or
        // text. Keep polling requests, but avoid filesystem/Lua work entirely.
        let versions: Vec<_> = std::iter::once(&self.doc)
            .chain(self.slots.iter().flatten().map(|buffer| &buffer.doc))
            .filter_map(|doc| doc.path.as_ref().map(|path| (path.clone(), doc.revision)))
            .collect();
        if self.lsp_document_versions.as_ref() == Some(&versions)
            && !self.lsp.has_starting_servers()
        {
            self.lsp.flush(&self.lsp_present);
            return;
        }
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let docs = std::iter::once(&self.doc).chain(
            self.slots
                .iter()
                .filter_map(|entry| entry.as_ref().map(|b| &b.doc)),
        );
        let mut present = HashSet::new();
        let mut synced = true;
        for doc in docs {
            let Some(path) = doc.path.as_ref() else {
                continue;
            };
            let config = match self.with_lua(10, |_| self.lsp_plugin.server_for(path, &cwd)) {
                Ok(Some(config)) => config,
                Ok(None) => continue,
                Err(error) => {
                    self.message = format!("LSP configuration error: {error}");
                    synced = false;
                    continue;
                }
            };
            present.insert(lsp::absolute(path));
            if let Err(error) = self
                .lsp
                .sync(&config, path, doc.revision, || doc.lsp_text())
            {
                self.message = format!("{} LSP: {error}", config.language);
                synced = false;
            }
        }
        self.lsp.flush(&present);
        self.lsp_present = present;
        // A starting server has not received didOpen yet. Retry after its
        // initialize response even when no text has changed in the meantime.
        self.lsp_document_versions =
            (synced && !self.lsp.has_starting_servers()).then_some(versions);
    }

    fn apply_lsp_definition(&mut self, target: lsp::Target) {
        // LSP coordinates are UTF-16 code units (or negotiated UTF-8/32).
        // Vimacs stores Unicode scalar indices in Vec<char>.
        let line_in_buffer = if self
            .doc
            .path
            .as_ref()
            .is_some_and(|p| lsp::absolute(p) == lsp::absolute(&target.path))
        {
            self.doc.lines.get(target.row)
        } else {
            self.slots
                .iter()
                .flatten()
                .find(|entry| {
                    entry
                        .doc
                        .path
                        .as_ref()
                        .is_some_and(|path| lsp::absolute(path) == lsp::absolute(&target.path))
                })
                .and_then(|entry| entry.doc.lines.get(target.row))
        };
        let col = if let Some(line) = line_in_buffer {
            lsp::char_index(line, target.character, target.encoding)
        } else {
            std::fs::read_to_string(&target.path)
                .ok()
                .and_then(|text| {
                    text.split('\n')
                        .nth(target.row)
                        .map(|line| line.trim_end_matches('\r').chars().collect::<Vec<_>>())
                })
                .map(|line| lsp::char_index(&line, target.character, target.encoding))
                .unwrap_or(target.character)
        };
        self.record_current_jump();
        self.visit_location(
            Location {
                path: target.path,
                row: target.row,
                col,
            },
            false,
        );
    }

    fn poll_lsp(&mut self) {
        for event in self.lsp.poll() {
            match event {
                LspEvent::Status(text) => self.message = text,
                LspEvent::Tool {
                    context,
                    tool,
                    encoding,
                    result,
                } => self.receive_tool(context, tool, encoding, result),
                LspEvent::Definition {
                    origin,
                    revision,
                    cursor,
                    target,
                } => {
                    let still_current = self
                        .doc
                        .path
                        .as_ref()
                        .is_some_and(|path| lsp::absolute(path) == origin)
                        && self.doc.revision == revision
                        && (self.doc.row, self.doc.col) == cursor;
                    if !still_current {
                        continue;
                    }
                    if let Some(target) = target {
                        self.apply_lsp_definition(target);
                    } else {
                        self.message = "No definition found".into();
                    }
                }
                LspEvent::Hover {
                    origin,
                    revision,
                    cursor,
                    text,
                } => {
                    let still_current = self
                        .doc
                        .path
                        .as_ref()
                        .is_some_and(|path| lsp::absolute(path) == origin)
                        && self.doc.revision == revision
                        && (self.doc.row, self.doc.col) == cursor;
                    if !still_current {
                        continue;
                    }
                    if let Some(text) = text {
                        self.show_hover_help(&text);
                    } else {
                        self.message = "No hover information at cursor".into();
                    }
                }
                LspEvent::Signature { context, help } => self.receive_signature(context, help),
                LspEvent::Resolved {
                    context,
                    index,
                    help,
                } => {
                    if self.completion_context_matches(&context) {
                        if let Some(menu) = self
                            .completion_menu
                            .as_mut()
                            .filter(|m| m.context == context && m.selected == index)
                        {
                            if let Some(item) = menu.items.get_mut(index) {
                                if let Some(mut book) = help {
                                    if let (Some(old), Some(page)) =
                                        (item.help.as_ref(), book.pages.first_mut())
                                    {
                                        page.label.clone_from(&old.pages[0].label);
                                    }
                                    item.help = Some(book);
                                    item.raw = serde_json::Value::Null;
                                }
                            }
                        }
                    }
                }
                LspEvent::Completion {
                    origin,
                    revision,
                    cursor,
                    encoding,
                    list,
                } => {
                    self.show_completions(
                        CompletionContext {
                            origin,
                            revision,
                            cursor,
                        },
                        encoding,
                        list,
                    );
                }
            }
        }
        self.sync_lsp_documents();
        self.poll_completion();
        self.poll_help();
    }

    fn hover_view(&self) -> Option<FinderView> {
        let content = self.hover_popup.as_ref()?;
        let matches = content
            .lines()
            .take(150)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        Some(FinderView {
            query: String::new(),
            selected: 0,
            total_matches: matches.len(),
            scanned: matches.len(),
            matches,
        })
    }

    fn open_mason_picker(&mut self) {
        self.plugin_picker = None;
        self.mason_picker = Some(BufferPicker::default());
        self.buffer_picker = None;
        self.hover_popup = None;
        self.sequence = Sequence::None;
        self.message =
            "Mason: Enter install · Ctrl+U update · Ctrl+S sync · Ctrl+R update all".into();
    }

    fn mason_view(&self, width: usize) -> Option<FinderView> {
        let picker = self.mason_picker.as_ref()?;
        let entries = self.mason.entries(&picker.query);
        let total = entries.len();
        let columns = finder_ui::Columns::new(
            width,
            self.mason
                .tools()
                .iter()
                .map(|t| (t.id.as_str(), t.label.as_str())),
        );
        Some(FinderView {
            query: picker.query.clone(),
            matches: entries
                .into_iter()
                .map(|tool| {
                    let status = self.mason.status(tool);
                    let (state, source) = status
                        .strip_prefix("installed · ")
                        .map_or((status.as_str(), ""), |s| ("installed", s));
                    columns.row(&tool.id, &tool.label, state, source)
                })
                .collect(),
            selected: if total == 0 {
                0
            } else {
                picker.selected.min(total.saturating_sub(1)) + 1
            },
            total_matches: total,
            scanned: self.mason.tools().len(),
        })
    }

    fn mason_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = self.mason_picker.as_ref() else {
            return;
        };
        let entries = self.mason.entries(&picker.query);
        let selected = entries.get(picker.selected).map(|tool| tool.id.clone());
        let count = entries.len();
        match key.code {
            KeyCode::Esc => self.mason_picker = None,
            KeyCode::Enter => {
                if let Some(id) = selected {
                    self.message = self.mason.queue(&id, false).unwrap_or_else(|error| error);
                }
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(id) = selected {
                    self.message = self.mason.queue(&id, true).unwrap_or_else(|error| error);
                }
            }
            KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let n = self.mason.queue_all(false);
                self.message = format!("Mason queued {n} missing servers");
            }
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let n = self.mason.queue_all(true);
                self.message = format!("Mason queued {n} server updates");
            }
            KeyCode::Down | KeyCode::Tab => {
                if let Some(picker) = &mut self.mason_picker {
                    picker.selected = (picker.selected + 1).min(count.saturating_sub(1));
                }
            }
            KeyCode::Up | KeyCode::BackTab => {
                if let Some(picker) = &mut self.mason_picker {
                    picker.selected = picker.selected.saturating_sub(1);
                }
            }
            KeyCode::Backspace => {
                if let Some(picker) = &mut self.mason_picker {
                    picker.query.pop();
                    picker.selected = 0;
                }
            }
            KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(picker) = &mut self.mason_picker {
                    picker.query.clear();
                    picker.selected = 0;
                }
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if let Some(picker) = &mut self.mason_picker {
                    if picker.query.len() < 128 {
                        picker.query.push(c);
                        picker.selected = 0;
                    }
                }
            }
            _ => {}
        }
    }

    fn poll_mason(&mut self) {
        for event in self.mason.poll() {
            match event {
                MasonEvent::Done {
                    id,
                    language,
                    updated,
                } => {
                    self.lsp_plugin.clear_cache();
                    self.lsp_document_versions = None;
                    self.lsp.reset_language(&language);
                    self.message = format!(
                        "Mason {} {id}; LSP ready to restart",
                        if updated { "updated" } else { "installed" }
                    );
                }
                MasonEvent::Message(message) => self.message = message,
            }
        }
    }

    fn active_name(&self) -> String {
        self.doc
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "[No Name]".into())
    }

    fn buffer_name(doc: &Document) -> String {
        doc.path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "[No Name]".into())
    }

    fn current_location(&self) -> Option<Location> {
        self.doc.path.as_ref().map(|path| Location {
            path: path_identity(path),
            row: self.doc.row,
            col: self.doc.col,
        })
    }

    fn record_current_jump(&mut self) {
        if let Some(location) = self.current_location() {
            if let Err(error) = self.jumps.remember(location) {
                self.message = format!("Jump history could not be saved: {error}");
            }
        }
    }

    fn record_current_change(&mut self) {
        if let Some(location) = self.current_location() {
            if let Err(error) = self.jumps.record_change(location) {
                self.message = format!("Change history could not be saved: {error}");
            }
        }
    }

    fn visit_location(&mut self, target: Location, linewise: bool) -> bool {
        let slot = self.named_slot(&target.path);
        // In-memory buffers take precedence: a file may have been deleted
        // on disk while its modified contents remain open in Vimacs.
        if slot.is_none() && !target.path.is_file() {
            self.message = format!("Jump target missing: {}", target.path.display());
            return false;
        }
        let Some(slot) = slot else {
            // Open through the standard buffer API but without adding
            // the origin as another jump to this already-traversed history.
            let next = match Document::open(target.path.clone()) {
                Ok(doc) => doc,
                Err(error) => {
                    self.message = format!("Jump target unreadable: {error}");
                    return false;
                }
            };
            let previous = self.active_slot;
            let current = self.take_current();
            self.slots[previous] = Some(current);
            let index = self.slots.len();
            self.slots.push(None);
            self.buffer_ids.push(self.next_buffer_id);
            self.next_buffer_id += 1;
            self.last_slot = Some(previous);
            self.activate(
                StoredBuffer {
                    doc: next,
                    scroll_row: 0,
                    scroll_col: 0,
                },
                index,
            );
            self.move_to_location(target, linewise);
            return true;
        };
        if slot != self.active_slot {
            self.switch_buffer_internal(slot, false);
        }
        self.move_to_location(target, linewise);
        true
    }

    fn move_to_location(&mut self, target: Location, linewise: bool) {
        self.doc.row = target.row.min(self.doc.lines.len().saturating_sub(1));
        let line = &self.doc.lines[self.doc.row];
        let col = if linewise {
            line.iter().position(|c| !c.is_whitespace()).unwrap_or(0)
        } else {
            target.col
        };
        self.doc.col = col.min(line.len());
        self.mode = Mode::Normal;
        self.selection = None;
        self.visual_anchor = None;
        self.sequence = Sequence::None;
        self.return_to_editor_after_switch();
        self.message = format!(
            "Jump: {}:{}:{}",
            self.doc
                .path
                .as_ref()
                .map_or(String::new(), |p| p.display().to_string()),
            self.doc.row + 1,
            self.doc.col + 1
        );
    }

    fn jump_back(&mut self) {
        let current = self.current_location();
        let mut result = self.jumps.back(current);
        let mut skipped = false;
        loop {
            match result {
                Ok(Some(place)) => {
                    if self.visit_location(place, false) {
                        return;
                    }
                    skipped = true;
                    result = self.jumps.back(None);
                }
                Ok(None) => {
                    if !skipped {
                        self.message = "At oldest jump".into();
                    }
                    return;
                }
                Err(error) => {
                    self.message = format!("Jump history error: {error}");
                    return;
                }
            }
        }
    }

    fn jump_forward(&mut self) {
        let mut skipped = false;
        loop {
            match self.jumps.forward() {
                Ok(Some(place)) => {
                    if self.visit_location(place, false) {
                        return;
                    }
                    skipped = true;
                }
                Ok(None) => {
                    if !skipped {
                        self.message = "At newest jump".into();
                    }
                    return;
                }
                Err(error) => {
                    self.message = format!("Jump history error: {error}");
                    return;
                }
            }
        }
    }

    fn jump_to_change(&mut self, older: bool) {
        let result = if older {
            self.jumps.older_change()
        } else {
            self.jumps.newer_change()
        };
        match result {
            Ok(Some(place)) => {
                self.record_current_jump();
                self.visit_location(place, false);
            }
            Ok(None) => {
                self.message = if older {
                    "No older edit location".into()
                } else {
                    "No newer edit location".into()
                }
            }
            Err(error) => self.message = format!("Change history error: {error}"),
        }
    }

    fn set_mark(&mut self, name: char) {
        let Some(location) = self.current_location() else {
            self.message = "Name this file before setting a persistent mark".into();
            return;
        };
        match self.jumps.set_mark(name, location) {
            Ok(true) => self.message = format!("Mark {name} saved"),
            Ok(false) => self.message = "Marks must be letters a-z or A-Z".into(),
            Err(error) => self.message = format!("Could not save mark: {error}"),
        }
    }

    fn jump_to_mark(&mut self, name: char, linewise: bool) {
        let Some(current) = self.current_location() else {
            self.message = "Name this file before jumping to a mark".into();
            return;
        };
        if let Some(place) = self.jumps.mark(name, &current.path) {
            self.record_current_jump();
            self.visit_location(place, linewise);
        } else {
            self.message = format!("Mark {name} not set");
        }
    }

    fn dirty_buffers(&self) -> usize {
        usize::from(self.doc.dirty)
            + self
                .slots
                .iter()
                .flatten()
                .filter(|buffer| buffer.doc.dirty)
                .count()
    }

    fn named_slot(&self, path: &Path) -> Option<usize> {
        let target = path_identity(path);
        if self
            .doc
            .path
            .as_ref()
            .is_some_and(|p| path_identity(p) == target)
        {
            return Some(self.active_slot);
        }
        self.slots.iter().position(|entry| {
            entry.as_ref().is_some_and(|buffer| {
                buffer
                    .doc
                    .path
                    .as_ref()
                    .is_some_and(|path| path_identity(path) == target)
            })
        })
    }

    fn take_current(&mut self) -> StoredBuffer {
        self.save_active_window();
        StoredBuffer {
            // An empty placeholder is replaced, never cloned or displayed.
            doc: std::mem::replace(&mut self.doc, Document::empty()),
            scroll_row: self.scroll_row,
            scroll_col: self.scroll_col,
        }
    }

    fn activate(&mut self, next: StoredBuffer, index: usize) {
        self.dismiss_help();
        self.dismiss_completion();
        self.doc = next.doc;
        self.scroll_row = next.scroll_row;
        self.scroll_col = next.scroll_col;
        self.active_slot = index;
        let _ = self.lua.cancel_keys();
        let enabled = self.syntax.enabled();
        self.syntax = SyntaxEngine::new(&self.doc);
        self.syntax.set_enabled(enabled);
        self.mode = Mode::Normal;
        self.selection = None;
        self.visual_anchor = None;
        self.sequence = Sequence::None;
        self.count = None;
        self.insert_changed = false;
        // Only visible text rows are invalidated; tree and terminal geometry
        // are unchanged, so there is no destructive whole-screen clear.
        for line in &mut self.screen.lines {
            *line = None;
        }
        self.screen.status = None;
        self.screen.origin = None;
        self.message = format!(
            "Buffer {}/{}: {}",
            index + 1,
            self.slots.len(),
            self.active_name()
        );
        self.save_active_window();
    }

    fn switch_buffer(&mut self, index: usize) {
        self.switch_buffer_internal(index, true);
    }

    fn switch_buffer_internal(&mut self, index: usize, record_jump: bool) {
        if index == self.active_slot || index >= self.slots.len() {
            return;
        }
        if self.slots[index].is_none() {
            return;
        }
        if record_jump {
            self.record_current_jump();
        }
        let Some(next) = self.slots[index].take() else {
            return;
        };
        let previous = self.active_slot;
        let current = self.take_current();
        self.slots[previous] = Some(current);
        self.last_slot = Some(previous);
        self.activate(next, index);
    }

    fn return_to_editor_after_switch(&mut self) {
        if let Some(mut tree) = self.tree.take() {
            if tree.focused {
                // A direct buffer switch should land in the editor, not leave
                // keyboard focus (or a fuzzy-file popup) in the old tree.
                let _ = self.with_lua(10, |_| tree.on_key("esc"));
                tree.leave();
            }
            self.tree = Some(tree);
        }
    }

    fn cycle_buffer(&mut self, forward: bool) {
        let count = self.slots.len();
        if count < 2 {
            self.message = "Only one buffer is open".into();
            return;
        }
        let index = if forward {
            (self.active_slot + 1) % count
        } else {
            (self.active_slot + count - 1) % count
        };
        self.switch_buffer(index);
        self.return_to_editor_after_switch();
    }

    fn last_buffer(&mut self) {
        if let Some(index) = self.last_slot {
            self.switch_buffer(index);
        } else {
            self.message = "No previous buffer".into();
        }
    }

    fn open_buffer_picker(&mut self) {
        self.plugin_picker = None;
        // Make the most recently visited buffer the initial selection.
        // Ctrl+P then Enter quickly jumps back without typing a filename.
        let selected = self
            .last_slot
            .unwrap_or(self.active_slot)
            .min(self.slots.len().saturating_sub(1));
        self.buffer_picker = Some(BufferPicker {
            panel: None,
            manual: None,
            diagnostics: false,
            query: String::new(),
            selected,
        });
        self.sequence = Sequence::None;
        self.message = "Buffers: type to filter, ↑↓ select, Enter switch, Esc cancel".into();
    }

    fn buffer_candidates(&self, query: &str) -> Vec<(usize, String)> {
        let mut entries: Vec<(usize, String, bool)> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let (doc, active) = if index == self.active_slot {
                    (&self.doc, true)
                } else {
                    (&slot.as_ref()?.doc, false)
                };
                let name = Self::buffer_name(doc);
                // Filename comes first so long absolute paths never hide
                // the useful part of an entry in a narrower terminal.
                let basename = doc
                    .path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "[No Name]".into());
                let file_match = matches_buffer(&basename, query);
                if !file_match && !matches_buffer(&name, query) {
                    return None;
                }
                let parent = doc
                    .path
                    .as_ref()
                    .and_then(|path| path.parent())
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Some((
                    index,
                    format!(
                        "{} {}{}  {}  {}",
                        if active { "▶" } else { " " },
                        if doc.dirty { "● " } else { "  " },
                        index + 1,
                        basename,
                        parent
                    ),
                    file_match,
                ))
            })
            .collect();
        // Filename hits take precedence over unrelated matches created by
        // combining characters across the absolute parent directory.
        if !query.is_empty() && entries.iter().any(|(_, _, file_match)| *file_match) {
            entries.retain(|(_, _, file_match)| *file_match);
        }
        entries
            .into_iter()
            .map(|(index, label, _)| (index, label))
            .collect()
    }

    fn picker_candidates(&self, picker: &BufferPicker) -> Vec<(usize, String)> {
        if let Some(panel) = &picker.panel {
            return panel.entries(&picker.query);
        }
        if picker.diagnostics {
            self.lsp
                .diagnostics(&self.doc)
                .iter()
                .enumerate()
                .map(|(index, d)| (index, d.label()))
                .filter(|(_, label)| matches_buffer(label, &picker.query))
                .collect()
        } else {
            self.buffer_candidates(&picker.query)
        }
    }

    fn buffer_picker_view(&self) -> Option<FinderView> {
        let picker = self.buffer_picker.as_ref()?;
        if let Some(book) = &picker.manual {
            let (cols, rows) = self.screen.size.unwrap_or((80, 24));
            let width = self
                .popups
                .finder_rect(cols, rows.saturating_sub(2) as usize)
                .map_or(60, |r| r.width);
            return Some(book.view(picker, width));
        }
        let entries = self.picker_candidates(picker);
        let total_matches = entries.len();
        let selected = picker.selected.min(entries.len().saturating_sub(1)) + 1;
        Some(FinderView {
            query: picker.query.clone(),
            matches: entries.into_iter().map(|(_, label)| label).collect(),
            selected,
            total_matches,
            scanned: self.slots.len(),
        })
    }

    fn buffer_picker_key(&mut self, key: KeyEvent) {
        if self.manual_key(key) {
            return;
        }
        let Some(picker) = self.buffer_picker.as_ref() else {
            return;
        };
        let panel = picker.panel.as_ref();
        if let Some(panel) = panel {
            let control = key.modifiers == KeyModifiers::CONTROL;
            if control && key.code == KeyCode::Char('g') {
                self.buffer_picker = None;
                self.message = "Cancelled".into();
                return;
            }
            if matches!(key.code, KeyCode::Left | KeyCode::Right) {
                if let Some(panel) = self.buffer_picker.as_mut().and_then(|p| p.panel.as_mut()) {
                    panel.scroll_sideways(key.code == KeyCode::Right);
                }
                return;
            }
            let confirm = control && key.code == KeyCode::Char('y');
            if (confirm || key.code == KeyCode::Enter)
                && self.screen.size.is_some_and(|(cols, rows)| {
                    finder_rect_for(cols, rows.saturating_sub(2) as usize).is_none()
                })
            {
                return;
            }
            if panel.preview() {
                if confirm {
                    let panel = self.buffer_picker.take().unwrap().panel.unwrap();
                    self.confirm_plan(panel);
                    return;
                }
                if key.code == KeyCode::Enter {
                    return;
                }
            }
        }
        // Only forward navigation needs a bound. Typing filters on the next draw.
        let count = if matches!(key.code, KeyCode::PageDown | KeyCode::Down | KeyCode::Tab) {
            self.buffer_picker_view()
                .map_or(0, |view| view.total_matches)
        } else {
            0
        };
        match key.code {
            KeyCode::Esc => {
                if panel.is_some() {
                    self.message = "Cancelled".into();
                }
                self.buffer_picker = None;
            }
            KeyCode::Enter => {
                let diagnostics = picker.diagnostics;
                let entries = self.picker_candidates(picker);
                let count = entries.len();
                let index = entries
                    .get(picker.selected.min(count.saturating_sub(1)))
                    .map(|(index, _)| *index);
                let panel = self.buffer_picker.take().and_then(|p| p.panel);
                if let Some(index) = index {
                    if let Some(panel) = panel {
                        self.choose_panel(panel, index);
                        return;
                    }
                    if diagnostics {
                        self.jump_diagnostic(index);
                        return;
                    }
                    self.switch_buffer(index);
                    self.return_to_editor_after_switch();
                }
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                let step = self
                    .screen
                    .size
                    .and_then(|(cols, rows)| {
                        let height = rows.saturating_sub(2) as usize;
                        if picker.manual.is_some() {
                            self.popups.finder_rect(cols, height)
                        } else {
                            finder_rect_for(cols, height)
                        }
                    })
                    .map_or(5, |r| r.height.saturating_sub(5));
                if let Some(picker) = &mut self.buffer_picker {
                    picker.selected = if key.code == KeyCode::PageUp {
                        picker.selected.saturating_sub(step)
                    } else {
                        (picker.selected + step).min(count.saturating_sub(1))
                    };
                }
            }
            KeyCode::Down | KeyCode::Tab => {
                if let Some(picker) = &mut self.buffer_picker {
                    picker.selected = (picker.selected + 1).min(count.saturating_sub(1));
                }
            }
            KeyCode::Up | KeyCode::BackTab => {
                if let Some(picker) = &mut self.buffer_picker {
                    picker.selected = picker.selected.saturating_sub(1);
                }
            }
            KeyCode::Backspace => {
                if let Some(picker) = &mut self.buffer_picker {
                    picker.query.pop();
                    picker.selected = 0;
                }
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(picker) = &mut self.buffer_picker {
                    picker.query.clear();
                    picker.selected = 0;
                }
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if let Some(picker) = &mut self.buffer_picker {
                    if picker.query.len() < 128 {
                        picker.query.push(c);
                        picker.selected = 0;
                    }
                }
            }
            _ => {}
        }
    }

    fn close_buffer(&mut self, discard: bool) {
        if self.doc.dirty && !discard {
            self.message = "Buffer modified; save it or use :bd! to discard".into();
            return;
        }
        // Closing a buffer is a jump-worthy event. Its last position remains
        // reachable even when the document is no longer held in memory.
        self.record_current_jump();
        if self.slots.len() == 1 {
            let enabled = self.syntax.enabled();
            self.doc = Document::empty();
            self.markdown.close(self.buffer_ids[0]);
            self.buffer_ids[0] = self.next_buffer_id;
            self.next_buffer_id += 1;
            self.syntax = SyntaxEngine::new(&self.doc);
            self.syntax.set_enabled(enabled);
            self.scroll_row = 0;
            self.scroll_col = 0;
            self.insert_changed = false;
            self.mode = Mode::Normal;
            self.selection = None;
            self.visual_anchor = None;
            for line in &mut self.screen.lines {
                *line = None;
            }
            self.screen.status = None;
            self.message = "Empty buffer".into();
            self.repair_window_buffers();
            return;
        }
        let closed = self.active_slot;
        let next = (closed + 1) % self.slots.len();
        let replacement = self.slots[next].take().expect("inactive buffer in slot");
        self.slots.remove(closed);
        self.markdown.close(self.buffer_ids.remove(closed));
        // Adjust target index because removing an earlier slot shifts it.
        let adjusted_next = if next > closed { next - 1 } else { next };
        self.last_slot = None;
        self.activate(replacement, adjusted_next);
        self.message = "Buffer closed".into();
        self.repair_window_buffers();
    }

    fn remember(&mut self) {
        self.record_current_change();
        self.doc.begin_change();
    }

    fn insert_change(&mut self) {
        if !self.insert_changed {
            self.remember();
            self.insert_changed = true;
        }
    }

    fn undo(&mut self) {
        self.message = if self.doc.replay(true) {
            self.insert_changed = false;
            "Undo"
        } else {
            "Nothing to undo"
        }
        .into();
    }

    fn redo(&mut self) {
        self.message = if self.doc.replay(false) {
            self.insert_changed = false;
            "Redo"
        } else {
            "Nothing to redo"
        }
        .into();
    }

    fn begin_insert(&mut self) {
        self.mode = Mode::Insert;
        self.insert_changed = false;
    }

    fn leave_insert(&mut self) {
        self.mode = Mode::Normal;
        self.doc.col = self.doc.col.saturating_sub(1);
        self.sequence = Sequence::None;
    }

    fn toggle_tree(&mut self) {
        self.screen.finder.preview = None;
        if self.tree.is_none() {
            let root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            match self.with_lua(10, |_| TreePlugin::new(self.lua.clone(), &root)) {
                Ok(tree) => self.tree = Some(tree),
                Err(error) => {
                    self.message = format!("Cannot load Lua tree plugin: {error}");
                    return;
                }
            }
        }
        if let Some(mut tree) = self.tree.take() {
            if let Err(error) = self.with_lua(10, |_| tree.toggle()) {
                self.message = format!("Tree plugin error: {error}");
            } else if tree.visible {
                self.message =
                    "Tree: / or f fuzzy find  j/k move  Enter open  Tab/Esc editor".into();
            }
            self.tree = Some(tree);
        }
        self.sequence = Sequence::None;
    }

    fn tree_key(&mut self, key: KeyEvent) {
        if self
            .screen
            .finder
            .preview
            .as_mut()
            .is_some_and(|p| p.key(key))
        {
            return;
        }
        let name = match key.code {
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                c.to_string()
            }
            KeyCode::Enter => "enter".into(),
            KeyCode::Esc => "esc".into(),
            KeyCode::Tab => "tab".into(),
            KeyCode::BackTab => "backtab".into(),
            KeyCode::Char(c @ ('u' | 'v' | 's')) if key.modifiers == KeyModifiers::CONTROL => {
                format!("ctrl-{c}")
            }
            KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => "ctrl-p".into(),
            KeyCode::Backspace => "backspace".into(),
            KeyCode::Left => "left".into(),
            KeyCode::Right => "right".into(),
            KeyCode::Up => "up".into(),
            KeyCode::Down => "down".into(),
            _ => return,
        };
        let action = match self
            .tree
            .as_ref()
            .map(|tree| self.with_lua(10, |_| tree.on_key(&name)))
        {
            Some(Ok(action)) => action,
            Some(Err(error)) => {
                self.message = format!("Lua file tree error: {error}");
                return;
            }
            None => return,
        };
        if key.code == KeyCode::Esc {
            self.screen.finder.preview = None;
        }
        if let Some(tree) = self.tree.as_mut().filter(|tree| !tree.visible) {
            if key.code == KeyCode::Esc
                || matches!(action, TreeAction::Open(_) | TreeAction::Split(..))
            {
                tree.leave();
            }
        }
        match action {
            TreeAction::None => {}
            TreeAction::Editor => {
                if let Some(tree) = &mut self.tree {
                    tree.leave();
                }
            }
            TreeAction::Close => {
                if let Some(tree) = &mut self.tree {
                    tree.close();
                }
            }
            TreeAction::Split(path, axis, before) => {
                self.open_tree_result(path, Some((axis, before)))
            }
            TreeAction::Open(path) => self.open_tree_result(path, None),
        }
    }

    fn open_tree_result(&mut self, path: PathBuf, split: Option<(windows::Axis, bool)>) {
        let target = self
            .screen
            .finder
            .preview
            .take()
            .filter(|p| p.moved && p.path == path)
            .map(|p| p.row);
        let before = self.windows.len();
        self.open_in_window(path.clone(), split);
        if (split.is_none() || self.windows.len() > before)
            && self.named_slot(&path) == Some(self.active_slot)
        {
            if let Some(row) = target {
                self.doc.row = row.min(self.doc.lines.len() - 1);
                self.doc.col = 0;
            }
            if let Some(tree) = &mut self.tree {
                tree.leave();
            }
        }
    }

    /// Keep Vim's unnamed register and the desktop clipboard in sync.
    /// Clipboard errors never prevent editing or internal yanks.
    fn store_register(&mut self, value: Register, action: &str) {
        self.register = Some(value);
        self.export_register(action);
    }

    fn export_register(&mut self, action: &str) {
        let Some(value) = self.register.as_ref() else {
            self.message = "Nothing copied yet".into();
            return;
        };
        let text = value.clipboard_text();
        self.message = match self.clipboard.write(&text) {
            Ok(destination) => format!("{action} ({destination})"),
            Err(error) => format!("{action} (internal only, :clipboard to retry) {error}"),
        };
    }

    fn paste_value(&mut self, value: Register, before: bool) {
        if matches!(&value, Register::Text(text) if text.is_empty()) {
            return;
        }
        if let Some(range) = self.selection.filter(|_| self.mode.is_visual()) {
            self.remember();
            if self.mode == Mode::VisualLine {
                let lines = match value {
                    Register::Lines(lines) => lines,
                    Register::Text(text) => {
                        let text = normalize_pasted_text(&text);
                        // A final newline terminates the last pasted line.
                        text.strip_suffix('\n')
                            .unwrap_or(&text)
                            .split('\n')
                            .map(|line| line.chars().collect())
                            .collect()
                    }
                };
                self.doc
                    .replace_lines(range.start.row..range.end.row + 1, lines);
            } else {
                self.doc.delete_text_range(range);
                self.doc
                    .insert_text(&normalize_pasted_text(&value.clipboard_text()));
            }
            self.leave_visual();
            return;
        }
        self.remember();
        match value {
            Register::Lines(lines) => {
                let row = self.doc.row + usize::from(!before);
                self.doc.replace_lines(row..row, lines);
            }
            Register::Text(text) => {
                if !before && self.doc.col < self.doc.line().len() {
                    self.doc.col += 1;
                }
                self.doc.insert_text(&normalize_pasted_text(&text));
                self.doc.col = self.doc.col.saturating_sub(1);
            }
        }
    }

    /// Prefer fresh text copied in another application, preserving the
    /// semantics of an unchanged linewise register. If the OS clipboard is not
    /// available (e.g. a remote/headless session), use Vimacs' own register.
    fn paste_clipboard(&mut self, before: bool) {
        let value = match self.clipboard.read() {
            Ok(text) => {
                if text.is_empty() {
                    return;
                }
                match self.register.as_ref() {
                    Some(register) if register.clipboard_text() == text => register.clone(),
                    _ => Register::Text(text),
                }
            }
            Err(_) => match self.register.clone() {
                Some(value) => value,
                None => return,
            },
        };
        self.paste_value(value, before);
    }

    /// Bracketed paste arrives as one event instead of a stream of hotkeys.
    /// In Insert mode this is one undoable edit, even with multiline Unicode.
    fn pasted(&mut self, text: &str) {
        self.cursor.restart();
        if self.extensions.visible() {
            self.extensions.paste(text);
            return;
        }
        if self.lsp.cancel_tools() {
            self.message = "LSP request cancelled".into();
        }
        let _ = self.lua.cancel_keys();
        self.dismiss_help();
        self.pasted_inner(text);
        self.sync_lua_events();
    }

    fn pasted_inner(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.dismiss_completion();
        if let Ok(Some(active)) = self.with_lua(10, |_| self.toggleterm.active()) {
            if let Some(session) = self.terminals.get_mut(&active) {
                if let Err(error) = session.paste(text) {
                    self.message = format!("PTY paste: {error}");
                }
            }
            return;
        }
        // Paste into input fields literally. Newlines never execute commands
        // or confirm a dialog; the user still presses Enter explicitly.
        if let Some(mut prompt) = self.prompt.take() {
            let input = text
                .chars()
                .take_while(|ch| *ch != '\r' && *ch != '\n')
                .filter(|ch| !ch.is_control());
            match &mut prompt {
                Prompt::Rename(value)
                | Prompt::Open(value)
                | Prompt::SaveAs(value)
                | Prompt::Command(value) => {
                    self.command_choice = None;
                    value.extend(input);
                }
                Prompt::Search(search) => {
                    search.query.extend(input);
                }
                Prompt::Quit => {}
            }
            if let Prompt::Search(search) = prompt {
                self.preview_search(search);
            } else {
                self.prompt = Some(prompt);
            }
            return;
        }
        if let Some(picker) = self
            .plugin_picker
            .as_mut()
            .or(self.mason_picker.as_mut())
            .or(self.buffer_picker.as_mut())
        {
            let remaining = 128usize.saturating_sub(picker.query.len());
            let mut used = 0;
            picker.query.extend(
                text.chars()
                    .take_while(|ch| *ch != '\r' && *ch != '\n')
                    .filter(|ch| !ch.is_control())
                    .take_while(|ch| {
                        used += ch.len_utf8();
                        used <= remaining
                    }),
            );
            picker.selected = 0;
            return;
        }
        if let Some(tree) = self.tree.as_ref().filter(|tree| tree.focused) {
            let query: String = text
                .chars()
                .take_while(|ch| *ch != '\r' && *ch != '\n')
                .filter(|ch| !ch.is_control())
                .collect();
            if self
                .screen
                .finder
                .preview
                .as_mut()
                .is_some_and(|p| p.paste(&query))
            {
                return;
            }
            if let Err(error) = self.with_lua(10, |_| tree.paste_query(&query)) {
                self.message = format!("Tree paste: {error}");
            }
            return;
        }
        self.hover_popup = None;
        self.sequence = Sequence::None;
        self.count = None;
        if self.mode == Mode::Insert {
            self.remember();
            self.doc.insert_text(&normalize_pasted_text(text));
            // Both the paste and subsequent typing get their own undo
            // group, even when the user was already inserting text.
            self.insert_changed = false;
        } else {
            self.paste_value(Register::Text(text.to_owned()), false);
        }
    }

    fn leave_visual(&mut self) {
        self.mode = Mode::Normal;
        self.selection = None;
        self.visual_anchor = None;
        self.sequence = Sequence::None;
        self.message.clear();
    }

    fn enter_visual(&mut self, mode: Mode, count: usize) {
        if self.mode == mode {
            self.leave_visual();
            return;
        }
        if !self.mode.is_visual() {
            self.visual_anchor = Some(Position {
                row: self.doc.row,
                col: self.doc.col,
            });
            if mode == Mode::VisualLine {
                self.doc.row = self
                    .doc
                    .row
                    .saturating_add(count.saturating_sub(1))
                    .min(self.doc.lines.len() - 1);
                self.doc.col = self.doc.col.min(self.doc.line().len());
            }
        }
        self.mode = mode;
        self.update_visual_selection();
        self.message =
            "y Copy | d Delete | c Change | p Paste | J/K Move | o Swap ends | Esc Cancel".into();
    }

    fn move_visual_lines(&mut self, down: bool, count: usize) {
        let Some(mut anchor) = self.visual_anchor.filter(|_| self.mode.is_visual()) else {
            return;
        };
        // A final empty row represents the file's terminating newline.
        let lines = &self.doc.lines;
        let limit = lines.len() - usize::from(lines.last().is_some_and(Vec::is_empty));
        let first = anchor.row.min(self.doc.row);
        let end = (anchor.row.max(self.doc.row) + 1).min(limit);
        if first >= end {
            return;
        }
        let steps = count.min(if down { limit - end } else { first });
        if steps == 0 {
            self.message = if down {
                "End of buffer"
            } else {
                "Start of buffer"
            }
            .into();
            return;
        }

        self.remember();
        self.doc.record_rows(
            if down { first } else { first - steps },
            end - first + steps,
            end - first + steps,
        );
        let target = if down {
            self.doc.lines[first..end + steps].rotate_left(end - first);
            first + steps
        } else {
            self.doc.lines[first - steps..end].rotate_right(end - first);
            first - steps
        };
        let moved = |row: usize| target + (row.min(end - 1) - first);
        anchor.row = moved(anchor.row);
        self.visual_anchor = Some(anchor);
        self.doc.row = moved(self.doc.row);
        self.doc.dirty = true;
        self.doc.invalidate_syntax_from(first.min(target));
        self.update_visual_selection();
        let n = end - first;
        let unit = if n == 1 { "line" } else { "lines" };
        self.message = format!("Moved {n} {unit} · J/K Move again · Esc Finish");
    }

    fn swap_visual_ends(&mut self) {
        if let Some(anchor) = self.visual_anchor.as_mut() {
            std::mem::swap(&mut self.doc.row, &mut anchor.row);
            std::mem::swap(&mut self.doc.col, &mut anchor.col);
            self.update_visual_selection();
        }
    }

    fn update_visual_selection(&mut self) {
        let Some(anchor) = self.visual_anchor else {
            return;
        };
        let here = Position {
            row: self.doc.row,
            col: self.doc.col,
        };
        if self.mode == Mode::VisualLine {
            let last = anchor.row.max(here.row);
            self.selection = Some(TextRange {
                start: Position {
                    row: anchor.row.min(here.row),
                    col: 0,
                },
                end: Position {
                    row: last,
                    col: self.doc.lines[last].len(),
                },
            });
            return;
        }
        let inclusive_end = |position: Position, doc: &Document| Position {
            row: position.row,
            col: (position.col + 1).min(doc.lines[position.row].len()),
        };
        self.selection = Some(if anchor <= here {
            TextRange {
                start: anchor,
                end: inclusive_end(here, &self.doc),
            }
        } else {
            TextRange {
                start: here,
                end: inclusive_end(anchor, &self.doc),
            }
        });
    }

    fn select_function(&mut self) {
        self.sequence = Sequence::None;
        match around_function(&self.doc) {
            Ok(Some(range)) => {
                self.record_current_jump();
                self.visual_anchor = Some(range.start);
                self.selection = Some(range);
                self.doc.row = range.end.row;
                self.doc.col = range.end.col.saturating_sub(1);
                if self.mode == Mode::VisualLine {
                    self.update_visual_selection();
                    return;
                }
                self.mode = Mode::Visual;
                self.message = "VISUAL FUNCTION: y Yank | d Delete | Esc Cancel".into();
            }
            Ok(None) => self.message = "No surrounding function at the cursor".into(),
            Err(error) => self.message = error,
        }
    }

    fn save(&mut self, target: Option<PathBuf>, force: bool) -> bool {
        if target.is_none() && self.doc.path.is_none() {
            self.prompt = Some(Prompt::SaveAs(String::new()));
            return false;
        }
        if target
            .as_ref()
            .and_then(|path| self.named_slot(path))
            .is_some_and(|index| index != self.active_slot)
        {
            self.message = "That file is already open in another buffer".into();
            return false;
        }
        match self.doc.save(target, force) {
            Ok(()) => {
                if let Some(path) = self.doc.path.as_ref() {
                    self.lsp.saved(path, self.doc.revision);
                }
                self.signs.saved(self.buffer_ids[self.active_slot]);
                self.lua_saved.push(self.buffer_ids[self.active_slot]);
                self.message = "File saved".into();
                true
            }
            Err(error) => {
                self.message = format!("Save error: {error}");
                false
            }
        }
    }

    /// Save every modified, named document without changing the active buffer,
    /// cursor, viewport or undo history. An unnamed document needs an explicit
    /// filename; failures leave those buffers dirty and don't stop later saves.
    fn save_all(&mut self) {
        let mut saved = 0usize;
        let mut unnamed = 0usize;
        let mut failed = 0usize;
        let mut first_error: Option<String> = None;

        let mut saved_ids = Vec::new();
        let mut save_if_dirty = |doc: &mut Document, id: u64| {
            if !doc.dirty {
                return;
            }
            let Some(path) = doc.path.as_ref() else {
                unnamed += 1;
                return;
            };
            let name = path.display().to_string();
            match doc.save(None, false) {
                Ok(()) => {
                    saved += 1;
                    if let Some(path) = doc.path.as_ref() {
                        self.lsp.saved(path, doc.revision);
                    }
                    self.signs.saved(id);
                    saved_ids.push(id);
                }
                Err(error) => {
                    failed += 1;
                    if first_error.is_none() {
                        first_error = Some(format!("{name}: {error}"));
                    }
                }
            }
        };

        save_if_dirty(&mut self.doc, self.buffer_ids[self.active_slot]);
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(slot) = slot {
                save_if_dirty(&mut slot.doc, self.buffer_ids[index]);
            }
        }
        self.lua_saved.extend(saved_ids);

        self.message = if saved == 0 && unnamed == 0 && failed == 0 {
            "All buffers already saved".into()
        } else if unnamed == 0 && failed == 0 {
            format!("Saved {saved} buffer(s)")
        } else {
            let mut message = format!("Saved {saved}");
            if unnamed > 0 {
                message.push_str(&format!("; {unnamed} unnamed (use :w FILE)"));
            }
            if failed > 0 {
                message.push_str(&format!("; {failed} failed"));
                if let Some(error) = first_error {
                    message.push_str(&format!(": {error}"));
                }
            }
            message
        };
    }

    fn open(&mut self, name: String) {
        self.open_in_window(PathBuf::from(name), None);
    }

    fn open_in_window(&mut self, path: PathBuf, split: Option<(windows::Axis, bool)>) {
        // Load first so an unreadable file never leaves an extra pane.
        let existing = self.named_slot(&path);
        let loaded = if existing.is_none() {
            match Document::open(path.clone()) {
                Ok(doc) => Some(doc),
                Err(error) => {
                    self.message = format!("Open error: {error}");
                    return;
                }
            }
        } else {
            None
        };
        if split.is_some_and(|(axis, before)| !self.split_positioned(axis, before)) {
            return;
        }
        if let Some(index) = existing {
            if index != self.active_slot {
                self.switch_buffer(index);
            } else {
                self.message = format!("Already open: {}", path.display());
            }
        } else if let Some(doc) = loaded {
            self.record_current_jump();
            let previous = self.active_slot;
            let current = self.take_current();
            self.slots[previous] = Some(current);
            let index = self.slots.len();
            self.slots.push(None);
            self.buffer_ids.push(self.next_buffer_id);
            self.next_buffer_id += 1;
            self.last_slot = Some(previous);
            self.activate(
                StoredBuffer {
                    doc,
                    scroll_row: 0,
                    scroll_col: 0,
                },
                index,
            );
        }
    }

    fn quit(&mut self) {
        if self.dirty_buffers() > 0 {
            self.prompt = Some(Prompt::Quit);
        } else {
            self.running = false;
        }
    }

    fn start_command(&mut self) {
        let mut names = self.lua.command_names().unwrap_or_default();
        names
            .retain(|name| !name.contains(char::is_whitespace) && !name.contains(char::is_control));
        names.extend(["lua", "luafile", "reload"].map(String::from));
        for (root, options) in [
            (
                "org",
                "todo check fold all up down promote demote deadline schedule capture agenda",
            ),
            ("agenda", "today week all"),
            ("terminal", "safe default top bottom left right float"),
            ("plugins", "add check install remove sync update"),
            ("gitsigns", "on off toggle index head refresh next prev"),
            ("cursor", "blink interval timeout reset"),
            ("cursor blink", "on off terminal"),
            ("numberstyle", "bold color reset"),
            ("numberstyle bold", "on off"),
            ("numberstyle color", "default"),
            ("md", "browser light dark images"),
            ("md images", "auto blocks kitty iterm off"),
        ] {
            if names.iter().any(|name| name == root) {
                names.extend(
                    options
                        .split_whitespace()
                        .map(|arg| format!("{root} {arg}")),
                );
            }
        }
        if names.iter().any(|name| name == "popup") {
            for (root, options) in popups::OPTIONS {
                names.extend(
                    options
                        .split_whitespace()
                        .map(|arg| format!("{root} {arg}")),
                );
            }
        }
        names.sort();
        names.dedup();
        let popular = [
            "help",
            "plugins",
            "md",
            "buffers",
            "w",
            "q",
            "tree",
            "mason",
            "diagnostics",
        ];
        names.sort_by_key(|name| {
            popular
                .iter()
                .position(|item| item == name)
                .unwrap_or(popular.len())
        });
        self.command_names = names;
        self.command_choice = None;
        self.prompt = Some(Prompt::Command(String::new()));
    }

    fn command(&mut self, command: &str) {
        let command = command.trim();
        if !command.is_empty() && command.bytes().all(|byte| byte.is_ascii_digit()) {
            let line = command.bytes().fold(0usize, |line, digit| {
                line.saturating_mul(10)
                    .saturating_add((digit - b'0') as usize)
            });
            self.go_to_line(line);
        } else if let Some(result) = self.substitute(command) {
            self.message = result;
        } else if !command.is_empty() {
            self.lua_command(command);
        }
        self.sync_lua_events();
    }

    fn go_to_line(&mut self, line: usize) {
        let row = line.saturating_sub(1).min(self.doc.lines.len() - 1);
        let col = self.doc.lines[row]
            .iter()
            .position(|ch| !ch.is_whitespace())
            .unwrap_or(0);
        if (self.doc.row, self.doc.col) != (row, col) {
            self.record_current_jump();
        }
        self.dismiss_completion();
        self.doc.row = row;
        self.doc.col = col;
        self.mode = Mode::Normal;
        self.selection = None;
        self.visual_anchor = None;
        self.sequence = Sequence::None;
        self.count = None;
        self.return_to_editor_after_switch();
        if let Some((_, rows)) = self.screen.size {
            let height = (rows.saturating_sub(2) as usize).max(1);
            if row < self.scroll_row || row >= self.scroll_row.saturating_add(height) {
                self.scroll_row = row
                    .saturating_sub(height / 2)
                    .min(self.doc.lines.len().saturating_sub(height));
            }
        }
        self.message = format!("Line {} of {}", row + 1, self.doc.lines.len());
    }

    fn prompt_key(&mut self, key: KeyEvent) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        if key.code == KeyCode::Esc
            || (key.code == KeyCode::Char('g') && key.modifiers.contains(KeyModifiers::CONTROL))
        {
            if let Prompt::Search(search) = prompt {
                self.restore_search_origin(&search);
            }
            self.message = "Cancelled".into();
            return;
        }
        match prompt {
            Prompt::Search(search) => self.search_key(search, key),
            Prompt::Rename(mut name) => {
                match key.code {
                    KeyCode::Enter => {
                        if !name.trim().is_empty() && name != self.symbol() {
                            self.request_tool(lsp::Tool::Rename(name));
                        } else {
                            self.message = "Rename cancelled".into();
                        }
                        return;
                    }
                    KeyCode::Backspace => {
                        name.pop();
                    }
                    KeyCode::Char(c)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                            && !c.is_control() =>
                    {
                        name.push(c)
                    }
                    _ => {}
                }
                self.prompt = Some(Prompt::Rename(name));
            }
            Prompt::Quit => match key.code {
                KeyCode::Char('y' | 'Y') => self.running = false,
                KeyCode::Char('n' | 'N') => self.message = "Quit cancelled".into(),
                _ => self.prompt = Some(Prompt::Quit),
            },
            Prompt::SaveAs(mut name) => match key.code {
                KeyCode::Enter if !name.is_empty() => {
                    self.save(Some(PathBuf::from(name)), false);
                }
                KeyCode::Backspace => {
                    name.pop();
                    self.prompt = Some(Prompt::SaveAs(name));
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    name.push(c);
                    self.prompt = Some(Prompt::SaveAs(name));
                }
                _ => self.prompt = Some(Prompt::SaveAs(name)),
            },
            Prompt::Open(mut name) => match key.code {
                KeyCode::Enter if !name.is_empty() => self.open(name),
                KeyCode::Backspace => {
                    name.pop();
                    self.prompt = Some(Prompt::Open(name));
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    name.push(c);
                    self.prompt = Some(Prompt::Open(name));
                }
                _ => self.prompt = Some(Prompt::Open(name)),
            },
            Prompt::Command(mut command) => match key.code {
                KeyCode::Down | KeyCode::Up | KeyCode::BackTab => {
                    let count = self.command_matches(&command).len();
                    if count > 0 && self.popups.commands > 0 {
                        self.command_choice = Some(match (key.code, self.command_choice) {
                            (KeyCode::Down, None) => 0,
                            (KeyCode::Down, Some(i)) => (i + 1) % count,
                            (_, i) => (i.unwrap_or(0) + count - 1) % count,
                        });
                    }
                    self.prompt = Some(Prompt::Command(command));
                }
                KeyCode::Tab | KeyCode::Enter => {
                    let choice = self.command_choice.take();
                    if key.code == KeyCode::Tab || choice.is_some() {
                        if let Some(name) = self.command_matches(&command).get(choice.unwrap_or(0))
                        {
                            command = (*name).to_owned();
                        }
                    }
                    if key.code == KeyCode::Tab {
                        self.prompt = Some(Prompt::Command(command));
                    } else {
                        self.command(&command);
                    }
                }
                KeyCode::Backspace => {
                    self.command_choice = None;
                    command.pop();
                    self.prompt = Some(Prompt::Command(command));
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.command_choice = None;
                    command.push(c);
                    self.prompt = Some(Prompt::Command(command));
                }
                _ => self.prompt = Some(Prompt::Command(command)),
            },
        }
    }

    fn key(&mut self, key: KeyEvent, page_height: usize) {
        self.cursor.restart();
        if self.extension_key(key) {
            return;
        }
        if self.lsp.cancel_tools() {
            self.message = "LSP request cancelled".into();
        }
        let page_height = page_height
            .saturating_sub(usize::from(self.screen.bufferline.is_some()))
            .max(1);
        if key.modifiers == KeyModifiers::ALT
            && self.visible_help().is_some()
            && self.prompt.is_none()
            && self.buffer_picker.is_none()
            && self.mason_picker.is_none()
            && self.plugin_picker.is_none()
            && !self.tree.as_ref().is_some_and(|t| t.focused)
            && self
                .with_lua(10, |_| self.toggleterm.active())
                .ok()
                .flatten()
                .is_none()
            && self.help_key(key)
        {
            return;
        }
        let cancel = key.code == KeyCode::Esc
            || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('g'));
        let hovering = self.help.hover.take().is_some();
        if cancel {
            self.dismiss_help();
            self.lsp.cancel_navigation();
            if hovering {
                return;
            }
        }
        if self
            .completion_menu
            .as_ref()
            .is_some_and(|menu| !self.completion_context_matches(&menu.context))
        {
            self.dismiss_completion();
        }
        if self.completion_eligible() {
            // Legacy terminals encode Ctrl+Space as NUL; enhanced keyboard
            // protocols can report Ctrl+Space or Ctrl+@ explicitly.
            let invoke = key.code == KeyCode::Null
                || (key.modifiers.contains(KeyModifiers::CONTROL)
                    && matches!(key.code, KeyCode::Char(' ' | '@')));
            if invoke {
                self.request_completion(true);
                return;
            }
            if let Some(menu) = &mut self.completion_menu {
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                {
                    match key.code {
                        KeyCode::Tab => {
                            self.accept_completion();
                            self.schedule_signature(
                                self.doc.line()[..self.doc.col].last() == Some(&'('),
                            );
                            self.sync_lua_events();
                            return;
                        }
                        KeyCode::Down => {
                            menu.selected = (menu.selected + 1) % menu.items.len();
                            self.schedule_resolve();
                            return;
                        }
                        KeyCode::Up | KeyCode::BackTab => {
                            menu.selected =
                                (menu.selected + menu.items.len() - 1) % menu.items.len();
                            self.schedule_resolve();
                            return;
                        }
                        _ => {}
                    }
                }
            }
        }
        let before = (
            self.active_slot,
            self.doc.path.clone(),
            self.doc.revision,
            self.doc.row,
            self.doc.col,
            self.mode,
        );
        let page_height = if self.windows.len() > 1 || self.markdown_enabled() {
            self.current_layout()
                .iter()
                .find(|r| r.window == self.active_window)
                .map_or(page_height, |r| {
                    let mut source = *r;
                    self.preview_rect(&mut source);
                    source.height.saturating_sub(1).max(1)
                })
        } else {
            page_height
        };
        self.key_inner(key, page_height);
        let after = (
            self.active_slot,
            self.doc.path.clone(),
            self.doc.revision,
            self.doc.row,
            self.doc.col,
            self.mode,
        );
        if before != after {
            if before.0 == after.0 && before.5 == Mode::Insert && after.5 == Mode::Insert && !cancel
            {
                let trigger =
                    before.2 != after.2 && matches!(key.code, KeyCode::Char('(' | ',' | ')'));
                self.schedule_signature(trigger);
            } else {
                self.dismiss_help();
            }
        } else if self.prompt.is_some()
            || self.buffer_picker.is_some()
            || self.plugin_picker.is_some()
            || self.mason_picker.is_some()
            || self.tree.as_ref().is_some_and(|t| t.focused)
        {
            self.dismiss_help();
        }
        if before != after || !self.completion_eligible() || cancel {
            self.dismiss_completion();
            let typing = matches!(
                key.code,
                KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete
            ) && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            if before.2 != after.2
                && typing
                && self.completion_eligible()
                && self.completion_trigger()
            {
                self.completion_due = Some(Instant::now() + COMPLETION_DELAY);
            }
        }
        self.sync_lua_events();
    }

    fn key_inner(&mut self, key: KeyEvent, page_height: usize) {
        // Focused PTYs and prompts own their input. Their keys must never leak
        // into editor commands, including Lua commands registered at runtime.
        if let Ok(Some(active)) = self.with_lua(10, |_| self.toggleterm.active()) {
            if popup_shortcut(key).as_deref().is_some_and(|name| {
                self.with_lua(10, |_| self.toggleterm.dismiss(name))
                    .unwrap_or(false)
            }) {
                let _ = self.with_lua(10, |_| self.toggleterm.hide());
                return;
            }
            if let Some(session) = self.terminals.get_mut(&active) {
                if let Err(error) = session.input(key) {
                    self.message = format!("PTY input: {error}");
                }
            }
            return;
        }
        if self.hover_popup.take().is_some() && key.code == KeyCode::Esc {
            return;
        }
        if self.prompt.is_some() {
            self.prompt_key(key);
            return;
        }
        // These focus-changing shortcuts retain their availability in pickers
        // and the tree. Their actions and availability are defined in Lua.
        if key.modifiers == KeyModifiers::CONTROL
            && matches!(key.code, KeyCode::Char('t' | 'n' | 'p'))
            && self.dispatch_lua_key(key, page_height)
        {
            return;
        }
        if self.plugin_picker.is_some() {
            self.plugin_picker_key(key);
            return;
        }
        if self.mason_picker.is_some() {
            self.mason_picker_key(key);
            return;
        }
        if self.buffer_picker.is_some() {
            self.buffer_picker_key(key);
            return;
        }
        if self.mode == Mode::Normal
            && (key.modifiers.contains(KeyModifiers::ALT)
                || (key.modifiers == KeyModifiers::CONTROL
                    && matches!(key.code, KeyCode::PageDown | KeyCode::PageUp)))
            && self.dispatch_lua_key(key, page_height)
        {
            return;
        }
        // Window prefixes may leave a focused sidebar. Ordinary tree/search
        // text still belongs to the plugin; prompts and PTYs were handled above.
        if self.tree.as_ref().is_some_and(|tree| tree.focused)
            && ((key.modifiers == KeyModifiers::CONTROL
                && matches!(key.code, KeyCode::Char('w' | 'x')))
                || self.lua.key_pending())
            && self.dispatch_lua_key(key, page_height)
        {
            return;
        }
        if self.tree.as_ref().is_some_and(|tree| tree.focused) {
            self.tree_key(key);
            return;
        }
        // Tab only changes focus, including the indistinguishable Ctrl+I byte
        // from legacy terminals. Explicit Ctrl+I and Alt+Right still use Lua.
        if self.mode == Mode::Normal && key.code == KeyCode::Tab && key.modifiers.is_empty() {
            if self.dispatch_lua_key(key, page_height) {
                return;
            }
            if let Some(tree) = &mut self.tree {
                if tree.visible {
                    tree.focus();
                    return;
                }
            }
            if self.windows.len() > 1 {
                self.window_cycle(true);
                return;
            }
        }
        if key.code == KeyCode::Esc {
            self.sequence = Sequence::None;
            self.count = None;
        }
        if self.sequence != Sequence::None
            && key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            self.dispatch_lua_key(key, page_height);
            return;
        }
        if self.sequence != Sequence::None {
            let sequence = std::mem::take(&mut self.sequence);
            if let KeyCode::Char(name) = key.code {
                match sequence {
                    Sequence::MarkSet => self.set_mark(name),
                    Sequence::MarkLine => self.jump_to_mark(name, true),
                    Sequence::MarkExact => self.jump_to_mark(name, false),
                    Sequence::None => {}
                }
            }
            self.count = None;
            return;
        }
        // Counts and arbitrary mark names are modal input syntax; the
        // operations they drive and all ordinary keymaps live in Lua.
        if self.mode != Mode::Insert
            && !self.lua.key_pending()
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            if let KeyCode::Char(digit @ '0'..='9') = key.code {
                if digit != '0' || self.count.is_some() {
                    self.count = Some(
                        self.count
                            .unwrap_or(0)
                            .saturating_mul(10)
                            .saturating_add((digit as u8 - b'0') as usize),
                    );
                    return;
                }
            }
        }
        if self.dispatch_lua_key(key, page_height) {
            return;
        }
        self.count = None;
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        if self.mode == Mode::Normal {
            self.sequence = match key.code {
                KeyCode::Char('m') => Sequence::MarkSet,
                KeyCode::Char('\'') => Sequence::MarkLine,
                KeyCode::Char('`') => Sequence::MarkExact,
                _ => Sequence::None,
            };
        } else if self.mode == Mode::Insert {
            // Literal input is the native hot path. Lua can override any key
            // above, while normal typing keeps the existing undo grouping.
            match key.code {
                KeyCode::Backspace if self.doc.col > 0 || self.doc.row > 0 => {
                    self.insert_change();
                    self.doc.backspace();
                }
                KeyCode::Delete => {
                    self.insert_change();
                    self.doc.delete();
                }
                KeyCode::Enter => {
                    self.insert_change();
                    self.doc.insert('\n');
                }
                KeyCode::Tab => {
                    self.insert_change();
                    self.doc.insert('\t');
                }
                KeyCode::Char(c) => {
                    self.insert_change();
                    self.doc.insert(c);
                }
                _ => {}
            }
        }
    }

    fn scroll_lines(&mut self, down: bool, amount: usize, height: usize) {
        self.dismiss_completion();
        let height = height.max(1);
        let last_row = self.doc.lines.len() - 1;
        let max_top = self.doc.lines.len().saturating_sub(height);
        // Normalize a viewport that has not been painted since a jump/resize.
        let top = self
            .scroll_row
            .min(self.doc.row)
            .min(max_top)
            .max(self.doc.row.saturating_sub(height - 1));
        let row = if down {
            self.doc.row.saturating_add(amount).min(last_row)
        } else {
            self.doc.row.saturating_sub(amount)
        };
        let top = if down {
            top.saturating_add(amount).min(max_top)
        } else {
            top.saturating_sub(amount)
        };
        if row != self.doc.row {
            self.record_current_jump();
        }
        self.doc.row = row;
        // Intermediate short lines must not erase the destination column.
        self.doc.col = self.doc.col.min(self.doc.line().len());
        self.scroll_row = top.min(row).max(row.saturating_sub(height - 1));
        self.sequence = Sequence::None;
        self.count = None;
        if self.mode.is_visual() {
            self.update_visual_selection();
        }
    }

    fn ensure_visible(&mut self, width: usize, height: usize) {
        if self.doc.row < self.scroll_row {
            self.scroll_row = self.doc.row;
        }
        if height > 0 && self.doc.row >= self.scroll_row + height {
            self.scroll_row = self
                .signs
                .step(
                    self.buffer_ids[self.active_slot],
                    self.doc.row,
                    height - 1,
                    false,
                    self.doc.lines.len(),
                )
                .max(self.scroll_row);
        }
        let column = visual_column(&self.doc.line()[..self.doc.col]);
        if column < self.scroll_col {
            self.scroll_col = column;
        }
        if width > 0 && column >= self.scroll_col + width {
            self.scroll_col = column - width + 1;
        }
    }

    fn draw(&mut self, output: &mut impl Write) -> io::Result<()> {
        let (cols, rows) = terminal::size()?;
        self.draw_at(output, cols, rows)
    }

    fn idle_footer(&self, width: usize) -> String {
        if self.mode != Mode::Normal || self.windows.len() < 2 {
            return self.message.clone();
        }
        let switch = if self.tree.as_ref().is_some_and(|tree| tree.visible) {
            "Ctrl+W w"
        } else {
            "Tab"
        };
        let available = width.saturating_sub(update::VERSION.len() + 3);
        let zoom = if self.window_zoomed {
            "Restore"
        } else {
            "Zoom"
        };
        let full = format!("{switch} Switch | :w Save | Ctrl+W c Close split | Ctrl+W z {zoom}");
        let compact = format!("{switch} Next | :close | :w | :zoom");
        let hints = if full.len() <= available {
            &full
        } else {
            &compact
        };
        let message = self.message.as_str();
        if message.is_empty() || message == WELCOME {
            return hints.clone();
        }
        // The active filename is also shown in the pane status line.
        if message.starts_with(&format!(
            "Window {}/{}: ",
            self.active_window + 1,
            self.windows.len()
        )) || message.starts_with(&format!(
            "Buffer {}/{}: ",
            self.active_slot + 1,
            self.slots.len()
        )) {
            return hints.clone();
        }
        let room = available.saturating_sub(message.width() + 3);
        for hint in [&full, &compact] {
            if hint.len() <= room {
                return format!("{message}   {hint}");
            }
        }
        self.message.clone()
    }

    // Compare the current viewport with the last painted frame. A simple j/k
    // movement repaints only changed gutter/active rows and the status line,
    // without clearing the screen.
    fn draw_at(&mut self, output: &mut impl Write, cols: u16, rows: u16) -> io::Result<()> {
        self.sync_markdown_browser();
        let syntax_invalid = self.syntax.refresh(&mut self.doc);
        if cols == 0 || rows == 0 {
            self.dismiss_completion();
            self.screen.clear_graphics(output)?;
            self.screen = ScreenCache::default();
            return Ok(());
        }

        // Painting moves the terminal cursor through the gutter and sidebar.
        // Hide it for every frame, then show it only after the final MoveTo
        // restores its editing position, even when output arrives in chunks.
        queue!(output, Hide)?;

        let physical_rows = rows;
        let show_buffers = self.bufferline && rows >= 5;
        let rows = rows - u16::from(show_buffers);
        let width = cols as usize;
        let height = rows.saturating_sub(2) as usize;
        let sidebar_width =
            tree_sidebar_width(width, self.tree.as_ref().is_some_and(|tree| tree.visible));
        let layout = self.layout_at(width, sidebar_width, rows);
        let mut active_rect = *layout
            .iter()
            .find(|rect| rect.window == self.active_window)
            .expect("focused window is always visible");
        let preview = self.preview_rect(&mut active_rect);
        let pane_x = active_rect.x;
        let pane_y = active_rect.y;
        let pane_height = active_rect.height.saturating_sub(1);
        let status_y = pane_y + pane_height;
        let pane_width = active_rect.width;
        let base_gutter = gutter_width(pane_width, self.doc.lines.len());
        let fold_width =
            self.signs
                .fold_width(self.buffer_ids[self.active_slot], pane_width, base_gutter);
        let rail_width = if self.window_zoomed && pane_width >= 24 {
            3
        } else {
            0
        };
        let gutter_width = base_gutter + fold_width + rail_width;
        let text_width = pane_width.saturating_sub(gutter_width);
        let window_layout: Vec<_> = layout
            .iter()
            .chain(preview.iter())
            // Focus and pane identity do not change the screen geometry.
            .map(|rect| (rect.x, rect.width, rect.y, rect.height))
            .collect();
        let layout_changed = self.screen.window_layout != window_layout;
        let has_splits = self.windows.len() > 1 || preview.is_some();
        self.ensure_visible(text_width, pane_height);
        self.save_active_window();

        let size_changed = self.screen.size != Some((cols, rows))
            || show_buffers != self.screen.bufferline.is_some();
        let viewport_changed = self.screen.origin != Some((self.scroll_row, self.scroll_col));
        let syntax_changed = self.screen.syntax_enabled != Some(self.syntax.enabled());
        let sidebar_changed = self.screen.sidebar_width != sidebar_width;
        let repaint_all =
            size_changed || viewport_changed || syntax_changed || sidebar_changed || layout_changed;

        // Initial frame, resize or a changed split geometry requires a full repaint.
        // Normal navigation in either pane still only changes the affected rows.
        if size_changed || sidebar_changed || layout_changed {
            queue!(output, ResetColor, MoveTo(0, 0), Clear(ClearType::All))?;
            let mut window_render = std::mem::take(&mut self.screen.window_render);
            window_render.invalidate_all();
            self.screen.clear_graphics(output)?;
            self.screen = ScreenCache::default();
            self.screen.window_render = window_render;
        }
        self.screen.lines.resize_with(height, || None);

        let tree_view = match self
            .tree
            .as_ref()
            .map(|tree| self.with_lua(height, |_| tree.view(height.saturating_sub(1))))
        {
            Some(Ok(view)) => Some(view),
            Some(Err(error)) => {
                self.message = format!("Tree render error: {error}");
                None
            }
            None => None,
        };
        let manual_rect = self.popups.finder_rect(cols, height);
        let buffer_view = match &self.buffer_picker {
            Some(picker) if picker.manual.is_some() => picker
                .manual
                .as_ref()
                .map(|book| book.view(picker, manual_rect.map_or(60, |r| r.width))),
            _ => self.buffer_picker_view(),
        };
        let tools = self
            .buffer_picker
            .as_ref()
            .and_then(|p| p.panel.as_ref())
            .map(|p| (p.title, p.note.clone(), p.preview()));
        let picking_diagnostics = self.buffer_picker.as_ref().is_some_and(|p| p.diagnostics);
        let picker_rect = finder_rect_for(cols, height);
        let picker_width = picker_rect.map_or(0, |rect| rect.width);
        let mason_view = self.mason_view(picker_width);
        let plugin_view = self.plugin_view(picker_width);
        let hover_view = self.hover_view();
        let finder_rect = if self
            .buffer_picker
            .as_ref()
            .is_some_and(|p| p.manual.is_some())
        {
            manual_rect
        } else if buffer_view.is_some()
            || mason_view.is_some()
            || plugin_view.is_some()
            || hover_view.is_some()
        {
            picker_rect
        } else if tree_view.as_ref().and_then(|v| v.finder.as_ref()).is_some() {
            self.popups.finder_rect(cols, height)
        } else {
            None
        };

        // On closing the dialog, invalidate just the rows it covered.
        // That restores the existing tree/editor content without clearing the
        // whole screen or affecting the incremental renderer's other rows.
        if let Some(old) = self.screen.finder.set_rect(finder_rect) {
            self.screen.preview.clear();
            for y in old.y as usize..old.y as usize + old.height {
                if let Some(line) = self.screen.lines.get_mut(y) {
                    *line = None;
                }
                if let Some(line) = self.screen.sidebar_lines.get_mut(y) {
                    *line = None;
                }
                if y == status_y {
                    self.screen.status = None;
                }
                self.screen.window_render.invalidate_rows(y, 1);
                if let Some(painted) = self.screen.window_dividers.get_mut(y) {
                    *painted = false;
                }
            }
        }

        let active_terminal = self
            .with_lua(10, |_| self.toggleterm.active())
            .ok()
            .flatten();
        let popup_rect = active_terminal
            .as_ref()
            .filter(|kind| self.terminals.contains_key(kind.as_str()))
            .and_then(|key| self.toggleterm.rect(key, cols, height));
        if let Some(old) = self.screen.terminal.set_rect(popup_rect) {
            self.screen.preview.clear();
            // Repaint only the previously covered region when hiding.
            for y in old.y as usize..old.y as usize + old.height as usize {
                if let Some(line) = self.screen.lines.get_mut(y) {
                    *line = None;
                }
                if let Some(line) = self.screen.sidebar_lines.get_mut(y) {
                    *line = None;
                }
                if y == status_y {
                    self.screen.status = None;
                }
                self.screen.window_render.invalidate_rows(y, 1);
                if let Some(painted) = self.screen.window_dividers.get_mut(y) {
                    *painted = false;
                }
                self.screen
                    .finder
                    .invalidate_underpaint(old.x as usize, y, old.width as usize);
            }
        }

        let buffer_id = self.buffer_ids[self.active_slot];
        let visible =
            self.signs
                .viewport(buffer_id, self.scroll_row, self.doc.row, status_y - pane_y);
        let local_cursor = (
            gutter_width
                + visual_column(&self.doc.line()[..self.doc.col]).saturating_sub(self.scroll_col),
            visible
                .iter()
                .position(|&i| i == self.doc.row)
                .unwrap_or_default(),
        );
        let screen_cursor = (pane_x + local_cursor.0, pane_y + local_cursor.1);
        let completion_rect =
            if finder_rect.is_none() && popup_rect.is_none() && self.completion_eligible() {
                self.completion_menu.as_ref().and_then(|menu| {
                    completion_ui::configured_rect(
                        pane_width as u16,
                        pane_height,
                        local_cursor,
                        &menu.labels,
                        self.popups,
                    )
                    .map(|mut rect| {
                        rect.x += pane_x as u16;
                        rect.y += pane_y as u16;
                        rect
                    })
                })
            } else {
                None
            };
        // Never let Tab accept a suggestion that the terminal cannot show.
        if completion_rect.is_none() && self.completion_menu.is_some() {
            self.dismiss_completion();
        }
        let command_panel = self.command_panel(cols, rows);
        if command_panel.is_none() {
            self.command_choice = None;
        }
        let overlay = command_panel.as_ref().map(|p| p.0).or(completion_rect);
        if let Some(old) = self.screen.completion.set_rect(overlay) {
            if preview.is_some_and(|p| old.x as usize + old.width > p.x) {
                self.screen.preview.clear();
            }
            for y in old.y as usize..old.y as usize + old.height {
                if let Some(line) = self.screen.lines.get_mut(y) {
                    *line = None;
                }
                if let Some(line) = self.screen.sidebar_lines.get_mut(y) {
                    *line = None;
                }
                if y == status_y {
                    self.screen.status = None;
                }
                self.screen.window_render.invalidate_rows(y, 1);
                if let Some(painted) = self.screen.window_dividers.get_mut(y) {
                    *painted = false;
                }
            }
        }

        let mut help_cache = std::mem::take(&mut self.screen.help);
        let book = if finder_rect.is_none() && popup_rect.is_none() && self.prompt.is_none() {
            self.visible_help()
        } else {
            None
        };
        if let Some(old) = help_cache.prepare(book, active_rect, screen_cursor, completion_rect) {
            for y in old.y as usize..old.y as usize + old.height {
                if let Some(line) = self.screen.lines.get_mut(y) {
                    *line = None;
                }
                self.screen.window_render.invalidate_rows(y, 1);
                self.screen
                    .completion
                    .invalidate_underpaint(old.x as usize, y, old.width);
            }
        }
        self.screen.help = help_cache;

        let mut selected_tree_row = 0;
        if sidebar_width > 0 {
            if let Some(view) = tree_view.as_ref() {
                selected_tree_row = view.selected;
                let focused = self.tree.as_ref().is_some_and(|tree| tree.focused);
                self.screen.sidebar_lines.resize_with(height, || None);
                for y in 0..height {
                    let text = if y == 0 {
                        view.title.clone()
                    } else {
                        view.lines.get(y - 1).cloned().unwrap_or_default()
                    };
                    let active = y > 0 && y == view.selected;
                    let cell = SidebarPaint {
                        style: y.checked_sub(1).and_then(|i| view.styles.get(i)).cloned(),
                        text,
                        active,
                        focused,
                    };
                    if self.screen.sidebar_lines[y].as_ref() == Some(&cell) {
                        continue;
                    }
                    let background = if active && focused {
                        Color::Rgb {
                            r: 65,
                            g: 64,
                            b: 78,
                        }
                    } else if active {
                        Color::Rgb {
                            r: 49,
                            g: 48,
                            b: 59,
                        }
                    } else {
                        Color::Rgb {
                            r: 34,
                            g: 35,
                            b: 42,
                        }
                    };
                    let foreground = if active {
                        Color::Rgb {
                            r: 226,
                            g: 213,
                            b: 255,
                        }
                    } else {
                        Color::Rgb {
                            r: 174,
                            g: 179,
                            b: 194,
                        }
                    };
                    queue!(output, MoveTo(0, y as u16), SetBackgroundColor(background),)?;
                    let mut remaining = sidebar_width.saturating_sub(1);
                    let mut label = cell.text.as_str();
                    let mut tint = foreground;
                    if let Some(style) = &cell.style {
                        for (part, [r, g, b]) in
                            [(&style.guide, [95, 99, 111]), (&style.icon, style.color)]
                        {
                            let Some(rest) = label.strip_prefix(part) else {
                                break;
                            };
                            let width = remaining.min(UnicodeWidthStr::width(part.as_str()));
                            queue!(
                                output,
                                SetForegroundColor(Color::Rgb { r, g, b }),
                                Print(fit_cells(part, width))
                            )?;
                            remaining -= width;
                            label = rest;
                        }
                        if let Some([r, g, b]) = style.label {
                            tint = Color::Rgb { r, g, b };
                        }
                    }
                    queue!(
                        output,
                        SetForegroundColor(tint),
                        Print(fit_cells(label, remaining)),
                        ResetColor,
                        SetForegroundColor(Color::Rgb {
                            r: 82,
                            g: 84,
                            b: 96
                        }),
                        Print("│"),
                        ResetColor
                    )?;
                    self.screen.sidebar_lines[y] = Some(cell);
                    // This row may lie behind the centered finder. If the
                    // sidebar just repainted it, the popup must redraw that
                    // portion even when its own text is unchanged.
                    self.screen
                        .finder
                        .invalidate_underpaint(0, y, sidebar_width);
                    self.screen
                        .terminal
                        .invalidate_underpaint(0, y, sidebar_width);
                    self.screen
                        .completion
                        .invalidate_underpaint(0, y, sidebar_width);
                }
            }
        }

        let diagnostics = self.lsp.diagnostics(&self.doc);
        for y in pane_y..status_y {
            let index = visible[y - pane_y];
            let line = self.doc.lines.get(index);
            let content = line.map(Vec::as_slice);
            let active = index == self.doc.row && line.is_some();
            let mut number = gutter_number(index, self.doc.row, self.doc.lines.len(), base_gutter);
            let diagnostic_color = diagnostics::gutter(diagnostics, index, &mut number);

            let old = self.screen.lines[y].as_ref();
            let text_stale = old.is_none_or(|painted| {
                painted.index != index || painted.content.as_deref() != content
            });
            let highlight_changed = old.is_none_or(|painted| painted.active != active);
            let line_selected = self.mode == Mode::VisualLine
                && self
                    .selection
                    .is_some_and(|r| (r.start.row..=r.end.row).contains(&index));
            let selected = if line_selected {
                // Include one virtual cell for the line break. This also distinguishes
                // a full-width highlight from a character selection in the paint cache.
                Some((0, line.map_or(0, Vec::len) + 1))
            } else {
                self.selection
                    .and_then(|range| range.columns(index, line.map_or(0, Vec::len)))
                    .or_else(|| if active { self.search_columns() } else { None })
            };
            let selection_changed = old.is_none_or(|painted| painted.selected != selected);
            let gutter_changed = old.is_none_or(|painted| painted.gutter != number);
            let syntax_stale =
                self.syntax.enabled() && syntax_invalid.is_some_and(|first| index >= first);
            let paint_text =
                repaint_all || text_stale || highlight_changed || syntax_stale || selection_changed;

            if !paint_text && !gutter_changed {
                continue;
            }
            self.screen.help.invalidate_row(y);
            if gutter_width > 0 && (paint_text || gutter_changed) {
                queue!(output, MoveTo(pane_x as u16, y as u16),)?;
                if rail_width > 0 {
                    self.paint_zoom_rail(output, y - pane_y, pane_height)?;
                }
                if fold_width > 0 {
                    self.signs.paint_fold(output, buffer_id, index)?;
                }
                self.number_style
                    .paint(output, &number, active, diagnostic_color)?;
                self.signs
                    .paint(output, self.buffer_ids[self.active_slot], index)?;
                self.screen
                    .finder
                    .invalidate_underpaint(pane_x, y, gutter_width);
                self.screen
                    .terminal
                    .invalidate_underpaint(pane_x, y, gutter_width);
                self.screen
                    .completion
                    .invalidate_underpaint(pane_x, y, gutter_width);
            }
            if paint_text {
                queue!(
                    output,
                    MoveTo((pane_x + gutter_width) as u16, y as u16),
                    ResetColor
                )?;
                if active {
                    queue!(output, SetBackgroundColor(CURRENT_LINE_BG))?;
                }

                let mut visible_width = 0;
                if let Some(line) = line {
                    if let Some(columns) = selected {
                        let spans = self.syntax.spans(&self.doc, index);
                        for (foreground, background, text) in render_selected_line(
                            line,
                            spans.unwrap_or(&[]),
                            self.scroll_col,
                            text_width,
                            columns,
                            active,
                        ) {
                            visible_width += UnicodeWidthStr::width(text.as_str());
                            queue!(
                                output,
                                SetForegroundColor(foreground),
                                SetBackgroundColor(background),
                                Print(text)
                            )?;
                        }
                        queue!(output, ResetColor)?;
                    } else if let Some((color, text)) = self.signs.styled(
                        buffer_id,
                        index,
                        line,
                        active,
                        self.scroll_col,
                        text_width,
                    ) {
                        visible_width = UnicodeWidthStr::width(text.as_str());
                        queue!(output, SetForegroundColor(color), Print(text))?;
                    } else if let Some(spans) = self
                        .syntax
                        .spans(&self.doc, index)
                        .filter(|s| !s.is_empty())
                    {
                        for (color, text) in
                            render_color_line(line, spans, self.scroll_col, text_width)
                        {
                            visible_width += UnicodeWidthStr::width(text.as_str());
                            queue!(output, SetForegroundColor(color), Print(text))?;
                        }
                    } else {
                        let text = render_line(line, self.scroll_col, text_width);
                        visible_width = UnicodeWidthStr::width(text.as_str());
                        queue!(output, Print(text))?;
                    }
                }
                let note = self.signs.note(
                    self.buffer_ids[self.active_slot],
                    index,
                    text_width.saturating_sub(visible_width),
                );
                if !note.is_empty() {
                    visible_width += UnicodeWidthStr::width(note.as_str());
                    queue!(output, SetForegroundColor(Color::DarkGrey), Print(note))?;
                }
                if active || line_selected {
                    // Fill to the right edge without clearing the terminal.
                    // This also highlights empty lines and trailing whitespace.
                    queue!(
                        output,
                        SetBackgroundColor(if line_selected {
                            VISUAL_SELECTION_BG
                        } else {
                            CURRENT_LINE_BG
                        }),
                        SetForegroundColor(Color::Reset),
                        Print(" ".repeat(text_width.saturating_sub(visible_width))),
                        ResetColor
                    )?;
                } else {
                    // Remove any tail left by a previously longer line.
                    if has_splits {
                        queue!(
                            output,
                            ResetColor,
                            Print(" ".repeat(text_width.saturating_sub(visible_width)))
                        )?;
                    } else {
                        queue!(output, ResetColor, Clear(ClearType::UntilNewLine))?;
                    }
                }
                self.screen
                    .finder
                    .invalidate_underpaint(pane_x + gutter_width, y, text_width);
                self.screen
                    .terminal
                    .invalidate_underpaint(pane_x + gutter_width, y, text_width);
                self.screen
                    .completion
                    .invalidate_underpaint(pane_x + gutter_width, y, text_width);
            }
            self.screen.lines[y] = Some(PaintedLine {
                index,
                content: line.cloned(),
                gutter: number,
                active,
                selected,
            });
        }

        self.draw_other_windows(
            output,
            &layout,
            size_changed || sidebar_changed || layout_changed || syntax_changed,
        )?;
        self.screen
            .window_dividers
            .resize(rows.saturating_sub(1) as usize, false);
        for y in 0..rows.saturating_sub(1) as usize {
            if !self.screen.window_dividers[y] {
                for rect in layout
                    .iter()
                    .filter(|r| r.x + r.width < width && (r.y..r.y + r.height).contains(&y))
                {
                    let x = rect.x + rect.width;
                    queue!(
                        output,
                        MoveTo(x as u16, y as u16),
                        ResetColor,
                        SetForegroundColor(Color::Rgb {
                            r: 82,
                            g: 84,
                            b: 96
                        }),
                        Print("│"),
                        ResetColor
                    )?;
                    self.screen.finder.invalidate_underpaint(x, y, 1);
                    self.screen.terminal.invalidate_underpaint(x, y, 1);
                    self.screen.completion.invalidate_underpaint(x, y, 1);
                }
                self.screen.window_dividers[y] = true;
            }
        }
        if (layout_changed || size_changed || sidebar_changed)
            && has_splits
            && rows >= 2
            && sidebar_width > 0
        {
            queue!(
                output,
                MoveTo(0, rows - 2),
                SetBackgroundColor(Color::DarkGrey),
                SetForegroundColor(Color::White),
                Print(fit_cells(" FILES", sidebar_width)),
                ResetColor
            )?;
        }

        if rows >= 2 {
            let filename = self
                .doc
                .path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "[No Name]".into());
            let mark = if self.doc.dirty { "**" } else { "--" };
            let line_status;
            let mode = match self.mode {
                Mode::Normal => "NORMAL",
                Mode::Insert => "INSERT",
                Mode::Visual => "VISUAL",
                Mode::VisualLine => {
                    let count = self.selection.map_or(1, |r| r.end.row - r.start.row + 1);
                    line_status = format!("VISUAL LINE · {count}");
                    &line_status
                }
            };
            let language = if self.syntax.enabled() {
                self.syntax.name()
            } else {
                "Highlight off"
            };
            let pane = if self.tree.as_ref().is_some_and(|tree| tree.visible) {
                " | TREE"
            } else {
                ""
            };
            // Keep global buffer counts before long paths so they stay visible
            // even on smaller terminals. The dirty count includes inactive files.
            let dirty = self.dirty_buffers();
            let save_hint = if dirty > 0 && !has_splits {
                format!("  {} b s", self.lua.leader_label())
            } else {
                String::new()
            };
            let plugin_hint = self.plugin_status_hint() + &self.extensions.status();
            let issues = diagnostics::summary(self.lsp.diagnostics(&self.doc));
            let hint = self.context_hint();
            let status = format!(
                " {mark} Vimacs [{mode}]{issues}{hint} | B {}/{}  ●{dirty}{save_hint}{plugin_hint} | {filename} | {language}{pane} | Ln {}, Col {} ",
                self.active_slot + 1, self.slots.len(),
                self.doc.row + 1, self.doc.col + 1
            );
            let status = if has_splits {
                let zoom = if self.window_zoomed {
                    format!(" ZOOM {}/{}", self.active_window + 1, self.windows.len())
                } else {
                    String::new()
                };
                let filename = self
                    .doc
                    .path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "[No Name]".into());
                fit_cells(
                    &format!(
                        " ▶ W{}{zoom}{issues}{hint}{plugin_hint} {}{filename} [{mode}] | Ln {}, Col {} ",
                        self.windows[self.active_window].id,
                        if self.doc.dirty { "● " } else { "" },
                        self.doc.row + 1,
                        self.doc.col + 1
                    ),
                    pane_width,
                )
            } else {
                fit_cells(&status, width)
            };
            if self.screen.status.as_deref() != Some(status.as_str()) {
                queue!(
                    output,
                    MoveTo(if has_splits { pane_x as u16 } else { 0 }, status_y as u16),
                    SetBackgroundColor(Color::DarkGrey),
                    SetForegroundColor(Color::White),
                    Print(&status),
                    ResetColor
                )?;
                self.screen
                    .finder
                    .invalidate_underpaint(pane_x, status_y, pane_width);
                self.screen
                    .terminal
                    .invalidate_underpaint(pane_x, status_y, pane_width);
                self.screen
                    .completion
                    .invalidate_underpaint(pane_x, status_y, pane_width);
                self.screen.status = Some(status);
            }
        }
        if let Some(rect) = preview {
            self.paint_markdown(
                output,
                rect,
                command_panel.is_some() || finder_rect.is_some() || popup_rect.is_some(),
            )?;
        }
        if show_buffers {
            self.paint_bufferline(output, width, rows - 1)?;
        }
        let manual = self.buffer_picker.as_ref().and_then(|p| p.manual.as_ref());
        let rows = physical_rows;
        if rows >= 1 {
            let message = match &self.prompt {
                Some(Prompt::Rename(name)) => format!("Rename {} → {name}", self.symbol()),
                Some(Prompt::SaveAs(name)) => format!("Save file: {name}"),
                Some(Prompt::Open(name)) => format!("Find file: {name}"),
                Some(Prompt::Command(command)) => format!(":{command}"),
                Some(Prompt::Search(search)) => search.label(),
                Some(Prompt::Quit) => format!(
                    "Discard unsaved changes in {} buffer(s) and quit? (y/n)", self.dirty_buffers()
                ),
                None if self.mason_picker.is_some() =>
                    "MASON  ↑↓ Select · Enter Install · Ctrl+U Update · Ctrl+S Sync · Ctrl+R Update All".into(),
                None if tools.is_some() && finder_rect.is_none() => "Enlarge terminal to review · Esc cancel".into(),
                None if tools.is_some() => tools.as_ref().unwrap().1.clone(),
                None if picking_diagnostics => "DIAGNOSTICS  Type to filter · ↑↓ Choose · Enter Jump · Esc Cancel".into(),
                None if manual.is_some() && finder_rect.is_none() => "Enlarge terminal for help · Esc back".into(),
                None if manual.is_some_and(|m|m.reading()) => "HELP  Type to search · ↑↓ Scroll · Ctrl+U Clear · Esc Back · Ctrl+G Close".into(),
                None if manual.is_some() => "HELP  Type to filter · ↑↓ Choose · Enter Read · Ctrl+U Clear · Esc Close".into(),
                None if self.buffer_picker.is_some() =>
                    "BUFFERS  Type to filter · ↑↓ Choose · Enter Switch · Esc Cancel".into(),
                None if self.completion_menu.is_some() => {
                    let more = if self.completion_menu.as_ref().unwrap().incomplete {
                        " · Type for more"
                    } else { "" };
                    format!("COMPLETE  ↑↓ Choose · Tab Accept · Ctrl+G Dismiss · Enter Newline{more}")
                }
                None if self.visible_help().is_some() => {
                    let overloads = if self.visible_help().is_some_and(|book| book.pages.len() > 1) {
                        " · Alt+[ / Alt+] Overloads"
                    } else { "" };
                    format!("HELP  Alt+↑↓ Scroll{overloads} · Ctrl+G Dismiss")
                }
                None if self.tree.as_ref().is_some_and(|tree| tree.focused) =>
                    if tree_view.as_ref().is_some_and(|v| v.finder.is_some()) {
                        match self.screen.finder.preview.as_ref(){
                            Some(p) if p.searching=>"PREVIEW  ↑↓ Matches  Enter Open  Ctrl+V/S Split  Esc Stop search".into(),
                            Some(p) if p.focused=>"PREVIEW  ↑↓ Move  / Search  n/N Match  ← Files  Enter Open  Ctrl+V/S Split".into(),
                            _ if self.popups.preview && manual_rect.and_then(finder_ui::file_split).is_some()=>"FILES  ↑↓ Choose  → Preview  Ctrl+F Search  Enter Open  Ctrl+V/S Split  Esc Cancel".into(),
                            _=>"FILES  ↑↓ Choose  Enter Open  Ctrl+V Vertical  Ctrl+S Horizontal  Esc Cancel".into(),
                        }
                    } else {
                        format!("TREE  / or f Find  j/k Move  Enter Open  {}  . Hidden  r Refresh  Tab/Esc Editor  q Close",tree_view.as_ref().map_or("",|v| v.hint.as_str()))
                    },
                None => match self.sequence {
                    Sequence::MarkSet => "m → a-z File mark | A-Z Global mark".into(),
                    Sequence::MarkLine => "' → mark (first nonblank on line)".into(),
                    Sequence::MarkExact => "` → mark (exact position)".into(),
                    Sequence::None => if self.lua.key_pending() {
                        format!("{} → {}", self.lua.pending_keys(), self.lua.key_hint())
                    } else { self.count.map_or_else(|| self.idle_footer(width), |n| n.to_string()) },
                },
            };
            // Shorten the startup hint before dropping the version. Prompts
            // and transient messages always take priority over the badge.
            let current = concat!("v", env!("CARGO_PKG_VERSION"), " ");
            let mut badge = self
                .available_update
                .as_ref()
                .map_or_else(|| current.to_owned(), |v| format!("{current}↑ v{v} "));
            let free = width.saturating_sub(UnicodeWidthStr::width(badge.as_str()));
            let message = if message == WELCOME && free <= WELCOME.len() {
                let short = "F1 Help | i Insert | :q Quit";
                if free > short.len() {
                    short
                } else {
                    "F1 Help"
                }
            } else {
                message.as_str()
            };
            let room = width.saturating_sub(UnicodeWidthStr::width(message));
            if self.prompt.is_some() || room <= current.len() {
                badge.clear();
            } else if room <= UnicodeWidthStr::width(badge.as_str()) {
                badge.truncate(current.len());
            }
            let message = fit_cells(message, width - UnicodeWidthStr::width(badge.as_str()));
            let footer = (message, badge);
            if self.screen.message.as_ref() != Some(&footer) {
                queue!(output, MoveTo(0, rows - 1), ResetColor, Print(&footer.0))?;
                if !footer.1.is_empty() {
                    let color = if footer.1.contains('↑') {
                        Color::Green
                    } else {
                        GUTTER_FG
                    };
                    queue!(
                        output,
                        SetForegroundColor(color),
                        Print(&footer.1),
                        ResetColor
                    )?;
                }
                self.screen.message = Some(footer);
            }
        }
        if let Some((rect, labels, choice)) = command_panel {
            self.screen
                .completion
                .paint_commands(output, rect, &labels, choice)?;
        } else if let (Some(rect), Some(menu)) = (completion_rect, self.completion_menu.as_ref()) {
            self.screen
                .completion
                .paint(output, rect, &menu.labels, menu.selected)?;
        }

        self.screen.help.paint(output)?;

        // Overlay the fully visible fzf-style picker after the normal editor
        // and sidebar have painted; only changed popup rows are output.
        if let Some(rect) = finder_rect {
            if let Some(finder) = plugin_view.as_ref() {
                self.screen
                    .finder
                    .paint(output, rect, finder, PickerKind::Plugins)?;
            } else if let Some(finder) = mason_view.as_ref() {
                self.screen
                    .finder
                    .paint(output, rect, finder, PickerKind::Mason)?;
            } else if let Some(finder) = hover_view.as_ref() {
                self.screen
                    .finder
                    .paint(output, rect, finder, PickerKind::Hover)?;
            } else if let (Some(book), Some(finder)) = (manual, buffer_view.as_ref()) {
                self.screen
                    .finder
                    .paint_manual(output, rect, finder, book, self.popups.preview)?;
            } else if let Some(finder) = buffer_view.as_ref() {
                self.screen.finder.paint(
                    output,
                    rect,
                    finder,
                    if let Some((title, _, preview)) = &tools {
                        PickerKind::Tools(title, *preview)
                    } else if picking_diagnostics {
                        PickerKind::Diagnostics
                    } else {
                        PickerKind::Buffers
                    },
                )?;
            } else if let Some(finder) = tree_view.as_ref().and_then(|view| view.finder.as_ref()) {
                let root = &self.tree.as_ref().unwrap().root;
                let slot = finder
                    .selected
                    .checked_sub(1)
                    .and_then(|i| finder.matches.get(i))
                    .map(|name| root.join(name))
                    .filter(|path| {
                        self.popups.preview
                            && finder_ui::file_split(rect).is_some()
                            && self
                                .screen
                                .finder
                                .preview
                                .as_ref()
                                .is_none_or(|p| p.path != *path)
                    })
                    .and_then(|path| self.named_slot(&path));
                let buffer = slot.map(|i| {
                    if i == self.active_slot {
                        &self.doc
                    } else {
                        &self.slots[i].as_ref().unwrap().doc
                    }
                });
                self.screen.finder.paint_files(
                    output,
                    rect,
                    finder,
                    root,
                    self.popups.preview,
                    buffer,
                )?;
            }
        }

        // The terminal is composed above both editor and fuzzy popups, and
        // never forwards child cursor-control codes to the outer terminal.
        if let (Some(rect), Some(kind)) = (popup_rect, active_terminal.as_ref()) {
            if let Some(session) = self.terminals.get_mut(kind) {
                if let Err(error) = session.resize(rect) {
                    self.message = format!("PTY resize: {error}");
                }
                self.screen.terminal.paint(output, rect, session)?;
            }
        }

        let (x, y) = match &self.prompt {
            _ if popup_rect.is_some() => {
                let rect = popup_rect.unwrap();
                let kind = active_terminal.as_ref().unwrap();
                let (x, y) = self.terminals.get(kind).unwrap().cursor(rect);
                (x as usize, y)
            }
            Some(Prompt::Rename(name)) => (
                UnicodeWidthStr::width(format!("Rename {} → {name}", self.symbol()).as_str()),
                rows.saturating_sub(1),
            ),
            Some(Prompt::SaveAs(name)) => (
                "Save file: ".len() + name.chars().count(),
                rows.saturating_sub(1),
            ),
            Some(Prompt::Open(name)) => (
                "Find file: ".len() + name.chars().count(),
                rows.saturating_sub(1),
            ),
            Some(Prompt::Command(command)) => (1 + command.chars().count(), rows.saturating_sub(1)),
            Some(Prompt::Search(search)) => (search.cursor(), rows.saturating_sub(1)),
            Some(Prompt::Quit) => (0, rows.saturating_sub(1)),
            None if finder_rect.is_some() => {
                let rect = finder_rect.unwrap();
                let query = plugin_view
                    .as_ref()
                    .or(mason_view.as_ref())
                    .or(buffer_view.as_ref())
                    .or_else(|| tree_view.as_ref().and_then(|view| view.finder.as_ref()))
                    .map_or("", |finder| finder.query.as_str());
                let (x, y) = if let (Some(book), Some(view)) = (manual, buffer_view.as_ref()) {
                    if !book.reading() && self.popups.preview {
                        finder_ui::file_cursor(rect, view)
                    } else {
                        finder_cursor(rect, query)
                    }
                } else {
                    tree_view
                        .as_ref()
                        .and_then(|v| v.finder.as_ref())
                        .filter(|_| {
                            self.popups.preview
                                && buffer_view.is_none()
                                && plugin_view.is_none()
                                && mason_view.is_none()
                                && hover_view.is_none()
                        })
                        .map_or_else(
                            || finder_cursor(rect, query),
                            |f| {
                                self.screen
                                    .finder
                                    .preview_cursor(rect)
                                    .unwrap_or_else(|| finder_ui::file_cursor(rect, f))
                            },
                        )
                };
                (x as usize, y)
            }
            None if sidebar_width > 0 && self.tree.as_ref().is_some_and(|tree| tree.focused) => {
                (2, selected_tree_row as u16)
            }
            None => (screen_cursor.0, screen_cursor.1 as u16),
        };
        if cols > 0 && rows > 0 {
            queue!(output, MoveTo((x.min(width - 1)) as u16, y.min(rows - 1)))?;
            let child_cursor = popup_rect
                .and(active_terminal.as_ref())
                .and_then(|kind| self.terminals.get(kind))
                .map(|session| !session.parser.screen().hide_cursor());
            self.cursor.paint(output, child_cursor)?;
        }
        self.extensions.paint(output, cols, rows)?;
        self.screen.size = Some((cols, rows - u16::from(show_buffers)));
        self.screen.origin = Some((self.scroll_row, self.scroll_col));
        self.screen.syntax_enabled = Some(self.syntax.enabled());
        self.screen.sidebar_width = sidebar_width;
        self.screen.window_layout = window_layout;
        output.flush()
    }
}

// Convert terminal key events into Lua plugin binding names. This is a
// generic dispatcher, not a hardcoded terminal-plugin shortcut table.
/// Resolve the opened file relative to the editor's actual working
/// directory *before* traversing ancestors. For e.g. "src/main.rs",
/// Path::ancestors() eventually yields an empty path; returning that as the
/// Git root causes portable-pty to reject its working directory.
fn project_root_for(file: Option<&Path>, cwd: &Path) -> PathBuf {
    let current = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let start = file
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| {
            if parent.is_absolute() {
                parent.to_path_buf()
            } else {
                current.join(parent)
            }
        })
        // The parent of an as-yet-unsaved file may not exist; use the
        // current directory instead of passing an invalid cwd to the PTY.
        .and_then(|parent| parent.canonicalize().ok().filter(|path| path.is_dir()))
        .unwrap_or_else(|| current.clone());

    // Git worktrees may have a .git *file*, not a directory.
    for dir in start.ancestors() {
        if dir.join(".git").exists() {
            return dir.to_path_buf();
        }
    }
    for dir in start.ancestors() {
        if ["Cargo.toml", "go.mod", "package.json"]
            .iter()
            .any(|marker| dir.join(marker).exists())
        {
            return dir.to_path_buf();
        }
    }
    // Always return a real absolute directory; never the empty path.
    start
}

fn popup_shortcut(key: KeyEvent) -> Option<String> {
    let KeyCode::Char(c) = key.code else {
        return None;
    };
    let modifiers = key.modifiers;
    if modifiers.contains(KeyModifiers::CONTROL) && !modifiers.contains(KeyModifiers::ALT) {
        Some(format!("ctrl-{}", c.to_ascii_lowercase()))
    } else if modifiers.contains(KeyModifiers::ALT) && !modifiers.contains(KeyModifiers::CONTROL) {
        Some(format!("alt-{}", c.to_ascii_lowercase()))
    } else {
        None
    }
}

fn tree_sidebar_width(columns: usize, visible: bool) -> usize {
    if !visible || columns < 48 {
        return 0;
    }
    (columns / 3).clamp(24, 34).min(columns - 20)
}

fn gutter_width(columns: usize, total_lines: usize) -> usize {
    // Never sacrifice the entire text area when the terminal is narrow.
    if columns < 5 {
        0
    } else {
        (total_lines.to_string().len().max(2) + 2).min(columns - 1)
    }
}

fn gutter_number(index: usize, cursor: usize, total_lines: usize, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if index >= total_lines {
        return " ".repeat(width);
    }
    let number = if index == cursor {
        index + 1
    } else {
        index.abs_diff(cursor)
    };
    let digits = number.to_string();
    let available = width.saturating_sub(2);
    // On exceptionally narrow screens, keep the gutter inside the viewport.
    let display = &digits[digits.len().saturating_sub(available)..];
    format!("{display:>available$}  ")
}

fn char_width(c: char, column: usize) -> usize {
    if c == '\t' {
        TAB_WIDTH - (column % TAB_WIDTH)
    } else {
        UnicodeWidthChar::width(c).unwrap_or(0)
    }
}

fn visual_column(line: &[char]) -> usize {
    let mut column = 0;
    for &c in line {
        column += char_width(c, column);
    }
    column
}

fn render_line(line: &[char], start: usize, width: usize) -> String {
    let mut output = String::new();
    let mut column = 0;
    let end = start.saturating_add(width);
    for &c in line {
        let size = char_width(c, column);
        if column >= end {
            break;
        }
        if c == '\t' || c.is_control() {
            for i in 0..size.max(usize::from(c.is_control())) {
                if column + i >= start && column + i < end {
                    output.push(' ');
                }
            }
        } else if size == 0 {
            if column > start && column <= end {
                output.push(c);
            }
        } else if column >= start && column + size <= end {
            output.push(c);
        } else {
            for i in 0..size {
                if column + i >= start && column + i < end {
                    output.push(' ');
                }
            }
        }
        column += size;
    }
    output
}

fn render_color_line(
    line: &[char],
    spans: &[Span],
    start: usize,
    width: usize,
) -> Vec<(Color, String)> {
    let mut runs: Vec<(Color, String)> = Vec::new();
    let mut column = 0;
    let end = start.saturating_add(width);
    for span in spans {
        for &c in &line[span.start..span.end] {
            if column >= end {
                break;
            }
            let size = char_width(c, column);
            let mut visible = String::new();
            if c == '\t' || c.is_control() {
                for i in 0..size.max(usize::from(c.is_control())) {
                    if column + i >= start && column + i < end {
                        visible.push(' ');
                    }
                }
            } else if size == 0 {
                if column > start && column <= end {
                    visible.push(c);
                }
            } else if column >= start && column + size <= end {
                visible.push(c);
            } else {
                for i in 0..size {
                    if column + i >= start && column + i < end {
                        visible.push(' ');
                    }
                }
            }
            if !visible.is_empty() {
                if let Some((last_color, text)) = runs.last_mut() {
                    if *last_color == span.foreground {
                        text.push_str(&visible);
                    } else {
                        runs.push((span.foreground, visible));
                    }
                } else {
                    runs.push((span.foreground, visible));
                }
            }
            column += size;
        }
    }
    runs
}

fn render_selected_line(
    line: &[char],
    spans: &[Span],
    scroll: usize,
    width: usize,
    selection: (usize, usize),
    active: bool,
) -> Vec<(Color, Color, String)> {
    let mut runs: Vec<(Color, Color, String)> = Vec::new();
    let mut visual_col = 0;
    let mut syntax_index = 0;
    let end = scroll.saturating_add(width);
    for (index, &ch) in line.iter().enumerate() {
        if visual_col >= end {
            break;
        }
        while syntax_index < spans.len() && index >= spans[syntax_index].end {
            syntax_index += 1;
        }
        let foreground = spans
            .get(syntax_index)
            .filter(|span| index >= span.start && index < span.end)
            .map_or(Color::Reset, |span| span.foreground);
        let background = if (selection.0..selection.1).contains(&index) {
            VISUAL_SELECTION_BG
        } else if active {
            CURRENT_LINE_BG
        } else {
            Color::Reset
        };
        let size = char_width(ch, visual_col);
        let mut visible = String::new();
        if ch == '\t' || ch.is_control() {
            for offset in 0..size.max(usize::from(ch.is_control())) {
                if visual_col + offset >= scroll && visual_col + offset < end {
                    visible.push(' ');
                }
            }
        } else if size == 0 {
            if visual_col > scroll && visual_col <= end {
                visible.push(ch);
            }
        } else if visual_col >= scroll && visual_col + size <= end {
            visible.push(ch);
        } else {
            for offset in 0..size {
                if visual_col + offset >= scroll && visual_col + offset < end {
                    visible.push(' ');
                }
            }
        }
        if !visible.is_empty() {
            if let Some((fg, bg, text)) = runs.last_mut() {
                if *fg == foreground && *bg == background {
                    text.push_str(&visible);
                } else {
                    runs.push((foreground, background, visible));
                }
            } else {
                runs.push((foreground, background, visible));
            }
        }
        visual_col += size;
    }
    runs
}

fn fit_cells(input: &str, width: usize) -> String {
    let mut result = String::new();
    let mut used = 0;
    for c in input.chars() {
        let size = UnicodeWidthChar::width(c).unwrap_or(0);
        if used + size > width {
            break;
        }
        result.push(c);
        used += size;
    }
    result.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    result
}

struct TerminalGuard;
impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        if let Err(error) = execute!(
            io::stdout(),
            EnterAlternateScreen,
            Hide,
            EnableBracketedPaste
        ) {
            let _ = terminal::disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            crossterm::cursor::SetCursorStyle::DefaultUserShape,
            Show,
            ResetColor,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let path = args.next();
    if matches!(path.as_deref(), Some("--help") | Some("-h")) {
        println!("Vimacs — minimal modal terminal editor\nUsage: vimacs [file] | --plugin-lock | --headless test.lua | --check-parser NAME | --version | --check-update | --upgrade\nDefaults: SPC f f Open | SPC f s Save | SPC q q Quit | :leader / :winmod Key settings\nInsert: i | Normal: Esc | F1 Context help | Commands: :w :q :q!");
        return Ok(());
    }
    if matches!(path.as_deref(), Some("--version") | Some("-V")) {
        println!("{} {}", env!("CARGO_PKG_NAME"), update::VERSION);
        return Ok(());
    }
    if path.as_deref() == Some("--plugin-lock") {
        let manager = plugin_manager::Manager::new(plugin_manager::default_root());
        println!("{}", plugin_lock::export(manager.installed())?);
        return Ok(());
    }
    if path.as_deref() == Some("--headless") {
        let script = args
            .next()
            .ok_or_else(|| io::Error::other("expected test.lua"))?;
        let mut editor = Editor::new(Document::empty());
        editor.extensions.headless = true;
        editor
            .with_lua(22, |runtime| runtime.load_file(Path::new(&script)))
            .map_err(|e| io::Error::other(e.to_string()))?;
        editor.drain_lua_actions();
        let start = Instant::now();
        while editor.extensions.pending() && editor.extensions.error.is_none() {
            if start.elapsed() > Duration::from_secs(10) {
                return Err(io::Error::other("headless timeout"));
            }
            editor.poll_extensions();
            editor.sync_lua_events();
            std::thread::sleep(Duration::from_millis(5));
        }
        editor.emit_lua("editor_exit", |_| Ok(()));
        editor.drain_lua_actions();
        if let Some(error) = editor.extensions.error.take() {
            return Err(io::Error::other(error));
        }
        return Ok(());
    }
    if path.as_deref() == Some("--check-parser") {
        let name = args.next().unwrap_or_default();
        let lang = function_select::dynamic(&name)
            .ok_or_else(|| io::Error::other(format!("Missing or incompatible parser: {name}")))?;
        println!("{name} ABI {}", lang.abi_version());
        return Ok(());
    }
    if args.next().is_some() {
        eprintln!("Usage: vimacs [file] | --plugin-lock | --headless test.lua | --check-parser NAME | --version | --check-update | --upgrade");
        std::process::exit(2);
    }
    if matches!(path.as_deref(), Some("--check-update" | "--upgrade")) {
        if let Err(error) = update::run(path.as_deref() == Some("--upgrade")) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let doc = match path {
        Some(path) => Document::open(PathBuf::from(path))?,
        None => Document::empty(),
    };
    let _terminal = TerminalGuard::enter()?;
    let mut stdout = io::stdout();
    let mut editor = Editor::new(doc);
    editor.load_lua_config();
    let mut check = update::start();
    while editor.running {
        if let Some(rx) = &check {
            match rx.try_recv() {
                Ok(version) => {
                    editor.available_update = Some(version);
                    check = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => check = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        // A PTY can produce output without key presses. Event polling
        // ensures interactive TUI refreshes while keeping idle CPU low.
        editor.poll_terminals();
        editor.poll_mason();
        editor.poll_plugins();
        editor.poll_extensions();
        editor.poll_signs();
        editor.poll_lsp();
        editor.sync_lua_events();
        editor.draw(&mut stdout)?;
        let delay = if editor.extensions.pending()
            || !editor.terminals.is_empty()
            || editor.completion_due.is_some()
            || editor.completion_pending.is_some()
            || editor.help.pending.is_some()
            || editor.help.due.is_some()
            || editor.help.resolve_due.is_some()
        {
            Duration::from_millis(24)
        } else {
            Duration::from_millis(90)
        };
        if event::poll(delay)? {
            match event::read()? {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    let height = terminal::size()?.1.saturating_sub(2) as usize;
                    editor.key(key, height);
                }
                Event::Paste(text) => editor.pasted(&text),
                Event::Resize(width, height) => {
                    editor.emit_lua("resize", |data| {
                        data.set("width", width)?;
                        data.set("height", height)
                    });
                    editor.drain_lua_actions();
                }
                _ => {}
            }
        }
    }
    editor.screen.clear_graphics(&mut stdout)?;
    editor.emit_lua("editor_exit", |_| Ok(()));
    editor.drain_lua_actions();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(editor: &mut Editor, key: KeyCode) {
        editor.key(KeyEvent::new(key, KeyModifiers::NONE), 10);
    }

    fn paint(editor: &mut Editor) -> String {
        // Color assertions must not depend on the test runner's NO_COLOR.
        crossterm::style::force_color_output(true);
        let mut output = Vec::new();
        editor.draw_at(&mut output, 80, 18).unwrap();
        String::from_utf8(output).unwrap()
    }

    fn temporary_buffer_project() -> PathBuf {
        static NEXT_PROJECT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "vimacs-buffers-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT_PROJECT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("one.rs"), "one\nsecond\nthird\n").unwrap();
        std::fs::write(root.join("two.md"), "# two\n").unwrap();
        root
    }

    #[test]
    fn popup_root_resolves_relative_files_inside_git_repository() {
        let project = temporary_buffer_project();
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::create_dir_all(project.join("src/deep")).unwrap();
        let root = std::fs::canonicalize(&project).unwrap();

        // Regression: traversing ancestors of a relative path reached ""
        // and returned that empty path when .git was in the process cwd.
        for file in ["src/main.rs", "src/deep/module.rs", "one.rs"] {
            let found = project_root_for(Some(Path::new(file)), &project);
            assert_eq!(found, root, "wrong git root for {file}");
            assert!(found.is_absolute() && found.is_dir());
        }
        assert_eq!(project_root_for(None, &project), root);
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn popup_root_resolves_absolute_paths_and_git_worktree_files() {
        let cwd = temporary_buffer_project();
        let other = temporary_buffer_project();
        std::fs::create_dir_all(other.join("src/deep")).unwrap();
        // Git linked worktrees use a .git text file with a gitdir: pointer.
        std::fs::write(other.join(".git"), "gitdir: /tmp/fake-worktree\n").unwrap();

        let file = other.join("src/deep/file.rs");
        let root = project_root_for(Some(&file), &cwd);
        assert_eq!(root, std::fs::canonicalize(&other).unwrap());
        assert!(root.is_dir() && root.is_absolute());
        let _ = std::fs::remove_dir_all(cwd);
        let _ = std::fs::remove_dir_all(other);
    }

    #[test]
    fn popup_root_uses_existing_directory_for_new_or_unnamed_file() {
        let root = temporary_buffer_project();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname='test'\n").unwrap();
        let expected = std::fs::canonicalize(&root).unwrap();

        for name in ["not-yet-created/main.rs", "src/file.rs"] {
            let found = project_root_for(Some(Path::new(name)), &root);
            assert_eq!(found, expected);
            assert!(found.is_dir() && found.is_absolute());
        }
        assert_eq!(project_root_for(None, &root), expected);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn mason_opens_same_fuzzy_popup_and_filters_language_catalog() {
        let mut editor = Editor::new(Document::from_text("example"));
        editor.command("mason");
        assert!(editor.mason_picker.is_some());
        let out = paint(&mut editor);
        assert!(out.contains("MASON"));
        assert!(out.contains("rust_analyzer"));
        assert!(out.contains("Ctrl+S sync"));
        for key in ['g', 'o', 'p', 'l', 's'] {
            press(&mut editor, KeyCode::Char(key));
        }
        let entries = editor.mason_view(60).unwrap();
        assert_eq!(entries.total_matches, 1);
        assert!(entries.matches[0].contains("gopls"));
        editor.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), 10);
        assert!(editor.mason_picker.is_none());
        assert!(!paint(&mut editor).contains("MASON"));
    }

    #[test]
    fn mason_leader_binding_and_commands_queue_tools_without_starting_downloads() {
        let mut editor = Editor::new(Document::from_text("example"));
        for key in [' ', 'l', 'm'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert!(editor.mason_picker.is_some());
        editor.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 10);
        assert!(editor.mason_picker.is_some(), "installer UI stays visible");
        // An explicit update is allowed even if a system server exists.
        editor.command("mason update gopls");
        assert!(editor.message.contains("gopls"));
        editor.command("mason install nonexistent");
        assert!(editor.message.contains("Unknown language server"));
        editor.command("mason log");
        assert!(editor.message.contains("install.log"));
        // Test does not tick the installer. Nothing runs without poll_mason.
    }

    #[test]
    fn save_all_shortcut_persists_dirty_active_and_inactive_buffers() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        press(&mut editor, KeyCode::Char('i'));
        press(&mut editor, KeyCode::Char('X'));
        press(&mut editor, KeyCode::Esc);
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        press(&mut editor, KeyCode::Char('i'));
        press(&mut editor, KeyCode::Char('Y'));
        press(&mut editor, KeyCode::Esc);
        editor.scroll_row = 2;
        editor.scroll_col = 4;
        assert_eq!(editor.dirty_buffers(), 2);
        let before_undo = editor.doc.history.undo.len();

        let status = paint(&mut editor);
        assert!(status.contains("B 2/2  ●2  SPC b s"));
        // Drawing may normalize scroll offsets for short files. Save-all
        // must preserve the viewport state as it stands at invocation time.
        let before_scroll = (editor.scroll_row, editor.scroll_col);
        for key in [' ', 'b', 's'] {
            press(&mut editor, KeyCode::Char(key));
        }

        assert_eq!(editor.dirty_buffers(), 0);
        assert_eq!(editor.active_slot, 1);
        assert_eq!((editor.scroll_row, editor.scroll_col), before_scroll);
        assert_eq!(
            editor.doc.history.undo.len(),
            before_undo,
            "save-all must not wipe undo"
        );
        assert!(std::fs::read_to_string(root.join("one.rs"))
            .unwrap()
            .starts_with('X'));
        assert!(std::fs::read_to_string(root.join("two.md"))
            .unwrap()
            .starts_with('Y'));
        assert!(!editor.slots[0].as_ref().unwrap().doc.dirty);
        assert!(editor.message.contains("Saved 2 buffer"));
        assert!(paint(&mut editor).contains("B 2/2  ●0"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn external_change_blocks_write_quit_even_when_clean_and_force_resets_baseline() {
        let root = temporary_buffer_project();
        let file = root.join("one.rs");
        let mut editor = Editor::new(Document::open(file.clone()).unwrap());
        std::fs::write(&file, "ONE\nsecond\nthird\n").unwrap();
        editor.command("wq");
        assert!(editor.running);
        assert!(editor.message.contains("changed on disk"));
        editor.doc.insert('!');
        editor.command("w");
        assert!(editor.doc.dirty);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "ONE\nsecond\nthird\n"
        );
        editor.command("w!");
        assert!(!editor.doc.dirty);
        editor.doc.backspace();
        editor.command("w");
        assert!(!editor.doc.dirty);
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            "one\nsecond\nthird\n"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_all_preserves_deleted_files_and_conflicts_but_saves_other_buffers() {
        let root = temporary_buffer_project();
        let file = root.join("one.rs");
        let new = root.join("new.txt");
        let mut editor = Editor::new(Document::open(file.clone()).unwrap());
        editor.doc.insert('X');
        std::fs::remove_file(&file).unwrap();
        editor.open(new.to_string_lossy().into_owned());
        editor.doc.insert('Y');
        std::fs::write(&new, "external").unwrap();
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.doc.insert('Z');
        editor.command("wa");
        assert!(editor.message.contains("2 failed"));
        assert_eq!(editor.dirty_buffers(), 2);
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(new).unwrap(), "external");
        assert_eq!(
            std::fs::read_to_string(root.join("two.md")).unwrap(),
            "Z# two\n"
        );
        editor.switch_buffer(0);
        editor.command("w!");
        assert!(std::fs::read_to_string(file).unwrap().starts_with('X'));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_as_requires_explicit_overwrite_and_keeps_original_identity_on_failure() {
        let root = temporary_buffer_project();
        let first = root.join("one.rs");
        let second = root.join("two.md");
        let mut editor = Editor::new(Document::open(first.clone()).unwrap());
        editor.doc.insert('X');
        editor.command(&format!("w {}", second.display()));
        assert!(editor.doc.dirty);
        assert_eq!(editor.doc.path.as_ref(), Some(&first));
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "# two\n");
        editor.command(&format!("w! {}", second.display()));
        assert_eq!(editor.doc.path.as_ref(), Some(&second));
        assert!(std::fs::read_to_string(&second).unwrap().starts_with('X'));
        editor.open(first.to_string_lossy().into_owned());
        editor.command(&format!("w! {}", second.display()));
        assert!(editor.message.contains("already open"));
        assert!(std::fs::read_to_string(second).unwrap().starts_with('X'));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_all_skips_unnamed_buffers_without_discarding_changes() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::empty());
        editor.doc.insert('!');
        editor.open(root.join("one.rs").to_string_lossy().into_owned());
        editor.doc.insert('X');

        editor.command("wa");
        assert_eq!(editor.dirty_buffers(), 1);
        assert!(editor.message.contains("Saved 1"));
        assert!(editor.message.contains("1 unnamed"));
        assert!(editor.message.contains(":w FILE"));
        assert!(std::fs::read_to_string(root.join("one.rs"))
            .unwrap()
            .starts_with('X'));

        editor.switch_buffer(0);
        assert!(editor.doc.path.is_none());
        assert!(editor.doc.dirty);
        assert_eq!(editor.doc.line().first(), Some(&'!'));
        editor.save(Some(root.join("scratch.txt")), false);
        assert_eq!(editor.dirty_buffers(), 0);
        assert_eq!(
            std::fs::read_to_string(root.join("scratch.txt")).unwrap(),
            "!"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_all_continues_after_error_and_reports_failed_buffer() {
        let root = temporary_buffer_project();
        let failed_path = root.join("does-not-exist").join("failed.rs");
        let mut editor = Editor::new(Document::empty());
        editor.doc.path = Some(failed_path.clone());
        editor.doc.insert('!');
        editor.open(root.join("one.rs").to_string_lossy().into_owned());
        editor.doc.insert('X');
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.doc.insert('Y');
        assert_eq!(editor.dirty_buffers(), 3);

        editor.command("wall");
        assert_eq!(editor.active_slot, 2);
        assert_eq!(editor.dirty_buffers(), 1);
        assert_eq!(
            editor.slots[0].as_ref().unwrap().doc.path.as_ref(),
            Some(&failed_path)
        );
        assert!(editor.slots[0].as_ref().unwrap().doc.dirty);
        assert!(editor.message.contains("Saved 2"));
        assert!(editor.message.contains("1 failed"));
        assert!(editor.message.contains("failed.rs"));
        assert!(std::fs::read_to_string(root.join("one.rs"))
            .unwrap()
            .starts_with('X'));
        assert!(std::fs::read_to_string(root.join("two.md"))
            .unwrap()
            .starts_with('Y'));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn footer_version_is_right_aligned_and_never_overwrites_a_prompt() {
        let mut editor = Editor::new(Document::empty());
        let mut vt = vt100::Parser::new(18.try_into().unwrap(), 80.try_into().unwrap(), 0);
        vt.process(paint(&mut editor).as_bytes());
        let version = format!("v{}", update::VERSION);
        assert!(vt.screen().contents().trim_end().ends_with(&version));
        editor.available_update = Some(semver::Version::new(999, 0, 0));
        vt.process(paint(&mut editor).as_bytes());
        assert!(vt
            .screen()
            .contents()
            .trim_end()
            .ends_with(&format!("{version} ↑ v999.0.0")));
        editor.command("version");
        assert!(editor.message.contains("--upgrade"));
        editor.prompt = Some(Prompt::Command("a".repeat(79)));
        vt.process(paint(&mut editor).as_bytes());
        assert!(vt
            .screen()
            .contents()
            .ends_with(&format!(":{}", "a".repeat(79))));
    }

    #[test]
    fn split_footer_tracks_tree_and_preserves_input_and_errors() {
        let mut editor = Editor::new(Document::empty());
        assert!(!paint(&mut editor).contains("Close split"));
        assert!(editor.window_split());
        assert!(paint(&mut editor).contains("Tab Switch | :w Save | Ctrl+W c Close split"));
        editor.toggle_tree();
        editor.tree.as_mut().unwrap().leave();
        editor.message.clear();
        assert!(paint(&mut editor).contains("Ctrl+W w Switch"));
        editor.prompt = Some(Prompt::Command("w".into()));
        let frame = paint(&mut editor);
        assert!(frame.contains(":w"));
        assert!(!frame.contains("Close split"));
        editor.prompt = None;
        editor.message = "Cannot save file".into();
        assert_eq!(editor.idle_footer(32), "Cannot save file");
        editor.message.clear();
        assert!(editor.idle_footer(45).contains(":close"));
        assert!(editor.window_close());
        assert!(!editor.idle_footer(120).contains("Close split"));
    }

    #[test]
    fn clean_footer_stays_compact_and_save_all_is_noop() {
        let mut editor = Editor::new(Document::from_text("unchanged"));
        let status = paint(&mut editor);
        assert!(status.contains("B 1/1  ●0"));
        assert!(!status.contains("SPC b s"));
        editor.command("wa");
        assert_eq!(editor.message, "All buffers already saved");
        assert_eq!(editor.dirty_buffers(), 0);
    }

    #[test]
    fn tab_focuses_tree_without_traversing_forward_history() {
        let root = temporary_buffer_project();
        std::fs::write(root.join("three.rs"), "three\nfour\n").unwrap();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.row = 2;
        editor.doc.col = 1;
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.open(root.join("three.rs").to_string_lossy().into_owned());

        // The tree can be visible, but we remain in the editor.
        editor.toggle_tree();
        editor.tree.as_mut().unwrap().leave();
        assert!(editor.tree.as_ref().unwrap().visible);

        let back = KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL);
        editor.key(back, 12);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.md"));
        editor.key(back, 12);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("one.rs"));
        assert_eq!((editor.doc.row, editor.doc.col), (2, 1));

        // Even with forward history, the Tab/legacy Ctrl+I byte changes focus.
        let origin = editor.current_location().unwrap();
        let history = editor.jumps.entries().to_vec();
        let tab = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
        editor.key(tab, 12);
        assert!(editor.tree.as_ref().is_some_and(|tree| tree.focused));
        editor.key(tab, 12);
        assert!(editor.tree.as_ref().is_some_and(|tree| !tree.focused));
        assert_eq!(editor.current_location(), Some(origin));
        assert_eq!(editor.jumps.entries(), history);
        assert!(editor.jumps.can_forward());

        // The unambiguous shortcut still retraces every newer jump.
        let forward = KeyEvent::new(KeyCode::Right, KeyModifiers::ALT);
        editor.key(forward, 12);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.md"));
        editor.key(forward, 12);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("three.rs"));
        assert!(!editor.jumps.can_forward());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn explicit_control_i_remains_forward_jump_with_enhanced_key_reporting() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.row = 2;
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL), 12);
        assert_eq!(editor.active_slot, 0);
        editor.key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::CONTROL), 12);
        assert_eq!(editor.active_slot, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_o_and_alt_right_jump_back_and_forward_across_buffers() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.row = 2;
        editor.doc.col = 1;
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        assert_eq!(editor.active_slot, 1);
        // Exercise the actual keyboard event dispatch.
        editor.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL), 12);
        assert_eq!(editor.active_slot, 0);
        assert_eq!((editor.doc.row, editor.doc.col), (2, 1));

        editor.key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT), 12);
        assert_eq!(editor.active_slot, 1);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.md"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn edit_positions_are_recalled_across_buffers_and_buffer_close() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.row = 2;
        editor.doc.col = 2;
        // Recording happens at the start of each editing command.
        editor.remember();
        editor.doc.insert('A');
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.doc.row = 0;
        editor.doc.col = 3;
        editor.remember();
        editor.doc.insert('B');
        assert_eq!(editor.jumps.changes().len(), 2);
        editor.jump_to_change(true);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.md"));
        editor.jump_to_change(true);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("one.rs"));
        assert_eq!((editor.doc.row, editor.doc.col), (2, 2));

        // Close the now-clean second file, then revisit its edit position.
        editor.switch_buffer(1);
        editor.doc.dirty = false; // simulate file saved
        editor.close_buffer(false);
        assert_eq!(editor.slots.len(), 1);
        editor.jump_to_change(false);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.md"));
        assert_eq!(editor.doc.row, 0);
        // Files reopened after buffer close are loaded from disk; unsaved
        // content is intentionally not persisted by the jumplist.
        assert_eq!(editor.doc.line().iter().collect::<String>(), "# two");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn marks_persist_across_buffer_closes_and_process_restart() {
        let root = temporary_buffer_project();
        let state = root.join("jump_history.json");
        {
            let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
            editor.jumps = JumpManager::from_path(state.clone());
            editor.doc.row = 2;
            editor.doc.col = 1;
            for key in ['m', 'A'] {
                press(&mut editor, KeyCode::Char(key));
            }
            for key in ['m', 'a'] {
                press(&mut editor, KeyCode::Char(key));
            }
            assert!(editor.message.contains("Mark a"));
            editor.open(root.join("two.md").to_string_lossy().into_owned());
            editor.switch_buffer(0);
            editor.close_buffer(false);
            for key in ['`', 'A'] {
                press(&mut editor, KeyCode::Char(key));
            }
            assert_eq!(editor.doc.row, 2);
            assert_eq!(editor.doc.col, 1);
        }

        let mut editor = Editor::new(Document::open(root.join("two.md")).unwrap());
        editor.jumps = JumpManager::from_path(state);
        for key in ['\'', 'A'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert!(editor.doc.path.as_ref().unwrap().ends_with("one.rs"));
        assert_eq!(editor.doc.row, 2);
        assert_eq!(editor.doc.col, 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn closing_clean_buffer_preserves_its_last_jump_position() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.doc.col = 3;
        editor.close_buffer(false);
        assert_eq!(editor.slots.len(), 1);
        assert!(editor.doc.path.as_ref().unwrap().ends_with("one.rs"));
        editor.jump_back();
        assert!(editor.doc.path.as_ref().unwrap().ends_with("two.md"));
        assert_eq!(editor.doc.col, 3);
        assert_eq!(editor.slots.len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn missing_jump_target_does_not_create_a_new_file() {
        // macOS temp paths often contain /var -> /private/var symlinks.
        // Use the canonical root so test fixtures match production
        // path_identity() when storing and comparing jump locations.
        let root = std::fs::canonicalize(temporary_buffer_project()).unwrap();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor
            .jumps
            .remember(Location {
                path: root.join("missing.rs"),
                row: 5,
                col: 0,
            })
            .unwrap();
        editor
            .jumps
            .remember(Location {
                path: root.join("one.rs"),
                row: 0,
                col: 0,
            })
            .unwrap();
        editor.jump_back();
        assert!(editor.message.contains("Jump target missing"));
        assert!(!root.join("missing.rs").exists());
        assert_eq!(editor.slots.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn vim_gg_and_g_semicolon_record_and_navigate_jumps_and_edits() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.row = 2;
        for key in ['g', 'g'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.doc.row, 0);
        editor.jump_back();
        assert_eq!(editor.doc.row, 2);
        editor.doc.row = 1;
        editor.remember();
        editor.doc.row = 2;
        editor.remember();
        for key in ['g', ';'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.doc.row, 2);
        for key in ['g', ';'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.doc.row, 1);
        for key in ['g', ','] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.doc.row, 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unsaved_file_can_be_left_and_restored_with_independent_undo() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        press(&mut editor, KeyCode::Char('j'));
        press(&mut editor, KeyCode::Char('i'));
        press(&mut editor, KeyCode::Char('X'));
        press(&mut editor, KeyCode::Esc);
        editor.scroll_row = 1;
        editor.scroll_col = 3;
        assert!(editor.doc.dirty);
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        assert_eq!(editor.slots.len(), 2);
        assert_eq!(editor.active_slot, 1);
        assert_eq!(editor.dirty_buffers(), 1);
        assert!(!editor.doc.dirty);
        assert_eq!(editor.doc.row, 0);
        press(&mut editor, KeyCode::Char('i'));
        press(&mut editor, KeyCode::Char('Y'));
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.dirty_buffers(), 2);
        editor.open(root.join("one.rs").to_string_lossy().into_owned());
        assert_eq!(editor.slots.len(), 2, "reopening must reuse the buffer");
        assert_eq!(editor.active_slot, 0);
        assert_eq!(editor.scroll_row, 1);
        assert_eq!(editor.scroll_col, 3);
        assert_eq!(editor.doc.row, 1);
        assert!(editor.doc.lines[1]
            .iter()
            .collect::<String>()
            .starts_with('X'));
        editor.undo();
        assert_eq!(editor.doc.lines[1].iter().collect::<String>(), "second");
        editor.switch_buffer(1);
        assert!(editor.doc.lines[0]
            .iter()
            .collect::<String>()
            .starts_with('Y'));
        editor.undo();
        assert_eq!(editor.doc.lines[0].iter().collect::<String>(), "# two");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tree_opens_second_file_without_discarding_modified_first_buffer() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.insert('!');
        let mut tree = TreePlugin::new(editor.lua.clone(), &root).unwrap();
        tree.toggle().unwrap();
        editor.tree = Some(tree);
        // Sorted root: one.rs, two.md.
        editor.tree_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
        editor.tree_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(editor
            .doc
            .path
            .as_ref()
            .is_some_and(|p| p.ends_with("two.md")));
        assert_eq!(editor.slots.len(), 2);
        assert!(editor.slots[0].as_ref().unwrap().doc.dirty);
        assert!(editor.tree.as_ref().is_some_and(|tree| !tree.focused));
        editor.switch_buffer(0);
        assert_eq!(editor.doc.lines[0].first(), Some(&'!'));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn alt_j_and_alt_k_cycle_buffers_without_leader() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.insert('!');
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        assert_eq!(editor.active_slot, 1);
        editor.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::ALT), 12);
        assert_eq!(editor.active_slot, 0);
        assert!(
            editor.doc.dirty,
            "modified buffer must survive direct switching"
        );
        assert_eq!(editor.doc.line().first(), Some(&'!'));

        editor.key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT), 12);
        assert_eq!(editor.active_slot, 1);
        editor.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::CONTROL), 12);
        assert_eq!(editor.active_slot, 0);
        editor.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::CONTROL), 12);
        assert_eq!(editor.active_slot, 1);
        assert_eq!(editor.slots.len(), 2);
        assert_eq!(editor.dirty_buffers(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_p_opens_existing_fuzzy_buffer_picker_and_switches_to_last_file() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.open(root.join("two.md").to_string_lossy().into_owned());

        let ctrl_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
        editor.key(ctrl_p, 12);
        assert!(editor.buffer_picker.is_some());
        assert!(paint(&mut editor).contains("SWITCH BUFFER"));
        // Default selection prefers the previous file for rapid back-and-forth.
        assert_eq!(editor.buffer_picker.as_ref().unwrap().selected, 0);
        editor.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 12);
        assert_eq!(editor.active_slot, 0);
        assert!(editor.buffer_picker.is_none());

        editor.key(ctrl_p, 12);
        assert_eq!(editor.buffer_picker.as_ref().unwrap().selected, 1);
        editor.key(ctrl_p, 12);
        assert!(editor.buffer_picker.is_none(), "Ctrl+P toggles the dialog");

        editor.key(ctrl_p, 12);
        for c in "two".chars() {
            editor.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 12);
        }
        assert_eq!(editor.buffer_picker_view().unwrap().total_matches, 1);
        editor.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 12);
        assert_eq!(editor.active_slot, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_p_works_with_tree_focused_and_does_not_close_it() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.toggle_tree();
        assert!(editor.tree.as_ref().is_some_and(|tree| tree.focused));

        editor.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL), 12);
        assert!(editor.buffer_picker.is_some());
        assert!(paint(&mut editor).contains("SWITCH BUFFER"));
        editor.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), 12);
        assert!(editor.buffer_picker.is_none());
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && tree.focused));
        editor.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::ALT), 12);
        assert_eq!(editor.active_slot, 0);
        assert!(
            editor
                .tree
                .as_ref()
                .is_some_and(|tree| tree.visible && !tree.focused),
            "fast buffer switching should return focus to the editor"
        );
        // Opening the chooser must not re-read or discard files.
        assert_eq!(editor.slots.len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn alt_keys_do_not_switch_buffers_while_inserting_text() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        press(&mut editor, KeyCode::Char('i'));
        editor.key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT), 12);
        editor.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::CONTROL), 12);
        assert_eq!(editor.mode, Mode::Insert);
        assert_eq!(editor.active_slot, 1);
        press(&mut editor, KeyCode::Esc);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn doom_buffer_navigation_and_last_buffer_are_stable() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        assert_eq!(editor.active_slot, 1);
        for key in [' ', 'b', 'p'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.active_slot, 0);
        for key in [' ', 'b', 'l'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.active_slot, 1);
        for key in [' ', 'b', 'n'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.active_slot, 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn buffer_picker_lists_dirty_buffers_and_switches_without_reloading() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.insert('!');
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        for key in [' ', 'b', 'b'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert!(editor.buffer_picker.is_some());
        let popup = paint(&mut editor);
        assert!(popup.contains("SWITCH BUFFER"));
        assert!(popup.contains("one.rs"));
        assert!(popup.contains("two.md"));
        assert!(popup.contains('●'), "dirty buffers are marked");
        for key in ['o', 'n', 'e'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.buffer_picker_view().unwrap().total_matches, 1);
        press(&mut editor, KeyCode::Enter);
        assert!(editor.buffer_picker.is_none());
        assert_eq!(editor.active_slot, 0);
        assert!(editor.doc.dirty);
        assert_eq!(editor.doc.lines[0].first(), Some(&'!'));
        let output = paint(&mut editor);
        assert!(!output.contains("SWITCH BUFFER"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn quit_and_close_protect_all_dirty_buffers() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.doc.insert('!');
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        editor.quit();
        assert!(
            matches!(editor.prompt, Some(Prompt::Quit)),
            "quit must notice an unsaved inactive buffer"
        );
        editor.prompt_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert!(editor.running);
        editor.close_buffer(false);
        assert_eq!(editor.slots.len(), 1);
        assert!(
            editor.doc.dirty,
            "closing clean buffer must restore dirty buffer"
        );
        editor.close_buffer(false);
        assert_eq!(editor.slots.len(), 1, "cannot close an unsaved buffer");
        editor.close_buffer(true);
        assert!(!editor.doc.dirty);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_open_and_duplicate_save_do_not_damage_other_buffers() {
        let root = temporary_buffer_project();
        let mut editor = Editor::new(Document::open(root.join("one.rs")).unwrap());
        editor.open(root.join("two.md").to_string_lossy().into_owned());
        std::fs::write(root.join("broken.bin"), [0xff, 0xfe]).unwrap();
        editor.open(root.join("broken.bin").to_string_lossy().into_owned());
        assert_eq!(editor.active_slot, 1);
        assert_eq!(editor.slots.len(), 2);
        editor.save(Some(root.join("one.rs")), false);
        assert!(
            editor.doc.path.as_ref().unwrap().ends_with("two.md"),
            "save-as cannot overwrite a file already open in another buffer"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn repeated_vertical_navigation_never_shows_cursor_in_line_numbers() {
        let root = temporary_buffer_project();
        let text = (0..120)
            .map(|row| format!("line {row:03}: text wide enough to scroll horizontally\n"))
            .collect::<String>();
        for (cols, rows, sidebar) in [(80, 18, false), (100, 24, true), (18, 8, false)] {
            let mut editor = Editor::new(Document::from_text(&text));
            editor.doc.col = 20;
            if sidebar {
                let mut tree = TreePlugin::new(editor.lua.clone(), &root).unwrap();
                tree.toggle().unwrap();
                tree.leave();
                editor.tree = Some(tree);
            }
            let mut parser = vt100::Parser::new(
                std::num::NonZeroU16::new(rows).unwrap(),
                std::num::NonZeroU16::new(cols).unwrap(),
                0,
            );
            let mut initial = Vec::new();
            editor.draw_at(&mut initial, cols, rows).unwrap();
            parser.process(&initial);
            assert!(!parser.screen().hide_cursor());

            for direction in ['j', 'k'] {
                for step in 0..90 {
                    let mut key = KeyEvent::new(KeyCode::Char(direction), KeyModifiers::NONE);
                    key.kind = KeyEventKind::Repeat;
                    editor.key(key, rows.saturating_sub(2) as usize);
                    let mut frame = Vec::new();
                    editor.draw_at(&mut frame, cols, rows).unwrap();
                    let sidebar_width = tree_sidebar_width(cols as usize, sidebar);
                    let gutter =
                        gutter_width(cols as usize - sidebar_width, editor.doc.lines.len());
                    let text_left = sidebar_width + gutter;
                    // A terminal may render between any two bytes/writes.
                    // Even an incomplete frame must never expose the paint
                    // cursor in the relative line numbers or the sidebar.
                    for byte in &frame {
                        parser.process(std::slice::from_ref(byte));
                        if !parser.screen().hide_cursor() {
                            assert!(parser.screen().cursor_position().1 as usize >= text_left,
                                "visible cursor in gutter during {direction} repeat {step} ({cols}x{rows})");
                        }
                    }
                    assert!(
                        !parser.screen().hide_cursor(),
                        "editing cursor must be restored"
                    );
                    assert_eq!(
                        parser.screen().cursor_position(),
                        (
                            (editor.doc.row - editor.scroll_row) as u16,
                            (text_left + visual_column(&editor.doc.line()[..editor.doc.col])
                                - editor.scroll_col) as u16,
                        )
                    );
                }
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn moving_up_and_down_never_repaints_the_file() {
        let mut editor = Editor::new(Document::from_text(
            "Unique first line\nUnique second line\nUnique third line",
        ));
        let first = paint(&mut editor);
        assert!(first.contains("Unique first line"));
        // Only old and new active rows repaint. Other text stays untouched.
        press(&mut editor, KeyCode::Char('j'));
        let next = paint(&mut editor);
        assert!(next.contains("Unique first line"));
        assert!(next.contains("Unique second line"));
        assert!(!next.contains("Unique third line"));
        assert!(!next.contains("\x1b[2J"));
        assert!(!next.contains("\x1b[0J"));
        assert!(next.contains("Ln 2"));
        press(&mut editor, KeyCode::Char('k'));
        let previous = paint(&mut editor);
        assert!(!previous.contains("Unique third line"));
        assert!(previous.contains("Ln 1"));
    }

    #[test]
    fn inserting_changes_only_the_edited_row() {
        let mut editor = Editor::new(Document::from_text("first row\nsecond row\nthird row"));
        // With syntax disabled, changing one line must not touch other lines.
        // With syntax enabled, following lines may need a reparse because
        // multi-line string/comment contexts can change.
        editor.syntax.set_enabled(false);
        paint(&mut editor);
        press(&mut editor, KeyCode::Char('j'));
        paint(&mut editor);
        press(&mut editor, KeyCode::Char('i'));
        paint(&mut editor);
        press(&mut editor, KeyCode::Char('X'));
        let output = paint(&mut editor);
        assert!(output.contains("Xsecond row"));
        assert!(!output.contains("first row"));
        assert!(!output.contains("third row"));
        assert!(!output.contains("\x1b[2J"));
    }

    #[test]
    fn scrolling_and_resize_refresh_visible_content() {
        let mut editor = Editor::new(Document::from_text(
            &(0..30)
                .map(|i| format!("row number {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ));
        paint(&mut editor);
        for _ in 0..20 {
            press(&mut editor, KeyCode::Char('j'));
        }
        let scrolled = paint(&mut editor);
        assert!(scrolled.contains("row number"));
        assert!(!scrolled.contains("\x1b[2J"));
        let mut resized = Vec::new();
        editor.draw_at(&mut resized, 60, 10).unwrap();
        assert!(String::from_utf8(resized).unwrap().contains("\x1b[2J"));
    }

    #[test]
    fn turning_highlighting_off_forces_repaint() {
        let mut editor = Editor::new(Document::from_text("# A heading"));
        editor.doc.path = Some(PathBuf::from("README.md"));
        paint(&mut editor);
        editor.command("syntax off");
        let repainted = paint(&mut editor);
        assert!(repainted.contains("# A heading"));
        assert!(!repainted.contains("\x1b[2J"));
    }

    #[test]
    fn tree_layout_preserves_text_width() {
        assert_eq!(tree_sidebar_width(80, false), 0);
        assert_eq!(tree_sidebar_width(80, true), 26);
        assert_eq!(tree_sidebar_width(40, true), 0);
        assert!(tree_sidebar_width(120, true) + gutter_width(86, 100) < 120);
    }

    #[test]
    fn relative_numbers_keep_absolute_cursor_position() {
        assert_eq!(gutter_width(80, 12_000), 7);
        assert_eq!(gutter_number(42, 42, 12_000, 7), "   43  ");
        assert_eq!(gutter_number(38, 42, 12_000, 7), "    4  ");
        assert_eq!(gutter_number(52, 42, 12_000, 7), "   10  ");
        assert_eq!(gutter_number(12_000, 42, 12_000, 7), "       ");
    }

    #[test]
    fn relative_numbers_and_highlight_are_visible_by_default() {
        let mut editor = Editor::new(Document::from_text("alpha\nbeta\ngamma"));
        let first = paint(&mut editor);
        assert!(first.contains("\x1b[48;2;49;50;57m"));
        assert!(first.contains(" 1  "));
        press(&mut editor, KeyCode::Char('j'));
        let next = paint(&mut editor);
        assert!(next.contains("beta"));
        assert!(next.contains("alpha"));
        assert!(!next.contains("gamma"));
        assert!(!next.contains("\x1b[2J"));
        assert!(next.contains(" 2  "));
    }

    fn scrolling_editor() -> Editor {
        let text = (0..100)
            .map(|row| format!("  line {row:03} with enough columns"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut doc = Document::from_text(&text);
        doc.path = Some(PathBuf::from("navigation-fixture.txt"));
        doc.row = 23;
        doc.col = 6;
        let mut editor = Editor::new(doc);
        editor.scroll_row = 20;
        editor
    }

    #[test]
    fn numeric_command_jumps_through_prompt_and_preserves_jump_origin() {
        let mut editor = scrolling_editor();
        paint(&mut editor);
        press(&mut editor, KeyCode::Char(':'));
        for ch in "52".chars() {
            press(&mut editor, KeyCode::Char(ch));
        }
        press(&mut editor, KeyCode::Enter);
        assert!(editor.prompt.is_none());
        assert_eq!((editor.doc.row, editor.doc.col), (51, 2));
        assert!(editor.doc.row >= editor.scroll_row && editor.doc.row < editor.scroll_row + 16);
        editor.jump_back();
        assert_eq!((editor.doc.row, editor.doc.col), (23, 6));
        editor.jump_forward();
        assert_eq!((editor.doc.row, editor.doc.col), (51, 2));
        assert!(!editor.doc.dirty);
        assert_eq!(editor.doc.revision, 0);
        assert!(editor.doc.history.undo.is_empty() && editor.doc.history.redo.is_empty());
    }

    #[test]
    fn numeric_commands_clamp_bounds_and_work_without_a_filename() {
        let mut editor = Editor::new(Document::from_text("  first\n\tsecond\n  last"));
        editor.command("  0002  ");
        assert_eq!((editor.doc.row, editor.doc.col), (1, 1));
        editor.command("0");
        assert_eq!((editor.doc.row, editor.doc.col), (0, 2));
        editor.command(&"9".repeat(400));
        assert_eq!((editor.doc.row, editor.doc.col), (2, 2));
        for command in ["12x", "-1", "", "12 34"] {
            editor.command(command);
            assert_eq!((editor.doc.row, editor.doc.col), (2, 2));
        }
        assert!(!editor.doc.dirty);
        let mut empty = Editor::new(Document::empty());
        empty.command("9999999999999999999999999999999999");
        assert_eq!((empty.doc.row, empty.doc.col), (0, 0));
    }

    #[test]
    fn fast_scroll_keys_move_viewport_and_cursor_together() {
        for (code, modifiers, down, amount) in [
            (KeyCode::Char('d'), KeyModifiers::CONTROL, true, 5),
            (KeyCode::Char('u'), KeyModifiers::CONTROL, false, 5),
            (KeyCode::Char('f'), KeyModifiers::CONTROL, true, 8),
            (KeyCode::Char('b'), KeyModifiers::CONTROL, false, 8),
            (KeyCode::PageDown, KeyModifiers::NONE, true, 8),
            (KeyCode::PageUp, KeyModifiers::NONE, false, 8),
            (KeyCode::Char('v'), KeyModifiers::CONTROL, true, 8),
            (KeyCode::Char('v'), KeyModifiers::ALT, false, 8),
        ] {
            let mut editor = scrolling_editor();
            editor.key(KeyEvent::new(code, modifiers), 10);
            let expected_row = if down { 23 + amount } else { 23 - amount };
            let expected_top = if down { 20 + amount } else { 20 - amount };
            assert_eq!(
                (editor.doc.row, editor.scroll_row, editor.doc.col),
                (expected_row, expected_top, 6)
            );
            editor.jump_back();
            assert_eq!((editor.doc.row, editor.doc.col), (23, 6));
            assert_eq!(editor.doc.revision, 0);
            assert!(!editor.doc.dirty);
            assert!(editor.doc.history.undo.is_empty());
        }
    }

    #[test]
    fn scroll_counts_are_consumed_and_full_pages_saturate_safely() {
        let mut editor = scrolling_editor();
        press(&mut editor, KeyCode::Char('3'));
        editor.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL), 10);
        assert_eq!((editor.doc.row, editor.scroll_row), (47, 44));
        assert!(editor.count.is_none());
        press(&mut editor, KeyCode::Char('j'));
        assert_eq!(editor.doc.row, 48);
        press(&mut editor, KeyCode::Char('3'));
        editor.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL), 10);
        assert_eq!(editor.doc.row, 51);
        editor.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL), 10);
        assert_eq!(editor.doc.row, 56, "half-page count applies to one command");
        for _ in 0..40 {
            press(&mut editor, KeyCode::Char('9'));
        }
        editor.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE), 10);
        assert_eq!((editor.doc.row, editor.scroll_row), (99, 90));
        assert!(editor.count.is_none());
        let history = editor.jumps.entries().len();
        editor.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL), 10);
        assert_eq!(
            editor.jumps.entries().len(),
            history,
            "no jump for a no-op at EOF"
        );
    }

    #[test]
    fn paging_clamps_column_only_at_destination_and_keeps_selection() {
        let mut editor = scrolling_editor();
        for line in &mut editor.doc.lines[24..31] {
            line.clear();
        }
        editor.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL), 10);
        assert_eq!((editor.doc.row, editor.doc.col), (31, 6));
        editor.doc.lines[39] = "hi".chars().collect();
        editor.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE), 10);
        assert_eq!((editor.doc.row, editor.doc.col), (39, 2));
        editor.enter_visual(Mode::Visual, 1);
        let anchor = editor.visual_anchor;
        editor.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL), 10);
        assert_eq!(editor.mode, Mode::Visual);
        assert_eq!(editor.visual_anchor, anchor);
        let selected = editor.selection.unwrap();
        assert_eq!(selected.start.row, 39);
        assert_eq!(selected.end.row, 44);
        assert!(!editor.doc.dirty);
    }

    #[test]
    fn paging_handles_tiny_viewports_and_single_line_documents() {
        for height in [0, 1, 2, 10, 200] {
            let mut editor = scrolling_editor();
            editor.count = Some(usize::MAX);
            editor.key(
                KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL),
                height,
            );
            assert_eq!(editor.doc.row, 99);
            assert!(editor.scroll_row <= editor.doc.lines.len().saturating_sub(height.max(1)));
            editor.count = Some(usize::MAX);
            editor.key(
                KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL),
                height,
            );
            assert_eq!((editor.doc.row, editor.scroll_row), (0, 0));
            let history = editor.jumps.entries().len();
            editor.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE), height);
            assert_eq!(editor.jumps.entries().len(), history);
            let mut empty = Editor::new(Document::empty());
            empty.key(
                KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
                height,
            );
            empty.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE), height);
            assert_eq!((empty.doc.row, empty.doc.col, empty.scroll_row), (0, 0, 0));
        }
    }

    #[test]
    fn scrolling_respects_prompt_picker_tree_and_insert_mode() {
        let mut editor = scrolling_editor();
        editor.prompt = Some(Prompt::Command("52".into()));
        editor.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL), 10);
        assert!(matches!(&editor.prompt, Some(Prompt::Command(value)) if value == "52"));
        assert_eq!(editor.doc.row, 23);
        editor.prompt = None;
        editor.open_buffer_picker();
        editor.pasted("query");
        editor.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL), 10);
        assert!(editor.buffer_picker.as_ref().unwrap().query.is_empty());
        assert_eq!(editor.doc.row, 23);
        editor.buffer_picker = None;
        let root = temporary_buffer_project();
        let mut tree = TreePlugin::new(editor.lua.clone(), &root).unwrap();
        tree.toggle().unwrap();
        tree.on_key("/").unwrap();
        tree.paste_query("query").unwrap();
        editor.tree = Some(tree);
        editor.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL), 10);
        assert!(editor
            .tree
            .as_ref()
            .unwrap()
            .view(10)
            .unwrap()
            .finder
            .unwrap()
            .query
            .is_empty());
        assert_eq!(editor.doc.row, 23);
        editor.tree = None;
        editor.begin_insert();
        editor.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL), 10);
        assert_eq!(
            editor.doc.row, 23,
            "insert controls must not become normal-mode motions"
        );
        editor.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE), 10);
        assert_eq!(
            (editor.mode, editor.doc.row, editor.scroll_row),
            (Mode::Insert, 31, 28)
        );
        assert!(!editor.doc.dirty);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn counted_vertical_jumps_work_on_large_files() {
        let mut editor = Editor::new(Document::from_text(
            &(0..500)
                .map(|i| format!("row {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ));
        for c in "125j".chars() {
            press(&mut editor, KeyCode::Char(c));
        }
        assert_eq!(editor.doc.row, 125);
        for c in "40k".chars() {
            press(&mut editor, KeyCode::Char(c));
        }
        assert_eq!(editor.doc.row, 85);
        for c in "420G".chars() {
            press(&mut editor, KeyCode::Char(c));
        }
        assert_eq!(editor.doc.row, 419);
        for c in "17gg".chars() {
            press(&mut editor, KeyCode::Char(c));
        }
        assert_eq!(editor.doc.row, 16);
        press(&mut editor, KeyCode::Char('G'));
        assert_eq!(editor.doc.row, 499);
        for c in "gg".chars() {
            press(&mut editor, KeyCode::Char(c));
        }
        assert_eq!(editor.doc.row, 0);
    }

    #[test]
    fn narrow_terminal_keeps_space_for_text() {
        assert_eq!(gutter_width(4, 2_000_000), 0);
        assert!(gutter_width(9, 2_000_000) < 9);
        let mut editor = Editor::new(Document::from_text("hello\nworld"));
        let mut output = Vec::new();
        editor.draw_at(&mut output, 4, 5).unwrap();
        assert!(String::from_utf8(output).unwrap().contains("hell"));
    }

    #[test]
    fn horizontal_movement_does_not_repaint_other_rows() {
        let mut editor = Editor::new(Document::from_text("abcdef\nsecond\nthird"));
        paint(&mut editor);
        press(&mut editor, KeyCode::Char('l'));
        let output = paint(&mut editor);
        assert!(!output.contains("abcdef"));
        assert!(!output.contains("second"));
        assert!(!output.contains("\x1b[2J"));
    }

    #[test]
    fn ctrl_n_toggles_tree_regardless_of_focus() {
        let mut editor = Editor::new(Document::from_text("editor text"));
        let press_ctrl_n = |editor: &mut Editor| {
            editor.key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL), 10);
        };

        // From the editor: open the tree and focus it.
        press_ctrl_n(&mut editor);
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && tree.focused));

        // From the focused tree: Ctrl+N must close it (regression).
        press_ctrl_n(&mut editor);
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| !tree.visible && !tree.focused));

        // Re-open the tree and enter the fuzzy finder.
        press_ctrl_n(&mut editor);
        editor.tree_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        assert!(editor
            .tree
            .as_ref()
            .unwrap()
            .view(10)
            .unwrap()
            .finder
            .is_some());

        // Ctrl+N remains the global toggle even while searching.
        press_ctrl_n(&mut editor);
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| !tree.visible && !tree.focused));

        // Reopening returns to the tree, not to the stale search prompt.
        press_ctrl_n(&mut editor);
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && tree.focused));
        assert!(editor
            .tree
            .as_ref()
            .unwrap()
            .view(10)
            .unwrap()
            .finder
            .is_none());
        assert_eq!(editor.doc.line().iter().collect::<String>(), "editor text");
    }

    #[test]
    fn overlay_is_repainted_after_sidebar_redraw_during_fuzzy_search() {
        let mut editor = Editor::new(Document::from_text(
            &vec!["SOME-EDITOR-CONTENT"; 60].join("\n"),
        ));
        let mut tree =
            TreePlugin::new(editor.lua.clone(), &std::env::current_dir().unwrap()).unwrap();
        tree.toggle().unwrap();
        editor.tree = Some(tree);

        // Use a 120-column terminal where the centered dialog intersects
        // both the sidebar and the editor (the reported macOS layout).
        let draw = |editor: &mut Editor| {
            let mut output = Vec::new();
            editor.draw_at(&mut output, 120, 40).unwrap();
            String::from_utf8(output).unwrap()
        };
        draw(&mut editor);
        press(&mut editor, KeyCode::Char('/'));
        assert!(draw(&mut editor).contains("FIND FILES"));

        let popup = editor.popups.finder_rect(120, 38).unwrap();
        let overlap_y = popup.y as usize;
        assert!((popup.x as usize) < tree_sidebar_width(120, true));

        // Simulate the tree re-rendering a row on the popup's title.
        // Previously this overwrote the left edge of the title, while
        // the popup cache incorrectly skipped repainting that row.
        editor.screen.sidebar_lines[overlap_y] = None;
        press(&mut editor, KeyCode::Char('p'));
        let frame = draw(&mut editor);
        assert!(
            frame.contains("FIND FILES"),
            "unchanged popup header must be repainted after tree overlap"
        );
        assert!(
            frame.contains("  > p"),
            "search input must remain intact when the tree repaints"
        );

        // Simulate an underlying editor repaint on the popup header too.
        editor.screen.lines[overlap_y] = None;
        let frame = draw(&mut editor);
        assert!(
            frame.contains("FIND FILES"),
            "popup border must survive redraws from the editor pane"
        );
        assert!(!frame.contains("\x1b[2J"), "no fullscreen clear needed");
    }

    #[test]
    fn focused_tree_slash_opens_visible_fuzzy_dialog_and_opens_file() {
        let temp = std::env::temp_dir().join(format!(
            "vimacs-finder-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(temp.join("src")).unwrap();
        std::fs::write(temp.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(temp.join("README.md"), "# Example").unwrap();

        let mut editor = Editor::new(Document::empty());
        let mut tree = TreePlugin::new(editor.lua.clone(), &temp).unwrap();
        tree.toggle().unwrap();
        editor.tree = Some(tree);
        let initial = paint(&mut editor);
        assert!(initial.contains("FILES"));

        press(&mut editor, KeyCode::Char('/'));
        let opened = paint(&mut editor);
        assert!(opened.contains("FIND FILES"), "finder must visibly open");
        assert!(
            opened.contains("README.md"),
            "unfiltered project files must be listed"
        );
        assert!(
            !opened.contains("\x1b[2J"),
            "search must not erase entire screen"
        );

        // Live fuzzy search should narrow to the nested file.
        for key in "mainrs".chars() {
            press(&mut editor, KeyCode::Char(key));
        }
        let matches = paint(&mut editor);
        assert!(matches.contains("src/main.rs"));
        assert!(matches.contains("mainrs"));
        press(&mut editor, KeyCode::Enter);
        assert_eq!(
            editor.doc.path.as_deref(),
            Some(temp.join("src/main.rs").as_path())
        );
        assert!(editor.tree.as_ref().is_some_and(|tree| !tree.focused));
        let restored = paint(&mut editor);
        assert!(!restored.contains("FIND FILES"));
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn fuzzy_search_esc_closes_only_popup_not_the_tree() {
        let mut editor = Editor::new(Document::from_text(
            &vec!["EDITOR_CONTENT_STAYS_VISIBLE"; 30].join("\n"),
        ));
        let mut tree =
            TreePlugin::new(editor.lua.clone(), &std::env::current_dir().unwrap()).unwrap();
        tree.toggle().unwrap();
        editor.tree = Some(tree);
        paint(&mut editor);
        press(&mut editor, KeyCode::Char('f'));
        assert!(paint(&mut editor).contains("FIND FILES"));
        press(&mut editor, KeyCode::Esc);
        let restored = paint(&mut editor);
        assert!(!restored.contains("FIND FILES"));
        assert!(restored.contains("EDITOR_CONTENT_STAYS_VISIBLE"));
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && tree.focused));
        assert!(!restored.contains("\x1b[2J"));
    }

    #[test]
    fn opening_tree_keeps_editor_buffer_and_renders_sidebar() {
        let mut editor = Editor::new(Document::from_text("UNCHANGED-EDITOR-CONTENT"));
        editor.toggle_tree();
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && tree.focused));
        let mut output = Vec::new();
        editor.draw_at(&mut output, 90, 18).unwrap();
        let first = String::from_utf8(output).unwrap();
        assert!(first.contains("FILES"));
        assert!(first.contains("UNCHANGED-EDITOR-CONTENT"));
        let mut output = Vec::new();
        editor.draw_at(&mut output, 90, 18).unwrap();
        // No unnecessary repaint of the sidebar or editor content.
        let second = String::from_utf8(output).unwrap();
        assert!(!second.contains("UNCHANGED-EDITOR-CONTENT"));
        editor.tree_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && !tree.focused));
        editor.toggle_tree();
        assert!(editor.tree.as_ref().is_some_and(|tree| !tree.visible));
        assert_eq!(
            editor.doc.line().iter().collect::<String>(),
            "UNCHANGED-EDITOR-CONTENT"
        );
    }

    #[test]
    fn visual_function_selection_and_yank() {
        let mut doc = Document::from_text(
            "pub fn from_text(text: &str) -> Self {\n  let v = { 42 };\n  Self { v }\n}\n",
        );
        doc.path = Some(PathBuf::from("src/document.rs"));
        doc.row = 1;
        doc.col = 5;
        let mut editor = Editor::new(doc);
        for key in ['v', 'a', 'f'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.mode, Mode::Visual);
        let selected = editor.selection.unwrap();
        assert_eq!(selected.start, Position { row: 0, col: 0 });
        assert_eq!(selected.end, Position { row: 3, col: 1 });
        let output = paint(&mut editor);
        assert!(output.contains("\x1b[48;2;83;69;111m"));
        press(&mut editor, KeyCode::Char('y'));
        assert_eq!(editor.mode, Mode::Normal);
        assert!(editor.selection.is_none());
        match editor.register.as_ref().unwrap() {
            Register::Text(text) => assert!(text.starts_with("pub fn from_text")),
            _ => panic!("expected selected function in register"),
        }
        assert_eq!(editor.doc.lines.len(), 5);
    }

    #[test]
    fn doom_function_shortcut_delete_is_undoable() {
        let mut doc = Document::from_text("fn f() {\n  println!(\"hi\");\n}\nfn g() {}\n");
        doc.path = Some(PathBuf::from("src/lib.rs"));
        doc.row = 1;
        let mut editor = Editor::new(doc);
        for key in [' ', 'v', 'f'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.mode, Mode::Visual);
        press(&mut editor, KeyCode::Char('d'));
        assert_eq!(editor.mode, Mode::Normal);
        assert!(editor.doc.lines[0].is_empty());
        assert!(editor.doc.lines[1]
            .iter()
            .collect::<String>()
            .contains("fn g"));
        press(&mut editor, KeyCode::Char('u'));
        assert!(editor.doc.lines[0]
            .iter()
            .collect::<String>()
            .starts_with("fn f"));
    }

    fn press_chars(editor: &mut Editor, chars: &str) {
        for c in chars.chars() {
            press(editor, KeyCode::Char(c));
        }
    }

    #[test]
    fn command_suggestions_and_bundled_plugins() {
        let mut editor = Editor::new(Document::from_text(""));
        press_chars(&mut editor, ":");
        assert!(paint(&mut editor).contains("plugins"));
        press_chars(&mut editor, "plu");
        press(&mut editor, KeyCode::Tab);
        assert!(matches!(&editor.prompt, Some(Prompt::Command(value)) if value=="plugins"));
        press(&mut editor, KeyCode::Enter);
        let view = editor.plugin_view(90).unwrap();
        assert_eq!(
            view.matches
                .iter()
                .filter(|s| s.contains("bundled"))
                .count(),
            6
        );
        press_chars(&mut editor, "mason");
        press(&mut editor, KeyCode::Enter);
        assert!(editor.plugin_picker.is_none() && editor.mason_picker.is_some());
    }

    #[test]
    fn command_selection_is_explicit_and_tracks_lua() {
        let mut editor = Editor::new(Document::from_text(""));
        editor.command(
            "lua vimacs.commands.add('zzexample', function() vimacs.message('custom ok') end)",
        );
        press_chars(&mut editor, ":zz");
        press(&mut editor, KeyCode::Enter);
        assert!(editor.message.contains("Unknown command"));
        press_chars(&mut editor, ":zz");
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Enter);
        assert_eq!(editor.message, "custom ok");
        press_chars(&mut editor, ":md images k");
        press(&mut editor, KeyCode::Tab);
        assert!(matches!(&editor.prompt, Some(Prompt::Command(value)) if value=="md images kitty"));
    }

    #[test]
    fn visual_move_counts_reselects_and_keeps_clipboard_and_crlf() {
        let mut editor = Editor::new(Document::from_text("old\r\n  β\r\n\r\nc\r\nd\r\n"));
        press_chars(&mut editor, "yyjVj2J");
        assert_eq!(editor.doc.lsp_text(), "old\r\nc\r\nd\r\n  β\r\n\r\n");
        assert_eq!(editor.mode, Mode::VisualLine);
        assert_eq!(editor.selection.unwrap().start.row, 3);
        assert_eq!(editor.doc.row, 4);
        press_chars(&mut editor, "J");
        assert_eq!(editor.doc.history.undo.len(), 1);
        press_chars(&mut editor, "K");
        assert_eq!(editor.doc.lsp_text(), "old\r\nc\r\n  β\r\n\r\nd\r\n");
        assert_eq!(editor.clipboard.read().unwrap(), "old\n");
        press(&mut editor, KeyCode::Esc);
        press_chars(&mut editor, "uu");
        assert_eq!(editor.doc.lsp_text(), "old\r\n  β\r\n\r\nc\r\nd\r\n");
        editor.redo();
        assert_eq!(editor.doc.lsp_text(), "old\r\nc\r\nd\r\n  β\r\n\r\n");
    }

    #[test]
    fn visual_move_preserves_reverse_character_selection_and_edges() {
        let mut e = Editor::new(Document::from_text("aa\nbb\ncc\ndd"));
        press_chars(&mut e, "VK");
        assert!(!e.doc.dirty);
        press(&mut e, KeyCode::Esc);
        press_chars(&mut e, "jjlvk");
        e.key(KeyEvent::new(KeyCode::Char('K'), KeyModifiers::SHIFT), 10);
        assert_eq!(e.doc.lsp_text(), "bb\ncc\naa\ndd");
        assert_eq!((e.doc.row, e.doc.col), (0, 1));
        assert_eq!(e.mode, Mode::Visual);
        assert_eq!(e.visual_anchor.unwrap(), Position { row: 1, col: 1 });
        press_chars(&mut e, "99J");
        assert_eq!(e.doc.lsp_text(), "aa\ndd\nbb\ncc");
        assert_eq!((e.doc.row, e.doc.col), (2, 1));
        assert_eq!(e.doc.history.undo.len(), 2);
    }

    #[test]
    fn visual_move_through_terminating_newline() {
        let mut e = Editor::new(Document::from_text("aa\nbb\ncc\n"));
        press_chars(&mut e, "jVGK");
        assert_eq!(e.doc.lsp_text(), "bb\ncc\naa\n");
        assert_eq!(e.selection.unwrap().end.row, 1);
        press_chars(&mut e, "J");
        assert_eq!(e.doc.lsp_text(), "aa\nbb\ncc\n");
    }

    #[test]
    fn markdown_preview_tracks_typing_and_undo_without_creating_a_buffer() {
        let mut e = Editor::new(Document::from_text("# Test\n\n**bold**"));
        let mut terminal = vt100::Parser::new(18.try_into().unwrap(), 80.try_into().unwrap(), 0);
        let mut frame = |e: &mut Editor| {
            terminal.process(paint(e).as_bytes());
            terminal.screen().contents()
        };
        e.command("leader ,");
        press_chars(&mut e, ",mp");
        let s = frame(&mut e);
        assert!(s.contains("▎ Test"), "{s}");
        assert!(s.contains("│ bold"));
        assert!(!e.doc.dirty);
        assert_eq!(e.windows.len(), 1);
        assert_eq!(e.slots.len(), 1);
        press_chars(&mut e, "A!");
        assert!(frame(&mut e).contains("▎ Test!"));
        press(&mut e, KeyCode::F(5));
        assert_eq!(e.mode, Mode::Insert);
        assert!(!frame(&mut e).contains("Markdown · LIVE"));
        press(&mut e, KeyCode::F(5));
        press(&mut e, KeyCode::Esc);
        press_chars(&mut e, "u");
        assert!(!frame(&mut e).contains("Test!"));
        e.open_buffer_picker();
        frame(&mut e);
        e.buffer_picker = None;
        assert!(frame(&mut e).contains("│ bold"));
        e.open("other.txt".into());
        assert!(!frame(&mut e).contains("Markdown · LIVE"));
        e.switch_buffer(0);
        assert!(frame(&mut e).contains("Markdown · LIVE"));
        e.command("md off");
        assert_eq!(frame(&mut e).matches("Test").count(), 1);
    }

    #[test]
    fn markdown_preview_scrolls_below_source_and_recovers_after_resize() {
        let md = (0..60)
            .map(|i| format!("# Topic {i}\n"))
            .collect::<String>();
        let mut e = Editor::new(Document::from_text(&md));
        e.command("markdown on");
        let frame = |e: &mut Editor, cols: u16, rows: u16| {
            let mut parser =
                vt100::Parser::new(rows.try_into().unwrap(), cols.try_into().unwrap(), 0);
            let mut bytes = vec![];
            e.draw_at(&mut bytes, cols, rows).unwrap();
            parser.process(&bytes);
            parser.screen().contents()
        };
        let narrow = frame(&mut e, 48, 23);
        assert!(
            narrow.lines().nth(11).unwrap().contains("▎ Topic 0"),
            "{narrow}"
        );
        e.key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT), 10);
        let mut scroll = vec![];
        e.draw_at(&mut scroll, 48, 23).unwrap();
        assert!(String::from_utf8(scroll).unwrap().contains("Topic 3"));
        assert_eq!(e.doc.row, 0);
        assert!(!frame(&mut e, 30, 7).contains("Markdown · LIVE"));
        press_chars(&mut e, "42G");
        assert!(frame(&mut e, 100, 23).contains("▎ Topic 41"));
        e.command("vs");
        let split = frame(&mut e, 101, 24);
        assert_eq!(split.matches("Markdown · LIVE").count(), 1, "{split}");
        assert!(split.contains("W1") && split.contains("W2"));
    }

    #[test]
    fn visual_line_shift_v_yanks_whole_rows_and_pastes_after_cursor() {
        let mut editor = Editor::new(Document::from_text("alpha\n\n世界\nlast"));
        editor.doc.col = 3;
        editor.key(KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT), 10);
        assert_eq!(editor.mode, Mode::VisualLine);
        press_chars(&mut editor, "2jy");
        assert_eq!(editor.mode, Mode::Normal);
        assert_eq!(editor.clipboard.read().unwrap(), "alpha\n\n世界\n");
        assert_eq!(editor.doc.row, 0);
        assert!(!editor.doc.dirty);
        press_chars(&mut editor, "Gp");
        assert_eq!(editor.doc.lsp_text(), "alpha\n\n世界\nlast\nalpha\n\n世界");
        assert_eq!((editor.doc.row, editor.doc.col), (4, 0));
        press_chars(&mut editor, "u");
        assert_eq!(editor.doc.lsp_text(), "alpha\n\n世界\nlast");
        assert!(editor.doc.history.undo.is_empty());
    }

    #[test]
    fn visual_line_move_block_above_another_line() {
        let mut editor = Editor::new(Document::from_text("a\nb\nc\nd"));
        press_chars(&mut editor, "jVjdggP");
        assert_eq!(editor.doc.lsp_text(), "b\nc\na\nd");
        assert_eq!((editor.doc.row, editor.doc.col), (0, 0));
        press_chars(&mut editor, "uu");
        assert_eq!(editor.doc.lsp_text(), "a\nb\nc\nd");
    }

    #[test]
    fn visual_line_backward_delete_last_and_all_rows() {
        let mut editor = Editor::new(Document::from_text("a\r\nb\r\nc"));
        press_chars(&mut editor, "GVkd");
        assert_eq!(editor.clipboard.read().unwrap(), "b\nc\n");
        assert_eq!(editor.doc.lsp_text(), "a");
        assert_eq!(editor.doc.row, 0);
        press_chars(&mut editor, "u");
        assert_eq!(editor.doc.lsp_text(), "a\r\nb\r\nc");
        press_chars(&mut editor, "GVggd");
        assert_eq!(editor.doc.lsp_text(), "");
        assert_eq!(editor.doc.lines.len(), 1);
        assert_eq!((editor.doc.row, editor.doc.col), (0, 0));
        press_chars(&mut editor, "u");
        assert_eq!(editor.doc.lsp_text(), "a\r\nb\r\nc");
    }

    #[test]
    fn visual_line_blank_row_is_an_editable_selection() {
        let mut editor = Editor::new(Document::from_text("a\n\nb"));
        press_chars(&mut editor, "jVd");
        assert_eq!(editor.doc.lsp_text(), "a\nb");
        assert_eq!(editor.clipboard.read().unwrap(), "\n");
        press_chars(&mut editor, "kp");
        assert_eq!(editor.doc.lsp_text(), "a\n\nb");
    }

    #[test]
    fn visual_line_change_is_one_undo_group() {
        let mut editor = Editor::new(Document::from_text("a\nb\nc\nd"));
        press_chars(&mut editor, "j2VcNEW");
        assert_eq!(editor.mode, Mode::Insert);
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.doc.lsp_text(), "a\nNEW\nd");
        assert_eq!(editor.clipboard.read().unwrap(), "b\nc\n");
        press_chars(&mut editor, "u");
        assert_eq!(editor.doc.lsp_text(), "a\nb\nc\nd");
        editor.redo();
        assert_eq!(editor.doc.lsp_text(), "a\nNEW\nd");
    }

    #[test]
    fn visual_line_paste_replaces_rows_and_preserves_surrounding_text() {
        let mut editor = Editor::new(Document::from_text("a\nb\nc\nd"));
        editor.clipboard.write("x\r\n\r\ny\r\n").unwrap();
        press_chars(&mut editor, "jVjp");
        assert_eq!(editor.doc.lsp_text(), "a\nx\n\ny\nd");
        press_chars(&mut editor, "uggjVG");
        editor.pasted("hello\nworld");
        assert_eq!(editor.doc.lsp_text(), "a\nhello\nworld");
        press_chars(&mut editor, "uggVjyGVp");
        assert_eq!(editor.doc.lsp_text(), "a\nb\nc\na\nb");
    }

    #[test]
    fn visual_line_switch_modes_swap_ends_and_cancel() {
        let mut editor = Editor::new(Document::from_text("abc\ndef\nghi"));
        press_chars(&mut editor, "lvjV");
        assert_eq!(editor.selection.unwrap().start, Position { row: 0, col: 0 });
        press_chars(&mut editor, "ov");
        assert_eq!(editor.mode, Mode::Visual);
        assert_eq!((editor.doc.row, editor.doc.col), (0, 1));
        assert_eq!(
            editor.doc.text_in_range(editor.selection.unwrap()),
            "bc\nde"
        );
        press_chars(&mut editor, "VV");
        assert_eq!(editor.mode, Mode::Normal);
        assert!(editor.visual_anchor.is_none());
        press_chars(&mut editor, "V99G");
        assert_eq!(editor.selection.unwrap().end.row, 2);
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.mode, Mode::Normal);
        assert!(editor.selection.is_none());
        assert!(!editor.doc.dirty);
    }

    #[test]
    fn visual_line_highlights_empty_rows_and_clears_their_tails() {
        let mut editor = Editor::new(Document::from_text("abc\n\ndef"));
        let mut vt = vt100::Parser::new(18.try_into().unwrap(), 80.try_into().unwrap(), 0);
        press_chars(&mut editor, "Vj");
        vt.process(paint(&mut editor).as_bytes());
        assert!(vt.screen().contents().contains("VISUAL LINE · 2"));
        let bg = vt100::Color::Rgb(83, 69, 111);
        let first = vt.screen().cursor_position().0 - 1;
        for row in first..=first + 1 {
            assert_eq!(vt.screen().cell(row, 78).unwrap().bgcolor(), bg);
        }
        assert_ne!(vt.screen().cell(first + 2, 78).unwrap().bgcolor(), bg);
        press_chars(&mut editor, "v");
        vt.process(paint(&mut editor).as_bytes());
        for row in first..=first + 1 {
            assert_ne!(vt.screen().cell(row, 78).unwrap().bgcolor(), bg);
        }
    }

    #[test]
    fn visual_line_function_object_removes_entire_function_rows() {
        let mut doc = Document::from_text("fn f() {\n    foo();\n}\nfn g() {}");
        doc.path = Some(PathBuf::from("src/lib.rs"));
        doc.row = 1;
        let mut editor = Editor::new(doc);
        press_chars(&mut editor, "Vafd");
        assert_eq!(editor.doc.lsp_text(), "fn g() {}");
        assert_eq!(
            editor.clipboard.read().unwrap(),
            "fn f() {\n    foo();\n}\n"
        );
    }

    #[test]
    fn visual_manual_motions_and_escape() {
        let mut editor = Editor::new(Document::from_text("abcd\nsecond\nthird"));
        press(&mut editor, KeyCode::Char('v'));
        press(&mut editor, KeyCode::Char('l'));
        let range = editor.selection.unwrap();
        assert_eq!(range.columns(0, 4), Some((0, 2)));
        paint(&mut editor);
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.mode, Mode::Normal);
        let output = paint(&mut editor);
        assert!(output.contains("abcd"));
        assert!(!output.contains("\x1b[2J"));
    }

    #[test]
    fn modal_editing() {
        let mut editor = Editor::new(Document::from_text("abc"));
        press(&mut editor, KeyCode::Char('i'));
        assert_eq!(editor.mode, Mode::Insert);
        press(&mut editor, KeyCode::Char('x'));
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.mode, Mode::Normal);
        assert_eq!(editor.doc.line().iter().collect::<String>(), "xabc");
        press(&mut editor, KeyCode::Char('u'));
        assert_eq!(editor.doc.line().iter().collect::<String>(), "abc");
        editor.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL), 10);
        assert_eq!(editor.doc.line().iter().collect::<String>(), "xabc");
    }

    #[test]
    fn leader_command_updates_status_and_available_keys_during_typing() {
        let mut editor = Editor::new(Document::from_text(""));
        editor.doc.insert('x');
        for c in ":leader ,".chars() {
            press(&mut editor, KeyCode::Char(c));
        }
        press(&mut editor, KeyCode::Enter);
        assert!(paint(&mut editor).contains(", b s"));
        press(&mut editor, KeyCode::Char(' '));
        assert!(!editor.lua.key_pending());
        press(&mut editor, KeyCode::Char(','));
        press(&mut editor, KeyCode::Char('f'));
        assert!(paint(&mut editor).contains(", f → /  f  s  t"));
        press(&mut editor, KeyCode::Char('f'));
        assert!(editor.prompt.is_none());
        assert!(paint(&mut editor).contains("FIND FILES"));
        assert!(!editor.tree.as_ref().unwrap().visible);
        press(&mut editor, KeyCode::Esc);
        editor.command("leader SPC");
        assert!(paint(&mut editor).contains("SPC b s"));
    }

    #[test]
    fn leader_open_and_save() {
        let mut editor = Editor::new(Document::empty());
        for key in [' ', 'f', 'f'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert!(editor.prompt.is_none());
        assert!(paint(&mut editor).contains("FIND FILES"));
        assert!(!editor.tree.as_ref().unwrap().visible);
        press(&mut editor, KeyCode::Esc);
        for key in [' ', 'f', 's'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert!(matches!(editor.prompt, Some(Prompt::SaveAs(_))));
    }

    #[test]
    fn yank_delete_paste() {
        let mut editor = Editor::new(Document::from_text("one\ntwo"));
        for key in ['y', 'y', 'j', 'p'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.doc.lines.len(), 3);
        assert_eq!(editor.doc.line().iter().collect::<String>(), "one");
        for key in ['d', 'd'] {
            press(&mut editor, KeyCode::Char(key));
        }
        assert_eq!(editor.doc.lines.len(), 2);
    }

    #[test]
    fn visual_yank_and_external_clipboard_paste() {
        let mut editor = Editor::new(Document::from_text("ab"));
        press(&mut editor, KeyCode::Char('v'));
        press(&mut editor, KeyCode::Char('y'));
        assert_eq!(editor.clipboard.read().unwrap(), "a");
        // Another application replaces the desktop clipboard.
        editor.clipboard.write("β\r\n世界").unwrap();
        press(&mut editor, KeyCode::Char('p'));
        assert_eq!(editor.doc.lsp_text(), "aβ\n世界b");
        press(&mut editor, KeyCode::Char('u'));
        assert_eq!(editor.doc.lsp_text(), "ab");
    }

    #[test]
    fn line_yank_preserves_linewise_paste_and_exports_newline() {
        let mut editor = Editor::new(Document::from_text("one\ntwo"));
        press(&mut editor, KeyCode::Char('y'));
        press(&mut editor, KeyCode::Char('y'));
        assert_eq!(editor.clipboard.read().unwrap(), "one\n");
        press(&mut editor, KeyCode::Char('p'));
        assert_eq!(editor.doc.lsp_text(), "one\none\ntwo");
        press(&mut editor, KeyCode::Char('d'));
        press(&mut editor, KeyCode::Char('d'));
        assert_eq!(editor.clipboard.read().unwrap(), "one\n");
    }

    #[test]
    fn delete_char_and_visual_delete_update_desktop_clipboard() {
        let mut editor = Editor::new(Document::from_text("abc"));
        press(&mut editor, KeyCode::Char('x'));
        assert_eq!(editor.clipboard.read().unwrap(), "a");
        press(&mut editor, KeyCode::Char('v'));
        press(&mut editor, KeyCode::Char('l'));
        press(&mut editor, KeyCode::Char('d'));
        assert_eq!(editor.clipboard.read().unwrap(), "bc");
        assert_eq!(editor.doc.lsp_text(), "");
    }

    #[test]
    fn bracketed_paste_is_multiline_unicode_and_single_undo() {
        let mut editor = Editor::new(Document::from_text("tail"));
        press(&mut editor, KeyCode::Char('i'));
        editor.pasted("hé\r\n世界");
        assert_eq!(editor.doc.lsp_text(), "hé\n世界tail");
        press(&mut editor, KeyCode::Esc);
        press(&mut editor, KeyCode::Char('u'));
        assert_eq!(editor.doc.lsp_text(), "tail");
    }

    #[test]
    fn bracketed_paste_in_normal_mode_inserts_literal_text() {
        let mut editor = Editor::new(Document::from_text("two"));
        editor.pasted("hello");
        assert_eq!(editor.doc.lsp_text(), "thellowo");
    }

    #[test]
    fn failed_yank_keeps_the_new_register_until_export_succeeds() {
        let mut editor = Editor::new(Document::from_text("new\nnext"));
        editor.clipboard.write("stale").unwrap();
        editor.clipboard.fail_writes = true;
        press_chars(&mut editor, "yy");
        assert!(editor.message.contains("internal only"));
        press_chars(&mut editor, "p");
        assert_eq!(editor.doc.lsp_text(), "new\nnew\nnext");
        editor.clipboard.fail_writes = false;
        editor.command("clipboard");
        assert_eq!(editor.clipboard.read().unwrap(), "new\n");
        editor.clipboard.write("external").unwrap();
        press_chars(&mut editor, "P");
        assert_eq!(editor.doc.lsp_text(), "new\nexternalnew\nnext");
    }

    #[test]
    fn counted_yank_and_empty_character_selection_protect_the_clipboard() {
        let mut editor = Editor::new(Document::from_text("β\n\n世界"));
        press_chars(&mut editor, "99yy");
        assert_eq!(editor.clipboard.read().unwrap(), "β\n\n世界\n");
        press_chars(&mut editor, "jvy");
        assert_eq!(editor.clipboard.read().unwrap(), "β\n\n世界\n");
        press_chars(&mut editor, "Vy");
        assert_eq!(editor.clipboard.read().unwrap(), "\n");
    }

    #[test]
    fn empty_clipboard_does_not_replay_stale_register() {
        let mut editor = Editor::new(Document::from_text("one\ntwo"));
        press(&mut editor, KeyCode::Char('y'));
        press(&mut editor, KeyCode::Char('y'));
        editor.clipboard.write("").unwrap();
        press(&mut editor, KeyCode::Char('p'));
        assert_eq!(editor.doc.lsp_text(), "one\ntwo");
        assert!(!editor.doc.dirty);
        assert!(editor.doc.history.undo.is_empty());
    }

    #[test]
    fn bracketed_paste_has_undo_boundaries_before_and_after() {
        let mut editor = Editor::new(Document::empty());
        press(&mut editor, KeyCode::Char('i'));
        press(&mut editor, KeyCode::Char('a'));
        editor.pasted("β\r\n世界");
        press(&mut editor, KeyCode::Char('z'));
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.doc.lsp_text(), "aβ\n世界z");
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), "aβ\n世界");
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), "a");
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), "");
        editor.redo();
        editor.redo();
        editor.redo();
        assert_eq!(editor.doc.lsp_text(), "aβ\n世界z");
    }

    #[test]
    fn pasted_prompt_text_never_executes_commands_or_confirms_quit() {
        let mut editor = Editor::new(Document::from_text("unchanged"));
        editor.prompt = Some(Prompt::Command(String::new()));
        editor.pasted("q!\r\nignored");
        assert!(matches!(&editor.prompt, Some(Prompt::Command(value)) if value == "q!"));
        assert!(editor.running);
        editor.prompt = Some(Prompt::Open(String::new()));
        editor.pasted("/tmp/世界.rs\nignored");
        assert!(matches!(&editor.prompt, Some(Prompt::Open(value)) if value == "/tmp/世界.rs"));
        editor.prompt = Some(Prompt::SaveAs(String::new()));
        editor.pasted("/tmp/notes.txt");
        assert!(matches!(&editor.prompt, Some(Prompt::SaveAs(value)) if value == "/tmp/notes.txt"));
        editor.prompt = Some(Prompt::Quit);
        editor.pasted("yes\n");
        assert!(editor.running);
        assert_eq!(editor.doc.lsp_text(), "unchanged");
    }

    #[test]
    fn pasted_search_query_is_literal_bounded_and_selects_first_match() {
        let mut editor = Editor::new(Document::empty());
        editor.buffer_picker = Some(BufferPicker {
            panel: None,
            manual: None,
            diagnostics: false,
            query: "a".into(),
            selected: 4,
        });
        editor.pasted("β\r\nignored");
        let picker = editor.buffer_picker.as_ref().unwrap();
        assert_eq!(picker.query, "aβ");
        assert_eq!(picker.selected, 0);
        editor.buffer_picker = None;
        editor.mason_picker = Some(BufferPicker::default());
        editor.pasted(&"世".repeat(100));
        let picker = editor.mason_picker.as_ref().unwrap();
        assert_eq!(picker.query.len(), 126);
        assert!(!editor.doc.dirty);
    }

    #[test]
    fn paste_cancels_pending_normal_command() {
        let mut editor = Editor::new(Document::from_text("one"));
        press(&mut editor, KeyCode::Char('d'));
        editor.pasted("x");
        press(&mut editor, KeyCode::Char('d'));
        assert_eq!(editor.doc.lsp_text(), "oxne");
        assert!(editor.lua.key_pending());
    }

    #[test]
    fn jump_navigation_skips_missing_files_in_both_directions() {
        let root = std::fs::canonicalize(temporary_buffer_project()).unwrap();
        let mut editor = Editor::new(Document::open(root.join("two.rs")).unwrap());
        for name in ["one.rs", "missing.rs"] {
            editor
                .jumps
                .remember(Location {
                    path: root.join(name),
                    row: 0,
                    col: 0,
                })
                .unwrap();
        }
        editor.jump_back();
        assert_eq!(
            editor.doc.path.as_deref(),
            Some(root.join("one.rs").as_path())
        );
        editor.jump_forward();
        assert_eq!(
            editor.doc.path.as_deref(),
            Some(root.join("two.rs").as_path())
        );
        assert!(!root.join("missing.rs").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unchanged_documents_reuse_lsp_sync_state_until_revision_changes() {
        let mut doc = Document::from_text("# title");
        doc.path = Some(PathBuf::from("README.md"));
        let mut editor = Editor::new(doc);
        editor.sync_lsp_documents();
        let versions = editor.lsp_document_versions.clone().unwrap();
        let present = editor.lsp_present.clone();
        editor.doc.right();
        editor.sync_lsp_documents();
        assert_eq!(editor.lsp_document_versions.as_ref(), Some(&versions));
        assert_eq!(editor.lsp_present, present);
        editor.doc.insert('x');
        editor.sync_lsp_documents();
        assert_ne!(editor.lsp_document_versions.as_ref(), Some(&versions));
    }

    #[test]
    fn tab_expansion() {
        assert_eq!(visual_column(&"a\tb".chars().collect::<Vec<_>>()), 5);
        assert_eq!(
            render_line(&"a\tb".chars().collect::<Vec<_>>(), 0, 8),
            "a   b"
        );
    }

    #[test]
    fn colored_lines_preserve_tabs_and_wide_characters() {
        let line: Vec<char> = "a\t界x".chars().collect();
        let spans = vec![
            Span {
                start: 0,
                end: 2,
                foreground: Color::Blue,
            },
            Span {
                start: 2,
                end: 4,
                foreground: Color::Red,
            },
        ];
        let runs = render_color_line(&line, &spans, 0, 9);
        assert_eq!(
            runs,
            vec![(Color::Blue, "a   ".into()), (Color::Red, "界x".into()),]
        );
    }

    fn completion_editor(text: &str) -> Editor {
        let mut doc = Document::from_text(text);
        doc.path = Some(PathBuf::from("completion-fixture.rs"));
        doc.col = doc.line().len();
        let mut editor = Editor::new(doc);
        editor.begin_insert();
        editor
    }

    fn provide_completions(editor: &mut Editor, value: serde_json::Value) -> CompletionContext {
        let context = CompletionContext {
            origin: lsp::absolute(editor.doc.path.as_ref().unwrap()),
            revision: editor.doc.revision,
            cursor: (editor.doc.row, editor.doc.col),
        };
        editor.completion_pending = Some(PendingCompletion {
            context: context.clone(),
            since: Instant::now(),
            manual: true,
        });
        editor.show_completions(
            context.clone(),
            lsp::Encoding::Utf16,
            completion::parse(&value),
        );
        context
    }

    #[test]
    fn completion_acceptance_and_following_typing_have_separate_undo_steps() {
        let mut editor = completion_editor("");
        for ch in "pri".chars() {
            press(&mut editor, KeyCode::Char(ch));
        }
        provide_completions(&mut editor, serde_json::json!([{"label":"println!"}]));
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.doc.lsp_text(), "println!");
        assert_eq!(editor.mode, Mode::Insert);
        assert!(editor.completion_menu.is_none() && editor.completion_due.is_none());
        press(&mut editor, KeyCode::Char('x'));
        press(&mut editor, KeyCode::Esc);
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), "println!");
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), "pri");
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), "");
    }

    #[test]
    fn completion_selection_uses_arrows_and_tab_while_enter_keeps_newline() {
        let mut editor = completion_editor("pri");
        let choices = serde_json::json!([{"label":"print"},{"label":"println"}]);
        provide_completions(&mut editor, choices.clone());
        press(&mut editor, KeyCode::Down);
        assert_eq!(editor.completion_menu.as_ref().unwrap().selected, 1);
        press(&mut editor, KeyCode::BackTab);
        assert_eq!(editor.completion_menu.as_ref().unwrap().selected, 0);
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.doc.lsp_text(), "println");
        provide_completions(&mut editor, serde_json::json!([{"label":"println2"}]));
        press(&mut editor, KeyCode::Enter);
        assert_eq!(editor.doc.lsp_text(), "println\n");
        assert!(editor.completion_menu.is_none());
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.doc.lsp_text(), "println\n\t");
    }

    #[test]
    fn completion_import_and_replacement_are_one_undoable_change() {
        let original = "// header\nfn run() { pri }";
        let mut editor = completion_editor(original);
        editor.doc.row = 1;
        editor.doc.col = 14;
        provide_completions(
            &mut editor,
            serde_json::json!([{
                "label":"println!",
                "textEdit":{"range":{"start":{"line":1,"character":11},
                    "end":{"line":1,"character":14}},"newText":"println!"},
                "additionalTextEdits":[{"range":{"start":{"line":0,"character":0},
                    "end":{"line":0,"character":0}},"newText":"use foo::Bar;\n"}]
            }]),
        );
        press(&mut editor, KeyCode::Tab);
        assert_eq!(
            editor.doc.lsp_text(),
            "use foo::Bar;\n// header\nfn run() { println! }"
        );
        assert_eq!((editor.doc.row, editor.doc.col), (2, 19));
        editor.undo();
        assert_eq!(editor.doc.lsp_text(), original);
        editor.redo();
        assert!(editor.doc.lsp_text().contains("use foo::Bar;"));
    }

    #[test]
    fn invalid_completion_preserves_document_and_undo_redo_history() {
        let mut editor = completion_editor("pri");
        editor.remember();
        editor.doc.insert('x');
        editor.undo();
        let before = (
            editor.doc.lsp_text(),
            editor.doc.revision,
            editor.doc.history.undo.len(),
            editor.doc.history.redo.len(),
        );
        provide_completions(
            &mut editor,
            serde_json::json!([{
                "label":"broken", "textEdit":{"range":{
                    "start":{"line":0,"character":0},"end":{"line":99,"character":0}
                },"newText":"bad"}
            }]),
        );
        press(&mut editor, KeyCode::Tab);
        assert_eq!(
            (
                editor.doc.lsp_text(),
                editor.doc.revision,
                editor.doc.history.undo.len(),
                editor.doc.history.redo.len()
            ),
            before
        );
        assert!(editor.message.contains("Cannot apply completion"));
    }

    #[test]
    fn completion_results_are_ignored_after_edit_movement_dismissal_and_switch() {
        let choices = serde_json::json!([{"label":"print"}]);
        let mut editor = completion_editor("pri");
        let context = provide_completions(&mut editor, choices.clone());
        press(&mut editor, KeyCode::Char('v'));
        editor.show_completions(
            context.clone(),
            lsp::Encoding::Utf16,
            completion::parse(&choices),
        );
        assert!(editor.completion_menu.is_none());
        assert_eq!(editor.doc.lsp_text(), "priv");
        let context = provide_completions(&mut editor, serde_json::json!([{"label":"private"}]));
        press(&mut editor, KeyCode::Left);
        editor.show_completions(context, lsp::Encoding::Utf16, completion::parse(&choices));
        assert!(editor.completion_menu.is_none() && editor.completion_pending.is_none());
        provide_completions(&mut editor, choices.clone());
        editor.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 10);
        assert!(editor.completion_menu.is_none());
        assert_eq!(editor.mode, Mode::Insert);
        assert!(editor.completion_due.is_none());
        let root = temporary_buffer_project();
        let context = provide_completions(&mut editor, choices.clone());
        editor.open(root.join("two.md").display().to_string());
        editor.begin_insert();
        editor.show_completions(context, lsp::Encoding::Utf16, completion::parse(&choices));
        assert!(editor.completion_menu.is_none() && editor.completion_pending.is_none());
        assert_eq!(editor.doc.lsp_text(), "# two\n");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn go_method_snippet_displays_preview_and_inserts_without_markers() {
        let mut e = completion_editor("fum");
        e.doc.path = Some(PathBuf::from("example.go"));
        let templates = completion::go_templates(&e.doc);
        assert_eq!(templates.len(), 1);
        assert!(templates[0].help.as_ref().unwrap().pages[0]
            .label
            .contains("func (r Type) method()"));
        provide_completions(&mut e, serde_json::json!([]));
        assert!(e.completion_menu.as_ref().unwrap().labels[0].contains("snip"));
        press(&mut e, KeyCode::Tab);
        assert!(e.doc.lsp_text().contains("func (r Type) method()"));
        assert!(!e.doc.lsp_text().contains('$'));
    }

    #[test]
    fn trigger_threshold_and_manual_mode_apply_to_new_input() {
        let mut e = completion_editor("");
        e.popups.configure("trigger 2");
        press_chars(&mut e, "a");
        assert!(e.completion_due.is_none());
        press_chars(&mut e, "b");
        assert!(e.completion_due.is_some());
        e.popups.configure("trigger manual");
        press_chars(&mut e, ".");
        assert!(e.completion_due.is_none());
    }

    #[test]
    fn completion_is_debounced_and_cursor_movement_cancels_pending_work() {
        let mut editor = completion_editor("");
        press(&mut editor, KeyCode::Char('p'));
        assert!(editor.completion_due.is_some());
        press(&mut editor, KeyCode::Char('r'));
        assert!(editor.completion_due.is_some());
        press(&mut editor, KeyCode::Left);
        assert!(editor.completion_due.is_none());
        press(&mut editor, KeyCode::Char('.'));
        assert!(editor.completion_due.is_some());
        editor.pasted("literal");
        assert!(editor.completion_due.is_none());
        assert!(editor.completion_menu.is_none());
    }

    #[test]
    fn completion_popup_is_cached_and_restores_covered_editor_rows() {
        let mut editor = completion_editor("pri\ncovered-row\nthird\nfourth\nfifth");
        editor.doc.row = 0;
        editor.doc.col = 3;
        paint(&mut editor);
        provide_completions(&mut editor, serde_json::json!([{"label":"print"}]));
        let popup = paint(&mut editor);
        assert!(popup.contains("› print"));
        assert!(!popup.contains("\x1b[2J"));
        let same = paint(&mut editor);
        assert!(!same.contains("› print"));
        editor.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 10);
        let restored = paint(&mut editor);
        assert!(restored.contains("covered-row"));
        assert!(!restored.contains("\x1b[2J"));
    }

    #[test]
    fn legacy_ctrl_space_invokes_completion_without_inserting_nul() {
        let mut editor = completion_editor("text");
        editor.doc.path = Some(PathBuf::from("completion-fixture.md"));
        press(&mut editor, KeyCode::Null);
        assert_eq!(editor.doc.lsp_text(), "text");
        assert!(editor.message.contains("No language server configured"));
        assert!(!editor.doc.dirty);
    }

    #[test]
    fn tiny_terminal_never_accepts_an_invisible_completion() {
        for (cols, rows) in [(0, 0), (5, 20), (80, 4), (80, 5)] {
            let mut editor = completion_editor("pri");
            provide_completions(&mut editor, serde_json::json!([{"label":"print"}]));
            editor.draw_at(&mut Vec::new(), cols, rows).unwrap();
            assert!(editor.completion_menu.is_none());
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.doc.lsp_text(), "pri\t");
        }
    }

    #[test]
    #[ignore = "run in CI with rustup component add rust-analyzer rust-src"]
    fn actual_rust_analyzer_editor_completion_can_be_selected_rendered_and_undone() {
        let _server = crate::lsp::analyzer_test_guard();
        let root = temporary_buffer_project();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("Cargo.toml"),
            "[package]\nname = \"vimacs-editor-completion\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        let text = "pub struct Widget { pub width: u32 }\npub fn run() { let widget = Widget { width: 42 }; widget.wid }\n";
        let source = root.join("src/lib.rs");
        std::fs::write(&source, text).unwrap();
        let mut editor = Editor::new(Document::open(source).unwrap());
        editor.begin_insert();
        editor.doc.row = 1;
        editor.doc.col =
            text.lines().nth(1).unwrap().find("widget.wid").unwrap() + "widget.wid".len();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut retry = Instant::now();
        let mut found = false;
        while Instant::now() < deadline {
            editor.poll_lsp();
            if let Some(menu) = &mut editor.completion_menu {
                if let Some(index) = menu
                    .items
                    .iter()
                    .position(|item| item.filter_text == "width" || item.label == "width")
                {
                    menu.selected = index;
                    found = true;
                    break;
                }
            }
            if Instant::now() >= retry {
                // Invoking again after an initially empty result mirrors
                // Ctrl+Space while the workspace finishes indexing.
                editor.request_completion(true);
                retry = Instant::now() + Duration::from_millis(400);
            }
            std::thread::sleep(Duration::from_millis(24));
        }
        if found {
            let output = paint(&mut editor);
            assert!(output.contains("width"));
            press(&mut editor, KeyCode::Tab);
            assert!(editor.doc.lsp_text().contains("widget.width"));
            assert_eq!(editor.mode, Mode::Insert);
            editor.undo();
            assert_eq!(editor.doc.lsp_text(), text);
            // Every attempt must come from a normal edit and the debounce
            // timer, without another manual completion request. A prior
            // nonempty result does not guarantee indexing is finished.
            press(&mut editor, KeyCode::Backspace);
            press(&mut editor, KeyCode::Char('d'));
            assert!(editor.completion_due.is_some());
            let automatic_deadline = Instant::now() + Duration::from_secs(30);
            let mut automatic_retry = Instant::now() + Duration::from_millis(400);
            let mut automatic = false;
            while Instant::now() < automatic_deadline {
                editor.poll_lsp();
                if let Some(menu) = &mut editor.completion_menu {
                    if let Some(index) = menu
                        .items
                        .iter()
                        .position(|item| item.filter_text == "width" || item.label == "width")
                    {
                        menu.selected = index;
                        automatic = true;
                        break;
                    }
                }
                if editor.completion_menu.is_none()
                    && editor.completion_pending.is_none()
                    && editor.completion_due.is_none()
                    && Instant::now() >= automatic_retry
                {
                    // An empty result while indexing is valid. Continue
                    // typing only after that attempt finishes; do not
                    // cancel a pending request or bypass auto scheduling.
                    press(&mut editor, KeyCode::Backspace);
                    press(&mut editor, KeyCode::Char('d'));
                    assert!(editor.completion_due.is_some());
                    automatic_retry = Instant::now() + Duration::from_millis(400);
                }
                std::thread::sleep(Duration::from_millis(24));
            }
            assert!(
                automatic,
                "Typing did not automatically show completion: {}",
                editor.message
            );
            paint(&mut editor);
            press(&mut editor, KeyCode::Tab);
            assert!(editor.doc.lsp_text().contains("widget.width"));
        }
        let status = editor.message.clone();
        drop(editor);
        let _ = std::fs::remove_dir_all(root);
        assert!(found, "Editor did not display a real completion: {status}");
    }

    #[test]
    fn unicode_width() {
        assert_eq!(visual_column(&"世界".chars().collect::<Vec<_>>()), 4);
        assert_eq!(
            render_line(&"世界".chars().collect::<Vec<_>>(), 1, 3),
            " 界"
        );
    }
}
