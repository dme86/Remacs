# Keyboard shortcuts

Use **F1** to see actions for your current position. Start with the [first file tutorial](first-file.md) if you are new to modes.

## Search offline help

On main after v0.4.0, type **`:help split`** and press Enter. The picker
shows topics, shortcuts and registered commands. **`:h wndw`** finds Window
by matching letters in order. **`:help`** starts with all topics.
Wide windows show a preview when finder previews are enabled.

- Type to filter. Use **↑ / ↓** or **Tab / Shift+Tab** to select a result.
- **Enter** or **→** opens the topic. Reading a command never runs it.
- Type to filter lines inside the article. **Ctrl+U** clears the search.
- Use **PageUp / PageDown** to scroll. **←** or **Esc** returns to the
  previous results. **Esc** in the list or **Ctrl+G** anywhere closes help.

The shortcut table shows defaults with your current leader. Command entries
include an active normal-mode shortcut when available. For actions specific
to the code under your cursor use **F1** or **Leader ?**.

## Quick reference

Vimacs starts in **NORMAL** mode. Press **`i`** to enter **INSERT** mode and
**`Esc`** to go back. Commands below use sequential keys: `SPC f f` means
press Space, then `f`, then `f` — not all three together. The minibuffer
shows the sequence so far and the available next keys. Throughout this guide,
`SPC` stands for the [configurable leader](#leader-and-window-shortcuts).

| Action | Shortcut |
| --- | --- |
| Insert mode | **`i`**, **`a`**, **`I`**, **`A`**, **`o`**, **`O`** |
| Normal mode | **`Esc`** |
| Move | **`h` / `j` / `k` / `l`**, arrows, **`w` / `b`**, optional count (e.g. **`5j`**, **`12k`**) |
| Word starts / whitespace-delimited starts | **w / b** and **W / B** |
| Next / previous word ends | **e / ge** and **E / gE** |
| Previous / next sentence or paragraph | **( / )** and **{ / }** |
| [Fold a function](code.md#fold-functions) | **za** toggle, **zc** close, **zo** open, **zM** close all, **zR** open all |
| Search forward / backward | **`/`** / **`?`** then text and **Enter** |
| Repeat search / reverse direction | **`n`** / **`N`**, optionally with a count like **`3n`** |
| Replace on this line or throughout the buffer | **`:s/old/new/g`** or **`:%s/old/new/g`** |
| Beginning / end of line | **`0` / `$`** |
| First / last line | **gg / G**, absolute jump via **42G** or **42gg** |
| Go to line number | **`:42`**, then **Enter** (first nonblank on line 42) |
| Scroll down / up half a page | **Ctrl+D / Ctrl+U** (Normal or Visual) |
| Scroll forward / back a page | **Ctrl+F / Ctrl+B** (Normal or Visual), **PageDown / PageUp** (Normal, Insert or Visual) |
| Jump backwards / forwards | **Ctrl+O / Ctrl+I** or **Alt+Left / Alt+Right** |
| Previous / next edit (global) | **g; / g,** |
| Set local / global mark | **ma / mA** |
| Jump to mark | **'a** (line) / **`a** (exact column), uppercase for cross-file |
| Select function (Tree-sitter) | **`vaf`** or **`SPC v f`** |
| Diagnostics list / current line | **`SPC l d`** or **`:diagnostics`** / **`gl`** |
| Next / previous diagnostic | **`]d`** / **`[d`** |
| Context help and searchable actions | **F1**, **`SPC ?`** or **`:context_help`** |
| Find references / go to implementation | **`gr`** / **`gi`** |
| Peek at definition | **`gD`** (uppercase D) |
| Rename symbol / code actions | **`SPC c r`** / **`SPC c a`** |
| LSP definition and hover | **`gd`** and **`K`** |
| Function signature and argument help | Automatic in calls, **Ctrl+K** in Insert mode or **`:signature`** |
| Scroll documentation / cycle overloads | **Alt+↑/↓** / **Alt+[** and **Alt+]** |
| Code completion (Insert mode) | Automatic, or **Ctrl+Space**; **↑/↓** choose, **Tab** accept |
| Language-server manager | **`:mason`** or **`SPC l m`** |
| Bundled and Git plugins | **`:plugins`** |
| Select characters / whole lines | **`v` / `V`** (Shift+V), then move the cursor. **`Esc`** cancels |
| Move selected lines down / up | **`J` / `K`** in either Visual mode, optionally preceded by a count |
| Markdown in the browser | **`SPC m b`** or **`:md browser`** |
| Live Markdown preview | **F5**, **`SPC m p`** or **`:md`** |
| Yank / delete / change / paste over selection | **`y` / `d` / `c` / `p`** in either Visual mode |
| Delete character / line | **`x` / `dd`** |
| Yank line / paste after / paste before | **`yy` / `p` / `P`** (system clipboard shared with other apps) |
| Undo / redo | **`u` / `Ctrl+R`** |
| Floating file finder | **`SPC f f`** |
| Open or create by path | **`Ctrl+X Ctrl+F`** or **`:e path`** |
| Switch buffers (searchable picker) | **`Ctrl+P`** or **`SPC b b`** |
| Next / previous buffer | **`Alt+n`** / **`Alt+p`**, **`Ctrl+PageDown`** / **`Ctrl+PageUp`** or `SPC b n/p` |
| Focus split left / down / up / right | Hold **Alt** and press **h / j / k / l** |
| Split below / to the right | **Alt+s** / **Alt+d** |
| Toggle the buffer line | **`SPC b t`** or **`:bufferline`** |
| Toggle last buffer | **`SPC b l`** |
| Close current buffer (only if saved) | **`SPC b d`** |
| Split vertically (side by side) | **`SPC w v`**, **`Ctrl+W v`** or **`Ctrl+X 3`** |
| Split horizontally (top and bottom) | **`SPC w s`**, **`Ctrl+W s`** or **`Ctrl+X 2`** |
| Focus below / above | **`SPC w j`** / **`SPC w k`**, or **`Ctrl+W j`** / **`Ctrl+W k`** |
| Grow / shrink height | **`SPC w +`** / **`SPC w -`**, or **`Ctrl+W +`** / **`Ctrl+W -`** |
| Focus left / right window | **`SPC w h` / `SPC w l`**, or **`Ctrl+W h` / `Ctrl+W l`** |
| Next / previous window | **Tab** cycles forward when the tree is hidden; **`SPC w w` / `SPC w W`**, **`Ctrl+W w` / `Ctrl+W W`**; **`Ctrl+X o`** cycles |
| Swap neighboring splits | **Ctrl+W x**, **Leader w x** or **:swap** |
| Maximize split / restore layout | **`Ctrl+W z`**, **`SPC w z`** or **`:zoom`** |
| Close window / keep only this window | **`SPC w c` / `SPC w o`**, **`Ctrl+W c` / `Ctrl+W o`**, or **`Ctrl+X 0` / `Ctrl+X 1`** |
| Grow / shrink window; equal widths | **`SPC w >` / `SPC w <`**; **`SPC w =`** (also **`Ctrl+W`** variants) |
| File preview | **→** focus, **←** return, **Ctrl+F** search content, **↑ / ↓** move, **Enter** open at line |
| Fuzzy file search | **`SPC f /`** or **`:find`** |
| Open in a vertical / horizontal split | **v / s** in the tree or **Ctrl+V / Ctrl+S** in the file finder |
| Toggle project file tree | **`SPC o p`**, **`SPC f t`** or **`Ctrl+N`** |
| Floating LazyGit (Lua toggleterm plugin) | **`SPC g`** |
| Floating project shell | **`Ctrl+T`** or **`SPC t`** |
| Save current buffer | **`SPC f s`** |
| Save all modified named buffers | **`SPC b s`** or **`:wa`** / **`:wall`** |
| Quit (prompts if modified) | **`SPC q q`** |
| Command minibuffer | **`:`** then a line number, `w`, `q`, `q!`, `wq`, `e FILE`, `w FILE`, `buffers`, `bn`, `bp`, `b#`, `bd`, `bd!`, `wa` or `wall` |
| Legacy Emacs-style file shortcuts | **`Ctrl+X Ctrl+F`**, **`Ctrl+X Ctrl+S`**, **`Ctrl+X Ctrl+C`** |

### Leader and window shortcuts

Type `:leader ,` and press Enter to use comma. Now `, f s` saves and `, w v`
splits to the right. Try `:leader f6` for a function key or `:leader space` to
restore Space. Run `:leader` to check the current prefix. Vimacs rejects
reserved keys and conflicting single-key actions, keeping the previous leader.

In Normal mode, **hold Alt** (Option on macOS) and press a key below. Keep
holding Alt to repeat actions or move across several windows. The terminal
sends each combination as a unit. Pressing Alt alone does nothing.

| While holding Alt | Action |
| --- | --- |
| `h j k l` | Focus left, down, up or right. With one window, `j/k` still cycle buffers. |
| `s` / `d` | Open another view below / to the right |
| `w` / `Shift+w` | Next / previous window in layout order |
| `1` through `9` | Focus the matching window label, e.g. `2` for W2 |
| `Shift+h/l` or `Shift+←/→` | Shrink / grow width |
| `Shift+k/j` or `Shift+↑/↓` | Shrink / grow height |
| `e` | Equalize split sizes |
| `n` / `p` | Next / previous buffer, even with multiple splits |

Use `:winmod` for a reminder, `:winmod ctrl-alt` to move these actions,
`:winmod off` to disable them or `:winmod alt` to restore them. The original
Alt+j/k buffer bindings return when you move or disable the shortcuts.
Alt+Left/Right keep navigating jump history and Alt+Up/Down scroll LSP help.

The commands apply to this session. To keep your choice, put these lines in
[`~/.config/vimacs/init.lua`](lua-api.md#configuration-and-interactive-development)
and run `:reload`. See [examples/init.lua](../examples/init.lua) for custom bindings.

```lua
vimacs.keymap.set_leader(",")
vimacs.keymap.set_winmod("alt")
```

On macOS, if Option produces special characters, configure the terminal to
send **Option as Meta** (Esc prefix). Where supported, use left Option for
Meta and keep right Option for typing symbols. Some terminals intercept
number keys or modified arrows. The leader and Ctrl+W bindings remain available.

The editor supports multiple independent file buffers, a status line, a minibuffer,
UTF-8 text editing, basic horizontal/vertical scrolling, and CRLF/LF preservation.
This is a **small subset** of Vim/Evil, not full compatibility with Doom Emacs.

Line numbers in `:NUM` are one-based: `:0` goes to the first line and a number
past the end goes to the last. Scrolling moves the viewport and cursor together,
keeping the cursor's screen row until a file boundary. Half-page scrolling uses
half the visible text height; in Normal mode, a count such as `3 Ctrl+D` moves
exactly three lines for that command only. Full pages leave two context lines (where space
allows); `3 Ctrl+F` moves three pages. Counts are consumed by the scroll and do
not affect the next motion. `Ctrl+V` / `Alt+V` remain full-page aliases, while
`Ctrl+PageDown` / `Ctrl+PageUp` still switch buffers in Normal mode. Scrolling
in Visual mode extends the selection. Return to a line-jump or scroll origin
with `Ctrl+O` in Normal mode. Prompts, search fields, the file tree and floating
terminals retain their own key handling.

## Command suggestions

Press **:** to open a small command menu above the input line. Type a few
letters in order. For example, `:plg` finds `:plugins`. Press **Tab** to fill
in the name, then **Enter** to run it. Exact names and prefixes rank first.
The menu also includes commands registered by your Lua configuration.

Use **↑/↓** to select a result and **Enter** to run it, or **Esc** to cancel.
Without an explicit selection, Enter runs the text you typed. Add a space
after `:plugins`, `:md` or `:popup` to explore subcommands. Try `:md img kt`
and press Tab to complete `:md images kitty`.

## Popup preferences

Type `:popup` to see current settings. Add a space to explore options with
the arrows and Tab. Try `:popup rows 5` and `:popup position above` in
Normal mode, then start typing in a source file. Vimacs uses the available
space and switches sides when the preferred side cannot fit a single entry.

| Command | Values | Default |
| --- | --- | --- |
| `:popup commands` | 1–12 command hints above `:`, or `off` | 6 |
| `:popup rows` | 1–30 visible suggestions | 10 |
| `:popup position` | `auto`, `above`, `below` the cursor | auto |
| `:popup docs` | Completion documentation and snippet preview, `on` or `off` | on |
| `:popup kinds` | Symbol type labels, `on` or `off` | on |
| `:popup trigger` | 1–8 identifier characters, or `manual` for Ctrl+Space only | 1 |
| `:popup finder` | `top`, `center`, `bottom` | center |
| `:popup finder-rows` | 5–60 visible files | 24 |
| `:popup preview` | File preview, `on` or `off` | on |

Use `:popup reset` to restore defaults. Settings last for the current session.
To keep them, put commands like these in `~/.config/vimacs/init.lua`:

```lua
vimacs.commands.run("popup", "rows 6")
vimacs.commands.run("popup", "position above")
vimacs.commands.run("popup", "trigger 2")
vimacs.commands.run("popup", "finder bottom")
vimacs.commands.run("popup", "finder-rows 12")
```

## Git changes

Press **Leader c n** for the next change or **Leader c p** for the previous
one. The sequence wraps at either end of the file. Leader defaults to Space.
The aliases `]c` and `[c` also work. See [GitSigns](terminal.md#changes-beside-the-line-numbers).

## Org notes

[Org and agenda](org.md) use **Leader o a** for the agenda and **Leader o c**
for capture. In .org files, **Tab** folds, **Shift+Tab** toggles the outline,
**Enter** checks an item and **Leader o t** cycles status. Use **Ctrl+W w**
to switch windows. **Leader o s** schedules and **Leader o d** sets a deadline.
