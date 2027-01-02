---@meta
-- Add this directory to Lua.workspace.library. Do not require this file.
---@class VimacsBuffer
---@field id integer
---@field path? string
---@field dirty boolean
---@field revision integer
---@field line_count integer
---@field row integer One-based line
---@field col integer One-based Unicode character
---@class VimacsDraft: VimacsBuffer
---@field lines string[] Editable copy, committed as one undo step
---@class VimacsSnapshot
---@field path string
---@field lines string[]
---@field exists boolean
---@field dirty boolean
---@field id? integer
---@field revision integer
---@class VimacsView
---@field searchable? boolean
---@field previews? string[]
---@field keys? string[] Ctrl combinations, lower-case letters
---@field query? string
---@field selected? integer
---@field lines string[]
---@field title? string
---@field position? 'center'|'top'|'bottom'|'left'|'right'
---@field width? integer Percentage
---@field height? integer Percentage
---@class VimacsResult
---@field stdout? string
---@field stderr? string
---@field code? integer
---@field error? string Spawn or I/O error
---@class VimacsSign
---@field row integer
---@field last? integer Inclusive end
---@field glyph string Single terminal cell
---@field color string Hex RGB
---@class VimacsPlugin
---@field api? integer
---@field dependencies? string[]
---@field command? string Load on first use
---@field opts? table

---@class Vimacs
---@field api_version integer
---@field root string
---@field config_dir string
---@field state table
vimacs = {}
---@param text string
function vimacs.message(text) end
---@param name string
---@param args? table
function vimacs.core(name,args) end
vimacs.buffer = {}
---@return integer
function vimacs.buffer.current() end
---@return VimacsBuffer[]
function vimacs.buffer.list() end
---@param id? integer
---@return VimacsBuffer
function vimacs.buffer.get(id) end
---@param id? integer
---@param first? integer
---@param last? integer
---@return string[]
function vimacs.buffer.get_lines(id,first,last) end
---Mutate the draft only. Errors discard the draft.
---@param id integer|nil
---@param edit fun(draft:VimacsDraft)
function vimacs.buffer.transaction(id,edit) end
---Main after 0.3.0. Only the inclusive range appears in draft.lines.
---@param id integer|nil
---@param first integer
---@param last integer
---@param edit fun(draft:VimacsDraft)
function vimacs.buffer.edit_range(id,first,last,edit) end
---@param id integer|nil
---@param lines string[]
function vimacs.buffer.set_lines(id,lines) end
function vimacs.buffer.set_cursor(id,row,col) end
function vimacs.buffer.insert(id,text) end
function vimacs.buffer.open(path) end
---@param id? integer
---@return {first:integer,last:integer}[] Inclusive one-based function ranges in source order
function vimacs.buffer.functions(id) end
---@param path string
---@param row integer
---@param split? 'horizontal'|'vertical'
function vimacs.buffer.visit(path,row,split) end
vimacs.fs = {}
---@param path string
---@return VimacsSnapshot
function vimacs.fs.snapshot(path) end
---@param snapshot VimacsSnapshot
---@param lines string[]
function vimacs.fs.update(snapshot,lines) end
function vimacs.buffer.switch(id) end
function vimacs.buffer.close(id,force) end
vimacs.ui = {}
---@param opts VimacsView
---@return integer id Available after 0.3.0
function vimacs.ui.float(opts) end
---@param opts VimacsView
---@return integer id Available after 0.3.0
function vimacs.ui.popup(opts) end
---@param opts VimacsView
---@return integer id Available after 0.3.0
function vimacs.ui.panel(opts) end
---@param opts VimacsView
---@param callback fun(text:string|nil,index:integer|nil,event:{key:string|nil,query:string,position:integer})
---@return integer id Available after 0.3.0
function vimacs.ui.picker(opts,callback) end
---@param id integer|nil
---@param rows VimacsSign[]
function vimacs.ui.gutter(id,rows) end
function vimacs.ui.validate_sign(style) end
---@param opts {title:string,query?:string,width?:integer}
---@param callback fun(value:string)
---@return integer
function vimacs.ui.input(opts,callback) end
---@param id integer|nil
---@param rows {row:integer,text:string,color?:string,hidden?:boolean,conceal?:integer,fold_end?:integer,marker?:{glyph:string,color:string}}[]
function vimacs.ui.decorate(id,rows) end
function vimacs.ui.statusline(text) end
function vimacs.ui.clear() end
---Close one view belonging to this plugin.
---@param id integer
function vimacs.ui.close(id) end
vimacs.diff = {}
---@param base 'head'|'index'
function vimacs.diff.watch(base) end
vimacs.async = {}
---Run directly in the project directory unless cwd is supplied.
---@param argv string[]
---@param callback fun(result:VimacsResult)
---@param cwd? string
---@return integer token
function vimacs.async.run(argv,callback,cwd) end
---@return integer token
function vimacs.async.watch(path,callback) end
---@return integer token
function vimacs.async.timer(ms,callback) end
---@return integer token
function vimacs.async.schedule(callback) end
---@return boolean
function vimacs.async.cancel(token) end
vimacs.commands = {}
---@param name string
---@param callback fun(args:string,context:table)
function vimacs.commands.add(name,callback) end
function vimacs.commands.remove(name) end
function vimacs.commands.run(name,args) end
function vimacs.commands.list() end
vimacs.keymap = {}
function vimacs.keymap.set(mode,keys,callback) end
---@param ext string File extension without dot
---@param key string Single Normal-mode key
---@param callback string|function
function vimacs.keymap.filetype(ext,key,callback) end
function vimacs.keymap.del(mode,keys) end
function vimacs.keymap.leader() end
function vimacs.keymap.winmod() end
function vimacs.keymap.set_leader(key) end
function vimacs.keymap.set_winmod(key) end
vimacs.hooks = {}
function vimacs.hooks.add(event,id,callback) end
function vimacs.hooks.remove(event,id) end
vimacs.window = {}
function vimacs.window.current() end
function vimacs.window.list() end
function vimacs.window.split(path) end
function vimacs.window.hsplit(path) end
function vimacs.window.focus(id) end
function vimacs.window.close(id) end
function vimacs.window.only(id) end
function vimacs.window.resize(delta) end
function vimacs.window.equalize() end
---Toggle the focused pane between maximized and its original split layout.
function vimacs.window.zoom() end
---Exchange the focused window with its neighbor, retaining focus.
function vimacs.window.swap() end
vimacs.plugins = {}
---@param specs table<string,VimacsPlugin>
---@param lock? table<string,string>
function vimacs.plugins.setup(specs,lock) end
function vimacs.plugins.inspect() end
function vimacs.plugins.profile() end
function vimacs.plugins.reload(name) end
function vimacs.plugins.load(name) end
function vimacs.plugins.list() end
function vimacs.plugins.add(spec) end
function vimacs.plugins.install(name) end
function vimacs.plugins.update(name) end
function vimacs.plugins.remove(name) end
function vimacs.plugins.check() end
