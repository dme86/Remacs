# Set up language servers

Open `:mason` to see which language tools are available. Start with the language you actually use. Once its server is ready, [try a definition jump](code.md).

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
