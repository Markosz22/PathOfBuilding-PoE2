-- Line coverage of the calculation modules for one fixture. coverage.py runs it in an isolated copy of the pin.
-- Argument: fixture path or "minion". Returns "phase\tfile\tline" records: "main" for the loaded build's own
-- calculations, "calc" for the candidate calculations that rankings and workers make, and "live\tfile\tline"
-- for every line that has bytecode in a function ("load" for the main chunk).
local input = ...
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
jit.off()
dofile("HeadlessWrapper.lua")
main.disableDevAutoSave = true

local targets = { ["CalcDefence.lua"] = true, ["CalcOffence.lua"] = true, ["CalcPerform.lua"] = true,
	["CalcTriggers.lua"] = true }
local seen, phase = { main = { }, calc = { } }, "main"
local names = { }
local getinfo = debug.getinfo
debug.sethook(function(_, line)
	local source = getinfo(2, "S").source
	local file = names[source]
	if file == nil then
		file = source:match("([%w_]+%.lua)$") or false
		if file and not targets[file] then file = false end
		names[source] = file
	end
	if file then
		local set = seen[phase]
		set[file .. "\t" .. line] = true
	end
end, "l")

if input == "minion" then
	newBuild()
	build.skillsTab:PasteSocketGroup("Skeletal Sniper 20/0  1")
	build.skillsTab.socketGroupList[1].includeInFullDPS = true
	build.buildFlag = true
else
	local file = assert(io.open(input, "rb"))
	loadBuildFromXML(file:read("*a"))
	file:close()
	build.buildFlag = true
end
runCallback("OnFrame")
runCallback("OnFrame")
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)

-- Candidates as in names_probe.lua: single additions, removals and paths, spread over the tree in ID order.
phase = "calc"
local calcFunc = build.calcsTab:GetMiscCalculator()
local add, remove, paths = { }, { }, { }
for _, node in pairs(build.spec.nodes) do
	if node.modKey ~= "" and not node.ascendancyName then
		if node.alloc then
			remove[#remove + 1] = node
		elseif node.path then
			local list = #node.path > 1 and paths or add
			list[#list + 1] = node
		end
	end
end
local function byId(a, b) return a.id < b.id end
table.sort(add, byId); table.sort(remove, byId); table.sort(paths, byId)
local function every(list, count, make)
	local step = math.max(1, math.floor(#list / count))
	for i = 1, #list, step do calcFunc(make(list[i]), true) end
end
calcFunc({ }, true)
every(add, 30, function(node) return { addNodes = { [node] = true } } end)
every(remove, 10, function(node) return { removeNodes = { [node] = true } } end)
every(paths, 20, function(node)
	local set = { }
	for _, pathNode in ipairs(node.path) do set[pathNode] = true end
	return { addNodes = set }
end)
debug.sethook()

-- Lines with bytecode, from every prototype of each target file.
local util = require("jit.util")
local out = { }
-- The main chunk runs once when the module loads, never in a calculation, so its lines are "load".
local function visit(fn, file, kind)
	local meta = util.funcinfo(fn)
	for pc = 1, meta.bytecodes - 1 do
		local info = util.funcinfo(fn, pc)
		if info.currentline and info.currentline > 0 then out[#out + 1] = kind .. "\t" .. file .. "\t" .. info.currentline end
	end
	for index = 1, meta.gcconsts do
		local child = util.funck(fn, -index)
		if type(child) == "proto" then visit(child, file, "live") end
	end
end
for file in pairs(targets) do
	visit(assert(loadfile("Modules/" .. file)), file, "load")
end
for name, set in pairs(seen) do
	for key in pairs(set) do out[#out + 1] = name .. "\t" .. key end
end
table.sort(out)
return table.concat(out, "\n")
