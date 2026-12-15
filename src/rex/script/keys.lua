-- Keep callbacks inside the VM. Project only the active bindings onto the
-- wire, including a removal when it also needs to mask a client's defaults.
local R, layer, location, normalize, array, diagnostic = ...
local entries, modes = {}, {}
local handles = setmetatable({}, {__mode="k"})
local active = false
local function valid(name)
    return type(name)=="string" and #name<=128 and name~="root" and name:match("^[a-z0-9_%-]+$")
end
local function declare(name)
    if name and not modes[name] then
        modes[name]={name=name,exclusive=false}
        table.insert(layer.modes,modes[name])
    end
    return modes[name]
end
local function parse(spec, where)
    if type(spec)~="string" then return diagnostic(where,"expected a key string") end
    local mode, tail=spec:match("^([^/]*)/(.*)$")
    if mode and not valid(mode) then return diagnostic(where,"invalid mode name "..mode) end
    local keys=array()
    for s in ((tail or spec)..">"):gmatch("(.-)>") do
        local key=#s>0 and #s<=128 and normalize(s)
        if not key then return diagnostic(where,"invalid key in "..spec) end
        if #keys>=32 then return diagnostic(where,"key sequence too long") end
        keys[#keys+1]=key
    end
    return {keys=keys,mode=mode,source=where}
end
function R.bind(spec,action,args)
    local where=location()
    local wire=parse(spec,where)
    if not wire then return end
    local entry={key=table.concat(wire.keys,">"),wire=wire}
    if type(action)=="function" then
        if wire.mode then return diagnostic(where,"a mode requires a named action") end
        entry.fn=action
        wire.action="client.key.forward"
    elseif type(action)=="string" and action~="" and (args==nil or type(args)=="table") then
        if active then error("only function bindings can change after load",2) end
        wire.action,wire.args=action,args
        entry.action=action
    else
        return diagnostic(where,"invalid binding action or arguments")
    end
    declare(wire.mode)
    table.insert(entries,entry)
end
local function remove(list,match)
    local count=0
    for i=#list,1,-1 do
        if match(list[i]) then table.remove(list,i);count=count+1 end
    end
    return count
end
function R.unbind(spec,target)
    local where=location()
    if type(spec)=="table" then
        if active then error("binding lists are only available at load",2) end
        local ref=handles[spec]
        if ref then return remove(entries,function(b) return b==ref end) end
        local name=spec.mode
        if not valid(name) or spec.key~=nil then return diagnostic(where,"expected a mode or a binding") end
        modes[name]=nil
        remove(layer.modes,function(m) return m.name==name end)
        table.insert(layer.removals,{mode=name,source=where})
        return remove(entries,function(b) return b.wire.mode==name end)
    end
    local wire=parse(spec,where)
    if not wire then return end
    if active and type(target)~="function" then error("only function bindings can change after load",2) end
    if type(target)~="function" then
        if target~=nil and type(target)~="string" then return diagnostic(where,"invalid unbind target") end
        wire.action=target
        table.insert(layer.removals,wire)
        declare(wire.mode)
    end
    local key=table.concat(wire.keys,">")
    return remove(entries,function(b)
        return b.wire.mode==wire.mode and b.key==key and (target==nil or b.fn==target or b.action==target)
    end)
end
function R.bindings(filter)
    if active then error("bindings are only available at load",2) end
    local result=array()
    filter=filter or {}
    for _,b in ipairs(entries) do
        local w=b.wire
        if (not filter.key or filter.key==b.key) and (not filter.mode or filter.mode==w.mode)
            and (not filter.action or filter.action==b.action) then
            local item={key=b.key,mode=w.mode,args=w.args,source=w.source,action=b.action,fn=b.fn}
            handles[item]=b
            table.insert(result,item)
        end
    end
    return result
end
function R.mode(name,options)
    if active then error("modes are only available at load",2) end
    local where=location()
    if not valid(name) then return diagnostic(where,"invalid mode name") end
    options=options or {}
    if type(options)~="table" or (options.exclusive~=nil and type(options.exclusive)~="boolean") then
        return diagnostic(where,"expected mode options with boolean exclusive")
    end
    for k in pairs(options) do
        if k~="exclusive" then diagnostic(where,"unknown mode option "..tostring(k),"warning") end
    end
    local mode=declare(name)
    if mode.source then diagnostic(where,"replacing mode "..name,"warning") end
    mode.source,mode.exclusive=where,options.exclusive or false
end
function R.modes()
    if active then error("modes are only available at load",2) end
    local result=array()
    for _,m in ipairs(layer.modes) do
        table.insert(result,{name=m.name,exclusive=m.exclusive,source=m.source})
    end
    return result
end
local function publish()
    active=true
    layer.bindings=array()
    for _,b in ipairs(entries) do table.insert(layer.bindings,b.wire) end
end
local function press(ctx)
    local event=type(ctx.key)=="table" and ctx.key or {key=ctx.key}
    event.keybinding=ctx.sequence:match("[^>]+$")
    event.prefix=ctx.prefix
    -- A callback can unbind itself. Only consider callbacks present when
    -- the key arrived, newest first.
    local callbacks={}
    for i=#entries,1,-1 do
        local b=entries[i]
        if b.key==ctx.sequence and b.fn then table.insert(callbacks,b.fn) end
    end
    for _,fn in ipairs(callbacks) do
        if fn(ctx,event) then return true end
    end
end
return publish,press
