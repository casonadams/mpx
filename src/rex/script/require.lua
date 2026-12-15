local chunk, cache, loading = ..., {}, {}
function require(name)
    if type(name) ~= "string" then error("expected a Lua module name", 2) end
    if cache[name] ~= nil then return cache[name] end
    if loading[name] then error("circular import of " .. name, 2) end
    local run = chunk(name)
    loading[name] = true
    local ok, value = pcall(run, name)
    loading[name] = nil
    if not ok then error(value, 2) end
    if value == nil then value = true end
    cache[name] = value
    return value
end
