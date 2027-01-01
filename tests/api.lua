-- Run with vimacs --headless tests/api.lua. No TTY, downloads or shell needed.
local v = vimacs
assert(v.api_version == 1)
local id = v.buffer.current()
assert(not pcall(v.buffer.transaction,id,function(d)
  d.lines[1]="discard"
  error("abort")
end))
v.buffer.transaction(id,function(d)
  assert(d.lines[1]=="")
  d.lines[1]="λ"
  d.lines[2]=d.lines[1].." ok"
  d.row,d.col=2,2
end)
local ran,scheduled=false,false
v.async.schedule(function()
  assert(v.buffer.get_lines(id)[2]=="λ ok")
  assert(v.buffer.get(id).row==2 and v.buffer.get(id).col==2)
  scheduled=true
end)
v.async.run({"printf","%s","a b"},function(result)
  assert(result.code==0 and result.stdout=="a b")
  ran=true
end)
local token=v.async.timer(5000,function() error("cancelled timer fired") end)
assert(v.async.cancel(token))
assert(not pcall(v.plugins.setup,{one={dependencies={"two"}},two={dependencies={"one"}}}))
assert(not pcall(v.plugins.setup,{one={api=999}}))
assert(not pcall(v.plugins.setup,{}, {missing="bad"}))
local loaded,stopped=0,0
package.preload.fixture=function()
  return {
    setup=function()
      loaded=loaded+1
      v.commands.add("fixture",function() v.ui.statusline("fixture") end)
    end,
    teardown=function() stopped=stopped+1 end,
  }
end
v.plugins.setup({fixture={api=1,command="fixture"}})
assert(loaded==0)
assert(v.commands.run("fixture") and loaded==1)
local loader=package.preload.fixture
package.preload.fixture=function() error("broken update") end
assert(not pcall(v.plugins.reload,"fixture"))
assert(stopped==0 and v.commands.run("fixture"))
package.preload.fixture=loader
v.plugins.reload("fixture")
-- The file itself is still in a transaction. The old instance remains
-- live until the outer load commits.
assert(stopped==0 and loaded==2 and v.commands.run("fixture"))
v.async.schedule(function() assert(stopped==1,"old teardown did not commit") end)
assert(#v.plugins.inspect()>0 and v.plugins.profile().fixture.calls>0)
v.hooks.add("editor_exit","contract",function()
  assert(ran and scheduled,"missing asynchronous result")
end)

-- Roll back earlier dependencies even when setup is nested in a file load.
local shared={value="before"}
shared.self=shared
v.state.left,v.state.right=shared,shared
local cleaned={}
package.preload.early=function()
  return {
    setup=function()
      v.state.left.value="changed"
      v.state.right={}
      v.state.extra=true
      v.commands.add("temporary",function() end)
      v.async.schedule(function() error("escaped rollback") end)
    end,
    teardown=function() cleaned[#cleaned+1]="early" end
  }
end
package.preload.late=function()
  return {
    setup=function() error("reject group") end,
    teardown=function() cleaned[#cleaned+1]="late" end
  }
end
assert(not pcall(v.plugins.setup,{early={},late={dependencies={"early"}}}))
assert(table.concat(cleaned,",")=="late,early")
assert(v.state.left==shared and shared.self==shared and v.state.right==shared)
assert(shared.value=="before" and not v.state.extra)
assert(not v.commands.run("temporary"))
assert(not pcall(v.buffer.edit_range,id,0,1,function() end))

-- Failed commands cannot leave callback registrations or cancel a live timer.
local existing=v.async.timer(60000,function() error("timer not cancelled") end)
v.commands.add("bad-job",function()
  assert(v.async.cancel(existing))
  v.async.schedule(function() error("escaped command") end)
  error("reject command")
end)
assert(not pcall(v.commands.run,"bad-job"))
assert(v.async.cancel(existing))
