-- Public, versioned editor API. Rust executes queued mutations after callbacks
-- return; Lua never retains a reference to the Rust Editor.
local r = vimacs
r.api_version = 1
r.state = {}
r._context = { buffers = {}, mode = "normal" }
local commands, mappings, hooks, options = {}, {}, {}, {}
local preserved_priorities, next_priority = {}, 0
local actions, owner, prefix, prefix_mode = {}, "interactive", "", nil
local bindings, prefix_index, prefix_dirty = {}, {}, true

local function copy(t)
  local out = {}
  for k, v in pairs(t) do out[k] = v end
  return out
end

local resources, lifecycle, timings, subscriptions = {}, {}, {}, {}
local function queue(action)
  if #actions >= 4096 then error("Lua action queue limit exceeded") end
  actions[#actions + 1] = action
end

-- A failed callback also discards its pending callback handles.
local function discard(checkpoint)
  for i=#actions,checkpoint+1,-1 do
    local action=actions[i]
    if action.token then
      local key="job-"..action.token..":callback"
      if action.kind=="cancel" then hooks[key]=action.previous
      else hooks[key]=nil end
    elseif action.kind=="diff" or action.kind=="clear" then
      subscriptions[action.owner]=action.previous
    end
    actions[i]=nil
  end
end

-- Mutations queued by a failed callback must never reach editor buffers.
-- Keep the hot path free of state copies. Only lifecycle operations add
-- snapshots to this journal. Every callback is a nested savepoint.
local journal, depth, cleaning = {}, 0, false
local finish
local labels=setmetatable({},{__mode="k"})
local function invoke(callback, ...)
  local checkpoint, mark = #actions, #journal
  depth = depth + 1
  local start = r._clock()
  local result = table.pack(pcall(callback, ...))
  local elapsed = r._clock()-start
  local info = timings[owner] or {calls=0,max_ms=0,total_ms=0}
  info.calls,info.total_ms = info.calls+1,info.total_ms+elapsed
  if elapsed>=info.max_ms then
    info.max_ms, info.slowest = elapsed, labels[callback] or tostring(callback)
  end
  timings[owner] = info
  return finish(result, checkpoint, mark)
end

local function register(registry, key, entry)
  local kind = registry == commands and "commands" or registry == mappings and "mappings"
    or registry == options and "options" or "hooks"
  if type(entry.callback)=="function" then labels[entry.callback]=kind.." "..key end
  if depth > 0 and not cleaning then
    local previous = registry[key]
    journal[#journal+1] = {undo=function()
      registry[key] = previous
      prefix_dirty = true
    end}
  end
  local preserved = preserved_priorities[owner]
  local priorities = preserved and preserved[kind]
  next_priority = next_priority + 1
  entry.owner, entry.priority = owner, priorities and priorities[key] or next_priority
  local layers = {}
  for _, previous in ipairs(registry[key] or {}) do
    if previous.owner ~= owner then layers[#layers + 1] = previous end
  end
  layers[#layers + 1] = entry
  table.sort(layers, function(a, b) return a.priority < b.priority end)
  registry[key] = layers
end

local function current(registry, key)
  local layers = registry[key]
  local entry = layers and layers[#layers]
  return entry and not entry.deleted and entry or nil
end

local function owned_remove(registry, who)
  for key, layers in pairs(registry) do
    local retained = {}
    for _, entry in ipairs(layers) do
      if entry.owner ~= who then retained[#retained + 1] = entry end
    end
    registry[key] = #retained > 0 and retained or nil
  end
end

local function normalize(keys)
  assert(type(keys) == "string" and keys ~= "", "keys must be a nonempty string")
  return keys:gsub("^%s+", ""):gsub("%s+$", ""):gsub("%s+", " ")
end

r.commands = {}
function r.commands.add(name, callback)
  assert(type(name) == "string" and name ~= "", "command name must be nonempty")
  assert(type(callback) == "function", "command callback must be a function")
  register(commands, name, { callback = callback })
end
function r.commands.remove(name) register(commands, name, { deleted = true }) end
function r.commands.list()
  local names = {}
  for name in pairs(commands) do
    if current(commands, name) then names[#names + 1] = name end
  end
  table.sort(names)
  return names
end
function r.commands.run(name, args)
  local command = current(commands, name)
  if not command then return false end
  r._with_owner(command.owner, invoke, command.callback, args or "", r._context)
  return true
end

r.keymap = {}
function r.keymap.set(mode, keys, callback)
  assert(mode == "normal" or mode == "insert" or mode == "visual" or mode == "global",
    "mode must be normal, insert, visual or global")
  assert(type(callback) == "function" or type(callback) == "string",
    "mapping must be a callback or command name")
  register(mappings, mode .. ":" .. normalize(keys), { callback = callback })
  prefix_dirty = true
end
function r.keymap.filetype(ext,key,callback)
  assert(ext:match("^[%w_]+$") and not key:find("%s"),"expected extension and single key")
  assert(type(callback)=="function" or type(callback)=="string","expected callback or command")
  register(mappings,"normal@"..ext:lower()..":"..normalize(key),{callback=callback})
  prefix_dirty=true
end
function r.keymap.del(mode, keys)
  register(mappings, mode .. ":" .. normalize(keys), { deleted = true })
  prefix_dirty = true
end
function r._cancel_keys()
  prefix, prefix_mode, r._key_pending, r._key_sequence, r._key_hint = "", nil, false, "", ""
end

-- Keep templates in their original owner layers. Resolve them only when the
-- keymap changes, so late configuration and module reloads need no rebinding.
function r.keymap.leader()
  local option = current(options, "leader")
  return option and option.value or "space"
end
function r.keymap.winmod()
  local option = current(options, "winmod")
  return option and option.value or "alt"
end

local function rebuild()
  local leader, mod = r.keymap.leader(), r.keymap.winmod()
  bindings, prefix_index = {}, {}
  for key, layers in pairs(mappings) do
    local entry = layers[#layers]
    local scope, sequence = key:match("^([^:]+:)(.*)$")
    local suffix = sequence:match("^<winmod>%-(.+)$")
    if suffix then
      sequence = mod ~= "off" and mod .. "-" .. suffix or nil
    else
      local rest = sequence:match("^<leader>( .+)$")
      if rest then sequence = leader .. rest end
    end
    if sequence then
      local resolved = scope .. sequence
      if not bindings[resolved] or bindings[resolved].priority < entry.priority then
        bindings[resolved] = entry
      end
    end
  end
  for key, entry in pairs(bindings) do
    if entry.deleted then
      bindings[key] = nil
    else
      local scope, sequence = key:match("^([^:]+:)(.*)$")
      local partial = ""
      for token in sequence:gmatch("%S+") do
        if partial ~= "" then
          local id = scope .. partial
          prefix_index[id] = prefix_index[id] or {}
          prefix_index[id][token] = true
        end
        partial = partial == "" and token or partial .. " " .. token
      end
    end
  end
  prefix_dirty = false
end

function r.keymap.list()
  if prefix_dirty then rebuild() end
  local result = {}
  for key, entry in pairs(bindings) do result[key] = entry.owner end
  return result
end

-- Help shows live user bindings, even after changing the leader.
function r.keymap.shortcuts(mode)
  if prefix_dirty then rebuild() end
  local result = {}
  for key, entry in pairs(bindings) do
    local scope, keys = key:match("^([^:]+):(.*)$")
    if type(entry.callback) == "string" and (scope == mode or
        (scope == "global" and not bindings[mode .. ":" .. keys])) then
      local old = result[entry.callback]
      if not old or #keys < #old or (#keys == #old and keys < old) then
        result[entry.callback] = keys
      end
    end
  end
  return result
end

local function lookup(mode, keys)
  if prefix_dirty then rebuild() end
  local scoped = mode=="normal" and bindings["normal@"..(r._context.filetype or "")..":"..keys]
  local exact = scoped or bindings[mode .. ":" .. keys] or bindings["global:" .. keys]
  if exact then return exact, false end
  return nil, prefix_index[mode .. ":" .. keys] or prefix_index["global:" .. keys] or false
end

local function set_option(name, value)
  register(options, name, { value = value })
  prefix_dirty = true
  r._cancel_keys()
end

local reserved = { tab = true, esc = true, ["ctrl-g"] = true, m = true, ["'"] = true, ["`"] = true }
local named = { space = true, enter = true, backspace = true, delete = true,
  left = true, right = true, up = true, down = true, home = true, ["end"] = true,
  pageup = true, pagedown = true, backtab = true }
function r.keymap.set_leader(key)
  assert(type(key) == "string", "Leader must be a key")
  if key == " " or key:lower() == "spc" then key = "space" end
  if utf8.len(key) ~= 1 then key = key:lower() end
  local base = key:gsub("^ctrl%-", ""):gsub("^alt%-", "")
  local fn = tonumber(base:match("^f([1-9]%d?)$") or "")
  assert(not key:find("[%s%c]") and (utf8.len(base) == 1 or named[base] or (fn and fn <= 24)),
    "Choose one leader key, e.g. space, comma (,), f6 or ctrl-z")
  assert(not reserved[key] and not key:match("^%d$") and not lookup("normal", key),
    "Leader conflicts with an existing shortcut or reserved key: " .. key)
  set_option("leader", key)
end

function r.keymap.set_winmod(mod)
  mod = mod:lower()
  if mod == "option" then mod = "alt" end
  assert(mod == "alt" or mod == "ctrl-alt" or mod == "off", "Use alt, ctrl-alt or off")
  if mod ~= "off" then
    local leader = r.keymap.leader()
    for template in pairs(mappings) do
      local suffix = template:match("^normal:<winmod>(%-%S+)$")
      assert(not (suffix and mod .. suffix == leader and current(mappings, template)),
        "Window modifier conflicts with leader: " .. leader)
    end
  end
  set_option("winmod", mod)
end

-- Show actual continuations, including user and plugin mappings.
local function next_keys(mode, keys)
  local choices = copy(prefix_index["global:" .. keys] or {})
  for key in pairs(prefix_index[mode .. ":" .. keys] or {}) do choices[key] = true end
  local names = {}
  for key in pairs(choices) do names[#names + 1] = key end
  table.sort(names)
  return table.concat(names, "  ")
end

function r._has_key(mode, key)
  if prefix ~= "" and prefix_mode == mode then return true end
  local binding, pending = lookup(mode, key)
  return binding ~= nil or pending
end

function r._dispatch_key(mode, key)
  if prefix_mode ~= mode then r._cancel_keys() end
  if key == "esc" or key == "ctrl-g" then r._cancel_keys() end
  -- A complete sequence wins, including C-x C-f despite standalone C-f.
  -- Otherwise direct modified shortcuts preempt an unrelated pending leader.
  local complete, continuing
  if prefix ~= "" then complete, continuing = lookup(mode, prefix .. " " .. key) end
  if prefix ~= "" and not complete and not continuing and (key:match("^ctrl%-") or key:match("^alt%-"))
      and lookup(mode, key) then
    r._cancel_keys()
  end
  local had_prefix = prefix ~= ""
  local keys = had_prefix and (prefix .. " " .. key) or key
  local binding, pending = lookup(mode, keys)
  if pending then
    prefix, prefix_mode, r._key_pending, r._key_sequence = keys, mode, true, keys
    r._key_hint = next_keys(mode, keys)
    return true
  end
  r._cancel_keys()
  if binding then
    if type(binding.callback) == "string" then
      assert(r.commands.run(binding.callback), "Unknown command: " .. binding.callback)
    else
      r._with_owner(binding.owner, invoke, binding.callback, r._context)
    end
    return true
  end
  -- Invalid multi-key sequences are consumed, like the original editor.
  return had_prefix
end

r.hooks = {}
function r.hooks.add(event, id, callback)
  assert(type(event) == "string" and event ~= "", "event must be nonempty")
  assert(type(id) == "string" and id ~= "", "hook id must be nonempty")
  assert(type(callback) == "function", "hook callback must be a function")
  register(hooks, event .. ":" .. id, { callback = callback, event = event })
end
function r.hooks.remove(event, id)
  register(hooks, event .. ":" .. id, { deleted = true })
end
function r.emit(event, data)
  -- Snapshot iteration allows hooks to add/remove hooks safely. Stable ids
  -- give deterministic callback order independent of Lua table hash order.
  local names, callbacks, errors = {}, {}, {}
  for id in pairs(hooks) do
    local hook = current(hooks, id)
    if hook and hook.event == event and
       (event ~= "diff" or subscriptions[hook.owner]==nil or subscriptions[hook.owner]==data.base) then names[#names + 1], callbacks[id] = id, hook end
  end
  table.sort(names)
  for _, id in ipairs(names) do
    local hook = callbacks[id]
    local ok, err = pcall(r._with_owner, hook.owner, invoke, hook.callback, data or {}, r._context)
    if not ok then errors[#errors + 1] = id .. ": " .. tostring(err) end
  end
  if #errors > 0 then error(table.concat(errors, "\n"), 0) end
end

r.buffer = {}
function r.buffer.functions(id) return r._functions(id or r.buffer.current()) end
function r.buffer.current() return r._context.current end
function r.buffer.list()
  local result = {}
  for _, buffer in ipairs(r._context.buffers or {}) do result[#result + 1] = copy(buffer) end
  return result
end
function r.buffer.get(id)
  id = id or r.buffer.current()
  for _, buffer in ipairs(r._context.buffers or {}) do
    if buffer.id == id then return copy(buffer) end
  end
  error("Unknown buffer: " .. tostring(id))
end
function r.buffer.get_lines(id, first, last)
  id = id or r.buffer.current()
  if r._get_range and (first or last) then
    local n=r.buffer.get(id).line_count
    first,last=math.max(first or 1,1),math.min(last or n,n)
    if first>last then return {} end
    return r._get_range(id,first,last)
  end
  local lines = r._get_lines and r._get_lines(id) or r.buffer.get(id).lines
  assert(lines, "Buffer text is only available during an editor callback")
  first, last = first or 1, last or #lines
  local result = {}
  for i = math.max(first, 1), math.min(last, #lines) do result[#result + 1] = lines[i] end
  return result
end
function r.buffer.set_lines(id, lines)
  assert(type(lines) == "table", "lines must be an array of strings")
  for _, line in ipairs(lines) do
    assert(type(line) == "string" and not line:find("[\r\n]"), "each line must be a string without newlines")
  end
  queue({ kind = "set_lines", id = id or r.buffer.current(), lines = copy(lines) })
end
function r.buffer.insert(id, text)
  assert(type(text) == "string", "insert text must be a string")
  queue({ kind = "insert", id = id or r.buffer.current(), text = text })
end
function r.buffer.set_cursor(id, row, col)
  assert(type(row) == "number" and row >= 1 and row % 1 == 0, "row must be a positive integer")
  assert(type(col) == "number" and col >= 1 and col % 1 == 0, "column must be a positive integer")
  queue({ kind = "cursor", id = id or r.buffer.current(), row = row, col = col })
end
function r.fs.snapshot(path) return r._snapshot(path) end
function r.fs.update(snapshot,lines)
  assert(#lines>0,"expected at least one line")
  queue({kind="file_update",path=snapshot.path,id=snapshot.id,revision=snapshot.revision,
    exists=snapshot.exists,expected=copy(snapshot.lines),lines=copy(lines)})
end
function r.buffer.visit(path,row,split)
  queue({kind="visit",path=path,row=row or 1,split=split})
end
function r.buffer.open(path)
  assert(type(path) == "string" and path ~= "", "path must be nonempty")
  queue({ kind = "open", path = path })
end
function r.buffer.switch(id) queue({ kind = "switch", id = id }) end
function r.buffer.close(id, force) queue({ kind = "close", id = id or r.buffer.current(), force = force == true }) end
-- Windows are views onto buffers, not copies of their text or undo history.
r.window = {}
function r.window.current() return r._context.window end
function r.window.list()
  local result = {}
  for _, window in ipairs(r._context.windows or {}) do result[#result + 1] = copy(window) end
  return result
end
local function window_id(id)
  id = id or r.window.current()
  assert(type(id) == "number" and id >= 1 and id % 1 == 0, "window id must be a positive integer")
  return id
end
function r.window.split(path)
  assert(path == nil or (type(path) == "string" and path ~= ""), "path must be nonempty")
  queue({ kind = "window", op = "split", path = path })
end
function r.window.hsplit(path)
  assert(path == nil or (type(path) == "string" and path ~= ""), "path must be nonempty")
  queue({ kind = "window", op = "hsplit", path = path })
end
function r.window.focus(id) queue({ kind = "window", op = "focus", id = window_id(id) }) end
function r.window.close(id) queue({ kind = "window", op = "close", id = window_id(id) }) end
function r.window.only(id) queue({ kind = "window", op = "only", id = window_id(id) }) end
function r.window.resize(delta)
  assert(type(delta) == "number" and delta % 1 == 0, "resize delta must be an integer")
  queue({ kind = "window", op = "resize", delta = delta })
end
function r.window.swap() queue({ kind = "window", op = "swap" }) end
function r.window.zoom() queue({ kind = "window", op = "zoom" }) end
function r.window.equalize() queue({ kind = "window", op = "equalize" }) end

function r.message(text) queue({ kind = "message", text = tostring(text) }) end
function r.core(name, args)
  assert(type(name) == "string", "core operation name must be a string")
  queue({ kind = "core", name = name, args = args or {} })
end
function r._take_actions()
  assert(depth==0 and not cleaning,"cannot drain actions during a callback")
  local result = actions
  actions = {}
  return result
end

-- Module loaders set owner even for nested require calls, so reloading one
-- file removes only the registrations made by that file.
function r._with_owner(who, callback, ...)
  local previous = owner
  owner = who
  local result = table.pack(pcall(callback, ...))
  owner = previous
  if not result[1] then error(result[2], 0) end
  return table.unpack(result, 2, result.n)
end

-- Wrap ordinary Lua searchers too, so a user module loaded with require has
-- the same ownership and reload behavior as the bundled preload modules.
for index, searcher in ipairs(package.searchers) do
  package.searchers[index] = function(name)
    local result = table.pack(searcher(name))
    if type(result[1]) == "function" then
      local loader = result[1]
      result[1] = function(...)
        local loaded = table.pack(r._with_owner(name, invoke, loader, ...))
        local module = loaded[1]
        if type(module) == "table" then
          for key, callback in pairs(module) do
            if type(callback) == "function" then
              module[key] = function(...)
                return r._with_owner(name, invoke, callback, ...)
              end
            end
          end
        end
        return table.unpack(loaded, 1, loaded.n)
      end
    end
    return table.unpack(result, 1, result.n)
  end
end

-- Snapshot table contents, preserving identity, cycles and aliases for
-- existing closures. Only plain Lua state is transactional.
local function checkpoint_state()
  local root, saved, todo = r.state, {}, {r.state}
  -- Reload passes these tables to the next setup. A teardown can still
  -- hold a local reference even if the table is not stored in vimacs.state.
  for _, instance in pairs(lifecycle) do
    todo[#todo+1] = instance.opts
  end
  while #todo>0 do
    local t=table.remove(todo)
    if type(t)=="table" and not saved[t] then
      local fields={}
      saved[t]=fields
      for key,value in next,t do
        fields[key]=value
        if type(key)=="table" then todo[#todo+1]=key end
        if type(value)=="table" then todo[#todo+1]=value end
      end
    end
  end
  return function()
    r.state=root
    for t,fields in pairs(saved) do
      for k in next,t do rawset(t,k,nil) end
      for k,v in next,fields do rawset(t,k,v) end
    end
  end
end

-- Registrations use copy-on-write layers. Restore the original maps by
-- identity so that nested savepoints and existing closures remain valid.
local function snapshot()
  local restore_state = checkpoint_state()
  local loaded = copy(package.loaded)
  local c, m, h, o = commands, mappings, hooks, options
  local res, life, subs = resources, lifecycle, subscriptions
  local priority = next_priority
  return function()
    restore_state()
    for key in pairs(package.loaded) do package.loaded[key] = nil end
    for key, value in pairs(loaded) do package.loaded[key] = value end
    commands, mappings, hooks, options = c, m, h, o
    resources, lifecycle, subscriptions = res, life, subs
    next_priority, prefix_dirty = priority, true
  end
end

local function fork()
  commands, mappings, hooks, options = copy(commands), copy(mappings), copy(hooks), copy(options)
  resources, lifecycle, subscriptions = copy(resources), copy(lifecycle), copy(subscriptions)
end

-- Run teardown against the retiring generation, including its package cache.
-- Even a callback holding a reference to a shared state table cannot erase
-- the live generation's values. Never deliver teardown actions to the host.
local function cleanup(name, callback, retiring)
  local restore, saved = snapshot(), actions
  if retiring then retiring() end
  fork()
  actions, cleaning = {}, true
  local ok, err = pcall(r._with_owner, name, invoke, callback)
  actions, cleaning = saved, false
  restore()
  if not ok and #actions < 4096 then
    r.message("teardown failed for "..name.." - "..tostring(err))
  end
end

finish = function(result, checkpoint, mark)
  local changed = false
  if result[1] and depth == 1 then
    for _, item in ipairs(journal) do
      if item.restore then changed = true break end
    end
  end
  if changed and r._preflight then
    local ok, err = pcall(r._preflight, actions)
    if not ok then result = table.pack(false, err) end
  end
  if not result[1] then
    for i = #journal, mark+1, -1 do
      local item = journal[i]
      journal[i] = nil
      if item.abort then item.abort() end
      if item.undo then item.undo() end
      if item.restore then
        discard(item.checkpoint)
        item.restore()
      end
    end
    discard(checkpoint)
  elseif depth == 1 and #journal > 0 then
    local entries = journal
    journal = {}
    for _, item in ipairs(entries) do
      if item.commit then item.commit() end
    end
    if changed then r._generation_committed() end
  end
  depth = depth - 1
  if not result[1] then error(result[2], 0) end
  return table.unpack(result, 2, result.n)
end

local function setup_module(name, module, opts)
  local teardown = module.teardown
  if teardown then
    journal[#journal+1] = {abort=function() cleanup(name, teardown) end}
  end
  module.setup(opts)
  lifecycle[name] = {teardown=teardown, opts=opts}
end

local function transaction(owners, callback)
  assert(not cleaning, "cannot start a plugin lifecycle change during teardown")
  assert(#actions+#owners<=4096,"not enough action capacity for reload")
  local checkpoint, mark = #actions, #journal
  local restore, previous = snapshot(), lifecycle
  journal[#journal+1] = {restore=restore, checkpoint=checkpoint}
  depth = depth + 1
  fork()
  local old_preserved = preserved_priorities
  preserved_priorities = copy(preserved_priorities)
  for _, who in ipairs(owners) do
    -- Preserve an existing owner's position below later user overrides while
    -- reloading it. Outside reload, every explicit registration wins normally.
    local priorities = { commands = {}, mappings = {}, hooks = {}, options = {} }
    for kind, registry in pairs({ commands = commands, mappings = mappings, hooks = hooks, options = options }) do
      for key, layers in pairs(registry) do
        for _, entry in ipairs(layers) do
          if entry.owner == who then priorities[kind][key] = entry.priority end
        end
      end
    end
    preserved_priorities[who] = priorities
    if resources[who] then queue({kind="release",owner=who}) end
    resources[who],lifecycle[who],subscriptions[who] = nil,nil,nil
    owned_remove(commands, who)
    owned_remove(mappings, who)
    owned_remove(hooks, who)
    owned_remove(options, who)
  end
  prefix_dirty = true
  local result = table.pack(pcall(callback))
  preserved_priorities = old_preserved
  if result[1] then
    for _, who in ipairs(owners) do
      local old = previous[who]
      if old and old.teardown then
        journal[#journal+1] = {commit=function() cleanup(who, old.teardown, restore) end}
      end
    end
    prefix_dirty = true
    r._cancel_keys()
  end
  return finish(result, checkpoint, mark)
end

function r._load_module(name, reload)
  local bundled = { folds=true, org=true, gitsigns = true, tree = true, toggleterm = true, lsp = true, mason = true, defaults = true }
  if bundled[name] then name = "vimacs." .. name end
  if not reload and package.loaded[name] then return package.loaded[name] end
  local prior = lifecycle[name]
  local targets = { name }
  -- The LSP module may retain the shared Mason module in a local variable.
  if name == "vimacs.mason" then targets[#targets + 1] = "vimacs.lsp" end
  return transaction(targets, function()
    if reload then for _, target in ipairs(targets) do package.loaded[target] = nil end end
    local result = require(name)
    if prior then
      setup_module(name,result,prior.opts)
    end
    if reload and #targets > 1 then require("vimacs.lsp") end
    return result
  end)
end

function r._load_file(path, source)
  local who = "file:" .. path
  return transaction({ who }, function()
    local chunk, err = load(source, "@" .. path, "t", _G)
    if not chunk then error(err, 0) end
    return r._with_owner(who, chunk)
  end)
end

function r._eval(source)
  local chunk, err = load(source, "=(Lua)", "t", _G)
  if not chunk then error(err, 0) end
  return invoke(chunk)
end

r.plugins = {}
function r.plugins.load(name) return r._host_load(name, false) end
function r.plugins.reload(name) return r._host_load(name, true) end
function r.plugins.list()
  local result = {}
  for _, plugin in ipairs(r._context.plugins or {}) do result[#result + 1] = copy(plugin) end
  return result
end
function r.plugins.add(spec)
  assert(type(spec) == "table", "plugin spec must be a table")
  assert(type(spec.name) == "string" and type(spec.repo) == "string", "plugin name and repo are required")
  assert(spec.branch == nil or type(spec.branch) == "string", "plugin branch must be a string")
  assert(spec.entry == nil or type(spec.entry) == "string", "plugin entry must be a string")
  queue({ kind = "plugin", op = "add", name = spec.name, repo = spec.repo,
    branch = spec.branch or "main", entry = spec.entry or "plugin.lua" })
end
function r.plugins.install(name)
  assert(type(name) == "string", "plugin name must be a string")
  queue({ kind = "plugin", op = "install", name = name })
end
function r.plugins.update(name)
  assert(name == nil or type(name) == "string", "plugin name must be a string")
  queue({ kind = "plugin", op = "update", name = name })
end
function r.plugins.check() queue({ kind = "plugin", op = "check" }) end
function r.plugins.remove(name)
  assert(type(name) == "string", "plugin name must be a string")
  queue({ kind = "plugin", op = "remove", name = name })
end
r.config = {}
function r.config.reload() return r._host_config() end

-- One isolated document draft, one editor action and one undo record.
local function edit_draft(id,edit,first,last)
  local draft = r.buffer.get(id)
  local version = draft.revision
  if first then
    assert(math.type(first)=="integer" and math.type(last)=="integer" and
      first>=1 and last>=first and last<=draft.line_count,"invalid line range")
  end
  draft.lines = r.buffer.get_lines(draft.id,first,last)
  for _,action in ipairs(actions) do
    assert(action.id~=draft.id or not ({edit=true,set_lines=true,cursor=true,insert=true})[action.kind],
      "pending edits for this buffer; combine them in one transaction")
  end
  local checkpoint = #actions
  local mark = #journal
  invoke(function()
    edit(draft)
    assert(#actions==checkpoint and #journal==mark,"edit the draft directly inside a transaction")
  end)
  assert(draft.id==(id or r.buffer.current()),"cannot change buffer identity")
  assert(math.type(draft.row)=="integer" and draft.row>0 and math.type(draft.col)=="integer" and draft.col>0,"invalid cursor")
  r.buffer.set_lines(draft.id,draft.lines)
  local action = actions[#actions]
  action.kind,action.row,action.col,action.revision="edit",draft.row,draft.col,version
  action.first,action.last=first,last
end
function r.buffer.transaction(id, edit) return edit_draft(id,edit) end
function r.buffer.edit_range(id,first,last,edit)
  assert(first and last,"expected an inclusive line range")
  return edit_draft(id,edit,first,last)
end

local function resource(kind, fields)
  fields.kind,fields.owner = kind,owner
  resources[owner]=true
  queue(fields)
end
r.ui = {validate_sign=r._sign}
function r.ui.gutter(id,rows)
  for _,item in ipairs(rows) do
    assert(math.type(item.row)=="integer" and item.row>0,"expected a one-based row")
    r.ui.validate_sign(item)
  end
  resource("gutter",{id=id or r.buffer.current(),rows=rows})
end
function r.ui.clear()
  resource("clear",{previous=subscriptions[owner]})
  if subscriptions[owner] then subscriptions[owner]=false end
end
r.diff = {}
function r.diff.watch(base)
  assert(base=="head" or base=="index","expected head or index")
  resource("diff",{base=base,previous=subscriptions[owner]})
  subscriptions[owner]=base
end

local serial = 0
local function listen(callback,repeatable)
  assert(type(callback)=="function","expected a callback")
  assert(#actions<4096,"Lua action queue limit exceeded")
  serial=serial+1
  local token,event = serial,"job-"..serial
  r.hooks.add(event,"callback",function(data)
    if not repeatable then hooks[event..":callback"]=nil end
    callback(data)
  end)
  return token
end

function r._forget(token)
  hooks["job-"..token..":callback"]=nil
end

r.async = {}
local function job(fields, callback)
  fields.token = listen(callback,fields.path~=nil)
  resource("job",fields)
  return fields.token
end
function r.async.timer(ms,callback)
  assert(math.type(ms)=="integer" and ms>=0 and ms<=86400000,"expected 0..86400000 ms")
  return job({ms=ms},callback)
end
function r.async.schedule(callback) return r.async.timer(0,callback) end
function r.async.watch(path,callback)
  assert(type(path)=="string" and path~="","expected a file path")
  return job({ms=250,path=path},callback)
end
function r.async.run(argv,callback,cwd)
  assert(type(argv)=="table" and #argv>0,"expected argv")
  assert(cwd==nil or type(cwd)=="string","expected a working directory")
  for _,arg in ipairs(argv) do assert(type(arg)=="string","expected string argument") end
  return job({ms=0,argv=copy(argv),cwd=cwd},callback)
end
function r.async.cancel(token)
  local key="job-"..token..":callback"
  if not current(hooks,key) or current(hooks,key).owner~=owner then return false end
  resource("cancel",{token=token,previous=hooks[key]})
  hooks[key]=nil
  return true
end
function r.ui.statusline(text)
  assert(type(text)=="string","expected status text")
  resource("status",{text=text})
end
local function view(opts,position,select_item)
  local lines=opts.lines or {}
  assert(type(opts.title or "")=="string" and type(opts.position or position)=="string","expected title and position strings")
  for _,size in ipairs({opts.width or 70,opts.height or 50}) do
    assert(math.type(size)=="integer" and size>=1 and size<=100,"expected 1..100 percent")
  end
  assert(type(lines)=="table","expected lines")
  for _,line in ipairs(lines) do assert(type(line)=="string","expected a string") end
  local token=select_item and listen(select_item)
  serial=serial+1
  local id=serial
  resource("view",{id=id,title=opts.title or "Esc to close",lines=copy(lines),token=token,
    input=opts.input==true,searchable=opts.searchable==true,query=opts.query or "",
    previews=copy(opts.previews or {}),keys=copy(opts.keys or {}),selected=opts.selected or 1,
    position=opts.position or position,width=opts.width or 70,height=opts.height or 50})
  return id
end
function r.ui.close(id)
  assert(math.type(id)=="integer","expected a view id")
  resource("close_view",{id=id})
end
function r.ui.float(opts) return view(opts,"center") end
function r.ui.popup(opts) return view(opts,"top") end
function r.ui.panel(opts) return view(opts,"bottom") end
function r.ui.input(opts,callback)
  local o=copy(opts)
  o.input,o.height=true,10
  return view(o,"center",function(data) if data.value then callback(data.value) end end)
end
function r.ui.picker(opts,callback)
  assert(type(callback)=="function" and (#opts.lines>0 or opts.searchable),"expected choices and callback")
  for _,line in ipairs(opts.lines) do assert(type(line)=="string","expected a string") end
  local items=copy(opts.lines)
  return view(opts,"center",function(data)
    if data.index or data.key then callback(items[data.index],data.index,data) end
  end)
end

function r.plugins.inspect()
  local out={}
  for kind,registry in pairs({command=commands,keymap=mappings,hook=hooks,option=options}) do
    for name,layers in pairs(registry) do
      for _,entry in ipairs(layers) do
        out[#out+1]={kind=kind,name=name,owner=entry.owner,active=current(registry,name)==entry}
      end
    end
  end
  return out
end
function r.plugins.profile()
  local out={}
  for who,stats in pairs(timings) do out[who]=copy(stats) end
  return out
end
r.commands.add("inspect",function(filter)
  local lines={}
  for _,item in ipairs(r.plugins.inspect()) do
    local text=("%s %s  %s  %s"):format(item.active and "+" or "-",item.owner,item.kind,item.name)
    if text:find(filter,1,true) then lines[#lines+1]=text end
  end
  table.sort(lines)
  r.ui.float{title="Registrations · + active · Esc close",lines=lines,width=90,height=80}
end)
r.commands.add("profile",function()
  local lines={}
  for who,stats in pairs(timings) do
    lines[#lines+1]=("%8.2f ms  %6d calls  %s  %s"):format(stats.max_ms,stats.calls,who,stats.slowest)
  end
  table.sort(lines,function(a,b) return a>b end)
  r.ui.float{title="Slowest callback per owner · Esc close",lines=lines,width=90}
end)

-- Opt-in lifecycle for modules. The existing manager pins immutable Git
-- snapshots. Resolve only declared local dependencies, never download on load.
function r.plugins.setup(specs,lock)
  local installed={}
  for _,plugin in ipairs(r.plugins.list()) do installed[plugin.name]=plugin.startup_sha end
  for name,sha in pairs(lock or {}) do
    assert(installed[name] and installed[name]==sha,"plugin lock mismatch: "..name)
  end
  local order,seen,stack={},{},{}
  local function visit(name)
    if seen[name] then return end
    assert(not stack[name],"cyclic plugin dependency: "..name)
    local spec=assert(specs[name],"missing dependency: "..name)
    assert(not spec.api or spec.api==r.api_version,"incompatible API: "..name)
    stack[name]=true
    for _,dep in ipairs(spec.dependencies or {}) do visit(dep) end
    stack[name],seen[name]=nil,true
    order[#order+1]=name
  end
  local names={}
  for name in pairs(specs) do names[#names+1]=name end
  table.sort(names)
  for _,name in ipairs(names) do visit(name) end
  local function activate(name)
    if lifecycle[name] then return end
    local spec=specs[name]
    for _,dep in ipairs(spec.dependencies or {}) do activate(dep) end
    local m=require(name)
    assert(type(m)=="table" and type(m.setup)=="function","expected setup in "..name)
    setup_module(name,m,spec.opts or {})
  end
  transaction({},function()
    for _,name in ipairs(order) do
      local cmd=specs[name].command
      if not cmd then activate(name)
      elseif not lifecycle[name] then
        local function lazy(args)
          transaction({},function()
            activate(name)
            assert(current(commands,cmd) and current(commands,cmd).callback~=lazy,"missing command "..cmd)
          end)
          r.commands.run(cmd,args)
        end
        r._with_owner(name,r.commands.add,cmd,lazy)
      end
    end
  end)
end
r.hooks.add("editor_exit","api.teardown",function()
  for name,entry in pairs(lifecycle) do
    if entry.teardown then cleanup(name,entry.teardown) end
  end
end)

function r.ui.decorate(id, rows)
  for _,item in ipairs(rows) do
    assert(math.type(item.row)=="integer" and item.row>0 and type(item.text)=="string","expected {row,text}")
  end
  resource("decorate",{id=id or r.buffer.current(),rows=rows})
end
