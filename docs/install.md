# Install and update Vimacs

## Download a binary

Open [GitHub Releases](https://github.com/dme86/vimacs/releases/latest).
Choose the file starting with `vimacs-` that matches your system. Run `uname -m`
in a terminal to check the processor. Apple Silicon reports `arm64` and uses
the `aarch64` build. Intel Macs use `x86_64`. Linux users need glibc.
Follow the [checksum and installation steps](releases.md#assets) before running it.

Run `"$HOME/.local/bin/vimacs" --version` to check the result. If the shorter
command `vimacs` fails, add `~/.local/bin` to your shell's PATH. In fish, run
`fish_add_path ~/.local/bin`. In zsh or bash, add `export PATH="$HOME/.local/bin:$PATH"`
to your shell configuration and reopen the terminal.

Ready? [Write your first file](first-file.md).

## Build from source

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

## Upgrading from 0.1.x

Install the new `vimacs` executable separately. Copy your previous configuration
to `~/.config/vimacs/` and update Lua references to the `vimacs` global and
`require("vimacs.…")` modules. Use the `VIMACS_` prefix for environment variables.
Review external plugins for compatibility before enabling them. Existing files
are left in place.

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
and the [release guide](releases.md) for versioning and GitHub Actions.

## Optional parsers

Syntax colors work immediately. Function folding, selection and structural context
help use optional native Tree-sitter grammars. When upgrading from a build
with embedded grammars, install the languages you use separately.

From a checkout with Cargo, Python 3 and a C compiler, run the following.

```sh
make parsers LANGS="rust go typescript tsx"
vimacs --check-parser rust
```

Omit LANGS to install all grammars. Supported names are rust, python, go,
javascript, typescript, tsx, c, cpp, java, bash, lua, ruby, php, c_sharp and
swift. Cargo verifies pinned sources. Only selected grammars are compiled.

For a release with parser assets, download the matching
`vimacs-parsers-vVERSION-TARGET.tar.gz` and verify its checksum against
`SHA256SUMS`. Extract the archive into the same configuration directory
as init.lua. For example, with the downloaded archive path in `$archive`:

```sh
config="${VIMACS_CONFIG_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/vimacs}"
mkdir -p "$config"
tar -xzf "$archive" -C "$config" parsers/rust.so parsers/go.so
```

Omit the two filenames to extract every parser. Native code runs with your
permissions. Use trusted sources and an absolute configuration path.
Restart Vimacs after replacing a loaded parser. The binary updater leaves
these files alone. Reinstall them if the ABI check fails.
