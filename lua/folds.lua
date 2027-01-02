-- Parse on demand. A closed parent masks its children without losing their state.
local v, buffers = vimacs, {}
local function render(id, ranges)
  local rows, last = {}, 0
  for _,r in ipairs(ranges) do
    if r.closed and r.first>last then
      last=r.last
      rows[#rows+1]={
        row=r.first, fold_end=last, text="… "..(last-r.first).." lines",
        marker=v.state.fold_marker or {glyph="▸",color="#61AFEF"},
      }
    end
  end
  v.ui.decorate(id,rows)
end

local function clear(id)
  if buffers[id] then
    buffers[id]=nil
    v.ui.decorate(id,{})
  end
end

v.commands.add("function-fold",function(action)
  local b=v.buffer.get()
  local id,row=b.id,b.row
  if action=="unfoldall" then return clear(id) end
  local cache=buffers[id]
  if not cache or cache.revision~=b.revision or cache.path~=b.path then
    local ok,ranges=pcall(v.buffer.functions,id)
    if not ok then return v.message(tostring(ranges):match("^[^\n]+")) end
    cache={revision=b.revision,path=b.path,ranges=ranges}
    buffers[id]=cache
  end
  local target
  for _,r in ipairs(cache.ranges) do
    if r.first>row then break end
    if r.first<r.last and row<=r.last then
      target=r
      if r.closed or action=="foldall" then break end
    end
  end
  if action=="foldall" then
    -- Keep nested children closed when the outer fold is reopened.
    for _,r in ipairs(cache.ranges) do r.closed=r.first<r.last end
  elseif not target then
    return v.message("No multi-line function here")
  else
    target.closed=action=="foldclose" or (action=="foldtoggle" and not target.closed)
  end
  if target and target.closed then v.buffer.set_cursor(id,target.first,1) end
  render(id,cache.ranges)
end)

v.hooks.add("buffer_change","invalidate-functions",function(e) clear(e.id) end)
v.hooks.add("buffer_saved","renamed-functions",function(e)
  if buffers[e.id] and buffers[e.id].path~=e.path then clear(e.id) end
end)
v.hooks.add("buffer_close","forget-functions",function(e) buffers[e.id]=nil end)
v.hooks.add("cursor_move","reveal-function",function(e)
  local cache=buffers[e.id]
  if not cache or not e.hidden then return end
  local changed=false
  for _,r in ipairs(cache.ranges) do
    if r.closed and e.row>r.first and e.row<=r.last then
      r.closed,changed=false,true
    end
  end
  if changed then render(e.id,cache.ranges) end
end)
return {}
