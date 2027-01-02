# Files, buffers and splits

## Compare two files

A **file** lives on disk. A **buffer** holds your working copy, including
unsaved edits. A **window** shows a buffer. You can have more buffers than
windows, or two windows looking at different parts of the same buffer.

1. Open a file. Press **Ctrl+N** to see the file tree. Choose a second file with the arrows and Enter.
2. Press **Ctrl+P**. Type a few letters of the first filename and press Enter. Your second file stays open.
3. Press **Space**, then **w**, then **v**. You now see the first file twice.
4. Use **Ctrl+P** to put the second file in the focused window. Use **Space w h** to look left and **Space w l** to look right.
5. Press **Space w c** to close one view. Both documents are still listed under **Ctrl+P**.

To switch without opening a list, try **Space b n** and **Space b p**.
On macOS with Alacritty, set `option_as_alt = "OnlyLeft"` in the existing
`[window]` section of `alacritty.toml` to use left Option for Alt shortcuts
and keep right Option for symbols.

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
buffers. Undo and redo share a budget of **100 steps or roughly 32 MiB per buffer**.
Vimacs stores the original lines of each edited range. Repeated typing on
one line in the same insert session keeps one copy of that line. A very
long line or a large replacement can still be expensive. The most recent
step is kept even when it exceeds the budget.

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

### Swap two splits

Press **Ctrl+W x**, **Leader w x** or type `:swap`. The two windows exchange
positions. Focus, cursor and scroll position follow the file. Pane sizes
stay in place. With more than two windows, the active window exchanges
places with the next in Tab order, or the previous one if it is last.
Swapping while zoomed restores the split layout.

### Temporarily maximize a split

Press **Ctrl+W z** or **Leader w z** to fill the editing area with the
focused split. Press it again to restore the previous layout and pane sizes.
A single colored column marks the zoomed view beside the line numbers. **ZOOM 2/3** in the
status line means the second of three views is maximized. Narrow panes
under 24 columns keep the status indicator alone.
The footer changes from **Zoom** to **Restore**. You can also use `:zoom`.
Cycle through maximized views with **Tab** (**Ctrl+W w** with the tree open).
Splitting, closing or resizing returns to the layout. **Ctrl+W o** closes
the other windows permanently, leaving their buffers available.

With multiple windows, the Normal mode footer shows shortcuts for switching,
saving and closing a split when space permits. Use **`:w`** to save the focused
buffer. Press **Ctrl+W** then **c** (or run **`:close`**) to close just that
window. Unsaved changes remain in the buffer, accessible via **Ctrl+P**.
To save and close one pane, use **`:w`**, check that the save succeeded,
then **Ctrl+W c**. **`:wq`** quits the editor.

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
`init.lua`. The [window API](lua-api.md#windows) exposes stable window IDs,
layout operations and window-change hooks to plugins.

## File tree (Lua plugin)

Open the project explorer using **SPC o p** (Space, o, p), **SPC f t**,
**Ctrl+N**, or **:tree**. The tree appears in a narrow left sidebar and
starts at the working directory you launched Vimacs from. You can navigate it
with j/k or arrow keys, expand and collapse directories using l/h, and open
a selected file with Enter. Tab or Esc returns focus to the editor; q
closes the sidebar. Press . to show/hide dotfiles, r to refresh, and g/G
to jump to the first/last entry. Opening a different file preserves
unsaved changes in the original buffer.

To compare two files, select the second file in the tree and press **v** to
open it on the **right** or **s** to open it **below** the current window.
Focus moves to the new pane. An already open file uses its existing buffer,
including unsaved edits. In the file finder use **Ctrl+V** or **Ctrl+S**
respectively, so typing plain v and s still filters the results.

### Customize the tree

In your `init.lua`, choose where the new pane appears and which keys open it.
This example puts new panes on the left or above and uses Nerd Font icons.

```lua
require("vimacs.tree").setup {
  vertical = "left",       -- default "right"
  horizontal = "above",    -- default "below"
  vertical_key = "v",
  horizontal_key = "s",
  icons = "nerd",          -- "unicode" (default), "nerd", "none"
  guides = true,
  close_on_open = true,    -- default false
}
```

With `close_on_open = true`, the sidebar closes after a file opens successfully
from the tree or its finder, including splits. Opening a folder, cancelling
the finder or failing to open a file keeps the sidebar visible.

For `nerd`, select a Nerd Font in your terminal. Use `unicode` if you see
empty squares. Choose two distinct printable keys for the tree. Finder
shortcuts stay **Ctrl+V** and **Ctrl+S** and follow the same directions.

The tree is implemented in **plugins/tree.lua** and executed by the shared
Lua 5.4 runtime (mlua). Rust provides filesystem metadata (`vimacs.fs.list`),
paints the sidebar, and processes file-open actions. `:reload tree` loads changes
to its runtime file while preserving the project's navigation state.

### Fuzzy file finding in the tree

Press **Leader f f** to search project files in a floating window with a
preview. Your sidebar stays as it was. Type part of a path, move with the
arrows and press **Enter** to open, **Ctrl+V** for a vertical split or
**Ctrl+S** for a horizontal split. **Esc** cancels. Use **Ctrl+X Ctrl+F**
or `:e path` for direct path entry, including new files.

Use **SPC f /** or **`:find`** to open the sidebar and search.
On wide terminals the results appear on the left, above the search field.
Use **↑ / ↓** to choose a file. The sidebar keeps its selection, scroll
position and expanded folders. Results appear only in the popup.

#### Navigate the file preview

Press **→** to focus the numbered preview. Use **↑ / ↓** or **k / j** for
one line, **Page Up / Page Down** for a page and **Home / End** for the
first or last preview line. **←** returns to the filename query.

Press **Ctrl+F** from the file list or **/** inside the preview to search
the selected file. Type or paste a literal, case-insensitive query.
**↑ / ↓** cycle through matching lines. **Esc** stops typing, then **n / N**
move between matches. **Ctrl+U** clears the text query. The filename query
stays separate, so you can still type paths like src/main.rs.

**Enter**, **Ctrl+V** and **Ctrl+S** open at the highlighted line, including
after returning to the list. Selecting a different file resets the preview.
Open files show unsaved edits. Previewing a closed file does not create a
buffer. The preview and its search cover the first 2 MiB or 100,000 lines,
whichever comes first. A partial preview is marked in the title.
Narrow windows and the command `:popup preview off` use a compact file list.
See [popup preferences](keys.md#popup-preferences) for placement.

Alternatively, focus the file tree, then press **`/`** (or **`f`**) to open a **centered file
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
saved—not unsaved text, document buffers, or undo history. The history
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
