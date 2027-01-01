-- Log every modifier name that code outside the stores reads, with the reading line and phase. Lines in calcLib
-- wrappers and CalcBreakdown.lua report their caller, as names.py scans the callers' arguments.
-- names.py --validate runs it in an isolated copy of the pin. Argument: fixture path or "minion".
local input = ...
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("HeadlessWrapper.lua")
main.disableDevAutoSave = true

local first = { Sum = 3, SumPositiveValues = 3, SumNegativeValues = 3, Tabulate = 3, HasMod = 3, Combine = 3,
	More = 2, Flag = 2, Override = 2, List = 2, Max = 2, GetCondition = 1, GetMultiplier = 1 }
local prefix = { GetCondition = "Condition:", GetMultiplier = "Multiplier:" }
local store = { ["ModStore.lua"] = true, ["ModDB.lua"] = true, ["ModList.lua"] = true }
local seen, depth = { }, 0

local function site()
	local level = 3
	while true do
		local info = debug.getinfo(level, "Slf")
		if not info then return "?", 0 end
		local file = info.short_src:match("[^/\\]+$") or info.short_src
		if not (store[file] or file == "CalcBreakdown.lua" or info.func == calcLib.mod or info.func == calcLib.mods or info.func == calcLib.val) then
			return info.short_src, info.currentline
		end
		level = level + 1
	end
end

-- Phase of the read: "before" in calcs.initEnv, and in calcs.perform until it calls calcs.defence for the player.
-- "after" from there on, including code that runs once calcs.perform has returned, until the next calculation
-- starts. "outside" before the first calculation, for example while items are parsed.
local phase = { "outside" }
local calcs = build.calcsTab.calcs
for _, fn in ipairs({ "initEnv", "perform" }) do
	local original = calcs[fn]
	calcs[fn] = function(...)
		if fn == "initEnv" and #phase == 1 then phase[1] = "outside" end
		phase[#phase + 1] = "before"
		local results = { pcall(original, ...) }
		phase[#phase] = nil
		if fn == "perform" then phase[#phase] = "after" end
		if not results[1] then error(results[2], 0) end
		return unpack(results, 2, table.maxn(results))
	end
end
local defence = calcs.defence
calcs.defence = function(env, actor, ...)
	if actor == env.player then phase[#phase] = "after" end
	return defence(env, actor, ...)
end

local function hook(class, method)
	local original = class[method]
	class[method] = function(self, ...)
		depth = depth + 1
		if depth == 1 then
			local source, line = site()
			local args = { ... }
			for i = first[method], prefix[method] and first[method] or select("#", ...) do
				local name = args[i]
				if type(name) == "string" then
					seen[source .. "\t" .. line .. "\t" .. (prefix[method] or "") .. name .. "\t" .. phase[#phase]] = true
				end
			end
		end
		local results = { pcall(original, self, ...) }
		depth = depth - 1
		if not results[1] then error(results[2], 0) end
		return unpack(results, 2)
	end
end
for _, className in ipairs({ "ModStore", "ModDB", "ModList" }) do
	local class = common.classes[className]
	for method in pairs(first) do
		if class[method] then hook(class, method) end
	end
end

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

-- Candidates: single additions, removals and paths, spread over the tree in ID order.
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
every(add, 60, function(node) return { addNodes = { [node] = true } } end)
every(remove, 20, function(node) return { removeNodes = { [node] = true } } end)
every(paths, 40, function(node)
	local set = { }
	for _, pathNode in ipairs(node.path) do set[pathNode] = true end
	return { addNodes = set }
end)

local lines = { }
for key in pairs(seen) do lines[#lines + 1] = key end
table.sort(lines)
return table.concat(lines, "\n")
