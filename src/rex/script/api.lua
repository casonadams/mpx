-- Only these closures can yield work to the Rust driver. Client scripts
-- have no file, process, network, or module-loader capabilities.
local context, cli, location, normalize, array, json, keymap, settings = ...
local suspend, setmetatable = coroutine.yield, setmetatable
coroutine, load, loadfile, dofile, collectgarbage, warn, string.dump = nil, nil, nil, nil, nil, nil, nil
if not cli then print = nil end
local actions, callbacks, timers, hosts = {}, {}, {}, array()
local loading = not cli
local layer = {bindings=array(), removals=array(), modes=array(), diagnostics=array(), actions=array(), hosts=hosts}
local R, api = {json=json,session={},block={},client={},layout={}}, {}
rex = R
-- Only one Lua thread runs at a time. A suspended action must let another
-- client run without inheriting its IDs, target servers or queued actions.
local ctx, queue, depth, running, servers
local function ask(request)
    local c,q,d,active,targets = ctx,queue,depth,running,servers
    local sid,bid,args = R.session_id,R.block_id,R.args
    local answer,err = suspend(request)
    ctx,queue,depth,running,servers = c,q,d,active,targets
    R.session_id,R.block_id,R.args = sid,bid,args
    return answer,err
end
local function enter(c)
    ctx, queue, depth, running = c, array(), 0, false
    servers = c.servers or {}
    c.servers = nil
    R.session_id, R.block_id, R.args = c.session_id, c.block_id, c.args or {}
end
enter(context)

local function diagnostic(where, message, level)
    table.insert(layer.diagnostics, {severity=level or "error",source=where,message=message})
end
local publish,press = keymap(R,layer,location,normalize,array,diagnostic)
local schema=settings(R,layer,location,diagnostic,array,function() return loading end)
local function request(name, p, server, defaults)
    if loading then
        local message=name.." is unavailable while loading the configuration"
        diagnostic(location(),message,"warning")
        return nil,message
    end
    local supplied = p~=nil
    p = p or {}
    if type(p) ~= "table" then error("arguments must be a table", 3) end
    local args = {}
    for k,v in pairs(p) do
        if type(v) == "table" and type(k)=="string" and k:match("block_id$") and v.id then
            args[k] = v.id
            if defaults and k=="block_id" and not p.session_id then args.session_id=v.session_id end
        else args[k] = v end
    end
    if defaults and name:match("^session%.") and not ({["session.list"]=true,["session.create"]=true,
        ["session.attach_all"]=true,["session.bootstrap"]=true})[name] then
        args.session_id = args.session_id or R.session_id
    end
    local op={op="call",method=name,server=server}
    if not server or supplied or next(args) then op.payload=args end
    return ask(op)
end
local function call(name,p)
    return request(name,p,ctx.server,false)
end
local function group(name,server,defaults)
    return setmetatable({}, {__index=function(_, k)
        return function(args)
            local target=server
            if defaults then target=ctx.server end
            return request(name.."."..k,args,target,defaults)
        end
    end})
end
R.call=call
R.session=group("session",nil,true)
R.client=group("client",nil,false)

function R.layout.block(opts) return {block=opts} end
for _,direction in ipairs({"horizontal","vertical"}) do
    R.layout[direction] = function(ratio, a, b)
        return {split={direction=direction,ratio=ratio,before=a,after=b}}
    end
end

local terminal = "com.superlogical.terminal"
local function blocks(server)
    local function send(name,p) return request(name,p,server or ctx.server,false) end
    local function ids()
        if not server then return R.block_id, R.session_id end
    end
    local function method(id, sid, creator, name, opts)
        local args = {}
        for k,v in pairs(opts or {}) do
            if k=="block_id" then id=v
            elseif k=="session_id" then sid=v
            else args[k]=v end
        end
        return send(creator.."."..name,{block_id=id, session_id=sid, args=args})
    end
    local block={}
    function block.call(creator, name, opts)
        local id,sid=ids()
        return method(id,sid,creator,name,opts)
    end
    return setmetatable(block, {__call=function(_, target, creator)
        local id, sid = ids()
        id=target or id
        if not id then error("no block selected",2) end
        if not id:match("^block:") then
            local result, err = send("target.resolve", {kinds={"block"},queries={id},scope={session=sid}})
            local hit = result and result.results[1]
            if not hit or hit.status~="resolved" then error(err or "could not resolve block",2) end
            id,sid=hit.target.block_id,hit.target.session_id
        end
        local b = {id=id,session_id=sid}
        local function check(self) if self~=b then error("use a colon to call a block method",3) end end
        function b:close(opts)
            check(self)
            local p=opts or {}
            p.session_id,p.block_id=sid,id
            return send("block.close",p)
        end
        function b:event(ev)
            check(self)
            local ok,err=send("block.event",{block_id=id,session_id=sid,event=ev})
            return ok and true or nil,err
        end
        function b:call(name,opts)
            check(self)
            return method(id,sid,creator or terminal,name,opts)
        end
        return setmetatable(b,{__index=function(_, k)
            return function(self,opts) check(self) return b:call(k,opts) end
        end})
    end})
end
R.block=blocks()
function R.servers()
    local names={}
    for i,name in ipairs(servers) do names[i]=name end
    return names
end
function R.server(name)
    for _,label in ipairs(servers) do
        if name==label then
            return {session=group("session",label,false),block=blocks(label),
                call=function(method,args) return request(method,args,label,false) end}
        end
    end
    error("rex.server: no server named "..tostring(name).." in this request",2)
end

function R.action(spec)
    local where=location()
    if type(spec)~="table" or type(spec.name)~="string" or not spec.name:match("^[a-z0-9_]+$")
        or type(spec.title)~="string" or type(spec.run)~="function" then
        return diagnostic(where,"expected an action name, title and run function")
    end
    if actions[spec.name] then return diagnostic(where,"duplicate action "..spec.name) end
    local args,err=schema(spec.args)
    if err then return diagnostic(where,err) end
    actions[spec.name]=spec.run
    table.insert(layer.actions,{name=spec.name,title=spec.title,description=spec.description,
        category=spec.category or "Actions",kind="lua",keywords=spec.keywords,args=args,repeats=spec.repeats or nil,source=where})
end
function R.invoke(name,args)
    if loading then
        local message="cannot invoke "..tostring(name).." while loading the configuration"
        diagnostic(location(),message,"warning")
        return nil,message
    end
    local fn=actions[name]
    if fn then
        if depth>=16 then return nil,"action recursion limit" end
        depth=depth+1
        local ok,value,err=pcall(fn,ctx,args or {})
        depth=depth-1
        if not ok then return nil,tostring(value) end
        return value,err
    end
    if cli then
        local reply,err=call("client.action",{session_id=R.session_id,block_id=R.block_id,action=name,args=args,origin=ctx.origin})
        if not reply then return nil,err end
        return reply.result
    end
    return nil,"unknown action "..tostring(name)
end
local function question(kind,options)
    if cli then return nil,"unsupported" end
    if not running or depth~=1 then
        local message="prompts are only available inside a top-level action"
        if loading then diagnostic(location(),message,"warning") end
        return nil,"failed",message
    end
    local answer,err=ask({op="prompt",kind=kind,options=options})
    if err then error(err,3) end
    return answer.value,answer.why,answer.detail
end
R.ui={
    input=function(options) return question("input",options) end,
    pick=function(options) return question("pick",options) end,
}
function R.client.queue(name,args)
    if not ctx.client_id then error("no client selected",2) end
    if cli then return call("client.perform",{client_id=ctx.client_id,action=name,args=args}) end
    table.insert(queue,{action=name,args=args})
end
function R.host(spec)
    if cli then return end
    if not loading then error("hosts can only be declared while loading the configuration",2) end
    table.insert(hosts,{source=location(),host=spec})
end
function R.log(...) if cli then print(...) end end
function R.stop(code) return ask({op="stop",code=code or 0}) end
function R.sleep(seconds) return ask({op="sleep",seconds=seconds}) end
function R.exec(argv,opts) return ask({op="exec",argv=argv,options=opts or {}}) end

local serial=0
local function timer(seconds, fn, repeat_it)
    assert(type(fn)=="function" and type(seconds)=="number" and seconds>0,"invalid timer")
    serial=serial+1
    local id=serial
    timers[id]=fn
    ask({op="timer",id=id,seconds=seconds,recurring=repeat_it})
    return function() timers[id]=nil;ask({op="cancel",id=id}) end
end
function R.after(s,f) return timer(s,f,false) end
function R.every(s,f) return timer(s,f,true) end
function R.on(event,fn)
    assert(type(fn)=="function" and type(event)=="string","invalid handler")
    callbacks[event]=callbacks[event] or {}
    table.insert(callbacks[event], fn)
end
function R.wait(event,filter,timeout)
    if type(filter)=="number" and not timeout then timeout,filter=filter,nil end
    while true do
        local result,err=ask({op="wait",event=event,filter=type(filter)=="table" and filter or nil,seconds=timeout})
        if not result then return nil,err end
        if type(filter)~="function" or filter(result.event,result.context) then return result.event,result.context end
    end
end

function api.layer()
    loading=false
    publish()
    return layer
end
function api.watching() return next(callbacks)~=nil end
function api.action(p)
    enter(p)
    running=true
    local result,err=R.invoke(p.action,p.args)
    running=false
    if err~=nil then error(err,0) end
    if result==true then result=nil end
    return {result=result,client_actions=queue}
end
function api.key(p)
    running=false
    enter(p)
    if press(p) then return {handled=true,client_actions=queue} end
    return {handled=false}
end
function api.event(p)
    enter(p.context)
    if p.timer then
        local fn=timers[p.timer]
        if not p.recurring then timers[p.timer]=nil end
        if fn then fn(ctx) end
    else
        for _,fn in ipairs(callbacks[p.name] or {}) do fn(ctx,p.event) end
        if p.event.type=="block_event" and p.name~="block_event" then
            for _,fn in ipairs(callbacks.block_event or {}) do fn(ctx,p.event) end
        end
    end
end
return api
