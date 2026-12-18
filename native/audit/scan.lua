-- Compile only. Never invoke a chunk from the inventory.
local info = require("jit.util")
local result = {}
local function visit(fn)
	local meta = info.funcinfo(fn)
	result[#result+1] = ("%d,%d,%d"):format(meta.linedefined, meta.lastlinedefined, meta.bytecodes)
	for index = 1, meta.gcconsts do
		local child = info.funck(fn, -index)
		if type(child) == "proto" then visit(child) end
	end
end
for path in (...):gmatch("[^\n]+") do
	local fn, message = loadfile(path)
	result[#result+1] = "@" .. path
	if fn then visit(fn) else result[#result+1] = "!" .. message:gsub("\n", " ") end
end
return table.concat(result, "\n")
