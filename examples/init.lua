-- Copy this file to your Vimacs configuration directory, or try it immediately:
--   :luafile /absolute/path/to/Vimacs/examples/init.lua
-- Edit the file and use :reload /absolute/path/to/Vimacs/examples/init.lua.

-- Uncomment to customize the prefix and held window modifier.
-- vimacs.keymap.set_leader(",")        -- default: "space"
-- vimacs.keymap.set_winmod("ctrl-alt") -- default: "alt", or "off"

-- Optional buffer line and extra shortcuts for contextual actions.
-- vimacs.commands.run("bufferline", "on")
-- vimacs.keymap.set("normal", "g p", "lsp-peek")

-- This table survives reloading the configuration in the same editor session.
vimacs.state.example = vimacs.state.example or { greetings = 0 }
local state = vimacs.state.example

vimacs.commands.add("hello", function(args, context)
  state.greetings = state.greetings + 1
  local who = args ~= "" and args or "Vimacs"
  vimacs.message(string.format("Hello %s! (%d, buffer %s)",
    who, state.greetings, tostring(context.current)))
end)
vimacs.keymap.set("normal", "<leader> h", "hello")

-- Read and replace a buffer as one undoable change. Lines contain Unicode text.
vimacs.commands.add("uppercase-buffer", function()
  local id = vimacs.buffer.current()
  local lines = vimacs.buffer.get_lines(id)
  for i, line in ipairs(lines) do lines[i] = string.upper(line) end
  vimacs.buffer.set_lines(id, lines)
end)
vimacs.keymap.set("normal", "<leader> U", "uppercase-buffer")

-- Register a hook with a stable ID so loading this file repeatedly replaces it.
vimacs.hooks.add("buffer_saved", "example.saved", function(event)
  vimacs.message("Saved " .. tostring(event.path or "buffer"))
end)

-- Existing editor commands are callable from Lua; no native keys are required.
vimacs.keymap.set("normal", "<leader> S", function()
  vimacs.commands.run("save_all", "")
end)


-- Window management uses the same public API as the bundled defaults.
-- SPC w v / h / l / c / o remain available; this adds a custom split shortcut.
vimacs.keymap.set("normal", "<leader> V", function()
  vimacs.window.split()
end)
vimacs.hooks.add("window_change", "example.windows", function(event)
  vimacs.state.example.window_count = event.count
end)

-- Active line number in each split. Defaults are #DFD3FF and normal weight.
-- vimacs.commands.run("numberstyle", "color #FFB454")
-- vimacs.commands.run("numberstyle", "bold off")
