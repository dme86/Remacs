-- Vimacs' default editor policy. Rust implements the named primitives below;
-- commands and keys are ordinary Lua registrations and may be replaced in init.lua.
local M = {}

local function native(name)
  return function(_, context)
    vimacs.core(name, context)
  end
end

local function command(name, action)
  vimacs.commands.add(name, native(action or name))
end

local function bind(mode, keys, name)
  vimacs.keymap.set(mode, keys, name)
end

vimacs.commands.add("signature", function(args)
  vimacs.core("signature", { args = args })
end)
bind("insert", "ctrl-k", "signature")

vimacs.commands.add("plugins", function(args)
  vimacs.core("plugins", { args = args })
end)

for _, name in ipairs({
  "save", "save_all", "quit", "open_prompt", "command_prompt",
  "diagnostics", "diagnostic_next", "diagnostic_previous", "diagnostic_line",
  "search_forward", "search_backward", "search_next", "search_previous",
  "buffer_picker", "buffer_next", "buffer_previous", "buffer_last",
  "select_function", "undo", "redo", "insert_mode", "append",
  "insert_home", "insert_end", "open_below", "open_above",
  "left", "right", "up", "down", "home", "end",
  "word_forward", "word_backward", "WORD_forward", "WORD_backward",
  "word_end", "WORD_end", "word_previous_end", "WORD_previous_end",
  "sentence_forward", "sentence_backward", "paragraph_forward", "paragraph_backward",
  "first_line", "last_line",
  "delete_char", "delete_line", "yank_line", "clipboard", "version", "paste", "paste_before",
  "visual_mode", "visual_line_mode", "visual_swap_ends", "visual_change",
  "visual_move_down", "visual_move_up",
  "visual_yank", "visual_delete", "scroll_down_half", "scroll_up_half",
  "scroll_down_page", "scroll_up_page", "jump_back", "jump_forward",
  "change_back", "change_forward", "cancel", "normal_mode", "jumps", "changes",
  "window_hsplit", "window_up", "window_down", "window_taller", "window_shorter",
  "window_split", "window_next", "window_previous", "window_left", "window_right",
  "window_close", "window_only", "window_swap", "window_zoom", "window_grow", "window_shrink", "window_equalize",
}) do
  command(name)
end

vimacs.commands.add("buffer_close", function(_, context)
  vimacs.core("buffer_close", context)
end)

-- Command-minibuffer aliases share the same registry as user commands.
for _, name in ipairs({ "w", "w!" }) do
  vimacs.commands.add(name, function(args)
    vimacs.core("save", { path = args ~= "" and args or nil, force = name == "w!" })
  end)
end
for _, name in ipairs({ "wa", "wall" }) do command(name, "save_all") end
command("q", "quit")
command("q!", "quit_force")
command("wq", "write_quit")
command("x", "write_quit")
vimacs.commands.add("e", function(args)
  if args ~= "" then vimacs.core("open", { path = args }) end
end)
for _, name in ipairs({ "buffers", "ls" }) do command(name, "buffer_picker") end
for _, name in ipairs({ "bn", "bnext" }) do command(name, "buffer_next") end
for _, name in ipairs({ "bp", "bprev" }) do command(name, "buffer_previous") end
command("b#", "buffer_last")
vimacs.commands.add("bd", function() vimacs.core("buffer_close", { force = false }) end)
vimacs.commands.add("bd!", function() vimacs.core("buffer_close", { force = true }) end)
vimacs.commands.add("syntax", function(args) vimacs.core("syntax", { args = args }) end)

for _, name in ipairs({ "vsplit", "vs" }) do
  vimacs.commands.add(name, function(args)
    vimacs.core("window_split", { path = args ~= "" and args or nil })
  end)
end
for _, name in ipairs({ "split", "sp" }) do
  vimacs.commands.add(name, function(args)
    vimacs.core("window_hsplit", { path = args ~= "" and args or nil })
  end)
end
command("only", "window_only")
command("swap", "window_swap")
command("zoom", "window_zoom")
command("close", "window_close")
vimacs.commands.add("wincmd", function(args, context)
  local operation = {
    s = "window_hsplit", j = "window_down", k = "window_up",
    ["+"] = "window_taller", ["-"] = "window_shorter", v = "window_split", w = "window_next", W = "window_previous",
    h = "window_left", l = "window_right", c = "window_close", o = "window_only", z = "window_zoom", x = "window_swap",
    [">"] = "window_grow", ["<"] = "window_shrink", ["="] = "window_equalize",
  }
  local action = operation[args]
  if action then vimacs.core(action, context)
  else vimacs.message("Usage: wincmd s|v|w|W|h|j|k|l|c|o|x|z|>|<|+|-|=") end
end)


-- Global shortcuts retain their old availability in Insert and Visual modes.
for keys, name in pairs({
  ["ctrl-x ctrl-f"] = "open_prompt",
  ["ctrl-x ctrl-s"] = "save",
  ["ctrl-x ctrl-c"] = "quit",
  ["ctrl-x 2"] = "window_hsplit", ["ctrl-x 3"] = "window_split", ["ctrl-x o"] = "window_next",
  ["ctrl-x 0"] = "window_close", ["ctrl-x 1"] = "window_only",
  ["ctrl-p"] = "buffer_picker",
  ["ctrl-g"] = "cancel",
  ["esc"] = "normal_mode",
  ["pagedown"] = "scroll_down_page",
  ["pageup"] = "scroll_up_page",
}) do bind("global", keys, name) end

for keys, name in pairs({
  ["<leader> f s"] = "save",
  ["<leader> b b"] = "buffer_picker", ["<leader> b n"] = "buffer_next",
  ["<leader> b p"] = "buffer_previous", ["<leader> b l"] = "buffer_last",
  ["<leader> b d"] = "buffer_close", ["<leader> b s"] = "save_all",
  ["<leader> q q"] = "quit", ["<leader> v f"] = "select_function",
  ["alt-j"] = "buffer_next", ["alt-k"] = "buffer_previous",
  ["ctrl-pagedown"] = "buffer_next", ["ctrl-pageup"] = "buffer_previous",
  ["alt-left"] = "jump_back", ["alt-right"] = "jump_forward",
  ["ctrl-o"] = "jump_back", ["ctrl-i"] = "jump_forward",
  ["ctrl-r"] = "redo", ["u"] = "undo",
  ["i"] = "insert_mode", ["a"] = "append", ["I"] = "insert_home",
  ["A"] = "insert_end", ["o"] = "open_below", ["O"] = "open_above",
  ["g ;"] = "change_back", ["g ,"] = "change_forward",
  ["d d"] = "delete_line", ["y y"] = "yank_line",
  ["] d"] = "diagnostic_next", ["[ d"] = "diagnostic_previous",
  ["g l"] = "diagnostic_line", ["<leader> l d"] = "diagnostics",
  ["/"] = "search_forward", ["?"] = "search_backward",
  ["n"] = "search_next", ["N"] = "search_previous",
  ["x"] = "delete_char", ["p"] = "paste", ["P"] = "paste_before", [":"] = "command_prompt",
}) do bind("normal", keys, name) end

for _, name in ipairs({ "markdown", "md", "MarkdownPreview" }) do
  vimacs.commands.add(name, function(args)
    vimacs.core("markdown", { args = args })
  end)
end
bind("normal", "<leader> m p", "markdown")
vimacs.commands.add("markdown_browser", function()
  vimacs.core("markdown", { args = "browser" })
end)
bind("normal", "<leader> m b", "markdown_browser")
for _, mode in ipairs({ "normal", "visual", "insert" }) do
  bind(mode, "f5", "markdown")
  for _, dir in ipairs({ "up", "down" }) do
    bind(mode, "alt-" .. dir, function() vimacs.core("markdown", { args = dir }) end)
  end
end

command("context_help")
for _, name in ipairs({"help", "h"}) do
  vimacs.commands.add(name, function(args)
    vimacs.core("manual", { query = args })
  end)
end
bind("normal", "f1", "context_help")
bind("normal", "<leader> ?", "context_help")
vimacs.commands.add("cursor", function(args)
  vimacs.core("cursor", { args = args })
end)

vimacs.commands.add("numberstyle", function(args)
  vimacs.core("numberstyle", { args = args })
end)

vimacs.commands.add("popup", function(args)
  vimacs.core("popup", { args = args })
end)

vimacs.commands.add("bufferline", function(args)
  vimacs.core("bufferline", { args = args })
end)
bind("normal", "<leader> b t", "bufferline")

vimacs.commands.add("leader", function(args)
  if args ~= "" then vimacs.keymap.set_leader(args) end
  vimacs.message("Leader = " .. vimacs.keymap.leader() .. "  ·  :leader space / :leader , / :leader f6")
end)
vimacs.commands.add("winmod", function(args)
  if args ~= "" then vimacs.keymap.set_winmod(args) end
  vimacs.message("Window modifier = " .. vimacs.keymap.winmod() ..
    "  ·  hjkl Focus  HJKL Resize  s/d Split  w Cycle  e Equalize  1-9 Window  n/p Buffer")
end)

-- Hold the modifier across repeated strokes. No key-up events are required.
-- Alt+Left/Right keep their jump bindings, Alt+Up/Down scroll LSP help.
for key, action in pairs({
  h = "window_left", l = "window_right", w = "window_next", W = "window_previous",
  H = "window_shrink", L = "window_grow", J = "window_taller", K = "window_shorter",
  ["shift-left"] = "window_shrink", ["shift-right"] = "window_grow",
  ["shift-down"] = "window_taller", ["shift-up"] = "window_shorter",
  s = "window_hsplit", d = "window_split", e = "window_equalize",
  n = "buffer_next", p = "buffer_previous",
}) do bind("normal", "<winmod>-" .. key, action) end
for key, action in pairs({ j = "window_down", k = "window_up" }) do
  bind("normal", "<winmod>-" .. key, function(context)
    if #(context.windows or {}) > 1 then
      vimacs.commands.run(action)
    else
      vimacs.commands.run(key == "j" and "buffer_next" or "buffer_previous")
    end
  end)
end
for id = 1, 9 do
  bind("normal", "<winmod>-" .. id, function() vimacs.window.focus(id) end)
end

-- Doom-style window leader and Vim's Ctrl+W use the same Lua commands.
for keys, name in pairs({
  s = "window_hsplit", j = "window_down", k = "window_up",
    ["+"] = "window_taller", ["-"] = "window_shorter", v = "window_split", w = "window_next", W = "window_previous",
  h = "window_left", l = "window_right", c = "window_close", o = "window_only", z = "window_zoom", x = "window_swap",
  [">"] = "window_grow", ["<"] = "window_shrink", ["="] = "window_equalize",
}) do
  bind("normal", "<leader> w " .. keys, name)
  bind("normal", "ctrl-w " .. keys, name)
end
bind("normal", "ctrl-w ctrl-w", "window_next")

for _, mode in ipairs({ "normal", "visual" }) do
  for keys, name in pairs({
    ["v"] = "visual_mode", ["V"] = "visual_line_mode",
    ["G"] = "last_line", ["g g"] = "first_line",
    ["h"] = "left", ["left"] = "left", ["j"] = "down", ["down"] = "down",
    ["k"] = "up", ["up"] = "up", ["l"] = "right", ["right"] = "right",
    ["0"] = "home", ["home"] = "home", ["$"] = "end", ["end"] = "end",
    ["w"] = "word_forward", ["b"] = "word_backward",
    ["W"] = "WORD_forward", ["B"] = "WORD_backward",
    ["e"] = "word_end", ["E"] = "WORD_end",
    ["g e"] = "word_previous_end", ["g E"] = "WORD_previous_end",
    [")"] = "sentence_forward", ["("] = "sentence_backward",
    ["}"] = "paragraph_forward", ["{"] = "paragraph_backward",
    ["ctrl-d"] = "scroll_down_half", ["ctrl-u"] = "scroll_up_half",
    ["ctrl-f"] = "scroll_down_page", ["ctrl-b"] = "scroll_up_page",
    ["ctrl-v"] = "scroll_down_page", ["alt-v"] = "scroll_up_page",
  }) do bind(mode, keys, name) end
end

bind("visual", "J", "visual_move_down")
bind("visual", "K", "visual_move_up")
bind("visual", "o", "visual_swap_ends")
bind("visual", "c", "visual_change")
bind("visual", "p", "paste")
bind("visual", "x", "visual_delete")
bind("visual", "y", "visual_yank")
bind("visual", "d", "visual_delete")
bind("visual", "a f", "select_function")

-- Insert text itself and completion navigation remain native. Ordinary text
-- needs no Lua command callback; every key can still be overridden at runtime.
for keys, name in pairs({
  left = "left", right = "right", up = "up", down = "down",
  home = "home", ["end"] = "end",
}) do bind("insert", keys, name) end

for key,name in pairs({a="foldtoggle",c="foldclose",o="foldopen",M="foldall",R="unfoldall"}) do
  vimacs.commands.add(name,function()
    vimacs.plugins.load("folds")
    vimacs.commands.run("function-fold",name)
  end)
  bind("normal","z "..key,name)
end

-- Keep the Org parser off the startup path.
local function org(args)
  vimacs.plugins.load("org")
  assert(vimacs.commands.run("org-action",args))
end
vimacs.commands.add("org",org)
for name,key in pairs({agenda="a",capture="c",todo="t",deadline="d",schedule="s"}) do
  local command_name=(name=="agenda" or name=="capture") and name or "org-"..name
  vimacs.commands.add(command_name,function(args) org(name.." "..args) end)
  bind("normal","<leader> o "..key,command_name)
end
for _,event in ipairs({"buffer_open","buffer_saved"}) do
  vimacs.hooks.add(event,"org-loader",function(e)
    if e.path and e.path:lower():match("%.org$") then org("refresh "..e.id) end
  end)
end

return M
