# Develop Vimacs

See the [release process](releases.md) and [Lua API](lua-api.md) for additional background.

## Scope

**Included in Vimacs:** opening, editing, and saving text; Vim-style Normal/Insert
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

## Measure editor performance

Run `make bench` on an idle machine. It uses the release profile and a temporary build directory. For repeated measurements with a warm Cargo cache, use the following command.

```sh
VIMACS_BENCH=1 cargo test --locked --release --bin vimacs benchmarks::editor_costs -- --ignored --nocapture --test-threads=1
```

The [benchmark](../src/benchmarks.rs) warms each case once and reports the median and minimum per operation across nine samples. Compare the same architecture, Rust toolchain and build profile. These are measurements without timing thresholds.

- Buffers contain 10,000 or 100,000 lines of 64 ASCII characters. Compare a whole-buffer Lua draft with a one-line range edit. Both include callback dispatch, commit and undo capture.
- Snapshot capture and drop are measured separately. The byte estimate includes line storage and vector headers, excluding allocator overhead.
- Repeated picker creation and closing and timer scheduling and cancellation exercise the Lua queue and host. Timer timings measure dispatch, excluding final worker joins. The test checks that no views, jobs or temporary callback registrations remain.

## Build the handbook

Edit the Markdown chapters in `docs/`. To add a chapter, link it from
`index.md` and add its filename to the navigation in `site/build.py`.
With Python 3 and Pandoc installed, run these commands from the repository root:

```sh
python3 docs/site/build.py
python3 -m http.server 8000 --directory _site
```

Open <http://localhost:8000/>. The build checks local links and generates a
search index. GitHub Actions publishes the same output to Pages on pushes to
`main`. Generated files stay out of version control.
