# Edit, search and copy

## Jump by word, sentence or paragraph

In `foo.bar baz`, start on the first letter. **w** stops on the dot and
the next **w** reaches `bar`. **W** from the start goes straight to `baz`.
**b** and **B** go back. Lowercase motions distinguish letters, digits
and underscores from runs of punctuation. Uppercase motions use whitespace.

Use **e** or **E** to reach an end and **ge** or **gE** to reach a previous end.
**(** and **)** find sentence starts using punctuation followed by whitespace
or a line break. **{** and **}** move to paragraph breaks at empty lines.
Counts work in Normal and Visual modes. Try **3w** or **v2E**.

## Move two lines together

Put the cursor on the first of three lines. Press **V** (Shift+V), then **j**.
Two lines should be highlighted. Press **J** (Shift+J) to move them below the
third line. Press **Esc** to finish. Use **u** to undo and **Ctrl+R** to redo.

To copy instead, select the lines and press **y**. This is called a *yank*.
Move to the destination and press **p** to paste below it. Try pasting in a
second application to check your system clipboard.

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

From an open editor, use `SPC f f` to search project files or `:e path/to/file` to enter a path.
Opening another file does **not** require saving the current one: unsaved changes
stay in their own buffer. Start an empty document with `vimacs` and save it
via `SPC f s`.

## Line numbers and cursor line

**Enabled by default:** a narrow left gutter displays *hybrid relative line numbers*:
the active line shows its absolute line number, while other lines show their
distance from it. For example, a row labeled `7` below the cursor can be
reached with `7j`, or use `7k` for a row seven lines above. Enter
`245G` or `245gg` to jump to absolute line 245.

The current line has a subtle full-width background tint, including empty
space to the right of the text. Both features are integrated with the
incremental renderer so moving between lines does not clear the screen.

### Style the active line number

In Normal mode, type `:numberstyle` and press Enter to inspect the current
color and weight. Try these commands one at a time. Each applies immediately
to the cursor line in every split. Other line numbers, the row background
and diagnostic markers keep their own styles.

| Command | Effect |
| --- | --- |
| `:numberstyle color #FFB454` | Use amber. Any six-digit RGB hex color works in a true-color terminal. |
| `:numberstyle color default` | Restore the original lavender (`#DFD3FF`) and keep the current weight. |
| `:numberstyle bold on` | Use bold digits. |
| `:numberstyle bold off` | Use normal weight (default). |
| `:numberstyle reset` | Restore both defaults. |

To keep your preferences across restarts, add these lines to
`~/.config/vimacs/init.lua` and run `:reload`:

```lua
vimacs.commands.run("numberstyle", "color #FFB454")
vimacs.commands.run("numberstyle", "bold off")
```

## Cursor blinking

On main after v0.4.0 the block cursor alternates between visible and hidden
every 600 ms, with no idle timeout. Typing or pasting makes it visible again.
The project terminal follows the child application's cursor visibility.

| Command | Effect |
| --- | --- |
| `:cursor` | Show the current settings |
| `:cursor blink on` | Blink continuously at the configured interval |
| `:cursor blink off` | Keep a steady block |
| `:cursor blink terminal` | Use the terminal's default shape and blinking |
| `:cursor interval 500` | Set the length of each phase in milliseconds (100–5000) |
| `:cursor timeout 10` | Blink for ten seconds after input, then stay visible |
| `:cursor timeout 0` | Enable blinking without a timeout |
| `:cursor reset` | Restore the Vimacs defaults |

To keep a custom setting, add these lines to `init.lua`.

```lua
vimacs.commands.run("cursor", "interval 500")
vimacs.commands.run("cursor", "timeout 10")
```

If your terminal forces native blinking, you may see two rhythms. In Alacritty
use `blinking = "Off"` in the cursor style to allow Vimacs to control the
rhythm. For terminal-managed blinking use `:cursor blink terminal` and set
`blink_timeout = 0` under `[cursor]` in Alacritty to disable its idle timeout.
