# Shell and Git

Press **Ctrl+T** and run `pwd` to see the project directory. Press **Ctrl+T** again to hide the shell. Reopen it to continue the session, or type `exit` at the shell prompt to end it.

## Floating terminal & LazyGit (Lua plugin)

Vimacs bundles **`plugins/toggleterm.lua`**, inspired by the configuration
in `dme86/neovim/lua/plugins/toggleterm.lua`. Unlike a shell command that
takes over the whole screen, it opens a configurable overlay with a real interactive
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

## If the shell stays blank

On main after v0.4.0, Vimacs starts the absolute path in `$SHELL` interactively.
If it is missing, cannot start, or exits within three seconds before you
type or paste, Vimacs tries `/bin/sh -i` once. The popup title identifies the fallback.
A slow shell stays alive. Vimacs never replays input into another shell.

If startup appears stuck, press **Ctrl+T** to hide the popup, then run
**`:terminal safe`**. This opens a separate plain shell in the project
directory with a `vimacs $` prompt and no user startup files. Ctrl+T now
toggles this shell across projects. Hide it and use **`:terminal default`**
to return to your usual shell. Both sessions retain their own state.
Safe mode still uses your environment and permissions. It is not a sandbox.

## Drop-down layout and project sessions

The shell opens at the top at 40% height. Try `:terminal bottom 35` or
`:terminal float 75 90`. The two numbers are height and width in percent.
The layout remains in effect for the session. To keep it across launches,
add this to `init.lua`.

```lua
require("vimacs.toggleterm").setup {
  shell = "default", -- or "safe" for plain /bin/sh on main after v0.4.0
  position = "top", -- top, bottom, left, right, float
  height = 40,
  width = 100,
}
```

For a side terminal, try `position="right", width=45, height=100`.
The overlay needs at least 54 columns and 14 editor rows. Resizing the
terminal resizes the PTY. LazyGit keeps its own centered layout.

Each project keeps a separate shell. Vimacs looks for a Git root first,
then Cargo.toml, go.mod or package.json, then the file's directory. A shell
you leave running in project A is still there when you return from project B.

## Changes beside the line numbers

GitSigns compares unsaved text against the index. Use `:gitsigns head`
to include staged changes and `:gitsigns index` to switch back. Press
**Leader c n** for the next change or **Leader c p** for the previous one.
Leader defaults to Space. The original `]c` and `[c` shortcuts still work. Use `:gitsigns refresh` after staging externally or wait for
the periodic check. `:gitsigns toggle` hides or restores signs.

```lua
require("vimacs.gitsigns").setup {
  enabled = true, base = "index",
  add          = { glyph = "▎", color = "#98C379" },
  change       = { glyph = "┃", color = "#61AFEF" },
  delete       = { glyph = "▁", color = "#E06C75" },
  topdelete    = { glyph = "▔", color = "#E06C75" },
  changedelete = { glyph = "≋", color = "#D19A66" },
  untracked    = { glyph = "┆", color = "#56B6C2" },
}
```

Override only the fields you need. A deletion attaches to the preceding
line or the top of the file. Ignored files, binary blobs and large inputs
(over 1 MiB or 50,000 buffer lines) are skipped. The [plugin guide](api.md)
shows how to build your own gutter layer.
