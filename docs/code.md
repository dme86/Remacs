# Navigate and understand code

## Fold functions

Install the [optional parser](install.md#optional-parsers) for your language.
In Normal mode, place the cursor anywhere inside a multi-line function and
press **za**. Its first line stays visible with a colored triangle beside
the line number and a count of hidden lines. Git signs and diagnostics
keep their own positions. Press **za** again to reopen it.

- **zc** closes the innermost function. **zo** opens a closed function.
- **zM** closes all functions. **zR** opens them all. Opening a parent
  preserves closed children.
- **j** and **k** skip hidden lines. A jump inside a fold reveals the target.
- Function folds are shared by views of a buffer. Editing that buffer clears
  them so outdated ranges cannot hide new text. The next fold command
  parses the new revision. Folding itself leaves text and undo history intact.

Customize the marker in init.lua with
`vimacs.state.fold_marker = {glyph = "+", color = "#E5C07B"}`.
Choose a single terminal cell. Try **:help folds** for command names.

## Follow a function call

A language server is a separate program that understands a programming
language. Vimacs asks it questions about your project through the Language
Server Protocol (LSP). Syntax colors alone do not mean a server is running.

1. Start Vimacs in the project directory. Use [Mason](servers.md) to check the server for your language.
2. Open a source file. Move to the name of a function being called and press **F1** to see available actions.
3. Press **Esc**, then **K** to read documentation. Try **gD** for a preview or **gd** to open the definition, even in another file.
4. Press **Ctrl+O** to return. Try **gr** to find other callers.

If a command is missing, check the file extension and server capabilities.
A diagnostic is a message about a potential problem. Use `:diagnostics` to inspect one.

## Language server support (Lua plugin)

Vimacs ships **`plugins/lsp.lua`** for LSP navigation shortcuts; the
desired servers and install recipes are configured in **`plugins/mason.lua`**.
The Rust host **`src/lsp.rs`** handles asynchronous LSP 3.17 JSON-RPC
over stdio; it starts **one server per language and workspace only when a
matching file is opened**, never one server per buffer.

Servers enabled in the Lua catalog provide navigation and completion; Rust
files use **rust-analyzer**:

| Action | Shortcut |
| --- | --- |
| Go to definition | **`gd`** in Normal mode |
| Hover documentation | **`K`** in Normal mode; Esc dismisses |
| Return from definition | **`Ctrl+O`** (existing global jumplist) |
| Request completion | **Ctrl+Space** in Insert mode |
| Choose / accept completion | **↑/↓** or **Shift+Tab** / **Tab** |
| Dismiss completion | **Ctrl+G** stays in Insert; **Esc** returns to Normal |

Install rust-analyzer using your Rust toolchain:

```sh
rustup component add rust-analyzer rust-src
```

Open a Rust project and run `vimacs src/main.rs`. The server starts in the
background, initializes, opens the current file and processes changes without
blocking the editor. `gd` works across files and reuses already-open buffers.
`K` opens documentation next to the cursor in the focused window.

### What can I do here?

Place the cursor on a call and press **F1** in Normal mode. If your terminal
uses F1 for something else, try **`SPC ?`** or **`:context_help`**. Type part of a
command description to narrow the list, use **↑/↓** to select an action,
then press **Enter** to run it. **Esc** returns to the editor.

The status line hints at actions on likely calls and lines with diagnostics.
Opening help checks the syntax around the cursor, the connected server's
capabilities, the current diagnostics and open windows. A diagnostic moves
quick fixes to the top. On a declaration, references take priority. The
shortcuts reflect your Lua mappings and current leader. Without a connected
server the menu still offers local editing, window and buffer commands.
Language-server capabilities describe supported requests. Specific symbols
may have no results.

| Normal mode | What happens |
| --- | --- |
| `gr` | Search references returned by the server, excluding the declaration. Press Enter to visit a match. |
| `gi` | Jump to a single implementation or choose among several. |
| `gD` | Read up to 100 lines around the first definition in a popup. The editor uses unsaved text from open buffers. Enter jumps to the definition, Esc keeps your position. |
| `SPC c r` | Type a new symbol name and press Enter to request a workspace rename. |
| `SPC c a` | Choose a server-provided fix or refactoring at the cursor. |

**Ctrl+O** returns from a jump. In the popups, **PageUp/PageDown** move by
a page and **←/→** reveal long lines. A new keystroke cancels a pending code
tool request. Wait for the result before typing a filter.

### Reviewing changes

Rename and text-based code actions open a preview grouped by file. **Ctrl+Y**
applies the entire preview, including rows hidden by a filter. **Esc** or
**Ctrl+G** cancels. Vimacs checks the targets before applying, keeps the
current window focused and opens additional files as modified buffers.
Use **`u`** once in each affected buffer to undo. **`:wa`** writes all changed
named buffers, including any earlier edits.

The preview accepts local UTF-8 text edits within the server's workspace.
Overlapping ranges, stale document versions, file operations and actions
requiring external commands are unsupported. Vimacs limits a preview to
512 files, 20,000 rows and 32 MiB of combined source and replacement text.
Unopened files must be at most 8 MiB each.

### Function help

In a Lua file with LuaLS installed, try typing `requ`. Highlight `require` in
the completion list and pause briefly. The documentation panel shows the
signature, return values, description and manual link supplied by LuaLS.
Press Tab to insert the name, then type `(` to see which argument goes next.
No extra Vimacs plugin is needed.

- Vimacs requests signature help on `(` and `,` and refreshes it as you edit.
  The active parameter is highlighted. Closing a nested call can restore the
  outer signature. **Ctrl+K** in Insert mode or **`:signature`** in Normal mode
  requests help at the current position.
- **Alt+↑/↓** scrolls three lines at a time. **Alt+[** and **Alt+]** switch
  overloads. **Ctrl+G** dismisses help without leaving Insert mode.
- **`:signature off`** disables automatic argument hints for the session.
  **`:signature on`** enables them again. Manual help remains available.
- Content depends on the language server. Standalone HTTP(S) links show their
  address and are clickable in terminals with OSC 8 support. Links never
  open automatically.

The panel fits inside the active split and leaves the cursor and completion
list visible. When space is tight it may be hidden. Vimacs requests missing
documentation only for the selected suggestion after a short pause and
ignores late replies after changes to the selection, cursor or buffer.

### Diagnostics

When the server publishes diagnostics, the gutter shows the most severe entry
on each line and the status line shows counts for errors (`E`), warnings (`W`),
information (`I`) and hints (`H`). Press `gl` for messages on the current line.
Use `]d` and `[d` to jump between locations, wrapping around the buffer.

Open `:diagnostics` or press `SPC l d` to filter messages in the current buffer.
Choose with the arrow keys and press Enter to jump. `Ctrl+O` returns to the
previous location. Edits clear old diagnostics, and out-of-date versioned
reports are ignored. Vimacs accepts push diagnostics for open files and retains
up to 2,000 entries per report. Servers that only offer pull diagnostics need
a separate client request, which this version does not implement.

### Completion

Completion suggestions appear in a small dropdown at the cursor after a
150 ms typing pause after the first identifier character, a dot, or `::`.
The label on the left identifies the kind of result, for example `fn`,
`var` or `snip`. The adjacent panel shows details and documentation when
available. Move through the list to change the preview.

Try typing `fum` on a blank line in a `.go` file. The method template shows
the code that Tab will insert. Edit the example names after insertion.
The built-in Go templates `func`, `fum`, `fmain`, `fori` and `forr` also
work without gopls. Other suggestions depend on the language server.
See [popup preferences](keys.md#popup-preferences) to change placement,
visible rows and automatic triggers.

**Ctrl+Space** explicitly requests suggestions at any position. **Tab** accepts
the highlighted entry; without a visible menu it still inserts a tab.
**Enter always inserts a newline**, so ordinary typing cannot accidentally
accept a suggestion. Up/Down and Shift+Tab navigate the list.

The editor synchronizes the current document before requesting suggestions
and discards results after edits, cursor movements, dismissal or buffer
switches. Server-provided replacement ranges and additional edits, such as
imports, are applied together as **one undoable change**, using the negotiated
Unicode position encoding. Invalid or overlapping edits leave the document
unchanged. Suggestions never block typing; rapid input cancels earlier work.
While a server is still indexing, Ctrl+Space can request a fresh list.

This first version supports plain-text completion and handles common snippet
placeholders defensively, but does not advertise full snippet support or offer
linked placeholder navigation or completion commands. Resolved documentation
never changes the edits applied by Tab.

**Memory/CPU design:** One rust-analyzer process is shared by all open Rust
buffers within a workspace. Vimacs uses document revision numbers so ordinary
cursor movement never sends text to the server. Changes are sent as minimal
Unicode-safe edits with the server's negotiated position encoding (UTF-16 by
default); no LSP server is started for files outside the configured languages.
After closing a buffer,
Vimacs informs the language server. External tools such as rust-analyzer are
not bundled with Vimacs.

Repeated navigation requests are deduplicated; superseded requests are canceled
and outstanding requests have a timeout and a fixed queue limit. Failed or
unresponsive initialization is reported instead of staying stuck at startup.
Workspace configuration is cached, so idle ticks and cursor motions do not
repeat filesystem root discovery. Mason updates invalidate the cache.

Refactoring actions remain on the roadmap. Language servers and
keybindings remain configured in Lua; add more languages to your runtime copy of
`plugins/mason.lua` and use `:reload mason`. GitHub Actions exercises a real rust-analyzer
server on both Linux and macOS in addition to protocol unit tests.

## Syntax-aware function selection

Move your cursor **anywhere inside a function**, press **`vaf`** (Visual,
around function) or **`SPC v f`** (Space, v, f). Vimacs highlights the whole
function, from its declaration through its closing delimiter, even with
nested braces or multiline definitions. The selection is real: press
**`y`** to copy it to the clipboard, **`d`** to delete it
(undo with **`u`**), or **`Esc`** to cancel. You can also create a
regular Visual selection with **`v`** and cursor motions.

Function boundaries are resolved on demand using [Tree-sitter](https://tree-sitter.github.io/),
using [separately installed parsers](install.md#optional-parsers) for
Rust, Python, Go, JavaScript/JSX, TypeScript/TSX, C, C++, Java, Bash,
Lua, Ruby, PHP, C#, and Swift. The innermost surrounding function is
preferred, including methods and common closures. There is no LSP
requirement. Context help can also use an installed parser.

Unsupported file types (including Markdown itself) report a message rather
than guessing. Embedded languages in Markdown code fences and very large
files (above 12 MiB) are not yet supported for function selection; ordinary
syntax highlighting is unaffected.

## Syntax highlighting

**Enabled by default**, with no plugin installation or configuration. Vimacs uses
[Syntect](https://github.com/trishume/syntect) plus the extended language
grammars from [two-face](https://docs.rs/two-face/latest/two_face/) (derived
from bat). This covers Markdown (including fenced code), Rust, C/C++, Python,
Go, JavaScript/TypeScript, Java, Kotlin, Swift, Lua, Shell, Fish, YAML, TOML,
JSON, Dockerfile, Terraform, Nix, SQL, HTML/CSS and many more. The active
language appears in the status line; unknown files use plain text.

Colors use 24-bit ANSI foregrounds with the embedded `base16-ocean.dark`
theme. The terminal's existing background remains unchanged. Use
`:syntax off` and `:syntax on` to toggle highlighting within a session.

Parsing is cached incrementally across lines; editing invalidates the affected
line and subsequent parser state. No external syntax files or language servers
are required. Syntax highlighting is lexical, not semantic LSP highlighting.

The embedded grammars have their own third-party licenses; see
[two-face's acknowledgments](https://docs.rs/two-face/latest/two_face/acknowledgement/index.html).
