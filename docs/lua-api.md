# Extending Vimacs with Lua

Vimacs runs one persistent Lua 5.4 interpreter per editor session. The bundled
tree, terminal, GitSigns, LSP and Mason modules, your configuration and your plugins all
share that interpreter and the public `vimacs` API. Loading a plugin does not
create another interpreter. Lua code can add commands, change keymaps, inspect
and edit buffers, and react to editor events without recompiling Rust.

See [the plugin guide](api.md) for transactions, UI, async work, lifecycle, locking, LuaLS and tests.

## Configuration and interactive development

Configuration runs after bundled plugins, default keymaps and installed Git
plugins. See
[`examples/init.lua`](../examples/init.lua) for a working starting point.

The configuration directory is the first applicable location:

1. `$VIMACS_CONFIG_DIR`, if set.
2. `$XDG_CONFIG_HOME/vimacs`, if set.
3. `~/.config/vimacs` (on both Linux and macOS).

Vimacs loads `init.lua` from that directory. Its `lua/?.lua` and
`lua/?/init.lua` paths are added to Lua's module search path, so reusable modules
can live beside your configuration. `vimacs.config_dir` contains the resolved
directory, `vimacs.root` the editor's initial working directory, and
`vimacs.api_version` is currently `1`.

For example:

```text
~/.config/vimacs/
  init.lua
  lua/my_helpers.lua
  plugins/mason.lua
  plugins/tree.lua
```

Bundled module source is searched in this order: the configuration directory's
`plugins/` folder; each directory in the platform-separated
`VIMACS_RUNTIME_PATH`; the development checkout's `plugins/` folder; embedded
installation defaults. The development fallback for `defaults.lua` is the
checkout's `lua/` folder. Each override directory contains files directly, such as
`tree.lua`. To customize Mason after installation, copy the repository's
`plugins/mason.lua` to `~/.config/vimacs/plugins/mason.lua`, edit it, then run
`:reload mason`. The same override rules apply to `defaults.lua`.

The command minibuffer supports:

```text
:lua vimacs.message("Hello from Lua")
:luafile /absolute/path/to/plugin.lua
:reload /absolute/path/to/plugin.lua
:reload tree
:reload mason
:reload
```

`:lua` executes a Lua chunk in the existing interpreter. `:luafile` executes a
file; `:reload PATH` loads its current contents again. `:reload NAME` reloads a
module, including any of the bundled plugins. With no argument, `:reload`
reloads the user configuration. A command you register as `greet` is available
immediately as `:greet arguments`.

Lua files are trusted programs with access to Lua's standard libraries. Do not
load code you would not run as your own user. Editor callbacks run on the editor
thread: keep them short, especially hooks. Rust continues to handle PTY sessions,
asynchronous language servers and installers, filesystem I/O, text storage,
syntax parsing and incremental terminal rendering.

## Managed Git plugins

The **`:plugins`** manager installs external Vimacs plugins from Git repositories.
It uses the same Lua interpreter and public API as local modules. Installed
entries load in stable alphabetical order after bundled plugins/defaults and
before `init.lua`. User configuration therefore keeps the final say over
commands, mappings and hooks.

Register and install a plugin with:

```text
:plugins add NAME REPO [BRANCH] [ENTRY]
```

`NAME` identifies the registration; `REPO` is the Git repository URL. Defaults
are branch `main` and entry `plugin.lua` relative to the repository root. For
example, **replace this placeholder URL** before running:

```text
:plugins add notes https://example.com/you/vimacs-notes.git main plugin.lua
```

`add` explicitly queues installation. `:plugins install NAME` installs an
already registered plugin; `:plugins sync` installs missing registrations only.
`:plugins update NAME` updates one installed plugin; `:plugins update` updates
all installed plugins, even if their last check did not report an update.
`:plugins check` compares remote branch hashes asynchronously. The same check
runs in the background at startup; availability produces a notification and
badge, without automatically updating installed code.

The popup accepts typing to filter, arrows/Tab to choose, Enter to install,
Ctrl+U to update the selected plugin, Ctrl+R to check, Ctrl+S to install missing
plugins, Ctrl+L to clear the filter and Esc to close.

Installation metadata and immutable Git commit snapshots live under the
absolute `VIMACS_PLUGIN_HOME` override, or otherwise:

- macOS: `~/Library/Application Support/Vimacs/plugins`.
- Linux: `$XDG_DATA_HOME/vimacs/plugins`, falling back to
  `~/.local/share/vimacs/plugins`.

Install/update selects code for the **next editor startup**; the current Lua
session keeps running its loaded version. `:plugins remove NAME` removes the
registration, unloads it on next startup and keeps cached snapshots. Local
source-development loaders such as `:luafile` and `:reload` remain available
as described above.

The manager is also accessible from Lua:

| API | Effect |
| --- | --- |
| `vimacs.plugins.add({ name = NAME, repo = REPO, branch = "main", entry = "plugin.lua" })` | Register and queue installation; `branch` and `entry` are optional. |
| `vimacs.plugins.install(name)` | Queue installation of a registered plugin. |
| `vimacs.plugins.update(name)` | Queue an update of one installed plugin. |
| `vimacs.plugins.update()` | Queue updates for all installed plugins. |
| `vimacs.plugins.check()` | Queue remote hash checks. |
| `vimacs.plugins.remove(name)` | Remove a registration; the running plugin remains until restart. |
| `vimacs.plugins.list()` | Read registered plugin metadata from the editor snapshot. |

Each list entry contains `name` and `status`, plus `startup_sha` for the
snapshot selected at this startup and `load_error` if its entry failed.
Git must be available on `PATH` for installation and remote update checks.

Use the manager for explicit installation/update actions, rather than adding
an unconditional install or update to `init.lua`.

A minimal repository can contain:

```text
plugin.lua
lua/notes/greeting.lua
```

For example, `lua/notes/greeting.lua`:

```lua
return function(name) return "Hello " .. name end
```

And the root `plugin.lua`:

```lua
local greeting = require("notes.greeting")
vimacs.commands.add("notes-hello", function(args)
  vimacs.message(greeting(args ~= "" and args or "Vimacs"))
end)
```

All installed snapshots' `lua/?.lua` and `lua/?/init.lua` paths are registered
before the first entry runs. Configuration-directory Lua paths take priority.
Namespace helpers by plugin, as above: every plugin shares `package.loaded`, so
generic module names such as `util` can collide. Plugins must target Vimacs'
API; arbitrary Neovim plugins are not compatible merely because they use Lua.
This first manager does not resolve dependencies or run build hooks.

## Commands and keys

```lua
vimacs.commands.add("greet", function(args, context)
  vimacs.message("Hello " .. (args ~= "" and args or "editor"))
end)

vimacs.keymap.set("normal", "<leader> h", "greet")
vimacs.keymap.set("normal", "<leader> H", function(context)
  vimacs.commands.run("greet", "from a keybinding")
end)

vimacs.keymap.del("normal", "<leader> h")
vimacs.commands.remove("greet")
```

Command callbacks receive the argument string and a context table. Key callbacks
receive the context directly; a string keymap value names a command. Command
and keymap registrations replace that file's earlier registration of the same
name or key. Later-loaded user files can override bundled registrations.
`vimacs.commands.list()` lists registered commands.
`vimacs.keymap.list()` returns a table of mode/sequence keys and their owners.

Modes are `normal`, `insert`, `visual` and `global`. A mode's own binding takes
precedence over its global binding. Separate sequence keys with spaces:
`space f f`, `g d`, `ctrl-x ctrl-s`. Letters are case-sensitive, so `g` and `G`
are distinct. Special names include `esc`, `enter`, `tab`, `backtab`, `space`,
`backspace`, `delete`, `left`, `right`, `up`, `down`, `home`, `end`, `pageup`,
and `pagedown`. Modifiers use `ctrl-`, `alt-` and `shift-` prefixes, in that
order when combined (for example `ctrl-alt-x`). Shifted letters use their
actual character, such as `A`; shifted special keys use names like
`shift-left`, while Shift+Tab is `backtab`. Availability depends on the
terminal's keyboard protocol.

Both characterwise (`v`) and linewise (`V`) selections use the `visual` keymap.
Callbacks receive `context.mode == "visual"` for both. Check `context.visual_line`
to distinguish whole lines. Bind `visual_line_mode` to another key in Normal
and Visual mode to toggle linewise selection from either mode.

#### Configurable prefixes

```lua
vimacs.keymap.set_leader(";")
vimacs.keymap.set_winmod("alt")
vimacs.keymap.set("normal", "<leader> r", "redo")
vimacs.keymap.set("normal", "<winmod>-x", "window_next")
```

`vimacs.keymap.leader()` returns the current token (default `space`).
`set_leader` accepts a single available key such as `,`, `;`, `f6` or `ctrl-z`.
Use `space`, `SPC` or a literal space for the space bar. Normal-mode counts,
marks, cancellation, Tab and existing single-key actions are reserved.
`vimacs.keymap.winmod()` returns `alt` by default. `set_winmod` accepts `alt`
(alias `option`), `ctrl-alt` or `off`. These settings participate in config
reload and rollback. `:leader` and `:winmod` show or change the values in the
current session.

Use `<leader>` as the first token of a sequence or `<winmod>-` at the start of
a modified shortcut. The templates follow configuration changes even when
registered before `init.lua`. Literal bindings such as `space r` always use
the specified physical key. When bindings resolve to the same sequence in a
mode, the higher-priority registration wins, including deletions.
`vimacs.keymap.list()` shows the resolved sequences. Use the template with
`vimacs.keymap.del` to remove a shortcut across changes of leader or modifier.

For example, to use Alt+arrows for splits in Normal mode as well, add the
following. This replaces the horizontal jump shortcuts. Alt+Up/Down still
scroll visible documentation first.

```lua
for _, direction in ipairs({ "left", "down", "up", "right" }) do
  vimacs.keymap.set("normal", "<winmod>-" .. direction, "window_" .. direction)
end
```

#### Key context

The context contains `mode`, `current` (the active buffer ID), `buffers`,
`window` (the focused window ID), `windows`,
`page_height` and an optional `count`. For example, `5j` supplies `count = 5` to
the `j` binding; an uncounted motion leaves `count` absent. Prefix sequences are
held in Lua's keymap dispatcher until complete. `Esc` and `Ctrl+G` cancel them.
Prompts, completion menus, pickers, the focused tree and active terminal keep
their own input handling before ordinary editor mappings. `global` applies to
the editor's three modes; it does not intercept every key in a focused popup.
The existing focus-changing shortcuts retain their availability across panes.

The default policy is in [`lua/defaults.lua`](../lua/defaults.lua), using this
same API. It registers named commands such as `save`, `save_all`, `buffer_next`,
`undo`, `insert_mode`, `select_function`, `scroll_down_half`, `search_forward`,
`search_backward`, `search_next` and `search_previous`, plus the existing
command aliases (`w`, `q`, `bn`, `bd`, and so on). You can invoke these commands
from your own Lua instead of reproducing native behavior.

On main after v0.4.0, `vimacs.commands.run("help", "split")` opens the
offline manual. Run `vimacs.commands.run("context_help")` for context-sensitive actions. The menu uses
`vimacs.keymap.shortcuts("normal")` to show a compact active binding for each
named command, including resolved leader templates. Callback-only shortcuts
have no command name. The bundled LSP commands include `lsp-references`,
`lsp-implementation`, `lsp-peek`, `lsp-rename` and `lsp-actions`. Rename and
code actions require explicit confirmation in the editor.

```lua
vimacs.commands.run("bufferline", "on")  -- also accepts "off" or "toggle"
vimacs.keymap.set("normal", "<leader> h", "help")
vimacs.keymap.set("normal", "g p", "lsp-peek")
```

The `signature` command requests help for the current call. It is bound to
`ctrl-k` in Insert mode. For example, add another binding with
`vimacs.keymap.set("insert", "alt-s", "signature")`. The arguments `off` and
`on` control automatic signature requests for this session.

The `diagnostics` command opens a filtered list for the current buffer.
`diagnostic_next`, `diagnostic_previous` and `diagnostic_line` navigate or
display messages from the most recent matching server report.

`vimacs.core(name, arguments)` queues a native primitive. It is the low-level
bridge used by default commands and bundled plugins. Prefer named commands and
the buffer API in user plugins; the core primitive names describe host
implementation operations rather than a second command namespace.

## Buffers

```lua
local id = vimacs.buffer.current()
local all = vimacs.buffer.list()
local metadata = vimacs.buffer.get(id)
local lines = vimacs.buffer.get_lines(id)

vimacs.buffer.set_lines(id, { "first line", "second line" })
vimacs.buffer.set_cursor(id, 2, 1)
vimacs.buffer.insert(id, "Hello ")
vimacs.buffer.open("notes.txt")
vimacs.buffer.switch(id)
vimacs.buffer.close(id, false) -- protect unsaved edits
```

Buffer IDs are stable, opaque session identifiers. Closing a buffer does not
reassign its ID to a new document. Buffer-list entries include `id`, `path`
(absent for unnamed documents), `dirty`, `row`, `col`, and `revision`.

Cursor rows and columns are **one-based**. Columns count Unicode scalar values,
matching the editor's text model; they do not count UTF-8 bytes or terminal
cells. `get_lines` returns an array of strings without line endings. Optional
`get_lines(id, first, last)` bounds are one-based and inclusive.
`set_lines` replaces the entire buffer; `insert` inserts text at that buffer's
cursor. Text mutations form undoable changes and refresh the document revision,
syntax state and language-server synchronization. Editing an inactive buffer
does not switch focus to it.

Lua reads the editor snapshot for the current callback. Mutations are queued
and applied after the callback returns, in order. Consequently, reading a buffer
immediately after calling `set_lines` in the same callback still sees its
previous contents. Build a local table if you need to inspect intermediate
edits, or observe the resulting `buffer_change` event. Lazy line reads avoid
copying every open document on each keystroke.

## Windows

A window is a view onto a buffer with its own cursor and scrolling. Text,
modified state and undo history belong to the buffer, so two windows can show
the same document without copying it.

```lua
local current = vimacs.window.current()
local windows = vimacs.window.list()

vimacs.window.split()                  -- same buffer, focus new right-hand view
vimacs.window.hsplit()                 -- focus a new view below this one
vimacs.window.hsplit("notes.txt")      -- open a file in the lower view
vimacs.window.split("notes.txt")       -- open a file in the new view
vimacs.window.focus(current)           -- focus a stable window ID
vimacs.window.close(current)           -- close one view, retain its buffer
vimacs.window.swap()                   -- exchange neighboring views and follow the focused window
vimacs.window.zoom()                   -- toggle maximization, preserving split sizes (main after 0.4.0)
vimacs.window.only()                   -- keep only the focused view
vimacs.window.resize(5)                -- grow focused view by five columns
vimacs.window.resize(-5)               -- shrink focused view by five columns
vimacs.window.equalize()               -- balance both dimensions
```

These operations use the same deferred action queue as buffer writes. Reading
`window.current()` or `window.list()` immediately after `split()` in one
callback still returns the pre-split snapshot. `close(id)` and `only(id)` accept
an optional stable window ID; omitted IDs mean the current window. Closing an
inactive window preserves focus and the active view's mode and position.
Closing the last window is protected. Window IDs are never reused during the
session.

List entries contain `id`, `buffer`, `active`, `row`, `col`, `scroll_row`,
`scroll_col` and `weight`. Cursor and scrolling coordinates are one-based.
Cursor columns count Unicode scalar values; horizontal scrolling counts terminal
cells, accounting for wide characters and expanded tabs. `weight` records the
last explicit resize span and resets to 1 after equalizing. Terminal resizing
preserves views and shows the focused window when space is limited.

The default commands are `window_split`, `window_hsplit`, `window_up`,
`window_down`, `window_taller`, `window_shorter`, `window_next`, `window_previous`,
`window_left`, `window_right`, `window_close`, `window_only`, `window_swap`, `window_zoom`, `window_grow`,
`window_shrink` and `window_equalize`. They are bound under `<leader> w` and
`ctrl-w` in Normal mode. Global Emacs-style aliases are `ctrl-x 2`, `ctrl-x 3`, `ctrl-x o`,
`ctrl-x 0` and `ctrl-x 1`. The command aliases `split` / `sp` and `vsplit` / `vs` accept an optional
file; `close`, `only` and `wincmd` expose the same operations. Existing `q`,
`q!` and `wq` retain their whole-editor behavior. `Ctrl+W` and `Ctrl+X`
window prefixes also work while the file tree has focus.

## Hooks and editor events

```lua
vimacs.hooks.add("buffer_saved", "my-plugin.saved", function(event)
  vimacs.message("Saved " .. tostring(event.path))
end)

vimacs.hooks.remove("buffer_saved", "my-plugin.saved")
```

A hook has an event name, a stable ID and a callback receiving an event table.
Reusing its ID replaces the previous callback. Use a plugin-specific prefix in
IDs so your hooks remain easy to identify. Available editor events are:

| Event | Trigger |
| --- | --- |
| `editor_ready` | Startup configuration has loaded and editing can begin. |
| `editor_exit` | The editor is shutting down. |
| `buffer_open` | A new document is added to the editor. |
| `buffer_close` | A document is removed from the editor. |
| `buffer_enter` | The active buffer changes. |
| `buffer_change` | Document contents change, including undo/redo and Lua edits. |
| `buffer_saved` | A document is successfully written. |
| `cursor_move` | The active cursor moves. |
| `mode_changed` | Normal, Insert or Visual mode changes. |
| `window_change` | Window layout, focused window or buffer assignment changes; includes `id`, `current`, `previous` and `count`. |
| `resize` | Terminal dimensions change; includes `width` and `height`. |

Plugins can also emit their own events with
`vimacs.emit("my-plugin.event", { value = 42 })`. Hook failures are reported in
the editor instead of terminating the process.

## Modules, reload and persistent state

Use `require("vimacs.tree")`, `require("vimacs.toggleterm")`,
`require("vimacs.lsp")` and `require("vimacs.mason")` to access the current
bundled modules. They are normal Lua modules in the shared package cache.
Mason's catalog is shared with the LSP plugin, so changes do not need to be
copied between independent configurations.

The plugins register `tree`, `terminal` (also `shell`), `lazygit`,
`lsp-definition`, `lsp-hover` and `mason` commands through the public API.
`vimacs.plugins.load(name_or_path)` and
`vimacs.plugins.reload(name_or_path)` expose the loader to Lua;
`vimacs.config.reload()` reloads `init.lua`. For a custom reusable module, put
`my_plugin.lua` under the configuration's `lua/` directory and load it with
`require("my_plugin")` or `vimacs.plugins.load("my_plugin")`. Both track module
ownership; `vimacs.plugins.reload("my_plugin")` refreshes its current source.
Alternatively, load a file with `vimacs.plugins.load(path)`. Bundled module names
such as `tree` are shorthand for `vimacs.tree` in the loader API.

Use `vimacs.state` for data that should outlive a reload:

```lua
vimacs.state.counter = vimacs.state.counter or { value = 0 }
local state = vimacs.state.counter

vimacs.commands.add("count", function()
  state.value = state.value + 1
  vimacs.message(tostring(state.value))
end)
```

Module-local variables are recreated when its file reloads. A cached local
reference to another module still points at that old table; use a fresh
`require` when a dependency's current configuration matters. The bundled LSP
plugin follows this rule for Mason. Tree navigation and terminal lifecycle
state live in `vimacs.state`, so reloading their implementations preserves
state within the current session.

The loader tracks the commands, maps and hooks registered by each module or
file. Reloading replaces that owner's registrations, so removed hooks and keys
do not accumulate. Registrations belonging to other files remain available.
Reload preserves each owner's priority: user overrides survive a reload of
bundled defaults, and removing a user override on its next reload reveals the
underlying default again.

### Reload and rollback

On current main, a reload inside a command, key binding, hook or module callback is provisional until the outer callback succeeds. Nested calls have their own savepoints. Catching an inner failure with `pcall` keeps the caller's earlier queued work. An uncaught failure discards that callback's actions, including pending releases. Independently dispatched hooks keep their own boundaries.

- A failed setup cleans up attempted instances in reverse order. Rollback restores the prior registrations, loaded module entries and plain tables in `vimacs.state` as of the lifecycle change. Repeated references and cycles keep their identity.
- On success, the old teardown sees the retiring generation's registrations, module cache and state. Its editor actions are discarded. It cannot remove a replacement's mappings, views or timers. Close external resources through handles local to that generation.
- Before retiring a generation the host checks pending resource limits, buffer and window identities, and draft revisions. Deferred actions then execute in order. A later I/O error, a process failure or an editor change after validation cannot undo host operations already applied. Errors appear in the editor or fail headless execution.

Ordinary callbacks do not copy all plugin state. Arbitrary globals, captured variables outside the tracked state, metatables, userdata and external effects such as file writes are outside rollback. The v0.3.0 release has narrower guarantees around nested reloads. See [runtime behavior by version](api.md#runtime-behavior-by-version) for cancellation, overlays and Git subscriptions.

Lua instruction and elapsed-time budgets stop runaway Lua loops, and the editor
bounds queued actions and event processing. These limits help contain accidental
recursion; they do not make blocking standard-library calls asynchronous.

Rust adapters resolve the current module when called. They do not retain an old
Lua function after reload. Language-server configuration caches are invalidated
when the runtime generation changes. Reload preserves unaffected language-server
services and stops services whose executable, language or workspace configuration
changed or was disabled; matching documents reconnect using the new catalog.
Rust continues to own the services and existing PTY sessions.

## Architecture and validation

`src/windows.rs` owns window view state and layout; the renderer paints shared
buffer contents into those views. `src/lua_runtime.rs` owns the interpreter and runtime loading, while
`lua/api.lua` implements registrations, dispatch and ownership. The four plugin
adapters convert Lua module results into typed Rust data. `lua/defaults.lua`
contains editor commands and bindings. The editor publishes small metadata
snapshots, provides lazy line reads and applies queued mutations through its
normal editing, undo and synchronization paths. No Lua callback holds a mutable
Rust editor reference across another callback.

Run the project's regular checks after changing the API or bundled plugins:

```sh
./dev
```

Runtime tests cover shared module state, command/key/hook dispatch and reload
behavior. Editor tests exercise Lua-driven editing and its integration with
existing buffer, undo and modal keybinding behavior.

## File-aware UI and edits

On main after v0.4.0, the bundled [Org plugin](../plugins/org.lua) uses these
public API v1 additions. They share the normal callback and ownership rules.

- `vimacs.keymap.filetype("org", "tab", callback)` overrides one Normal key
  for a filename extension. The callback can also be a registered command name.
- `vimacs.ui.input({title="Name",query=""}, callback)` passes one line on
  Enter. Esc cancels. Bracketed paste joins multiple lines with spaces.
- `vimacs.ui.picker` accepts `searchable=true`, an initial query, a one-based
  selected position, parallel multiline previews and Ctrl keys such as
  `keys={"t"}`. The callback receives the original line, original index and
  an event with query, filtered position and optional key. A Ctrl action can
  fire with no matches, in which case both line and index are nil.
- `vimacs.ui.decorate(id, rows)` accepts optional color (#RRGGBB), hidden
  (skip this row in the viewport) and conceal (replace this many leading
  characters with spaces and a bullet on inactive colored lines). Include
  text, even if empty. Pass an empty list to remove the owner's rows.
- `vimacs.buffer.visit(path, row, split)` opens a one-based line. Omit split
  for the active window or use "vertical" or "horizontal".
- `vimacs.fs.snapshot(path)` reads a regular file up to 2 MiB, preferring
  an open document. Missing files yield one empty line and exists=false.
  Keep the snapshot unchanged. Pass a separate line array to
  `vimacs.fs.update(snapshot, lines)`. The deferred host action checks buffer
  identity, revision and original text. Dirty buffers stay dirty. Clean or
  closed files are saved, creating missing parent folders for closed files.
  Each file update is independent. A later action failure cannot undo a disk write.

## Function ranges and folds

During an editor callback, `vimacs.buffer.functions(id)` parses the current
text of a buffer (default current) and returns a list in source order.
Each entry has one-based inclusive first and last rows. Nested functions
are included. Use pcall when a parser may be missing. The parser input limit
is 12 MiB.

A decoration can hide rows after its header through an inclusive fold_end.
Supply a marker with a one-cell glyph and RGB color. Keep ranges disjoint
within each owner's layer. The editor removes the layer on plugin unload.

```lua
vimacs.ui.decorate(nil, {
  {row=2, fold_end=6, text="… 4 lines", marker={glyph="▸", color="#61AFEF"}}
})
```

The cursor_move event includes a hidden flag for jumps into concealed rows.
See [the fold commands](../lua/folds.lua) for nested ranges and invalidation.
