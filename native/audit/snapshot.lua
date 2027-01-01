-- Run unchanged in a clean upstream checkout and in the native fork.
-- Prefix the fixture with "launch:" for calculator outputs without rankings.
local input = ...
local launch = input:match("^launch:(.+)$")
input = launch or input
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
local ffi = require("ffi")
ffi.cdef[[void Sleep(unsigned long);]]
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
-- Only the fork has this module. Upstream starts as it is, so the comparison covers it.
local items = loadfile("Modules/NativeItems.lua")
if items then items() end
dofile("HeadlessWrapper.lua")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
main.disableDevAutoSave = true
if input == "route-inventory" then
	newBuild()
	local count = 0
	for _ in pairs(build.spec.nodes) do count = count + 1 end
	return tostring(count)
elseif input == "minion" then
	newBuild()
	build.skillsTab:PasteSocketGroup("Skeletal Sniper 20/0  1")
	build.skillsTab.socketGroupList[1].includeInFullDPS = true
	build.buildFlag = true
	runCallback("OnFrame")
	runCallback("OnFrame")
else
	local file = assert(io.open(input, "rb"))
	loadBuildFromXML(file:read("*a"))
	file:close()
end
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
local tab = build.calcsTab
tab.nodePowerMaxDepth = nil
local lines, bytes = {}, ffi.new("double[1]")
local function hex(value)
	return (value:gsub(".", function(c) return ("%02x"):format(c:byte()) end))
end
local function collect(prefix, output)
	for key, value in pairs(output) do
		local name = prefix .. "." .. key
		if type(value) == "number" then
			bytes[0] = value
			lines[#lines+1] = name .. "=" .. hex(ffi.string(bytes, 8))
		elseif type(value) == "boolean" then
			lines[#lines+1] = name .. "=" .. tostring(value)
		elseif type(value) == "string" then
			lines[#lines+1] = name .. "=s:" .. hex(value)
		elseif type(value) == "table" and key == "SkillDPS" then
			-- Preserve ordering even though the field records are sorted.
			for index, skill in ipairs(value) do
				collect(name .. "." .. index, skill)
			end
		elseif type(value) == "table" and (key == "MainHand" or key == "OffHand" or key == "Minion") then
			collect(name, value)
		end
	end
end
collect("MAIN", tab.mainOutput)
collect("CALCS", tab.calcsOutput)
assert(#lines > 0, "Empty build output")
if launch then
	table.sort(lines)
	return table.concat(lines, "\n")
end
local native = os.getenv("POB_POWER_THREADS")
local runs = 0
if native then
	local power = require("Modules.NativePower")
	local calculate = power.calculate
	power.calculate = function(...)
		local scores = assert(calculate(...), "Unexpected serial fallback")
		runs = runs + 1
		return scores
	end
end
local stats = { "CombinedDPS", "combined", "Life", "FullDPS", "TotalEHP", "PhysicalTakenHit" }
if input == "minion" then stats[#stats+1] = "MinionLife" end
local function rank(stat, label)
	tab.powerStat, tab.powerMax, tab.pathPowerQueue = nil, nil, nil
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat == stat or (stat == "combined" and entry.combinedOffDef) then
			tab.powerStat = entry
			break
		end
	end
	assert(tab.powerStat, "Missing ranking " .. stat)
	local before, start = runs, os.clock()
	local function calculate()
		tab:PowerBuilder()
		if tab.pathPowerQueue then tab:PathPowerBuilder() end
	end
	if native then
		tab.miscCalculator[1] = function()
			error("Unexpected serial override for "..(tab.powerStat.stat or "combined"))
		end
		local co = coroutine.create(calculate)
		repeat
			assert(coroutine.resume(co))
			assert(os.clock() - start < 300, "Power timeout")
			-- The workers need the processor, not this loop
			ffi.C.Sleep(1)
		until coroutine.status(co) == "dead"
		assert(runs > before, "No native calculation for " .. stat)
	else
		calculate()
	end
	collect(label .. ".max", tab.powerMax)
	local n = #lines
	for id, node in pairs(build.spec.nodes) do
		collect(label .. "." .. id, node.power)
	end
	assert(#lines > n, "Empty ranking " .. stat)
end
-- Automatic levelling updates the configuration after calculating the base.
-- Compare that first frame before the usual settled rankings.
if build.characterLevelAutoMode and tab.mainEnv.player.level ~= build.characterLevel then
	rank("Life", "initialLife")
end
build.buildFlag = true
runCallback("OnFrame")
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
-- At the level of the rankings
collect("settledMAIN", tab.mainOutput)
collect("settledCALCS", tab.calcsOutput)
for _, stat in ipairs(stats) do rank(stat, stat) end
-- The workers keep outputs. Ranked again, the first stat has to give the same.
if native then
	rank(stats[1], "again")
else
	for i = 1, #lines do
		local rest = lines[i]:match("^" .. stats[1] .. "(%..*)")
		if rest then lines[#lines+1] = "again" .. rest end
	end
end
table.sort(lines)
return table.concat(lines, "\n")
