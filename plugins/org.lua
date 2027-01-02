-- Org files remain plain text. All coordinates here are one-based.
local v, M = vimacs, {}
local buf, ui = v.buffer, v.ui
local defaults = {
  directory="~/org", todo_keywords={"TODO","IN_PROGRESS","WAITING","DONE","CANCELLED"},
  done_keywords={"DONE","CANCELLED"}, folding=true, progress=true, conceal=true,
  colors={TODO="#E06C75",IN_PROGRESS="#E5C07B",WAITING="#61AFEF",DONE="#98C379",CANCELLED="#7F848E"},
  keys={fold="tab",all="backtab",check="enter",up="alt-up",down="alt-down",promote="alt-left",demote="alt-right"}
}
local config, folds, states, finished = {}, {}, {}, {}
local function is_org(path) return path and path:lower():match("%.org$") end
local function expand(path)
  return (path:gsub("^~/",function() return assert(os.getenv("HOME")).."/" end))
end
local function inbox() return expand(config.inbox or config.directory.."/inbox.org") end

local function checkbox(line)
  local prefix,mark,rest=line:match("^(%s*[-+*]%s+)%[([ Xx%-])%](.*)$")
  if prefix then return prefix,mark,rest end
  return line:match("^(%s*%d+[.)]%s+)%[([ Xx%-])%](.*)$")
end

-- Close headings on the first sibling or ancestor. Running totals include children.
local function parse(lines,cursor)
  local headings,stack,boxes={}, {}, {}
  local total,checked,block,here=0,0
  local function close(last)
    local h=table.remove(stack)
    h.last,h.total,h.checked=last,total-h.total,checked-h.checked
  end
  for i,line in ipairs(lines) do
    local low=line:lower()
    if block then
      if low:match("^%s*#%+end_"..block.."%s*$") then block=nil end
    else
      block=low:match("^%s*#%+begin_([%w_]+)")
      local stars,title=line:match("^(%*+)%s+(.*)$")
      if stars then
        while #stack>0 and stack[#stack].level>=#stars do close(i-1) end
        local word=title:match("^%S+")
        local h={row=i,level=#stars,title=title,state=states[word] and word,
          total=total,checked=checked,parent=stack[#stack],index=#headings+1}
        headings[#headings+1],stack[#stack+1]=h,h
      elseif not block then
        local h=stack[#stack]
        local _,mark=checkbox(line)
        if mark then
          boxes[i]=mark
          total=total+1
          if mark:lower()=="x" then checked=checked+1 end
        elseif h and line:match("^%s*%u+:") then
          for label,date in line:gmatch("(%u+):%s*<(%d%d%d%d%-%d%d%-%d%d)") do
            if label=="DEADLINE" or label=="SCHEDULED" then h[label]=date end
          end
        end
      end
      if i==cursor then here=stack[#stack] end
    end
  end
  local last=#lines-(lines[#lines]=="" and 1 or 0)
  while #stack>0 do close(last) end
  return headings,here,boxes
end

local function refresh(id)
  if not is_org(buf.get(id).path) then
    if folds[id] then ui.decorate(id,{}) end
    folds[id]=nil
    return
  end
  local lines=buf.get_lines(id)
  local headings=parse(lines)
  local rows,hidden={},0
  folds[id]=folds[id] or {}
  for _,h in ipairs(headings) do
    if h.row>hidden then
      local text=""
      if config.progress and h.total>0 and not h.title:match("%[%d*/%d*%]") and not h.title:match("%[%d*%%%]") then text=(" [%d/%d]"):format(h.checked,h.total) end
      local fold_end
      if config.folding and h.last>h.row and folds[id][h.row]==lines[h.row] then
        hidden=h.last
        text=text.." … "..(hidden-h.row)
        fold_end=hidden
      end
      rows[#rows+1]={row=h.row,text=text,fold_end=fold_end,
        marker=fold_end and {glyph="▸",color="#61AFEF"},color=config.colors[h.state] or
        ({"#61AFEF","#C678DD","#56B6C2"})[(h.level-1)%3+1],conceal=config.conceal and h.level or 0}
    end
  end
  ui.decorate(id,rows)
end

local function cycle(line,h)
  local prefix,title=line:match("^(%*+%s+)(.*)$")
  if h.state then title=title:sub(#h.state+1):gsub("^%s+","") end
  local next_state=config.todo_keywords[(states[h.state] or 0)%#config.todo_keywords+1]
  return prefix..next_state..(title=="" and "" or " "..title)
end

local function day(offset)
  local t=os.date("*t")
  t.day,t.hour,t.isdst=t.day+offset,12,nil
  return os.date("%Y-%m-%d",os.time(t))
end
local function stamp(value)
  if value=="today" then value=day(0) elseif value=="tomorrow" then value=day(1) end
  local y,m,d=value:match("^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
  if not y then return end
  local time=os.time{year=tonumber(y),month=tonumber(m),day=tonumber(d)}
  if os.date("%Y-%m-%d",time)~=value then return end
  return "<"..value.." "..({"Sun","Mon","Tue","Wed","Thu","Fri","Sat"})[os.date("*t",time).wday]..">"
end
local function planning(b,h,label,value)
  local function apply(input)
    local date=stamp(input)
    if not date then return v.message("Expected YYYY-MM-DD, today or tomorrow") end
    if buf.get(b.id).revision~=b.revision then return v.message("Buffer changed, try again") end
    local line=buf.get_lines(b.id,h.row+1,h.row+1)[1] or ""
    local field=label..": "..date
    if line:match("^%s*DEADLINE:") or line:match("^%s*SCHEDULED:") then
      local replaced,n=line:gsub(label..":%s*<[^>]+>",field,1)
      buf.edit_range(b.id,h.row+1,h.row+1,function(d)
        d.lines[1]=n>0 and replaced or line.." "..field
      end)
    else
      buf.edit_range(b.id,h.row,h.row,function(d) d.lines[2]=field end)
    end
  end
  if value~="" then return apply(value) end
  ui.input({title=label.." · YYYY-MM-DD / today / tomorrow"},apply)
end

local function edit(action,value)
  local b=buf.get()
  if not is_org(b.path) then return v.message("Open an .org file first") end
  local id=b.id
  local lines=buf.get_lines(id)
  local headings,h,boxes=parse(lines,b.row)
  if action=="check" and boxes[b.row] then
    local prefix,mark,rest=checkbox(lines[b.row])
    local checked=mark:lower()=="x"
    local updates,first={},b.row
    while config.progress and h do
      local count=h.checked+(checked and -1 or 1)
      local line=lines[h.row]:gsub("%[%d*/%d*%]",("[%d/%d]"):format(count,h.total),1)
      line=line:gsub("%[%d*%%%]",function() return "["..math.floor(100*count/h.total).."%]" end,1)
      if line~=lines[h.row] then updates[h.row],first=line,h.row end
      h=h.parent
    end
    return buf.edit_range(id,first,b.row,function(d)
      for row,line in pairs(updates) do d.lines[row-first+1]=line end
      d.lines[#d.lines]=prefix..(checked and "[ ]" or "[X]")..rest
    end)
  end
  if action=="all" or action=="fold" then
    local f=folds[id] or {}
    if action=="all" then
      if next(f) then f={} else
        for _,item in ipairs(headings) do
          if not item.parent then f[item.row]=lines[item.row] end
        end
        while h and h.parent do h=h.parent end
      end
    elseif h then
      if f[h.row] then f[h.row]=nil else f[h.row]=lines[h.row] end
    end
    if h and f[h.row] then buf.set_cursor(id,h.row,1) end
    folds[id]=f
    return refresh(id)
  end
  if not h then return v.message("Place the cursor on an Org heading or checkbox") end
  if action=="todo" or (action=="check" and h.row==b.row) then
    return buf.edit_range(id,h.row,h.row,function(d) d.lines[1]=cycle(d.lines[1],h) end)
  elseif action=="deadline" or action=="schedule" then
    return planning(b,h,action=="deadline" and "DEADLINE" or "SCHEDULED",value)
  elseif action=="promote" or action=="demote" then
    if action=="promote" and h.level==1 then return end
    folds[id]={}
    return buf.edit_range(id,h.row,h.last,function(d)
      for j=h.index,#headings do
        local i=headings[j].row-h.row+1
        if i>#d.lines then break end
        d.lines[i]=action=="promote" and d.lines[i]:sub(2) or "*"..d.lines[i]
      end
    end)
  elseif action=="up" or action=="down" then
    for j=h.index+(action=="up" and -1 or 1),action=="up" and 1 or #headings,action=="up" and -1 or 1 do
      local other=headings[j]
      if other.level<=h.level then
        if other.level~=h.level or other.parent~=h.parent then break end
        local a,z=h,other
        if action=="up" then a,z=other,h end
        folds[id]={}
        return buf.edit_range(id,a.row,z.last,function(d)
          local reordered={}
          table.move(lines,z.row,z.last,1,reordered)
          table.move(lines,a.row,a.last,#reordered+1,reordered)
          d.lines=reordered
          d.row=b.row+(action=="up" and -1 or 1)*(other.last-other.row+1)
        end)
      end
    end
    return v.message("No sibling heading in that direction")
  end
  v.message("Org · todo, fold, all, check, up, down, promote, demote, schedule, deadline, agenda, capture")
end

local function capture(text)
  local function append(value)
    value=value:match("^%s*(.-)%s*$")
    if value=="" then return end
    local snap=v.fs.snapshot(inbox())
    local out={ }
    table.move(snap.lines,1,#snap.lines,1,out)
    if out[#out]=="" then table.remove(out) end
    out[#out+1]="* "..config.todo_keywords[1].." "..value
    out[#out+1]=""
    v.fs.update(snap,out)
  end
  if text=="" then return ui.input({title="Capture · "..inbox().." · Enter save / Esc cancel"},append) end
  append(text)
end

local function sources()
  local paths={}
  if config.agenda_files then
    for _,path in ipairs(config.agenda_files) do paths[#paths+1]=expand(path) end
  else
    local ok,entries=pcall(v.fs.list,expand(config.directory))
    if ok then
      for _,entry in ipairs(entries) do
        if not entry.is_dir and is_org(entry.path) then paths[#paths+1]=entry.path end
      end
    end
    for _,b in ipairs(buf.list()) do
      if is_org(b.path) then paths[#paths+1]=b.path end
    end
  end
  paths[#paths+1]=inbox()
  return paths
end

local filters={d="today",w="week",a="all"}
local function agenda(mode,query,selected)
  if mode=="" then mode="all" end
  if mode~="all" and mode~="today" and mode~="week" then return v.message("Use :agenda [today|week|all]") end
  local today,limit=day(0),day(mode=="week" and 6 or 0)
  local tasks,seen,skipped={}, {}, 0
  for _,path in ipairs(sources()) do
    local ok,s=pcall(v.fs.snapshot,path)
    if not ok then skipped=skipped+1
    elseif not seen[s.path] then
      seen[s.path]=true
      for _,h in ipairs(parse(s.lines)) do
        local date=h.DEADLINE or h.SCHEDULED
        if h.SCHEDULED and h.SCHEDULED<(date or "") then date=h.SCHEDULED end
        if (h.state or date) and not finished[h.state] and
           (mode=="all" or (date and date<=limit)) then
          local label=date and ((date<today and "! " or date==today and "• " or "  ")..date) or "  undated   "
          local name=s.path:match("[^/]+$")
          tasks[#tasks+1]={snap=s,h=h,date=date or "~",
            line=("%s  %s  · %s:%d"):format(label,h.title,name,h.row),
            preview=s.path.."\n"..table.concat(s.lines,"\n",h.row,math.min(h.last,h.row+14))}
        end
      end
    end
  end
  table.sort(tasks,function(a,b)
    if a.date~=b.date then return a.date<b.date end
    if a.snap.path~=b.snap.path then return a.snap.path<b.snap.path end
    return a.h.row<b.h.row
  end)
  local lines,previews={},{}
  for i,t in ipairs(tasks) do lines[i],previews[i]=t.line,t.preview end
  ui.picker({
    title="Agenda · "..mode..(skipped>0 and (" · "..skipped.." unreadable") or "")..
      " · ^T status  ^V/^S split  ^D today  ^W week  ^A all",
    width=94,height=75,lines=lines,previews=previews,searchable=true,
    query=query,selected=selected,keys={"t","v","s","d","w","a"}
  },function(_,index,data)
    local key=data.key
    if filters[key] then return agenda(filters[key],data.query) end
    local t=tasks[index]
    if not t then return agenda(mode,data.query) end
    if key=="t" then
      local out={}
      table.move(t.snap.lines,1,#t.snap.lines,1,out)
      out[t.h.row]=cycle(out[t.h.row],t.h)
      v.fs.update(t.snap,out)
      v.async.schedule(function() agenda(mode,data.query,data.position) end)
    else
      if t.snap.id and next(folds[t.snap.id] or {}) then
        folds[t.snap.id]={}
        refresh(t.snap.id)
      end
      buf.visit(t.snap.path,t.h.row,({v="vertical",s="horizontal"})[key])
    end
  end)
end

v.commands.add("org-action",function(args)
  local name,value=args:match("^(%S*)%s*(.*)$")
  if name=="refresh" then refresh(tonumber(value))
  elseif name=="agenda" or name=="" then agenda(value)
  elseif name=="capture" then capture(value)
  else edit(name,value) end
end)
v.hooks.add("buffer_change","org-refresh",function(e)
  if folds[e.id] or is_org(e.path) then refresh(e.id) end
end)
v.hooks.add("buffer_close","org-close",function(e) folds[e.id]=nil end)

local bound={}
local function options(opts)
  local config,states,finished={},{},{}
  for k,value in pairs(defaults) do config[k]=value end
  for k,value in pairs(opts) do config[k]=value end
  assert(#config.todo_keywords>0,"expected todo_keywords")
  for i,word in ipairs(config.todo_keywords) do
    assert(word:match("^%S+$") and not states[word],"expected unique single-word states")
    states[word]=i
  end
  for _,word in ipairs(config.done_keywords) do finished[word]=true end
  return config,states,finished
end
local function configure(opts)
  config,states,finished=options(opts)
  for _,key in ipairs(bound) do v.keymap.del("normal@org",key) end
  bound={}
  for name,default in pairs(defaults.keys) do
    local key=config.keys[name]
    if key==nil then key=default end
    if key and (config.folding or (name~="fold" and name~="all")) then
      bound[#bound+1]=key
      v.keymap.filetype("org",key,function() edit(name,"") end)
    end
  end
end
v.commands.add("org-configure",function()
  configure(v.state.org_options or {})
  for _,b in ipairs(buf.list()) do if is_org(b.path) then refresh(b.id) end end
end)
function M.setup(opts)
  options(opts or {})
  v.state.org_options=opts or {}
  v.commands.run("org-configure")
end
v.commands.run("org-configure")
return M
