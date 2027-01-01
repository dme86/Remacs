<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/vimacs-dark.svg">
    <img src="assets/vimacs-light.svg" alt="Vimacs" width="300">
  </picture>
</p>

<h1 align="center">Vimacs</h1>
<p align="center"><strong>A keyboard-driven terminal editor for Linux and macOS.</strong></p>

Vimacs combines Vim-style editing with discoverable shortcuts and Lua plugins.
Keep several files open, compare them side by side, jump to definitions and
preview Markdown without leaving the terminal.

**[Start the guided tour](https://dme86.github.io/vimacs/)** · [Download](https://github.com/dme86/vimacs/releases/latest) · [Installation](docs/install.md) · [Keyboard shortcuts](docs/keys.md)

With Rust and a C/C++ toolchain installed, run these commands from this checkout:

```sh
make install
"$HOME/.local/bin/vimacs" README.md
```

Press **i** to type, **Esc** to return to Normal mode and **F1** for help.
Use **:w** to save or **:q** to quit, followed by Enter.

[Documentation](docs/index.md) · [Contributing](docs/development.md) · [MIT license](LICENSE)
