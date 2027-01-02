# Plugins and configuration

## Explore what ships with Vimacs

A plugin adds behavior to the editor. Type `:plugins` and press Enter.
Filter for `tree` and press Enter again. The file sidebar opens. Press **q**
while it has focus to close it. You have just used a plugin without installing anything.

| Bundled module | Try it | What it does |
| --- | --- | --- |
| [org](org.md) | `:agenda` | Organize notes, tasks and dates |
| tree | `:tree` | Browse project files |
| toggleterm | **Ctrl+T** | Open a shell in your project |
| mason | `:mason` | Manage language servers |
| lsp | `:diagnostics` | Inspect messages from a connected server |

## Change a shortcut

Try `:leader ,` and then press **,** **f** **f** to open the file prompt.
Press **Esc** to cancel. Use `:leader space` to restore the default.
For persistent settings, see the [Lua guide](lua-api.md).

`:plugins` lists the bundled Mason, LSP, GitSigns, toggleterm and tree modules alongside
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

The [Lua API guide](lua-api.md) documents configuration discovery, commands,
multi-key mappings, buffers, editor events and reload behavior.
[examples/init.lua](../examples/init.lua) is a usable configuration example;
[lua/defaults.lua](../lua/defaults.lua) contains the existing default editor policy.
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
[managed plugin API and repository layout](lua-api.md#managed-git-plugins)
for authoring details.
