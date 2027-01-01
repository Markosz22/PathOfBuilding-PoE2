-- Calculate multi-node passive candidates once in this process. node_order.py runs it
-- in fresh processes, because the order of node-keyed tables changes per launch.
-- Argument: fixture path, then optionally "|" and comma-separated target node IDs.
local input = ...
local fixture, targets = input:match("^([^|]+)|?(.*)$")
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
local ffi = require("ffi")
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
-- Only the fork has this module. Upstream starts as it is, so the comparison covers it.
local items = loadfile("Modules/NativeItems.lua")
if items then items() end
dofile("HeadlessWrapper.lua")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
main.disableDevAutoSave = true
local file = assert(io.open(fixture, "rb"))
loadBuildFromXML(file:read("*a"))
file:close()
build.buildFlag = true
runCallback("OnFrame")
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)

-- Record the order in which the environment holds the added nodes.
local calcs = build.calcsTab.calcs
local initEnv, added, order = calcs.initEnv, nil, nil
calcs.initEnv = function(build, mode, override, ...)
	local env, a, b, c = initEnv(build, mode, override, ...)
	if override and override.addNodes == added and not order then
		order = {}
		for id in pairs(env.allocNodes) do
			if added[build.spec.nodes[id]] then order[#order+1] = id end
		end
	end
	return env, a, b, c
end

local bytes = ffi.new("double[1]")
local function hex(value)
	bytes[0] = value
	return (ffi.string(bytes, 8):gsub(".", function(c) return ("%02x"):format(c:byte()) end))
end
local function collect(lines, prefix, output)
	for key, value in pairs(output) do
		if type(value) == "number" then
			lines[#lines+1] = prefix .. key .. "=" .. hex(value)
		elseif type(value) == "table" and (key == "MainHand" or key == "OffHand" or key == "Minion") then
			collect(lines, prefix .. key .. ".", value)
		end
	end
end

local wanted
if targets ~= "" then
	wanted = {}
	for id in targets:gmatch("%d+") do wanted[#wanted+1] = assert(build.spec.nodes[tonumber(id)], id) end
else
	wanted = {}
	for _, node in pairs(build.spec.nodes) do
		if not node.alloc and node.path and #node.path > 1 and build.treeTab:IsPowerReportNode(node) then
			wanted[#wanted+1] = node
		end
	end
	table.sort(wanted, function(a, b) return a.id < b.id end)
end
local calcFunc = build.calcsTab:GetMiscCalculator()
local result = {}
for _, node in ipairs(wanted) do
	assert(node.path and not node.alloc, "Not an unallocated path target")
	added, order = {}, nil
	for _, pathNode in pairs(node.path) do added[pathNode] = true end
	local lines = {}
	collect(lines, "", calcFunc({ addNodes = added }, true))
	table.sort(lines)
	result[#result+1] = node.id .. " order=" .. table.concat(order, ",") .. "\n" .. table.concat(lines, "\n")
end
return table.concat(result, "\n#\n")
