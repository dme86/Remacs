-- Override individual signs in init.lua with require("vimacs.gitsigns").setup {...}.
-- Each glyph occupies exactly one terminal cell.
local M = {}
M.defaults = {
  enabled = true,
  base = "index",
  add          = { glyph = "▎", color = "#98C379" },
  change       = { glyph = "┃", color = "#61AFEF" },
  delete       = { glyph = "▁", color = "#E06C75" },
  topdelete    = { glyph = "▔", color = "#E06C75" },
  changedelete = { glyph = "≋", color = "#D19A66" },
  untracked    = { glyph = "┆", color = "#56B6C2" },
}

local api, config, hunks = vimacs, M.defaults, {}
local function refresh()
  hunks = {}
  api.ui.clear()
  if config.enabled then api.diff.watch(config.base) end
end

function M.setup(opts)
  opts = opts or {}
  local next_config = {}
  for key, default in pairs(M.defaults) do
    local v = opts[key]
    if v == nil then v = config[key] end
    if type(default) == "table" then
      v = {glyph=v.glyph or config[key].glyph,color=v.color or config[key].color}
      api.ui.validate_sign(v)
    end
    next_config[key] = v
  end
  assert(next_config.base=="index" or next_config.base=="head","expected index or head")
  assert(type(next_config.enabled)=="boolean","enabled must be boolean")
  config = next_config
  refresh()
end

api.hooks.add("diff","signs",function(event)
  if not config.enabled then return end
  hunks[event.id] = event.hunks
  for _, range in ipairs(event.ranges) do
    local style = config[range.kind]
    range.glyph,range.color = style.glyph,style.color
  end
  api.ui.gutter(event.id,event.ranges)
end)
api.hooks.add("buffer_close","signs",function(event) hunks[event.id]=nil end)
api.hooks.add("editor_ready","signs",refresh)
if api.buffer.current() then refresh() end

api.commands.add("gitsigns", function(args)
  if args=="next" or args=="prev" then
    local doc = api.buffer.get()
    local rows = hunks[doc.id] or {}
    if #rows==0 then return api.message("No Git changes in this buffer") end
    local target = args=="next" and rows[1] or rows[#rows]
    for _,row in ipairs(rows) do
      if args=="next" and row>doc.row then target=row break end
      if args=="prev" and row<doc.row then target=row end
    end
    return api.buffer.set_cursor(doc.id,target,1)
  elseif args=="on" or args=="off" then config.enabled=args=="on"
  elseif args=="toggle" then config.enabled=not config.enabled
  elseif args=="index" or args=="head" then config.base=args
  elseif args~="" and args~="refresh" then return api.message("Use :gitsigns on/off/toggle/index/head/refresh/next/prev") end
  if args~="" then refresh() end
  api.message("Git signs "..(config.enabled and "on" or "off").." · base "..config.base)
end)
local jumps = {
  ["<leader> c n"] = "next", ["<leader> c p"] = "prev",
  ["] c"] = "next", ["[ c"] = "prev",
}
for key, direction in pairs(jumps) do
  api.keymap.set("normal", key, function()
    api.commands.run("gitsigns", direction)
  end)
end
return M
