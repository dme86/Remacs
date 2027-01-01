-- Vimacs' floating terminal plugin, inspired by toggleterm.nvim.
-- Lua owns mappings, which session is visible, commands and session lifetime.
-- The Rust host only supplies PTY I/O and terminal rendering.
--
-- Override this module or use vimacs.keymap from init.lua; no rebuild needed.
local M = {}
local state = vimacs.state.toggleterm or { sessions = {} }
vimacs.state.toggleterm = state
local sessions = state.sessions

local shell_mode = "default"
local layout = {position="top", height=40, width=100}
function M.setup(opts)
  local pos = opts.position or layout.position
  assert(({top=true,bottom=true,left=true,right=true,float=true})[pos], "invalid terminal position")
  local function percent(value)
    assert(math.type(value)=="integer" and value>=1 and value<=100, "expected 1..100 percent")
    return value
  end
  local shell = opts.shell or shell_mode
  assert(shell == "default" or shell == "safe", "expected shell default or safe")
  layout = {position=pos, height=percent(opts.height or layout.height), width=percent(opts.width or layout.width)}
  shell_mode = shell
end

function M.layout(key)
  if sessions[key] and sessions[key].program == "lazygit" then return "float",90,80 end
  return layout.position,layout.width,layout.height
end

M.dismiss_key = "ctrl-t"

M.keys = {
  ["ctrl-t"] = "shell",
  ["<leader> t"] = "shell",
  ["<leader> g"] = "lazygit",
}

M.programs = {
  shell = { command = "shell", title = "dme :: popup terminal" },
  lazygit = { command = "lazygit", title = "dme :: lazygit" },
}

function M.binding(key)
  local first, rest = key:match("^(%S+)( .+)$")
  if first == vimacs.keymap.leader() then key = "<leader>" .. rest end
  return M.keys[key]
end

function M.dismiss(key)
  return key == M.dismiss_key
end

function M.active()
  return state.active
end

function M.toggle(kind, cwd)
  if kind == "shell" and shell_mode == "safe" then kind = "safe_shell" end
  local program = kind == "safe_shell" and { command = "safe-shell", title = "Safe shell" } or M.programs[kind]
  if not program then return { action = "error", message = "Unknown popup: " .. tostring(kind) } end
  local name = kind
  if sessions[name .. ":" .. cwd] or (sessions[name] and sessions[name].cwd ~= cwd) then
    kind = name .. ":" .. cwd
  end
  if state.active == kind then
    state.active = nil
    return { action = "hide", kind = kind }
  end
  state.active = kind
  local session = sessions[kind]
  if session then
    return { action = "show", kind = kind, title = session.title }
  end
  session = { title = program.title, cwd = cwd, program = name }
  sessions[kind] = session
  return {
    action = "open",
    kind = kind,
    command = program.command,
    cwd = cwd,
    title = program.title,
  }
end

function M.hide()
  local previous = state.active
  state.active = nil
  return previous
end

function M.exited(kind)
  sessions[kind] = nil
  if state.active == kind then state.active = nil end
end

for kind in pairs(M.programs) do
  vimacs.commands.add(kind, function() vimacs.core("terminal", { kind = kind }) end)
end
vimacs.commands.add("terminal", function(args)
  if args == "safe" or args == "default" then
    M.setup{shell=args}
  elseif args ~= "" then
    local pos,h,w = args:match("^(%a+)%s*(%d*)%s*(%d*)$")
    assert(pos,"terminal [top|bottom|float|left|right] [height] [width]")
    M.setup{position=pos,height=tonumber(h),width=tonumber(w)}
  end
  vimacs.core("terminal", {kind="shell"})
end)
for key, kind in pairs(M.keys) do
  local mode = key:match("^ctrl%-") and "global" or "normal"
  vimacs.keymap.set(mode, key, kind)
end

return M
