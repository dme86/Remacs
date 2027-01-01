# Build your first plugin

A plugin can be a few lines in your configuration. Rust owns the documents, terminal, background workers and rendering. Lua decides when to use them. Try this small tool that jumps to unfinished work in the current file.

## A TODO picker

Paste this into `~/.config/vimacs/init.lua`, save and run `:reload`. Open a file with two TODO comments and type `:todos`. Choose a line with **j** or **k**, then press **Enter**. **Esc** cancels.

```lua
local v = vimacs
v.commands.add("todos", function()
  local doc = v.buffer.get()
  local items, rows = {}, {}
  for row, text in ipairs(v.buffer.get_lines(doc.id)) do
    if text:find("TODO", 1, true) then
      items[#items+1] = row .. "  " .. text
      rows[#rows+1] = row
    end
  end
  if #items == 0 then return v.message("No TODOs") end
  v.ui.picker({title="Jump to TODO", lines=items}, function(_, i)
    if v.buffer.get(doc.id).revision ~= doc.revision then
      return v.message("File changed. Run :todos again.")
    end
    v.buffer.set_cursor(doc.id, rows[i], 1)
  end)
end)
v.keymap.set("normal", "<leader> x t", "todos")
```

Open `:inspect todos` to see the owner. Remove the mapping and reload to see it disappear. A syntax error during reload keeps the last working registrations. The [full API reference](lua-api.md) covers configuration paths, events, windows, keyboard notation and management commands.

## Read your edits immediately

Ordinary getters see the state at callback entry. When two edits depend on each other, use one local draft. Row and column start at 1. Columns count Unicode characters.

```lua
vimacs.buffer.transaction(nil, function(d)
  d.lines[1] = d.lines[1]:upper()
  table.insert(d.lines, 2, string.rep("=", utf8.len(d.lines[1])))
  d.row, d.col = 2, 1
end)
```

Pass a buffer ID instead of nil to edit an inactive document. Modify only the draft. The second line sees the edited first line. Returning submits one replacement and cursor change with one undo record. Raising an error discards it. A changed revision at commit rejects the write. Combine pending writes to the same buffer into one draft. For a read after the editor applies actions, use `vimacs.async.schedule`. Transactions copy the whole buffer, so avoid running them on every cursor movement.

## Compose a UI

Use `local ui = vimacs.ui`. All views accept a table with `lines` (array of strings), optional `title`, `width` and `height` in percent and `position` (top, bottom, left, right or center).

| Call | Effect |
| --- | --- |
| `ui.popup(opts)`, `ui.float(opts)`, `ui.panel(opts)` | Top, centered or bottom text overlay. Scroll with arrows or j/k. Close with Esc, q or Enter. |
| `ui.picker(opts, fn)` | Calls `fn(text, index)` on Enter with a one-based index. |
| `ui.statusline(" CI passing")` | Adds a short label to the focused pane. |
| `ui.decorate(id, {{row=2, text="review"}})` | Displays a note after the line without editing the file. |
| `ui.gutter(id, {{row=2, last=3, glyph="+", color="#88CC66"}})` | Marks an inclusive line range. Each glyph must occupy one cell. |
| `ui.clear()` | Clears this owner's UI and diff subscription. |

Each gutter or decoration call replaces that owner's entries for the buffer. Pass an empty array to clear them. One modal view can be visible at a time. Panels share the overlay renderer and do not resize splits. Native PTYs and LSP integration still use host adapters.

[GitSigns](../plugins/gitsigns.lua) is a working example. `vimacs.diff.watch("index")` or `"head"` selects one shared Git baseline for visible files. A `diff` hook receives `id`, one-based hunk starts in `hunks` and `ranges` with `row`, `last` and `kind`. Subscribe to that event to reuse the existing comparison without starting another worker. Lua chooses glyphs, colors and navigation.

## Run work outside the editor

```lua
vimacs.commands.add("branch", function()
  vimacs.async.run({"git", "branch", "--show-current"}, function(result)
    if result.error then return vimacs.message(result.error) end
    if result.code ~= 0 then return vimacs.message(result.stderr) end
    vimacs.ui.statusline("  " .. result.stdout:gsub("%s+$", ""))
  end)
end)
```

`run(argv, callback, cwd?)` starts a program directly in the project root unless you supply a directory. Each stream retains up to 1 MiB. `timer(ms, fn)` runs once, `schedule(fn)` runs on a later event-loop turn and `watch(path, fn)` polls size and modification time every 250 ms, including creation and removal. All return a token. Call `vimacs.async.cancel(token)` from the same owner. Up to 64 jobs can be live. Cancellation targets the direct child. Keep callbacks short and recheck buffer revisions before applying delayed results.

## Modules, lazy setup and teardown

Save a module under `lua/review.lua` inside your configuration directory.

```lua
local M = {}
function M.setup(opts)
  vimacs.commands.add("review", function()
    vimacs.ui.panel({title="Review", lines={opts.text}})
  end)
end
function M.teardown()
  -- Close external resources held by this module here.
end
return M
```

Register it in `init.lua`.

```lua
vimacs.plugins.setup({
  review = {api=1, command="review", opts={text="Ready"}, dependencies={}}
})
```

The first `:review` loads the module. Omit `command` for eager loading. List required module names in `dependencies` and include each in the same specification. Cycles, missing dependencies and incompatible API declarations fail before setup. Use `:reload review` to replace the module. A successful replacement releases the previous owner's jobs and UI and calls the former teardown. Failed loads restore registrations and pending actions. Teardown runs again for active modules on exit. External side effects and arbitrary Lua globals cannot be rolled back.

## Changes on main after v0.3.0

These additions are available in builds from main. Feature-test `vimacs.buffer.edit_range` and `vimacs.ui.close` when supporting v0.3.0.

### Edit part of a document

```lua
vimacs.buffer.edit_range(nil, 10, 12, function(d)
  for i, line in ipairs(d.lines) do
    d.lines[i] = line:gsub("%s+$", "")
  end
end)
```

The bounds are one-based and inclusive. Here `d.lines[1]` represents document line 10. Cursor coordinates remain document-relative. Assign an empty array to delete the selected lines. Only the requested lines travel to Lua and only that range is spliced back. Undo still stores a full document snapshot. A stale revision rejects the edit.

### Manage independent views and comparisons

All four view constructors now return a stable ID. A plugin can open multiple views and dismiss its own with `vimacs.ui.close(id)`. The newest view handles input. Closing it restores the previous one. There is a limit of 32 simultaneous overlays. Panels remain overlays.

Each owner can independently select `index` or `head`. Owners with the same baseline share the comparison worker. Check `event.base` in a passive diff hook to tell the two streams apart. Clearing one owner's UI leaves other subscriptions intact.

### Understand cleanup boundaries

Setup failure runs cleanup for attempted modules in reverse order. Previous instances remain active until the outer load commits. On failure the host restores registrations, queued actions and plain tables reachable from `vimacs.state`, preserving shared references and cycles. Globals, metatables, userdata, external I/O and host actions that have already committed are outside this guarantee. A host failure is reported separately.

Cancelling a running process or unloading its owner stops the job's Unix process group. Descendants that explicitly leave that group can survive. The worker drains both streams without separate reader threads. Editor shutdown waits for worker cleanup.

## Pin managed Git plugins

The existing manifest tracks installed commits. To enforce a reviewed set across machines, save the output of `vimacs --plugin-lock` as `plugins.lock.json` in the configuration directory. Each entry under `plugins` contains a full `sha` and can include a `dependencies` array of managed plugin names. With a lock present, the complete installed set, commit IDs, API and dependency graph are checked before any managed search path or entry loads. Review and regenerate pins after intentional updates, preserving any manually declared dependencies. This verifies installed snapshots. It does not fetch missing commits. Without the file, entries load alphabetically.

## Test, profile and maintain

- Add the repository's [types directory](../types/vimacs.lua) to LuaLS `workspace.library` for signatures and inline help.
- Run `vimacs --headless tests/api.lua` from the checkout. The [contract suite](../tests/api.lua) starts with an empty buffer, skips user init and managed startup, waits up to ten seconds for jobs and exits nonzero on an uncaught error. Cancel persistent watches before exit.
- `:inspect [filter]` lists commands, mappings, options and hooks, including shadowed owners. `:profile` ranks owners by their worst callback. Lua can read `vimacs.plugins.inspect()` and `vimacs.plugins.profile()`. Times are inclusive wall-clock milliseconds. Nested calls can overlap.
- Public API level 1 is additive. Check `vimacs.api_version` for compatibility and feature-test new functions on older builds. Breaking changes require an API level bump. Document replacements at least one minor release before removal. Names beginning with an underscore are internal. Invalid calls raise Lua errors. Deferred host failures appear in the editor message area or fail a headless run.
