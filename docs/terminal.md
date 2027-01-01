# Shell and Git

Press **Ctrl+T** and run `pwd` to see the project directory. Press **Ctrl+T** again to hide the shell. Reopen it to continue the session, or type `exit` at the shell prompt to end it.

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
