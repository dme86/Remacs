<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/vimacs-dark.svg">
    <img src="assets/vimacs-light.svg" alt="Vimacs" width="300">
  </picture>
</p>

<h1 align="center">Vimacs</h1>
<p align="center"><strong>A little editor with room to grow.</strong></p>

**Vimacs** is a tiny terminal text editor written in Rust, inspired by the
keyboard-first editing experience of [MicroEmacs](https://github.com/mittelmark/microemacs).
No GUI, no menus, no daemon, and no configuration required to start editing.
The default keymap is **Vim-style modal editing** with a **Doom-inspired Space leader**.

This is an independent implementation, **not** a port of MicroEmacs' C code.
It includes multiple buffers, a shared and reloadable Lua runtime, persistent
jumps, native clipboard integration and asynchronous LSP navigation.

## Upgrading from 0.1.x

Install the new `vimacs` executable separately. Copy your previous configuration
to `~/.config/vimacs/` and update Lua references to the `vimacs` global and
`require("vimacs.…")` modules. Use the `VIMACS_` prefix for environment variables.
Review external plugins for compatibility before enabling them. Existing files
are left in place.

## Get started

Install [stable Rust with Cargo](https://rustup.rs/), GNU Make, Git and a C/C++
toolchain. The following commands cover the platform tools. The Linux examples
also include optional helpers to keep copied text available after Vimacs exits.

| System | Platform tools |
| --- | --- |
| macOS | `xcode-select --install` |
| Debian / Ubuntu | `sudo apt install build-essential git pkg-config wl-clipboard xclip` |
| Fedora | `sudo dnf install make gcc gcc-c++ git pkgconf-pkg-config wl-clipboard xclip` |
| Arch Linux | `sudo pacman -S --needed base-devel git wl-clipboard xclip` |
| openSUSE | `sudo zypper install make gcc gcc-c++ git pkg-config wl-clipboard xclip` |

```sh
git clone https://github.com/dme86/vimacs.git
cd vimacs
make install
"$HOME/.local/bin/vimacs" README.md
```

`make install` checks prerequisites and builds the locked release in a temporary
directory. It installs just the executable in `~/.local/bin`. No root access
is needed. Add `export PATH="$HOME/.local/bin:$PATH"` to your shell profile if
needed. Run `make install` again after updating the checkout.

| Command | Purpose |
| --- | --- |
| `make doctor` | Check build tools and show clipboard options without changing the clipboard |
| `make install PREFIX="$HOME/tools"` | Install to `~/tools/bin/vimacs` |
| `make install PREFIX=/usr DESTDIR="$PWD/stage"` | Stage a package under `stage/usr/bin` |
| `make uninstall` | Remove the executable, leaving configuration and plugins alone. Use the same `PREFIX` and `DESTDIR` as for installation |
| `make test` / `make check` | Run unit tests / run formatting checks, Clippy and tests |

To try the editor without installing it, use `./dev run --locked -- README.md`.

Open an existing file or pass a new filename to create it on first save.
Start with `vimacs` to open an empty unnamed buffer.

## Releases and upgrades

The bottom right of the editor shows the installed version. A green
`v0.2.0 ↑ v0.2.1` means a newer stable release is available. Use `:version`
to see the version and the corresponding shell command.

| Shell command | Purpose |
| --- | --- |
| `vimacs --version` | Print the installed version offline |
| `vimacs --check-update` | Check GitHub now, bypassing the daily cache |
| `vimacs --upgrade` | Replace the running command's executable with the latest stable build |
| `make check-update` / `make upgrade` | Run those commands on the installation under `PREFIX/bin` |

The startup check runs in the background at most once per 24 hours. It uses
`curl` to request public GitHub release metadata over HTTPS. No file names,
document contents or usage data are sent. The cache holds a timestamp and
the most recent stable tag. Set `VIMACS_UPDATE_CHECK=0` to disable startup
requests. Manual checks still work. Offline startup is silent.

**Only an explicit upgrade installs a release.** It needs `curl` and a writable
install directory. It verifies the size and GitHub SHA-256 digest, checks the
downloaded executable's `--version`, then replaces the file atomically. Restart
open sessions to use it. Configuration and plugins stay in place. If you use
a package manager, upgrade through that manager. Source builds can still use
`make install` from an updated checkout.

See [Releases](https://github.com/dme86/vimacs/releases) for published builds
and the [release guide](docs/releases.md) for versioning and GitHub Actions.

## Keyboard shortcuts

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
| Context help and searchable actions | **F1**, **`SPC ?`** or **`:help`** |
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
| Open file in a buffer | **`SPC f f`** (or select in tree) |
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
| Close window / keep only this window | **`SPC w c` / `SPC w o`**, **`Ctrl+W c` / `Ctrl+W o`**, or **`Ctrl+X 0` / `Ctrl+X 1`** |
| Grow / shrink window; equal widths | **`SPC w >` / `SPC w <`**; **`SPC w =`** (also **`Ctrl+W`** variants) |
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
[`~/.config/vimacs/init.lua`](docs/lua-api.md#configuration-and-interactive-development)
and run `:reload`. See [examples/init.lua](examples/init.lua) for custom bindings.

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

## Select whole lines

Press **Shift+V** in Normal mode to select the entire current line. The status
line shows the selection size, including blank lines. Extend it with `j` / `k`,
the arrow keys, `gg` (start of file) or `G` (end of file). Press `o` to move
the other end. Switch between `v` and `V` without losing the anchor. Press the
active mode key again or `Esc` to cancel.

| Keys | Result |
| --- | --- |
| `3Vy` or `V2jy` | Copy the current line and the next two lines |
| `VjJ` | Move this line and the next one down together, keeping both selected |
| `Vk3K` | Move this line and the previous one up three places |
| `Vkd` | Cut the current and previous lines |
| `Vaf` | Select the surrounding function by whole lines in a supported language |
| `Vjc` | Replace two lines by typing in Insert mode. Press `Esc`, then `u` to undo the whole change |
| `Vjp` | Replace two lines with the clipboard contents |

In either Visual mode, **J** and **K** move all touched lines, including
blank lines. Press them repeatedly to adjust the position. Indentation,
selection direction and the clipboard are preserved. Press `Esc`, then `u`
to undo the last move, including a counted move like `3J`.

After copying or cutting lines, use `p` to put the block below the cursor or
`P` to put it above. The two paste commands also work after `yy` and `dd`.

## Live Markdown preview

Press **F5** while editing, even in Insert or Visual mode. In Normal mode,
**`<leader> m p`**, **`:md`**, **`:markdown`** and **`:MarkdownPreview`**
also toggle the preview. Use `:md on` or `:md off` to set it explicitly.
Try it on this README or an unsaved buffer.

The preview follows your cursor and updates as you type. It appears on the
right in wide panes and below the source in narrow ones. If the pane is too
small, enlarge it to bring the preview back. Each buffer remembers its setting
while open. Your existing splits and focus stay intact.

Scroll the preview with **Alt+↑/↓** or `:md up` and `:md down`. Moving the
source cursor resumes automatic scrolling. Open LSP documentation takes
priority for the Alt shortcuts.

Vimacs renders headings, emphasis, links, lists, task boxes, block quotes,
code blocks, local images and tables directly in the terminal. The terminal
preview runs in memory and needs no browser or image conversion tools.
Heading levels use distinct rules, colors and emphasis within the
terminal's fixed-size cells. Tables respect column alignment and wrap long
values inside cells. In very narrow panes each value gets its column label.

### Images in the terminal

Open this README and run `:md` to see the logo. Vimacs supports Markdown
images like `![Icon](assets/vimacs-dark.svg)`, HTML `<img>` tags and
`<picture>` with light and dark sources. Use `:md light` or `:md dark` to
choose the matching source for your terminal. Images scale with the pane.

| Command | Image display |
| --- | --- |
| `:md images` | Show the current mode |
| `:md images auto` | Detect Kitty or Ghostty, iTerm2 or WezTerm. Use colored half blocks elsewhere, including inside tmux and screen |
| `:md images blocks` | Force colored text cells if native graphics look wrong |
| `:md images kitty` / `:md images iterm` | Force a supported graphics protocol |
| `:md images off` | Show alternative text |

Set `VIMACS_IMAGES` to `auto`, `blocks`, `kitty`, `iterm` or `off` to set the
startup preference. Supported formats are PNG, JPEG, GIF, WebP and SVG.
The terminal shows a static frame. SVGs work best with text converted to
paths. Embedded files and external resources in SVGs are disabled.

Both previews resolve images relative to the named Markdown file. Paths
must stay within its folder or subfolders. Remote URLs, missing files and
unsupported images fall back to text. The previews limit local image data
to 12 MiB per file and 32 MiB in total per preview.

### Browser preview

Use **`<leader> m b`** or **`:md browser`** to open the current buffer in your
default browser. This view has six heading sizes, light and dark themes, and
scrollable tables. Clear **Follow cursor** to read elsewhere while editing.
The browser and terminal previews can run together.

Only one buffer is served at a time, including unsaved edits. Switching buffers
leaves the preview pinned to its original document. Toggle it again there,
close that buffer or use **`:md stop`** from any buffer to stop serving.
Closing just the tab leaves the preview service running until stopped. The
last rendered page can remain visible in an open tab after disconnecting.

The browser option starts a read-only server on `127.0.0.1` with a random
per-session URL. Anyone with local access and that URL can read the preview.
Vimacs writes no preview files and loads no external assets. Only referenced
local images are served. Click an image or focus it and press Enter to
enlarge it. Press Esc to return. The preview recognizes a small set of README
tags for images, headings, centered paragraphs and emphasis. Other HTML is
escaped and links stay inert. Opening the tab uses `open` on macOS and
`xdg-open` on Linux.

## Search the current buffer

In Normal mode, type `/TODO` or `?TODO` to preview the next or previous hit.
Search is literal, case-sensitive and limited to one line per match. It wraps
around the buffer and includes unsaved edits. The current hit is highlighted.
Press `Enter` to jump, or `Esc` / `Ctrl+G` to restore the cursor and scrolling.
Only confirmed jumps in named buffers enter the jump history (`Ctrl+O`).

Use `n` to continue in the original direction and `N` to go the other way.
An empty query followed by `Enter` reuses the last pattern in the new direction.
Press `Esc` in Normal mode to clear the highlight.

## Replace text

In Normal mode, type a command and press Enter. Each command creates a single
undo step (`u`) and leaves the changes unsaved until you write the buffer.

| Command | Result |
| --- | --- |
| `:s/old/new/` | Replace the first occurrence on the current line |
| `:%s/old/new/g` | Replace all occurrences in this buffer |
| `:%s//new/gi` | Reuse the last search, ignoring case |
| `:%s#/tmp/app#/srv/app#g` | Use a different separator for paths |
| `:%s/item-(\d+)/id-$1/gr` | Use a regular expression and a capture group |

Patterns and replacements are literal by default. Add `g` for every match on
each selected line, `i` to ignore case and `r` for Rust regex syntax with
`$1` or `${name}` captures. An empty replacement deletes matches. Escape the
delimiter with a backslash or choose another delimiter. Matches never cross
line boundaries.

## System clipboard

Use `yy` for one line, `3yy` for three lines or `y` in either Visual mode.
Yanking a whole line includes its newline, even on a blank line. An empty
character selection leaves the clipboard alone. Cuts also update the clipboard.

- **macOS** uses the native pasteboard and falls back to `pbcopy` on write errors.
- **Wayland** tries `wl-copy` from `wl-clipboard`. **X11** tries `xclip` with
  the clipboard selection. These helpers serve copied text after editor exit.
  If a helper is absent or fails, Vimacs uses its built-in desktop backend.
  Persistence then depends on your desktop clipboard manager.
- **SSH** users can opt in with `VIMACS_CLIPBOARD=osc52 vimacs file.txt`.
  Vimacs sends yanks and cuts to the local terminal. The terminal must allow
  OSC 52 writes and may limit their size. Delivery cannot be confirmed.
  In this mode `p` and `P` use the internal register. Use your terminal's
  paste shortcut for text copied elsewhere.

On the desktop, `p` and `P` use the system clipboard and preserve whole-line
paste while its contents match the register. A cleared clipboard or image
pastes nothing. A failed read falls back to the internal register.

If a write fails, the status shows **internal only**. Paste uses the latest
internal copy until the next successful export. Run **`:clipboard`** to retry
the last yank or cut without selecting the text again. This replaces the
current system clipboard contents.

Terminal paste (e.g. **Cmd+V** in macOS terminals, or **Ctrl+Shift+V** on
Linux) uses bracketed paste. Multi-line UTF-8 text is inserted literally,
without triggering Normal-mode commands, and is one undoable edit when in
Insert mode, with separate undo steps for text typed before and after the paste.
In file/command prompts and all search pickers, paste inserts the first line
as literal input; press Enter yourself to submit it. Clipboard access is lazy;
no GUI clipboard connection is needed
until the first copy or `p`. Linux Wayland support uses the compositor's
`ext-data-control-v1` or `wlr-data-control` protocol (or XWayland fallback).

### macOS

Vimacs runs directly in Terminal.app, iTerm2, Alacritty, or `rst` on macOS.
With a recent Rust toolchain installed:

```sh
make install
"$HOME/.local/bin/vimacs" ~/Documents/notes.txt
```

From an open editor, use `SPC f f` to enter a filename, or `:e path/to/file`.
Opening another file does **not** require saving the current one: unsaved changes
stay in their own buffer. Start an empty document with `vimacs` and save it
via `SPC f s`.

## Command suggestions

Type `:` to see live command names, including your Lua commands. Keep typing to
filter by prefix, use ↑/↓ to select, Tab to complete, Enter to run or Esc to
cancel. Without a selection Enter runs exactly what you typed. Try `:plugins `
or `:md images ` with a trailing space for subcommands.

`:plugins` lists the bundled Mason, LSP, toggleterm and tree modules alongside
registered Git plugins. Enter opens the indicated command for a bundled module
or installs a registered plugin. Bundled defaults ship with Vimacs and update
with the editor. No remote catalog is fetched. Register a trusted external
repository with `:plugins add NAME REPO`.

## Lua configuration and plugins

Commands, default keymaps, hooks and plugins run in **one persistent Lua 5.4
runtime**. Rust provides fast text operations, rendering, I/O, PTY sessions and
asynchronous LSP services. The tree, toggleterm, LSP and Mason plugins share the
same public API and module cache.

Try a command immediately with `:lua vimacs.message("Hello")`, load a plugin with
`:luafile /path/to/plugin.lua`, then edit it and use `:reload /path/to/plugin.lua`.
`:reload tree`, `:reload toggleterm`, `:reload lsp` and `:reload mason` update the
bundled modules without rebuilding or restarting. `:reload` reloads your user
configuration. Registered Lua commands are available directly from `:`.

User configuration lives in `~/.config/vimacs/init.lua` (or
`$XDG_CONFIG_HOME/vimacs/init.lua`; `$VIMACS_CONFIG_DIR` overrides the directory).
Place modified bundled plugin files in that directory's `plugins/` folder,
such as `~/.config/vimacs/plugins/mason.lua`, then reload the module.

The [Lua API guide](docs/lua-api.md) documents configuration discovery, commands,
multi-key mappings, buffers, editor events and reload behavior.
[examples/init.lua](examples/init.lua) is a usable configuration example;
[lua/defaults.lua](lua/defaults.lua) contains the existing default editor policy.
Embedded Lua files remain available as installation fallbacks.

## Git plugin manager

Open **`:plugins`** to search and manage external Vimacs Lua plugins. Git must
be available on PATH. To add one, replace this example's placeholder URL with
a repository you trust:

```text
:plugins add notes https://example.com/you/vimacs-notes.git
```

**`add` registers and installs the plugin explicitly.** Optional arguments select
the branch and repository-relative entry file:
`:plugins add NAME REPO [BRANCH] [ENTRY]` (defaults: `main`, `plugin.lua`).
Installations and updates run in the background and become active **after
restarting Vimacs**. They do not reload the running plugin.

| Action | Command / popup keys |
| --- | --- |
| Open searchable manager | **`:plugins`** |
| Install a registered plugin | **`:plugins install NAME`** or **Enter** on its row |
| Install missing registered plugins | **`:plugins sync`** or **Ctrl+S** |
| Update one installed plugin | **`:plugins update NAME`** or **Ctrl+U** on its row |
| Update all installed plugins | **`:plugins update`** |
| Check remote branch hashes | **`:plugins check`** or **Ctrl+R** |
| Remove a registration | **`:plugins remove NAME`** |

Type to filter; arrows or Tab select a row, **Ctrl+L** clears the filter, and
**Esc** closes the popup. Update availability appears as a badge and a
notification. Vimacs also checks remote branch hashes asynchronously at startup;
checks do not install updates. `update` without a name updates all installed
plugins regardless of a previous check result. `sync` installs only missing
plugins. Removal takes effect after restart and retains cached snapshots.

Installed code is stored as immutable Git commit snapshots with a manifest:

- macOS: `~/Library/Application Support/Vimacs/plugins`.
- Linux: `${XDG_DATA_HOME:-~/.local/share}/vimacs/plugins`.
- Set **`VIMACS_PLUGIN_HOME`** to an absolute directory to override that location.

At startup, installed entries load alphabetically in the shared Lua interpreter,
after bundled plugins/defaults and before `init.lua`, so user configuration can
override them. A repository's `plugin.lua` must use the **Vimacs Lua API**;
Neovim plugins are not automatically compatible. Namespaced helper modules can
live under `lua/`, for example `lua/notes/helpers.lua` loaded with
`require("notes.helpers")`. Configuration-directory Lua modules have priority.
This version does not manage plugin dependencies or build hooks. See the
[managed plugin API and repository layout](docs/lua-api.md#managed-git-plugins)
for authoring details.

## Mason-like language-server manager (Lua plugin)

Vimacs includes its own **`plugins/mason.lua`** for declaring the languages and
language servers you want available. It is inspired by the Mason ecosystem
in Neovim, but **is not Mason.nvim or its full package registry**. The same
Lua catalog is consumed by `plugins/lsp.lua`: enabling a language makes
the LSP client recognize it, and the manager knows how to install it.

The initial desired list is **Rust, Lua, Go, Bash, JSON and YAML**. Python,
TypeScript/JavaScript and TOML recipes are included but commented out. Edit
`ensure_installed` in your runtime copy of `plugins/mason.lua`, then use
`:reload mason` to change it.
New languages can be added with an executable command, file extensions, root
markers and a typed installation recipe.

| Action | Command / keys |
| --- | --- |
| Open searchable server manager | **`:mason`** or **`SPC l m`** |
| Install highlighted server | **Enter** in the manager |
| Update highlighted server | **Ctrl+U** in the manager |
| Install all missing desired servers | **`:mason sync`** or **Ctrl+S** |
| Update all desired servers | **`:mason update`** or **Ctrl+R** |
| Install one server | **`:mason install gopls`** |
| Update one server | **`:mason update gopls`** |
| View installer log location | **`:mason log`** |

The popup is the same fuzzy UI used for files and buffers. Server entries
show whether they're installed locally, found on the system PATH, missing,
queued, installing or failed. Install/update jobs run **asynchronously and
one at a time**, so editing remains responsive. After installing a server,
Vimacs retries a previously unavailable LSP without requiring a restart.

**No surprise downloads:** `auto_install = false` and
`auto_update_days = 0` are the defaults. The single explicit
`:mason sync` command installs missing enabled tools. Optionally set
`auto_install = true` or a positive `auto_update_days = 7` in the Lua file
to enable startup installation or periodic refresh (based on
successful managed installs/updates). Automatic updates only cover entries
with a recorded successful installation/update; nothing checks network
versions in the background otherwise. Updates may fetch latest package
versions and execute package-manager install scripts.

**Storage:** Go, npm and Cargo servers install into Vimacs' private directory
(`~/Library/Application Support/Vimacs/mason` on macOS or
`${XDG_DATA_HOME:-~/.local/share}/vimacs/mason` on Linux). The LSP client
uses managed executables in preference to the system PATH.

Rust uses **`rustup component add rust-analyzer rust-src`** rather than
bundling a second compiler. LuaLS uses **Homebrew** (`brew install
lua-language-server`), which changes the regular Homebrew environment
rather than the private Vimacs directory; on Linux, install LuaLS via your
system package manager if `brew` is unavailable. Running
`:mason update` on Rust ensures its components are present in the current
toolchain; **`rustup update` remains a separate, explicit operation**.
Other recipes use local `go install`, `npm install --global --prefix`, or
`cargo install --root`. The required package-manager binary must already be
available on PATH. No arbitrary shell command strings are evaluated.

This first version manages **LSP servers**, not DAP adapters, linters or
formatters, and does not implement Mason.nvim's online registry or version
pinning. Installation logs are kept at `mason/install.log`. The manager's
local package list is intentionally small and auditable.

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
uses F1 for something else, try **`SPC ?`** or **`:help`**. Type part of a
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
150 ms typing pause: after two identifier characters, a dot, or `::`.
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

## Floating terminal & LazyGit (Lua plugin)

Vimacs bundles **`plugins/toggleterm.lua`**, inspired by the configuration
in `dme86/neovim/lua/plugins/toggleterm.lua`. Unlike a shell command that
takes over the whole screen, it opens a centered popup with a real interactive
PTY, an ANSI/VT100 renderer and a curved border.

- **`SPC g`** opens **LazyGit** in the current project's Git root.
- **`Ctrl+T`** (or **`SPC t`**) opens your `$SHELL` in the project root.
- **`Ctrl+T` while a popup is active** hides it and returns to the editor.
  The process continues in the background; reopening resumes its state.
- Inside the popup, keys like arrows, Enter, Escape and Ctrl combinations
  are sent directly to the child program. `q` exits LazyGit normally.

The Lua plugin **owns the bindings, command selection, titles and lifecycle**.
Its adapter uses the shared runtime; Rust supplies PTY sessions, keyboard input
and drawing. Modify your runtime copy of `plugins/toggleterm.lua`, then use
`:reload toggleterm` to customize it. Existing session state survives reload.

LazyGit is an **optional external program**, not bundled with Vimacs. On macOS,
for example: `brew install lazygit`. If it is missing, Vimacs shows an error
and continues editing normally.

Each popup session keeps its own working directory and stays alive when hidden.
Terminal output is buffered in a bounded channel; Rust repaints only changed
popup lines and restores the editor after the popup closes. The terminal
is deliberately separate from Vimacs' file buffers and doesn't alter or
automatically save modified documents. Restarting Vimacs ends its PTY sessions.

## Persistent jumps and named marks

Vimacs follows Vim's distinction between a **jumplist** (places you jumped
from) and a **changelist** (places you edited). Both histories are global
across buffers in Vimacs. Edit one file, switch to another, and return to
either location with just a shortcut.

| Action | Keys |
| --- | --- |
| Older / newer jump | **Ctrl+O / Ctrl+I**, or **Alt+Left / Alt+Right** |
| Older / newer edit | **g; / g,** |
| Set local / global mark | **ma / mA** (lowercase scoped to file, uppercase global) |
| Jump to exact marked position | **`a / `A** |
| Jump to first nonblank character on marked line | **'a / 'A** |

**Example:** edit main.rs, switch to document.rs and edit again. Repeating
**g;** visits the most recent edit locations even across files. **Ctrl+O**
moves back through major navigation positions, **Alt+Right** moves forward.
When a target file is closed, Vimacs automatically reopens it. Missing or
unreadable files are skipped when traversing the jumplist. If a file is
already open, Vimacs reuses that exact buffer, including unsaved edits.

Locations persist as a small JSON file:

- macOS: **~/Library/Application Support/Vimacs/jumps.json**
- Linux: **${XDG_STATE_HOME:-~/.local/state}/vimacs/jumps.json**

Only absolute file paths, line/column coordinates, and named marks are
saved—not unsaved text, document buffers, or undo snapshots. The history
holds at most **200 jumps and 200 edits**; repeated changes on the same
line are collapsed. Distinct jump columns on the same line remain separate,
and new jumps after going backward discard the previous forward branch.
Traversing existing history does not rewrite the history file.
Removed files do not cause placeholder files to be
created.

**Difference from Vim:** Vim's changelist is traditionally per buffer and
its jumplist per window; Vimacs deliberately uses a global edit history.
**Tab changes focus and never traverses jump history.** In legacy PTY mode,
Ctrl+I and Tab send the same character, so Ctrl+I also performs Tab's focus
action there. An explicitly reported **Ctrl+I** and **Alt+Right** (Option+Right
in rst) remain forward-jump shortcuts. Use Alt+Right when your terminal cannot
distinguish Ctrl+I from Tab. Like Vim's simple location marks, these
coordinates cannot yet follow arbitrary insertions after a file has
been closed and reopened. Concurrent processes can overwrite one another's
history; this is a first lightweight persistent version.

## Multiple file buffers

Every opened document has its **own editable text, unsaved/dirty flag,
cursor, scroll position, and undo/redo history**. Opening another file
from the tree, the fuzzy finder, `SPC f f`, or `:e FILE` leaves the old
buffer intact. Opening a file already in the buffer list switches back to
that same buffer rather than rereading the file and losing edits.

Use **`SPC b t`** or **`:bufferline`** to toggle a compact list of open
buffers above the minibuffer. It marks the active buffer with `▶` and unsaved
changes with `●`. The current buffer stays visible on narrow screens.
The line defaults to off. To enable it on startup, add
`vimacs.commands.run("bufferline", "on")` to `init.lua`.

**`Ctrl+P`** opens the same centered, fuzzy-searchable buffer popup as **`SPC b b`**.
The previously used buffer is preselected, so **`Ctrl+P`, `Enter`** quickly
switches back without typing. Press `Ctrl+P` again or `Esc` to dismiss it.
Start typing
to filter by name/path, use Up/Down (or Tab/Shift+Tab), and Enter to switch.
A `●` denotes unsaved edits and `▶` marks the active buffer.
**`Alt+n`** and **`Alt+p`** cycle through buffers directly in Normal mode.
With just one window, **`Alt+j`** and **`Alt+k`** also cycle through buffers.
**`Ctrl+PageDown`** and **`Ctrl+PageUp`** provide an alternative if your
terminal does not transmit Alt/Meta combinations. The original
**`SPC b n`** and **`SPC b p`** also work. These direct shortcuts work even
with the tree focused, returning focus to the editor after switching.
**`SPC b l`** toggles between the two most recently active buffers.
The footer shows a compact **`B 2/4  ●2  SPC b s`** when you're in
buffer 2 of 4 and two buffers have unsaved edits. The `●` count includes
inactive buffers; when none are dirty it shows `●0` and hides the save hint.
These counters are kept ahead of the filename so they remain visible
even in narrower terminals.

Vimacs checks for changes on disk before writing. If a file changed, disappeared
or was created by another program, the write stops and the buffer stays open.
This also applies to `:wq` and Save All. Save a separate copy with `:w NEWFILE`
or explicitly overwrite with `:w!` (current file) or `:w! FILE` (Save As).
Even a forced Save As refuses a path open in another buffer. This check does
not lock files against concurrent writes.

Use **`SPC b s`** in Normal mode (or **`:wa`** / **`:wall`**) to save
**all modified, named buffers**, without switching files or losing their
cursor, scroll, or undo state. If one write fails, Vimacs continues saving
the others and reports the failure; the affected buffer remains dirty.
Unnamed unsaved buffers are skipped safely and reported so you can name
and save them explicitly with `:w FILE`.

**`SPC b d`** or `:bd` closes a clean buffer; a dirty buffer is protected
until saved, unless you explicitly use `:bd!` to discard it.
Quit checks **all** open buffers, including inactive ones, and prompts before
discarding unsaved changes. `:q!` still exits without saving.

Buffers are kept **in memory only**, with no session persistence or
automatic disk swap. Switching uses Rust ownership moves (no document clone);
the bundled syntax grammars and theme are loaded once and shared by all
buffers. Undo histories still use snapshots, but the editor now limits retained
history to **100 steps or roughly 32 MiB per buffer**, whichever is smaller.
For very large files, at least one undo snapshot is preserved even if it
exceeds the limit. Incremental/delta-based undo is planned later.

## Split windows

Use **`SPC w s`**, **`Ctrl+W s`**, **`Ctrl+X 2`** or **`:split`** to open a view
below the current one. Use **`SPC w j/k`** to move down or up. Each view has
its own status line. Horizontal and vertical splits can be nested in any order.
Grow or shrink the height by two rows with **`SPC w +`** / **`SPC w -`**.
A count sets the number of rows to move.

Use **`SPC w v`**, **`Ctrl+W v`** or **`Ctrl+X 3`** to split the current
window into two side-by-side views. The new window starts with the same buffer
and takes focus. Use **`SPC w h/l`** to move left/right, **`SPC w w`** to cycle
forward, or **`SPC w W`** to cycle backward. The active window is marked in its
status line. Existing file-open and buffer-picker commands change the buffer
in the focused window.

In Normal mode, **Tab** focuses the visible file tree; Tab there returns to
the last active window. With the tree hidden, including after closing it,
Tab cycles forward through two or more windows and wraps from last to first.
With one window and no visible tree, Tab leaves the view unchanged. These
focus actions never follow jump history. Insert/Visual mode, prompts, pickers
and terminal popups retain their own input handling.

Each window keeps its own cursor and scroll position. Two windows displaying
the same buffer share text, dirty state and undo history, so edits appear in
both without creating duplicate files or conflicting copies. Up to 16 windows
can be opened. Small terminal sizes temporarily show fewer views while
keeping the window layout and buffers available.

**`SPC w >` / `SPC w <`** grow or shrink the focused window by five columns;
a Normal-mode count such as **`10 SPC w >`** changes ten columns. **`SPC w =`**
balances both dimensions. **`SPC w c`** closes the current view, and **`SPC w o`**
keeps only that view. Closing a window retains its buffer, including unsaved
edits; closing the final window is protected.

The command minibuffer accepts **`:vsplit`** / **`:vs`** and **`:split`** / **`:sp`**,
optionally followed by a filename. Use **`:close`**, **`:only`** or **`:wincmd`**
with the same final key as the corresponding **`Ctrl+W`** command.
The existing **`:q`**, **`:q!`**, **`:wq`** and **`SPC q q`** still operate on
the whole editor and retain their buffer-protection behavior. Prompts and active
terminal popups retain their own input handling.

Window commands and all default bindings live in Lua and can be replaced in
`init.lua`. The [window API](docs/lua-api.md#windows) exposes stable window IDs,
layout operations and window-change hooks to plugins.

## Line numbers and cursor line

**Enabled by default:** a narrow left gutter displays *hybrid relative line numbers*:
the active line shows its absolute line number, while other lines show their
distance from it. For example, a row labeled `7` below the cursor can be
reached with `7j`, or use `7k` for a row seven lines above. Enter
`245G` or `245gg` to jump to absolute line 245.

The current line has a subtle full-width background tint, including empty
space to the right of the text. Both features are integrated with the
incremental renderer so moving between lines does not clear the screen.

## File tree (Lua plugin)

Open the project explorer using **SPC o p** (Space, o, p), **SPC f t**,
**Ctrl+N**, or **:tree**. The tree appears in a narrow left sidebar and
starts at the working directory you launched Vimacs from. You can navigate it
with j/k or arrow keys, expand and collapse directories using l/h, and open
a selected file with Enter. Tab or Esc returns focus to the editor; q
closes the sidebar. Press . to show/hide dotfiles, r to refresh, and g/G
to jump to the first/last entry. Opening a different file preserves
unsaved changes in the original buffer.

The tree is implemented in **plugins/tree.lua** and executed by the shared
Lua 5.4 runtime (mlua). Rust provides filesystem metadata (`vimacs.fs.list`),
paints the sidebar, and processes file-open actions. `:reload tree` loads changes
to its runtime file while preserving the project's navigation state.

### Fuzzy file finding in the tree

Focus the file tree, then press **`/`** (or **`f`**) to open a **centered file
finder overlay** over the editor. Matches are visible immediately, even
before typing. Type a filename or any subsequence, for example `rdme` to
find `README.md`, or `rndr` to find `src/render_engine.rs`.
It searches the entire project including collapsed folders and updates the
ranked matches live. The overlay leaves the file tree open in the background.

The finder is currently a built-in, fzf-*style* Lua fuzzy matcher, **not** an
external `fzf` subprocess and does not require `fzf` to be installed.
If desired, an optional native fzf backend can be added later.

In search mode, use **Up/Down** or **Tab/Shift+Tab** to choose a match,
**Enter** to open it, **Backspace** to edit the query, **Ctrl+U** to clear it,
and **Esc** to cancel the search while keeping the tree open. You can type
`j` and `k` as part of the search query; they are ordinary letters *during*
search mode. Outside search mode, `j/k` remain navigation keys.

The project file list is scanned **once when search starts**, cached while
typing, and limited to 20,000 files / 32 levels to avoid uncontrolled
recursion. Generated/dependency directories such as `.git`, `node_modules`
and `target` are skipped in searches. Hidden files follow the tree's
dotfile visibility setting (`.` toggles it *outside* search mode). The
finder is synchronous in this first iteration; very large project trees may
cause a brief pause on the initial scan.

The sidebar is hidden by default. The editor automatically adjusts the
gutter, horizontal scrolling and cursor coordinates when the tree is shown.

## Syntax-aware function selection

Move your cursor **anywhere inside a function**, press **`vaf`** (Visual,
around function) or **`SPC v f`** (Space, v, f). Vimacs highlights the whole
function, from its declaration through its closing delimiter, even with
nested braces or multiline definitions. The selection is real: press
**`y`** to copy it to the clipboard, **`d`** to delete it
(undo with **`u`**), or **`Esc`** to cancel. You can also create a
regular Visual selection with **`v`** and cursor motions.

Function boundaries are resolved on demand using [Tree-sitter](https://tree-sitter.github.io/),
not regex matching or brace counting. The first implementation supports
Rust, Python, Go, JavaScript/JSX, TypeScript/TSX, C, C++, Java, Bash,
Lua, Ruby, PHP, C#, and Swift. The innermost surrounding function is
preferred, including methods and common closures. There is no LSP
requirement, and parsing runs **only when selecting a function**.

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

## Scope

**Included in v0.1:** opening, editing, and saving text; Vim-style Normal/Insert
modes, basic motions, search and replace, line yank/delete/paste, snapshot-based undo/redo,
Doom-inspired leader shortcuts, hybrid relative line numbers, current-line highlighting,
built-in syntax highlighting, multiple buffers, nested split windows, persistent jumps and marks,
native clipboard integration, context help, asynchronous LSP diagnostics, navigation,
rename, text-based code actions, hover, signature help and completion, a Lua server
manager, a file finder, floating terminals, status line, and minibuffer.

**Not yet included:** LSP file operations, tab pages or mouse support. This release is not
intended to replace a full-featured editor yet. Undo currently keeps up to 100 in-memory whole-document snapshots;
some complex Unicode grapheme clusters and control sequences need more work.

## Development

```sh
./dev                                  # format check, Clippy and tests
./dev test --locked search::           # one group of tests
./dev test --locked actual_lua_ls -- --ignored  # requires lua-language-server
./dev run --locked -- README.md        # try the editor
./dev install --locked --path .        # keep the installed executable only
```

`./dev` runs Cargo in a fresh temporary build directory and removes it on exit,
including failed builds. The checks in a single run share dependencies.
Separate invocations compile from scratch. Cargo's shared registry and installed
commands are untouched by cleanup. For a faster edit/build loop, regular Cargo
commands keep their usual `target/` directory. Run `cargo clean` in that checkout
to remove it. Development and test profiles skip incremental caches and retain
line numbers for backtraces.

See [MicroEmacs](https://github.com/mittelmark/microemacs) for the historical
inspiration. Vimacs does not import MicroEmacs source code.

MIT license.
