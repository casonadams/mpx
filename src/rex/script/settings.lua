-- Preserve declaration order so a whole-rule assignment can replace
-- earlier edits to its members. Rust resolves the result against defaults.
local R, layer, location, diagnostic, array, loading = ...
layer.changes=array()
R.match={}
for _,name in ipairs({"uuid","id","name","any"}) do
    local matcher={match=name}
    R.match[name]=setmetatable(matcher,{__call=function(_,opts)
        return {match=name,prefix=opts.prefix}
    end})
end
function R.match.under(dir) return {match="under",dir=dir} end

-- A flag with a value uses Lua's mixed table form, {"keep", values=1}.
-- Convert just these tables. The rest of the API uses JSON objects or arrays.
local function flag(v)
    if type(v)~="table" or not v[1] then return v end
    local t={}
    for k,val in pairs(v) do t[tostring(k)]=val end
    return t
end
local function flags(v)
    if type(v)~="table" then return v end
    local t={}
    for k,item in pairs(v) do t[k]=flag(item) end
    return t
end
function R.set(key,value)
    if not loading() then error("settings are only available while loading the configuration",2) end
    local where=location()
    if type(key)~="string" or #key==0 or #key>512 or value==nil then
        return diagnostic(where,"expected a setting name and value")
    end
    if key:find("%.flags%.") then value=flag(value)
    elseif key:match("%.flags$") then value=flags(value)
    elseif type(value)=="table" and value.flags then
        local copy={}
        for k,v in pairs(value) do copy[k]=v end
        copy.flags=flags(value.flags)
        value=copy
    end
    table.insert(layer.changes,{key=key,value=value,source=where})
end

local kinds={string=true,number=true,integer=true,boolean=true,object=true,array=true,any=true}
return function(args)
    if args==nil then return end
    if type(args)~="table" then return nil,"expected a table of arguments" end
    if type(args.properties)=="table" or args.type=="object" then return args end
    local props,required={},array()
    for key,kind in pairs(args) do
        if type(key)~="string" or type(kind)~="string" then return nil,"invalid action argument" end
        local name,optional=kind:match("^([a-z]+)(%??)$")
        if not kinds[name] then return nil,"invalid action argument type "..kind end
        props[key]=name=="any" and {} or {type=name}
        if optional=="" then table.insert(required,key) end
    end
    table.sort(required)
    return {type="object",additionalProperties=false,properties=props,required=#required>0 and required or nil}
end
